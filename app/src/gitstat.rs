//! Git-Status in Projektordnern: geänderte Dateien bekommen eine Markierung wie im Code-Editor.
//!
//! `git status` kann Programme aus der `.git/config` des Ordners starten (Filter, fsmonitor). Darum läuft es
//! erst, wenn der Ordner in der Statusleiste einmal freigegeben wurde.
//!
//! Läuft nur, wenn der angezeigte Ordner in einem Git-Projekt liegt, und nur nach einer Änderung
//! im Ordner (höchstens alle 1,5 s), in einem eigenen Faden, ohne Konsolenfenster.
//! `--no-optional-locks`: git schreibt dabei nichts in `.git`, sonst würde die Ordnerwache
//! das als Änderung melden und es liefe immer wieder.

use flink_core::Waker;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// Neu (noch nicht in Git) oder hinzugefügt.
    New,
    /// Geändert, umbenannt oder gelöscht.
    Modified,
    /// Konflikt beim Zusammenführen.
    Conflict,
}

impl Mark {
    pub fn color(self) -> egui::Color32 {
        match self {
            Mark::New => egui::Color32::from_rgb(110, 200, 140),
            Mark::Modified => egui::Color32::from_rgb(226, 184, 92),
            Mark::Conflict => crate::theme::danger(),
        }
    }
    pub fn letter(self) -> &'static str {
        match self {
            Mark::New => "U",
            Mark::Modified => "M",
            Mark::Conflict => "!",
        }
    }
}

/// Ergebnis für ein Projekt: Pfade relativ zur Wurzel (klein geschrieben, mit `/`).
#[derive(Default)]
pub struct RepoStatus {
    pub branch: String,
    pub changes: Vec<(String, Mark)>,
}

#[derive(Default)]
struct Repo {
    status: Option<Arc<RepoStatus>>,
    /// Ordnerstand, für den zuletzt gefragt wurde.
    asked: Option<u64>,
    running: bool,
    last_run: Option<Instant>,
}

#[derive(Default)]
struct State {
    roots: HashMap<PathBuf, Option<PathBuf>>,
    repos: HashMap<PathBuf, Repo>,
}

#[derive(Clone)]
pub struct Git {
    st: Arc<Mutex<State>>,
    waker: Waker,
}

/// Was die Liste für einen Ordner braucht: Markierung je direktem Eintrag (Name klein).
pub struct DirMarks {
    pub branch: String,
    pub total: usize,
    pub marks: HashMap<String, Mark>,
    /// Noch nicht freigegeben: die Projektwurzel. Dann ist sonst alles leer.
    pub frage: Option<PathBuf>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn find_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|a| a.join(".git").exists()).map(|a| a.to_path_buf())
}

impl Git {
    pub fn new(waker: Waker) -> Git {
        Git { st: Default::default(), waker }
    }

    /// Markierungen für `dir`. `rev` = Stand des Ordners (neuer Stand ⇒ neu fragen).
    pub fn marks(&self, dir: &Path, rev: u64, erlaubt: &[String]) -> Option<DirMarks> {
        if crate::dirsize::is_remote(dir) || crate::places::is_virtual(dir) {
            return None;
        }
        let mut st = lock(&self.st);
        let root = match st.roots.get(dir) {
            Some(r) => r.clone(),
            None => {
                let r = find_root(dir);
                st.roots.insert(dir.to_path_buf(), r.clone());
                r
            }
        }?;
        if !crate::settings::pinned(erlaubt, &root) {
            return Some(DirMarks { branch: String::new(), total: 0, marks: HashMap::new(), frage: Some(root) });
        }
        let repo = st.repos.entry(root.clone()).or_default();
        if repo.asked != Some(rev) && !repo.running {
            repo.asked = Some(rev);
            repo.running = true;
            let wait = repo.last_run.map(|t| Duration::from_millis(1500).saturating_sub(t.elapsed())).unwrap_or_default();
            let (me, root2) = (self.clone(), root.clone());
            std::thread::spawn(move || {
                std::thread::sleep(wait);
                let status = run_git(&root2);
                let mut st = lock(&me.st);
                let r = st.repos.entry(root2).or_default();
                r.running = false;
                r.last_run = Some(Instant::now());
                if let Some(s) = status {
                    r.status = Some(Arc::new(s));
                }
                drop(st);
                (me.waker)();
            });
        }
        let status = repo.status.clone()?;
        drop(st);
        let rel = dir.strip_prefix(&root).ok()?;
        let mut prefix = rel.to_string_lossy().replace('\\', "/").to_lowercase();
        if !prefix.is_empty() {
            prefix.push('/');
        }
        let mut marks: HashMap<String, Mark> = HashMap::new();
        let mut total = 0;
        for (p, m) in &status.changes {
            let Some(rest) = p.strip_prefix(&prefix) else { continue };
            let child = rest.split('/').next().unwrap_or("");
            if child.is_empty() {
                continue;
            }
            total += 1;
            let e = marks.entry(child.to_string()).or_insert(*m);
            if *m > *e {
                *e = *m;
            }
        }
        Some(DirMarks { branch: status.branch.clone(), total, marks, frage: None })
    }

    /// Ordner neu einlesen lassen (z. B. nach F5).
    pub fn forget(&self, dir: &Path) {
        let mut st = lock(&self.st);
        st.roots.remove(dir);
    }
}

fn run_git(root: &Path) -> Option<RepoStatus> {
    let mut cmd = std::process::Command::new(flink_shell::open::aus_pfad("git.exe", root)?);
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"]).arg(root).args(["status", "--porcelain=v1", "-z", "-b", "-unormal"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse(&out.stdout))
}

fn parse(raw: &[u8]) -> RepoStatus {
    let text = String::from_utf8_lossy(raw);
    let mut parts = text.split('\0');
    let mut st = RepoStatus::default();
    while let Some(e) = parts.next() {
        // Nie mitten in einem Zeichen teilen
        let Some((xy, path)) = e.split_at_checked(3) else { continue };
        let xy = xy.as_bytes();
        if xy[0] == b'#' {
            // "## main...origin/main [ahead 1]"
            let b = path.split("...").next().unwrap_or(path);
            st.branch = b.split(' ').next().unwrap_or(b).trim().to_string();
            continue;
        }
        let (x, y) = (xy[0], xy[1]);
        if [x, y].iter().any(|z| matches!(z, b'R' | b'C')) {
            // danach folgt der alte Name
            parts.next();
        }
        let m = if x == b'U' || y == b'U' || (x == b'A' && y == b'A') || (x == b'D' && y == b'D') {
            Mark::Conflict
        } else if x == b'?' || x == b'A' {
            Mark::New
        } else {
            Mark::Modified
        };
        let p = path.trim_end_matches('/').to_lowercase();
        st.changes.push((p, m));
    }
    st
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ohne_freigabe_laeuft_kein_git() {
        let o = std::env::temp_dir().join(format!("flink-git-{}", std::process::id()));
        std::fs::create_dir_all(o.join(".git")).unwrap();
        let g = Git::new(std::sync::Arc::new(|| {}));
        assert_eq!(g.marks(&o, 1, &[]).and_then(|m| m.frage), Some(o.clone()));
        assert!(lock(&g.st).repos.is_empty(), "git darf nicht angestoßen werden");
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn krumme_zeilen_stuerzen_nicht_ab() {
        let s = parse("ää\0 R neu.txt\0alt.txt\0?? b.txt\0".as_bytes());
        assert_eq!(s.changes.len(), 2, "der alte Name zählt nicht als eigene Zeile");
    }

    #[test]
    fn parses_porcelain() {
        let raw = b"## main...origin/main [ahead 1]\0 M app/src/main.rs\0?? neu/\0R  b.txt\0a.txt\0UU c.rs\0A  d.rs\0";
        let s = parse(raw);
        assert_eq!(s.branch, "main");
        assert_eq!(
            s.changes,
            vec![
                ("app/src/main.rs".into(), Mark::Modified),
                ("neu".into(), Mark::New),
                ("b.txt".into(), Mark::Modified),
                ("c.rs".into(), Mark::Conflict),
                ("d.rs".into(), Mark::New),
            ]
        );
    }
}
