//! Messung Paket 7 (Stufe A): Index über ein Laufwerk aufbauen, speichern, laden, Suchzeiten.
//! Nur lesend; der Index landet in `%TEMP%\flink-test\index-messung` (nicht im App-Ordner).
//!
//! `cargo run -p flink-search --release --example suche_messen -- [Wurzel, Standard C:\]`

use flink_search::{build, store, BuildOptions, Progress, Query, RunOptions};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "C:\\".into()));
    let dir = std::env::temp_dir().join("flink-test").join("index-messung");
    println!("Wurzel: {}", root.display());

    for (label, background) in [("normal", false), ("Hintergrund-Priorität", true)] {
        let t = Instant::now();
        let p = Progress::default();
        let opts = BuildOptions { background, exclude: vec![root.join("$Recycle.Bin"), root.join("System Volume Information")], ..Default::default() };
        let ix = build(&root, &opts, &AtomicBool::new(false), &p).expect("Aufbau");
        println!("Aufbau ({label}): {} Einträge in {}", ix.live_len(), ms(t.elapsed()));
        if background {
            break;
        }
    }

    let t = Instant::now();
    let opts = BuildOptions { exclude: vec![root.join("$Recycle.Bin"), root.join("System Volume Information")], ..Default::default() };
    let ix = build(&root, &opts, &AtomicBool::new(false), &Progress::default()).expect("Aufbau");
    let build_time = t.elapsed();
    let file = dir.join(store::file_name(&root));
    let t = Instant::now();
    store::save(&ix, &file).expect("speichern");
    let save_time = t.elapsed();
    let file_size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let t = Instant::now();
    let loaded = store::load(&file).expect("laden");
    let load_time = t.elapsed();
    assert_eq!(loaded.len(), ix.len());
    drop(loaded);

    println!(
        "Einträge {} | Aufbau {} | Speicher {:.0} MB | Datei {:.0} MB | speichern {} | laden {}",
        ix.live_len(),
        ms(build_time),
        ix.memory_bytes() as f64 / 1048576.0,
        file_size as f64 / 1048576.0,
        ms(save_time),
        ms(load_time)
    );

    let queries = [
        "flink", "rust", "main.rs", "*.pdf", "ext:pdf", "*.rs", "urlaub jpg", "a", "e", "size:>100mb",
        "date:heute", "ext:jpg size:>5mb", "*bericht*2026*", "xyzgibtsnicht",
    ];
    let mut rows = Vec::new();
    for q in queries {
        let parsed = Query::parse(q);
        let o = RunOptions { limit: 5_000, ..Default::default() };
        let mut tq = Vec::new();
        let mut tr = Vec::new();
        let mut total = 0;
        for _ in 0..7 {
            let t = Instant::now();
            let h = flink_search::query::run(&ix, &parsed, &o);
            tq.push(t.elapsed());
            // Anzeige: Pfade der ersten 5 000 Treffer bauen.
            let paths: usize = h.ids.iter().map(|&i| ix.path(i).as_os_str().len()).sum();
            std::hint::black_box(paths);
            tr.push(t.elapsed());
            total = h.total;
        }
        let (a, b) = (median(tq), median(tr));
        println!("{q:<22} {total:>9} Treffer  Suche {:>9}  inkl. Pfade {:>9}", ms(a), ms(b));
        rows.push((q, total, a, b));
    }

    // Markdown-Block für docs/messwerte.md
    println!("\n---- für messwerte.md ----");
    println!("| Anfrage | Treffer | Suche | mit Pfaden (≤ 5 000) |");
    println!("|---|---:|---:|---:|");
    for (q, total, a, b) in rows {
        println!("| `{q}` | {total} | {} | {} |", ms(a), ms(b));
    }
    let _ = std::fs::remove_file(&file);
}
