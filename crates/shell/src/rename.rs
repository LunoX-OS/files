//! Umbenennen (einzeln und mehrere mit Vorschau), Neuer Ordner, Neue Textdatei.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Regel für das Umbenennen mehrerer Dateien.
#[derive(Clone, Debug)]
pub enum Rule {
    /// Nummerieren. `pattern` enthält `{n}` (Zähler) und optional `{name}` (alter Name ohne Endung),
    /// z. B. `"Urlaub {n}"`. Die Endung bleibt erhalten.
    Number { pattern: String, start: u32, step: u32, pad: usize },
    /// Suchen/Ersetzen im Namen (ohne Endung).
    Replace { find: String, with: String, case_sensitive: bool },
}

/// Warum ein Eintrag nicht übernommen werden kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    EmptyName,
    InvalidChars,
    /// Zwei Dateien würden gleich heißen.
    DuplicateTarget,
    /// Eine andere, nicht mitumbenannte Datei heißt schon so.
    Exists,
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub from: PathBuf,
    pub to: PathBuf,
    pub conflict: Option<Conflict>,
}

impl Preview {
    pub fn unchanged(&self) -> bool {
        self.from == self.to
    }
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

fn replace_nocase(s: &str, find: &str, with: &str) -> String {
    if find.is_empty() {
        return s.to_string();
    }
    let ls: Vec<char> = s.chars().collect();
    let lf: Vec<char> = find.chars().collect();
    let low = |c: &char| c.to_lowercase().next().unwrap_or(*c);
    let mut out = String::new();
    let mut i = 0;
    while i < ls.len() {
        if i + lf.len() <= ls.len() && ls[i..i + lf.len()].iter().zip(&lf).all(|(a, b)| low(a) == low(b)) {
            out.push_str(with);
            i += lf.len();
        } else {
            out.push(ls[i]);
            i += 1;
        }
    }
    out
}

fn check_name(name: &str) -> Option<Conflict> {
    if name.trim().is_empty() || name == "." || name == ".." {
        return Some(Conflict::EmptyName);
    }
    if name.chars().any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32)
        || name.ends_with('.')
        || name.ends_with(' ')
    {
        return Some(Conflict::InvalidChars);
    }
    None
}

/// Berechnet die Vorschau für mehrere Dateien (Reihenfolge = übergebene Reihenfolge).
/// Es wird nichts verändert.
pub fn preview(paths: &[PathBuf], rule: &Rule) -> Vec<Preview> {
    let mut out: Vec<Preview> = Vec::with_capacity(paths.len());
    let mut counter_idx: u32 = 0;
    for p in paths {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Ordner haben keine Endung im Sinne des Umbenennens.
        let is_dir = p.is_dir();
        let (stem, ext) = if is_dir { (name.as_str(), "") } else { split_ext(&name) };
        let new_name = match rule {
            Rule::Number { pattern, start, step, pad } => {
                let n = start.saturating_add(step.saturating_mul(counter_idx));
                counter_idx += 1;
                let num = format!("{:0width$}", n, width = *pad);
                format!("{}{}", pattern.replace("{n}", &num).replace("{name}", stem), ext)
            }
            Rule::Replace { find, with, case_sensitive } => {
                let s = if *case_sensitive || find.is_empty() {
                    if find.is_empty() { stem.to_string() } else { stem.replace(find.as_str(), with) }
                } else {
                    replace_nocase(stem, find, with)
                };
                format!("{s}{ext}")
            }
        };
        let to = p.with_file_name(&new_name);
        out.push(Preview { from: p.clone(), to, conflict: check_name(&new_name) });
    }

    // Doppelte Ziele und Kollisionen mit vorhandenen Dateien.
    let sources: HashSet<String> = out.iter().map(|p| key(&p.from)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    for pv in out.iter_mut() {
        if pv.conflict.is_some() || pv.unchanged() {
            continue;
        }
        let k = key(&pv.to);
        if !seen.insert(k.clone()) {
            pv.conflict = Some(Conflict::DuplicateTarget);
        } else if pv.to.exists() && !sources.contains(&k) {
            pv.conflict = Some(Conflict::Exists);
        }
    }
    // Auch unveränderte Dateien belegen ihren Namen.
    for pv in out.iter_mut() {
        if pv.unchanged() {
            continue;
        }
        let k = key(&pv.to);
        let clash = !seen.insert(k) && pv.conflict.is_none();
        let _ = clash;
    }
    out
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Wendet eine Vorschau an. Bricht ohne Änderung ab, wenn irgendein Eintrag einen Konflikt hat.
/// Tauschen/Zyklen funktionieren (zweistufig über Zwischennamen). Liefert die tatsächlich
/// umbenannten Paare (von → nach), z. B. für die Rückgängig-Liste.
pub fn apply(previews: &[Preview]) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    if let Some(c) = previews.iter().find_map(|p| p.conflict) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Konflikt: {c:?}")));
    }
    let pairs: Vec<(PathBuf, PathBuf)> = previews.iter().filter(|p| !p.unchanged()).map(|p| (p.from.clone(), p.to.clone())).collect();
    rename_pairs(&pairs)?;
    Ok(pairs)
}

/// Benennt Paare (von → nach) um, zweistufig, mit Zurückrollen bei Fehlern.
pub fn rename_pairs(pairs: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    if pairs.is_empty() {
        return Ok(());
    }
    if pairs.len() == 1 {
        return fs::rename(&pairs[0].0, &pairs[0].1);
    }
    let mut stage: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new(); // von, temp, nach
    for (i, (from, to)) in pairs.iter().enumerate() {
        let mut tmp = from.with_file_name(format!(".flink-tmp-{}-{}", std::process::id(), i));
        let mut n = 0;
        while tmp.exists() {
            n += 1;
            tmp = from.with_file_name(format!(".flink-tmp-{}-{}-{}", std::process::id(), i, n));
        }
        if let Err(e) = fs::rename(from, &tmp) {
            for (f, t, _) in stage.iter().rev() {
                let _ = fs::rename(t, f);
            }
            return Err(e);
        }
        stage.push((from.clone(), tmp, to.clone()));
    }
    let mut done: Vec<usize> = Vec::new();
    for (i, (_, tmp, to)) in stage.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, to) {
            for &j in done.iter().rev() {
                let _ = fs::rename(&stage[j].2, &stage[j].1);
            }
            for (f, t, _) in stage.iter().rev() {
                let _ = fs::rename(t, f);
            }
            return Err(e);
        }
        done.push(i);
    }
    Ok(())
}

/// Einzelne Datei oder Ordner umbenennen. Liefert den neuen Pfad.
pub fn rename_one(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    if let Some(c) = check_name(new_name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Ungültiger Name: {c:?}")));
    }
    let to = path.with_file_name(new_name);
    if to != path {
        // Nur Groß/klein ändern ist erlaubt (gleiche Datei), sonst darf das Ziel nicht existieren.
        if to.exists() && key(&to) != key(path) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Name existiert schon"));
        }
        fs::rename(path, &to)?;
    }
    Ok(to)
}

fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}{ext}"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// "Neuer Ordner", bei Bedarf "Neuer Ordner (2)" …
pub fn new_folder(dir: &Path) -> io::Result<PathBuf> {
    let p = unique(dir, "Neuer Ordner", "");
    fs::create_dir(&p)?;
    Ok(p)
}

/// "Neue Textdatei.txt", bei Bedarf "Neue Textdatei (2).txt" …
pub fn new_text_file(dir: &Path) -> io::Result<PathBuf> {
    let p = unique(dir, "Neue Textdatei", ".txt");
    fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
    Ok(p)
}
