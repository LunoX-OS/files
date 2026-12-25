//! Suchanfragen: Wörter und Platzhalter wie beim Ordnerfilter (`flink_core::Filter`), dazu
//! `ext:pdf`, `size:>100mb`, `date:heute`, `typ:ordner`. Ausführung parallel über den Index.
//!
//! Schnellweg: Das längste feste Stück der Anfrage wird mit `memchr::memmem` im Schlüsselpuffer
//! gesucht; nur diese Einträge werden genauer geprüft.

use crate::index::{Index, NONE};
use flink_core::sort::fold;
use flink_core::Filter;
use memchr::memmem::Finder;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const HIDDEN: u32 = 0x2;

/// Nur Ordner, nur Dateien oder beides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Any,
    Dirs,
    Files,
}

/// Ortszeit-Umrechnung für `date:`. Unter Windows mit der echten Zeitzone, in Tests fest.
pub trait Clock {
    /// Heutiges Datum (Jahr, Monat, Tag) in Ortszeit.
    fn today(&self) -> (i32, u32, u32);
    /// Mitternacht (Ortszeit) dieses Tages als Unix-Sekunden.
    fn local_midnight(&self, y: i32, m: u32, d: u32) -> i64;
}

/// Eine zerlegte Suchanfrage.
#[derive(Clone, Debug, Default)]
pub struct Query {
    name: Filter,
    driver: Option<Vec<u8>>,
    exts: Vec<String>,
    size: Option<(u64, u64)>,
    date: Option<(i64, i64)>,
    kind: Kind,
    /// Filter, die nicht verstanden wurden (zum Anzeigen).
    pub problems: Vec<String>,
}

impl Query {
    /// Zerlegt mit der Ortszeit des Rechners.
    pub fn parse(s: &str) -> Query {
        Query::parse_with(s, &crate::time::SystemClock)
    }

    pub fn parse_with(s: &str, clock: &dyn Clock) -> Query {
        let mut q = Query::default();
        let mut words: Vec<String> = Vec::new();
        for tok in s.split_whitespace() {
            let (head, val) = match tok.split_once(':') {
                Some((h, v)) => (h.to_lowercase(), v),
                None => (String::new(), ""),
            };
            match head.as_str() {
                "ext" | "endung" => {
                    let before = q.exts.len();
                    q.exts.extend(
                        val.split([',', ';', '|'])
                            .map(|e| fold(e.trim_start_matches('.')))
                            .filter(|e| !e.is_empty()),
                    );
                    if q.exts.len() == before {
                        q.problems.push(tok.to_string());
                    }
                }
                "size" | "größe" | "groesse" | "grosse" => match parse_size(val) {
                    Some(r) => q.size = Some(intersect(q.size, r)),
                    None => q.problems.push(tok.to_string()),
                },
                "date" | "datum" | "dm" => match parse_date(val, clock) {
                    Some(r) => q.date = Some(intersect(q.date, r)),
                    None => q.problems.push(tok.to_string()),
                },
                "typ" | "type" | "art" => match fold(val).as_str() {
                    "ordner" | "order" | "dir" | "folder" => q.kind = Kind::Dirs,
                    "datei" | "dateien" | "file" | "files" => q.kind = Kind::Files,
                    _ => q.problems.push(tok.to_string()),
                },
                // Alles andere (auch "C:") ist ein normales Suchwort.
                _ => words.push(tok.to_string()),
            }
        }
        let text = words.join(" ");
        q.name = Filter::new(&text);
        q.driver = pick_driver(&text, &q.exts);
        q
    }

    /// Ohne Wörter und ohne Filter: nichts zu suchen.
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.exts.is_empty() && self.size.is_none() && self.date.is_none()
            && self.kind == Kind::Any
    }

    fn matches(&self, ix: &Index, i: u32, show_hidden: bool) -> bool {
        let n = ix.node(i);
        if !n.is_alive() || i == 0 {
            return false;
        }
        if !show_hidden && n.attrs & HIDDEN != 0 {
            return false;
        }
        self.matches_entry(ix.key(i), n.is_dir(), n.size, n.mtime as i64)
    }

    /// Gemeinsame Prüfung für die Ordneransicht und den Laufwerksindex.
    pub fn matches_entry(&self, key: &str, dir: bool, size: u64, modified_unix: i64) -> bool {
        match self.kind {
            Kind::Dirs if !dir => return false,
            Kind::Files if dir => return false,
            _ => {}
        }
        if !self.name.is_empty() && !self.name.matches_key(key) {
            return false;
        }
        if !self.exts.is_empty() {
            if dir {
                return false;
            }
            let Some((_, ext)) = key.rsplit_once('.') else { return false };
            if !self.exts.iter().any(|e| e == ext) {
                return false;
            }
        }
        if let Some((lo, hi)) = self.size {
            if dir || size < lo || size > hi {
                return false;
            }
        }
        if let Some((from, to)) = self.date {
            let t = modified_unix;
            if t < from || t >= to {
                return false;
            }
        }
        true
    }
}

fn intersect<T: Ord + Copy>(prev: Option<(T, T)>, r: (T, T)) -> (T, T) {
    match prev {
        Some((a, b)) => (a.max(r.0), b.min(r.1)),
        None => r,
    }
}

/// Längstes festes Stück (gefaltet), das in jedem Treffer vorkommen muss.
fn pick_driver(text: &str, exts: &[String]) -> Option<Vec<u8>> {
    let folded = fold(text);
    let best = folded
        .split_whitespace()
        .flat_map(|w| w.split(['*', '?']))
        .max_by_key(|s| s.len())
        .filter(|s| !s.is_empty())
        .map(|s| s.as_bytes().to_vec());
    match (best, exts) {
        (Some(b), [e]) if b.len() < e.len() + 2 => Some(ext_needle(e)),
        (Some(b), _) => Some(b),
        (None, [e]) => Some(ext_needle(e)),
        _ => None,
    }
}

/// ".pdf\0": trifft genau die Namen, die auf .pdf enden.
fn ext_needle(e: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(e.len() + 2);
    v.push(b'.');
    v.extend_from_slice(e.as_bytes());
    v.push(0);
    v
}

/// "100mb", "1,5 gb" → Bytes (1 KB = 1024 Byte, wie im Explorer).
fn parse_bytes(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let num: f64 = num.replace(',', ".").parse().ok()?;
    let mul: f64 = match unit.trim() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0f64.powi(4),
        _ => return None,
    };
    let v = num * mul;
    (v.is_finite() && v >= 0.0).then(|| v.round() as u64)
}

/// `>100mb`, `>=1gb`, `<1kb`, `<=5mb`, `=0`, `10mb..1gb`, `10mb-1gb`; ohne Zeichen = mindestens.
fn parse_size(v: &str) -> Option<(u64, u64)> {
    for sep in ["..", "-"] {
        if let Some((a, b)) = v.split_once(sep) {
            if !a.is_empty() && !b.is_empty() {
                return Some((parse_bytes(a)?, parse_bytes(b)?));
            }
        }
    }
    let (op, rest) = split_op(v);
    let x = parse_bytes(rest)?;
    Some(match op {
        ">" => (x.saturating_add(1), u64::MAX),
        "<" => (0, x.checked_sub(1)?),
        "<=" => (0, x),
        "=" => (x, x),
        _ => (x, u64::MAX),
    })
}

fn split_op(v: &str) -> (&str, &str) {
    for op in [">=", "<=", ">", "<", "="] {
        if let Some(rest) = v.strip_prefix(op) {
            return (op, rest);
        }
    }
    ("", v)
}

/// Ein Datumswort als Tagesbereich [Anfang, Ende) in Tagen seit 1970 (Ortskalender).
fn date_days(v: &str, clock: &dyn Clock) -> Option<(i64, i64)> {
    let (y, m, d) = clock.today();
    let today = days_from_civil(y, m, d);
    let w = fold(v);
    Some(match w.as_str() {
        "heute" | "today" => (today, today + 1),
        "gestern" | "yesterday" => (today - 1, today),
        "woche" | "week" | "diesewoche" | "thisweek" => (today - (today + 3).rem_euclid(7), today + 1),
        "monat" | "month" | "diesermonat" | "thismonth" => (days_from_civil(y, m, 1), today + 1),
        "jahr" | "year" | "diesesjahr" | "thisyear" => (days_from_civil(y, 1, 1), today + 1),
        _ => return parse_day_spec(&w),
    })
}

/// `2026`, `2026-12`, `2026-12-12`, `12.12.2026`, `12.2026`.
fn parse_day_spec(w: &str) -> Option<(i64, i64)> {
    let num = |s: &str| s.parse::<i64>().ok();
    let ymd = |y: i64, m: Option<i64>, d: Option<i64>| -> Option<(i64, i64)> {
        if !(1601..=2200).contains(&y) {
            return None;
        }
        match (m, d) {
            (None, _) => Some((days_from_civil(y as i32, 1, 1), days_from_civil(y as i32 + 1, 1, 1))),
            (Some(m), None) if (1..=12).contains(&m) => {
                let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
                Some((days_from_civil(y as i32, m as u32, 1), days_from_civil(ny as i32, nm as u32, 1)))
            }
            (Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d) => {
                let s = days_from_civil(y as i32, m as u32, d as u32);
                // 31.02. ergäbe einen Tag im März: ablehnen.
                (civil_from_days(s) == (y as i32, m as u32, d as u32)).then_some((s, s + 1))
            }
            _ => None,
        }
    };
    if w.contains('.') {
        let p: Vec<&str> = w.split('.').collect();
        return match p.as_slice() {
            [d, m, y] => ymd(num(y)?, Some(num(m)?), Some(num(d)?)),
            [m, y] => ymd(num(y)?, Some(num(m)?), None),
            _ => None,
        };
    }
    let p: Vec<&str> = w.split('-').collect();
    match p.as_slice() {
        [y] if y.len() == 4 => ymd(num(y)?, None, None),
        [y, m] => ymd(num(y)?, Some(num(m)?), None),
        [y, m, d] => ymd(num(y)?, Some(num(m)?), Some(num(d)?)),
        _ => None,
    }
}

/// `date:` als Bereich [von, bis) in Unix-Sekunden.
fn parse_date(v: &str, clock: &dyn Clock) -> Option<(i64, i64)> {
    let days = if let Some((a, b)) = v.split_once("..") {
        let (a, b) = (date_days(a, clock)?, date_days(b, clock)?);
        (a.0, b.1)
    } else {
        let (op, rest) = split_op(v);
        let (s, e) = date_days(rest, clock)?;
        const LOW: i64 = i64::MIN / 4;
        const HIGH: i64 = i64::MAX / 4;
        match op {
            ">" => (e, HIGH),
            ">=" => (s, HIGH),
            "<" => (LOW, s),
            "<=" => (LOW, e),
            _ => (s, e),
        }
    };
    let to_unix = |day: i64| -> i64 {
        if day <= i64::MIN / 8 {
            return i64::MIN;
        }
        if day >= i64::MAX / 8 {
            return i64::MAX;
        }
        let (y, m, d) = civil_from_days(day);
        clock.local_midnight(y, m, d)
    };
    Some((to_unix(days.0), to_unix(days.1)))
}

/// Tage seit 1970-01-01 (proleptischer gregorianischer Kalender).
pub(crate) fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// Einstellungen für einen Suchlauf.
#[derive(Clone, Copy, Debug)]
pub struct RunOptions {
    /// Höchstens so viele Treffer sammeln (gezählt werden alle).
    pub limit: usize,
    pub show_hidden: bool,
    /// Nur unterhalb dieses Eintrags (z. B. aktueller Ordner).
    pub scope: Option<u32>,
    /// Fäden; 0 = automatisch.
    pub threads: usize,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { limit: 5_000, show_hidden: true, scope: None, threads: 0 }
    }
}

/// Treffer in einem Index (Reihenfolge = Indexreihenfolge).
#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub ids: Vec<u32>,
    /// Alle Treffer, auch über `limit` hinaus.
    pub total: usize,
}

const PARALLEL_ABOVE: usize = 60_000;

/// Sucht `q` in `ix`.
pub fn run(ix: &Index, q: &Query, opts: &RunOptions) -> Hits {
    let n = ix.nodes.len();
    if q.is_empty() || n <= 1 {
        return Hits::default();
    }
    let scope = opts.scope.filter(|&s| s != 0 && s != NONE);
    let finder = q.driver.as_deref().map(Finder::new);
    let check = |i: u32| q.matches(ix, i, opts.show_hidden) && scope.is_none_or(|s| i != s && ix.is_within(i, s));

    let threads = if opts.threads == 0 {
        std::thread::available_parallelism().map(|p| p.get()).unwrap_or(4).min(16)
    } else {
        opts.threads
    };
    if n < PARALLEL_ABOVE || threads <= 1 {
        let mut h = Hits::default();
        scan(ix, 1, n, finder.as_ref(), &check, opts.limit, &mut h);
        return h;
    }

    let parts = threads * 4;
    let step = n.div_ceil(parts);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Hits)>> = Mutex::new(Vec::with_capacity(parts));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= parts {
                    break;
                }
                let a = (k * step).max(1);
                let b = ((k + 1) * step).min(n);
                if a >= b {
                    continue;
                }
                let mut h = Hits::default();
                scan(ix, a, b, finder.as_ref(), &check, opts.limit, &mut h);
                results.lock().unwrap_or_else(|e| e.into_inner()).push((k, h));
            });
        }
    });
    let mut parts_out = results.into_inner().unwrap_or_else(|e| e.into_inner());
    parts_out.sort_by_key(|(k, _)| *k);
    let mut out = Hits::default();
    for (_, h) in parts_out {
        out.total += h.total;
        let room = opts.limit.saturating_sub(out.ids.len());
        out.ids.extend(h.ids.into_iter().take(room));
    }
    out
}

/// Einträge `a..b` prüfen. Mit `finder` nur die, deren Schlüssel das feste Stück enthält.
fn scan(
    ix: &Index,
    a: usize,
    b: usize,
    finder: Option<&Finder>,
    check: &dyn Fn(u32) -> bool,
    limit: usize,
    out: &mut Hits,
) {
    let mut take = |i: u32| {
        if check(i) {
            out.total += 1;
            if out.ids.len() < limit {
                out.ids.push(i);
            }
        }
    };
    let Some(f) = finder else {
        for i in a..b {
            take(i as u32);
        }
        return;
    };
    let nodes = &ix.nodes;
    let lo = nodes[a].key_off as usize;
    let hi = if b < nodes.len() { nodes[b].key_off as usize } else { ix.keys.len() };
    let mut j = a;
    let mut last = usize::MAX;
    for off in f.find_iter(&ix.keys[lo..hi]) {
        let abs = (lo + off) as u32;
        while j + 1 < b && nodes[j + 1].key_off <= abs {
            j += 1;
        }
        if j != last {
            last = j;
            take(j as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flink_core::Listing;
    use std::path::Path;

    /// UTC, "heute" = 12.12.2026.
    struct Fixed;
    impl Clock for Fixed {
        fn today(&self) -> (i32, u32, u32) {
            (2026, 12, 12)
        }
        fn local_midnight(&self, y: i32, m: u32, d: u32) -> i64 {
            days_from_civil(y, m, d) * 86_400
        }
    }

    fn ft(unix: i64) -> u64 {
        flink_core::model::unix_to_filetime(unix)
    }

    fn sample() -> Index {
        let today = days_from_civil(2026, 12, 12) * 86_400;
        let mut l = Listing::new();
        l.push("Urlaub 2024.jpg", 0, 3 << 20, ft(today + 3600));
        l.push("Rechnung März.pdf", 0, 200 << 20, ft(today - 86_400));
        l.push("Fotos", 0x10, 0, ft(today - 40 * 86_400));
        l.push("notizen.txt", 0x2, 10, ft(today - 400 * 86_400));
        l.push("bericht.PDF", 0, 50 << 10, ft(today - 3 * 86_400));
        let mut ix = Index::new(Path::new("C:\\"));
        let r = ix.append_listing(0, &l);
        let fotos = r.start + 2;
        let mut sub = Listing::new();
        sub.push("strand.jpg", 0, 1 << 20, ft(today));
        sub.push("pdfs-alt", 0x10, 0, ft(today));
        ix.append_listing(fotos, &sub);
        ix
    }

    fn names(q: &str) -> Vec<String> {
        names_opts(q, RunOptions::default())
    }

    fn names_opts(q: &str, o: RunOptions) -> Vec<String> {
        let ix = sample();
        let h = run(&ix, &Query::parse_with(q, &Fixed), &o);
        assert_eq!(h.total, h.ids.len());
        h.ids.iter().map(|&i| ix.name(i).to_string()).collect()
    }

    #[test]
    fn words_and_globs() {
        assert_eq!(names("urlaub"), ["Urlaub 2024.jpg"]);
        assert_eq!(names("*.jpg"), ["Urlaub 2024.jpg", "strand.jpg"]);
        assert_eq!(names("MARZ pdf"), ["Rechnung März.pdf"]);
        assert_eq!(names("s*d"), Vec::<String>::new(), "Platzhalter trifft den ganzen Namen");
        assert_eq!(names("s*d*"), ["strand.jpg"]);
        assert!(names("gibtsnicht").is_empty());
        assert!(names("").is_empty());
        // Treffer reichen nie über zwei Namen ("jpgrechnung").
        assert!(names("jpgr").is_empty());
    }

    #[test]
    fn filters() {
        assert_eq!(names("ext:pdf"), ["Rechnung März.pdf", "bericht.PDF"]);
        assert_eq!(names("ext:.jpg;txt"), ["Urlaub 2024.jpg", "notizen.txt", "strand.jpg"]);
        assert_eq!(names("size:>100mb"), ["Rechnung März.pdf"]);
        assert_eq!(names("size:<1kb"), ["notizen.txt"]);
        assert_eq!(names("size:1mb..5mb"), ["Urlaub 2024.jpg", "strand.jpg"]);
        assert_eq!(names("date:heute"), ["Urlaub 2024.jpg", "strand.jpg", "pdfs-alt"]);
        assert_eq!(names("date:gestern"), ["Rechnung März.pdf"]);
        assert_eq!(names("date:woche typ:datei"), ["Urlaub 2024.jpg", "Rechnung März.pdf", "bericht.PDF", "strand.jpg"]);
        assert_eq!(names("date:<2026"), ["notizen.txt"]);
        assert_eq!(names("date:01.11.2026..30.11.2026"), ["Fotos"]);
        assert_eq!(names("typ:ordner"), ["Fotos", "pdfs-alt"]);
        assert_eq!(names("pdf typ:datei"), ["Rechnung März.pdf", "bericht.PDF"]);
        let q = Query::parse_with("size:viel date:morgen ext:", &Fixed);
        assert_eq!(q.problems.len(), 3);
    }

    #[test]
    fn hidden_scope_and_limit() {
        let o = RunOptions { show_hidden: false, ..Default::default() };
        assert!(names_opts("notizen", o).is_empty());
        let ix = sample();
        let fotos = ix.lookup("Fotos").unwrap();
        let o = RunOptions { scope: Some(fotos), ..Default::default() };
        let h = run(&ix, &Query::parse_with("*", &Fixed), &o);
        assert_eq!(h.total, 2);
        let o = RunOptions { limit: 1, ..Default::default() };
        let h = run(&ix, &Query::parse_with("*", &Fixed), &o);
        assert_eq!((h.ids.len(), h.total), (1, 7));
    }

    #[test]
    fn parallel_equals_single() {
        let mut ix = Index::new(Path::new("C:\\"));
        let mut l = Listing::new();
        for i in 0..150_000u32 {
            l.push(&format!("datei {i} {}.txt", if i % 7 == 0 { "rot" } else { "blau" }), 0, i as u64, ft(0));
        }
        ix.append_listing(0, &l);
        for q in ["rot", "*7*", "datei 1 ", "size:>140000", "ext:txt rot", "blau 99"] {
            let q = Query::parse_with(q, &Fixed);
            let one = run(&ix, &q, &RunOptions { threads: 1, limit: usize::MAX, ..Default::default() });
            let many = run(&ix, &q, &RunOptions { threads: 8, limit: usize::MAX, ..Default::default() });
            assert_eq!(one.total, many.total);
            assert_eq!(one.ids, many.ids);
            assert!(one.total > 0);
        }
    }

    #[test]
    fn calendar() {
        for d in [-1000, 0, 1, 365, 20_000, 20_799] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2026, 12, 12), 20_799);
        assert!(parse_day_spec("31.02.2026").is_none());
        assert_eq!(parse_bytes("1,5kb"), Some(1536));
    }
}

#[cfg(test)]
mod local_filters {
    use super::*;
    #[test]
    fn metadata_and_name_must_both_match() {
        let q = Query::parse("bericht ext:pdf;docx size:>1kb");
        assert!(q.matches_entry("mein bericht.docx", false, 1025, 0));
        assert!(!q.matches_entry("bericht.pdf", false, 1024, 0));
        assert!(!q.matches_entry("bericht.pdf", true, 2048, 0));
        assert!(!q.matches_entry("anderes.pdf", false, 2048, 0));
        assert!(!q.matches_entry("bericht.pdf.bak", false, 2048, 0));
    }
}
