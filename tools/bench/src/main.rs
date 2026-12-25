//! Messwerkzeug: legt Testordner in `%TEMP%\flink-bench` an (nie in echten Ordnern), misst
//! Lesen, Sortieren und Filtern und schreibt `docs/messwerte.md`.
//!
//! Aufruf (immer als Release messen):
//!   cargo run -p flink-bench --release -- [--sizes 1000,10000,100000] [--runs 7]
//!                                          [--no-powershell] [--no-write] [--clean]

use flink_core::{
    read_dir_chunked, sort, spawn_load, Filter, Folder, FolderOptions, LoadEvent, LoadOptions,
    Listing, SortKey, SortSpec, Status,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

struct Args {
    sizes: Vec<usize>,
    runs: usize,
    powershell: bool,
    write: bool,
    clean: bool,
}

fn parse_args() -> Args {
    let mut a = Args { sizes: vec![1_000, 10_000, 100_000], runs: 7, powershell: true, write: true, clean: false };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--sizes" => {
                a.sizes = it.next().unwrap_or_default().split(',').filter_map(|s| s.trim().parse().ok()).collect()
            }
            "--runs" => a.runs = it.next().and_then(|s| s.parse().ok()).unwrap_or(7).max(1),
            "--no-powershell" => a.powershell = false,
            "--no-write" => a.write = false,
            "--clean" => a.clean = true,
            _ => {
                eprintln!("Unbekannt: {x}");
                std::process::exit(2);
            }
        }
    }
    a
}

fn bench_root() -> PathBuf {
    std::env::temp_dir().join("flink-bench")
}

const WORDS: [&str; 6] = ["Bericht", "foto", "Rechnung", "Notiz", "Übersicht", "data"];
const EXTS: [&str; 6] = ["txt", "jpg", "pdf", "docx", "rs", "png"];

/// Testordner mit `n` Einträgen (jeder 500. ein Ordner). Wird wiederverwendet, wenn vorhanden.
fn ensure_folder(n: usize) -> std::io::Result<PathBuf> {
    let dir = bench_root().join(format!("n{n}"));
    let marker = bench_root().join(format!("n{n}.ok"));
    if marker.exists() && dir.exists() {
        return Ok(dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    eprintln!("Lege {n} Einträge in %TEMP%\\flink-bench\\n{n} an …");
    let t = Instant::now();
    let threads = std::thread::available_parallelism().map(|p| p.get()).unwrap_or(4).min(8);
    std::thread::scope(|s| -> std::io::Result<()> {
        let mut hs = Vec::new();
        for k in 0..threads {
            let dir = &dir;
            hs.push(s.spawn(move || -> std::io::Result<()> {
                let mut i = k;
                while i < n {
                    // Verstreute Nummern, damit natürliches Sortieren echte Arbeit hat.
                    let num = (i * 7919) % n;
                    let word = WORDS[i % WORDS.len()];
                    if i % 500 == 0 {
                        std::fs::create_dir(dir.join(format!("{word} Ordner {num}")))?;
                    } else {
                        let f = std::fs::File::create(dir.join(format!("{word} {num}.{}", EXTS[i % EXTS.len()])))?;
                        // Klein halten (passt in die MFT, belegt keinen Platz), aber unterschiedlich.
                        f.set_len(((i * 37) % 700) as u64)?;
                    }
                    i += threads;
                }
                Ok(())
            }));
        }
        for h in hs {
            h.join().expect("Faden")?;
        }
        Ok(())
    })?;
    std::fs::write(&marker, n.to_string())?;
    eprintln!("  fertig in {:.1} s", t.elapsed().as_secs_f64());
    Ok(dir)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn read_all(dir: &Path) -> Listing {
    let never = AtomicBool::new(false);
    let mut out = Listing::new();
    let o = LoadOptions::default();
    read_dir_chunked(dir, o.first_chunk, o.chunk, &never, |c| {
        out.append(&c);
        true
    })
    .expect("lesen");
    out
}

fn time_sort(l: &Listing, key: SortKey) -> f64 {
    let mut v: Vec<u32> = l.live_indices().collect();
    let t = Instant::now();
    sort::sort_indices(l, &mut v, &SortSpec::new(key, false));
    let r = ms(t.elapsed());
    std::hint::black_box(&v);
    r
}

#[derive(Default, Clone)]
struct Row {
    n: usize,
    first_rows: f64,
    read: f64,
    sort_name: f64,
    sort_size: f64,
    sort_date: f64,
    read_sort: f64,
    folder_ready: f64,
    filter: f64,
    std_fs: f64,
    ps_gci: Option<f64>,
    ps_shell: Option<f64>,
    mem_mb: f64,
}

fn measure(dir: &Path, n: usize, runs: usize, ps: bool) -> Row {
    let mut first = Vec::new();
    let mut read = Vec::new();
    let mut s_name = Vec::new();
    let mut s_size = Vec::new();
    let mut s_date = Vec::new();
    let mut total = Vec::new();
    let mut ready = Vec::new();
    let mut filt = Vec::new();
    let mut stdfs = Vec::new();
    let mut mem = 0.0;

    // Einmal aufwärmen (Dateisystem-Zwischenspeicher füllen).
    let _ = read_all(dir);

    for _ in 0..runs {
        // Erste Zeilen: Zeit bis zum ersten Stück aus dem Hintergrund-Laden.
        let t = Instant::now();
        let h = spawn_load(dir.to_path_buf(), &LoadOptions::default(), None);
        match h.recv_timeout(Duration::from_secs(30)) {
            Some(LoadEvent::Chunk(_)) | Some(LoadEvent::Done { .. }) => {}
            Some(LoadEvent::Failed(e)) => panic!("{e}"),
            None => panic!("Zeitüberschreitung"),
        }
        first.push(ms(t.elapsed()));
        drop(h);

        let t = Instant::now();
        let l = read_all(dir);
        let r = ms(t.elapsed());
        assert_eq!(l.live_len(), n, "Anzahl stimmt nicht");
        read.push(r);
        mem = l.memory_bytes() as f64 / 1_048_576.0;

        let sn = time_sort(&l, SortKey::Name);
        s_name.push(sn);
        s_size.push(time_sort(&l, SortKey::Size));
        s_date.push(time_sort(&l, SortKey::Modified));
        total.push(r + sn);

        let all: Vec<u32> = l.live_indices().collect();
        let t = Instant::now();
        let hits = Filter::new("foto 12").apply(&l, &all);
        filt.push(ms(t.elapsed()));
        std::hint::black_box(hits);

        // So wie die Oberfläche es nutzt: Folder öffnen bis "fertig" (Stücke einmischen inklusive).
        let t = Instant::now();
        let mut f = Folder::open(dir, SortSpec::default(), FolderOptions { watch: false, ..Default::default() }, None);
        while *f.status() != Status::Ready {
            f.poll();
            if let Status::Failed(e) = f.status() {
                panic!("{e}");
            }
            std::thread::yield_now();
        }
        ready.push(ms(t.elapsed()));
        assert_eq!(f.total(), n);

        // Vergleich: der übliche Rust-Weg (read_dir + Metadaten pro Datei).
        let t = Instant::now();
        let mut c = 0u64;
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            c += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
        std::hint::black_box(c);
        stdfs.push(ms(t.elapsed()));
    }

    let (ps_gci, ps_shell) = if ps { powershell(dir, runs.min(5)) } else { (None, None) };

    Row {
        n,
        first_rows: median(first),
        read: median(read),
        sort_name: median(s_name),
        sort_size: median(s_size),
        sort_date: median(s_date),
        read_sort: median(total),
        folder_ready: median(ready),
        filter: median(filt),
        std_fs: median(stdfs),
        ps_gci,
        ps_shell,
        mem_mb: mem,
    }
}

/// Zeiten von PowerShell `Get-ChildItem` und Shell-Namensraum (`Shell.Application`), gemessen
/// innerhalb von PowerShell (Startzeit zählt nicht). Median in ms.
fn powershell(dir: &Path, runs: usize) -> (Option<f64>, Option<f64>) {
    let p = dir.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$p='{p}'; $null = Get-ChildItem -LiteralPath $p -Force; \
         $a=@(); 1..{runs} | % {{ $a += (Measure-Command {{ Get-ChildItem -LiteralPath $p -Force | Out-Null }}).TotalMilliseconds }}; \
         $sh = New-Object -ComObject Shell.Application; $b=@(); \
         1..{runs} | % {{ $b += (Measure-Command {{ $f = $sh.NameSpace($p); $null = $f.Items().Count }}).TotalMilliseconds }}; \
         ($a -join ';') + '|' + ($b -join ';')"
    );
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output();
    let Ok(out) = out else { return (None, None) };
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().rev().find(|l| l.contains('|')).unwrap_or("");
    let parse = |s: &str| -> Option<f64> {
        let v: Vec<f64> = s.split(';').filter_map(|x| x.trim().replace(',', ".").parse().ok()).collect();
        (!v.is_empty()).then(|| median(v))
    };
    let mut parts = line.split('|');
    (parts.next().and_then(parse), parts.next().and_then(parse))
}

fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86_400) as i64;
    // Tage seit 1970 → Datum (Algorithmus nach H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{d:02}.{m:02}.{y}")
}

fn fmt(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.0}")
    }
}

fn opt(v: Option<f64>) -> String {
    v.map(fmt).unwrap_or_else(|| "–".into())
}

fn report(rows: &[Row], runs: usize) -> String {
    let mut s = String::new();
    s.push_str("# Flink – Messwerte\n\n");
    s.push_str(&format!(
        "Stand: {} · erzeugt von `tools/bench` (Release-Build) · Median aus {runs} Läufen · \
         warmer Dateisystem-Zwischenspeicher · {} logische Kerne · Testordner in `%TEMP%\\flink-bench`.\n\n",
        today(),
        std::thread::available_parallelism().map(|p| p.get()).unwrap_or(0)
    ));
    s.push_str("Alle Zeiten in Millisekunden.\n\n");
    s.push_str("## Flink\n\n");
    s.push_str("| Einträge | erste Zeilen | lesen | sortieren Name | Größe | Datum | lesen + sortieren | Folder fertig | filtern | Speicher (MB) |\n");
    s.push_str("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for r in rows {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | **{}** | {} | {} | {:.1} |\n",
            r.n, fmt(r.first_rows), fmt(r.read), fmt(r.sort_name), fmt(r.sort_size), fmt(r.sort_date),
            fmt(r.read_sort), fmt(r.folder_ready), fmt(r.filter), r.mem_mb
        ));
    }
    s.push_str("\n- *erste Zeilen*: vom Start des Hintergrund-Ladens bis das erste Stück (256 Einträge) da ist.\n");
    s.push_str("- *Folder fertig*: `Folder::open` bis Status „fertig“, inklusive stückweisem Einmischen und Sortieren (so wie die Oberfläche es nutzt).\n");
    s.push_str("- *filtern*: Filter „foto 12“ über alle Einträge.\n\n");
    s.push_str("## Vergleich\n\n");
    s.push_str("| Einträge | Flink lesen + sortieren | Rust `read_dir` + Metadaten | PowerShell `Get-ChildItem` | Shell-Namensraum (Explorer-Unterbau) |\n");
    s.push_str("|---:|---:|---:|---:|---:|\n");
    for r in rows {
        s.push_str(&format!(
            "| {} | **{}** | {} | {} | {} |\n",
            r.n, fmt(r.read_sort), fmt(r.std_fs), opt(r.ps_gci), opt(r.ps_shell)
        ));
    }
    s.push_str("\n- Rust `read_dir` nutzt unter Windows ebenfalls `FindNextFileW` und ist daher ähnlich schnell; ");
    s.push_str("Flinks „lesen“ enthält zusätzlich das Anlegen der Sortierschlüssel (gefaltete Namen), die das Sortieren danach schnell machen.\n");
    s.push_str("- PowerShell-Zeiten innerhalb von PowerShell gemessen (`Measure-Command`, ohne Startzeit).\n");
    s.push_str("- Shell-Namensraum = `Shell.Application.NameSpace(…).Items()`, dieselbe Schicht, über die der Explorer Ordner aufzählt. Nur eine Näherung: ");
    s.push_str("die echte Explorer-Ladezeit (bis die Liste sichtbar ist) lässt sich nicht automatisch messen, sie ist eher länger (Symbole, Spalten, Gruppierung).\n\n");
    s.push_str("## Abnahme Paket 2\n\n");
    if let Some(r) = rows.iter().find(|r| r.n == 100_000) {
        let ok = |b: bool| if b { "erfüllt" } else { "**nicht erfüllt**" };
        s.push_str(&format!(
            "- 100 000 Dateien gelesen und sortiert < 400 ms: {} ms → {}\n",
            fmt(r.read_sort), ok(r.read_sort < 400.0)
        ));
        s.push_str(&format!(
            "- Über `Folder` (wie in der Oberfläche) komplett < 400 ms: {} ms → {}\n",
            fmt(r.folder_ready), ok(r.folder_ready < 400.0)
        ));
        s.push_str(&format!(
            "- Erste Zeilen < 100 ms: {} ms → {}\n",
            fmt(r.first_rows), ok(r.first_rows < 100.0)
        ));
    } else {
        s.push_str("- (Kein Lauf mit 100 000 Einträgen.)\n");
    }
    // Eigene Dateien, die dieses Werkzeug nicht überschreibt
    s.push_str("\n## Suche (Paket 7)\n\n");
    s.push_str("Eigene Datei: [messwerte-suche.md](messwerte-suche.md).\n");
    s.push_str("Kurz: 1,95 Mio. Einträge auf C:, jede Suche 1–13 ms (Ziel < 50 ms erfüllt), Index 163 MB RAM.\n");
    s.push_str("\n## Start, Infobereich, Speicher (Paket 8)\n\n");
    s.push_str("Eigene Datei: [messwerte-start.md](messwerte-start.md) (`python tools/startzeit.py <flink.exe>`).\n");
    s
}

fn main() {
    let args = parse_args();
    if args.clean {
        let _ = std::fs::remove_dir_all(bench_root());
        eprintln!("Testordner gelöscht.");
        return;
    }
    if cfg!(debug_assertions) {
        eprintln!("Hinweis: Debug-Build – für echte Werte mit --release messen.");
    }
    let mut rows = Vec::new();
    for &n in &args.sizes {
        let dir = ensure_folder(n).expect("Testordner anlegen");
        eprintln!("Messe {n} Einträge …");
        let r = measure(&dir, n, args.runs, args.powershell);
        eprintln!(
            "  erste Zeilen {} ms · lesen {} ms · sortieren {} ms · gesamt {} ms · Folder {} ms · GCI {} ms · Shell {} ms",
            fmt(r.first_rows), fmt(r.read), fmt(r.sort_name), fmt(r.read_sort), fmt(r.folder_ready),
            opt(r.ps_gci), opt(r.ps_shell)
        );
        rows.push(r);
    }
    let text = report(&rows, args.runs);
    if args.write {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("docs").join("messwerte.md");
        std::fs::write(&docs, &text).expect("messwerte.md schreiben");
        eprintln!("Geschrieben: docs/messwerte.md");
    } else {
        println!("{text}");
    }
}
