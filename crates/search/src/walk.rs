//! Index aufbauen: alle Ordner parallel durchlaufen (Stufe A, ohne Adminrechte).
//!
//! Mehrere Lese-Fäden holen sich Ordner aus einer gemeinsamen Warteschlange und lesen sie mit
//! `flink_core::read_dir` (FindFirstFileExW, öffnet keine Dateien, lädt keine OneDrive-Platzhalter).
//! Ein Faden (der Aufrufer) hängt die Ergebnisse an und verteilt die neuen Unterordner.
//! Verknüpfungen (Junctions/Symlinks) werden nie betreten: keine Doppelten, keine Schleifen.

use crate::index::Index;
use flink_core::Listing;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};

/// Einstellungen für den Aufbau.
#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    /// Lese-Fäden; 0 = automatisch (Kerne, höchstens 8).
    pub threads: usize,
    /// Niedrige CPU- und Festplatten-Priorität (Windows "Hintergrundmodus").
    pub background: bool,
    /// Diese Ordner (absolut) samt Inhalt auslassen.
    pub exclude: Vec<PathBuf>,
}

/// Fortschritt, während der Aufbau läuft.
#[derive(Debug, Default)]
pub struct Progress {
    pub dirs: AtomicUsize,
    pub entries: AtomicUsize,
}

struct Job {
    node: u32,
    path: PathBuf,
}

struct Queue {
    jobs: Vec<Job>,
    done: bool,
}

fn exclude_set(list: &[PathBuf]) -> HashSet<String> {
    list.iter().map(|p| key_of(p)).collect()
}

fn key_of(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

/// Baut den Index für `root`. `None`, wenn `cancel` gesetzt wurde.
pub fn build(root: &Path, opts: &BuildOptions, cancel: &AtomicBool, progress: &Progress) -> Option<Index> {
    let mut ix = Index::new(root);
    if !fill(&mut ix, 0, root, opts, cancel, progress) {
        return None;
    }
    ix.nodes.shrink_to_fit();
    ix.names.shrink_to_fit();
    ix.keys.shrink_to_fit();
    Some(ix)
}

/// Durchläuft `path` und hängt alles unter Eintrag `node` an. `false` bei Abbruch.
pub(crate) fn fill(
    ix: &mut Index,
    node: u32,
    path: &Path,
    opts: &BuildOptions,
    cancel: &AtomicBool,
    progress: &Progress,
) -> bool {
    let excluded = exclude_set(&opts.exclude);
    let threads = if opts.threads == 0 {
        std::thread::available_parallelism().map(|p| p.get()).unwrap_or(4).clamp(2, 8)
    } else {
        opts.threads
    };
    let shared = Arc::new((Mutex::new(Queue { jobs: vec![Job { node, path: path.to_path_buf() }], done: false }), Condvar::new()));
    let (tx, rx) = channel::<(u32, PathBuf, Listing)>();
    let mut handles = Vec::with_capacity(threads);
    for _ in 0..threads {
        let shared = shared.clone();
        let tx = tx.clone();
        let background = opts.background;
        let h = std::thread::Builder::new().name("flink-index".into()).spawn(move || {
            if background {
                crate::sys::background_thread();
            }
            let (lock, cv) = &*shared;
            loop {
                let job = {
                    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(j) = q.jobs.pop() {
                            break Some(j);
                        }
                        if q.done {
                            break None;
                        }
                        q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let Some(job) = job else { return };
                // Kein Zugriff, gelöscht, Netz weg: als leer zählen.
                let l = flink_core::read_dir(&job.path).unwrap_or_default();
                if tx.send((job.node, job.path, l)).is_err() {
                    return;
                }
            }
        });
        match h {
            Ok(h) => handles.push(h),
            Err(_) => break,
        }
    }
    drop(tx);

    let finish = |shared: &Arc<(Mutex<Queue>, Condvar)>| {
        let (lock, cv) = &**shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        cv.notify_all();
    };

    if handles.is_empty() {
        return false;
    }
    let mut pending = 1usize;
    let mut ok = true;
    while pending > 0 {
        let Ok((dir, dpath, l)) = rx.recv() else {
            ok = false;
            break;
        };
        pending -= 1;
        if cancel.load(Ordering::Relaxed) {
            ok = false;
            break;
        }
        let range = ix.append_listing(dir, &l);
        progress.dirs.fetch_add(1, Ordering::Relaxed);
        progress.entries.fetch_add(range.len(), Ordering::Relaxed);
        let mut new_jobs = Vec::new();
        for i in range {
            if ix.descend(i) {
                let p = dpath.join(ix.name(i));
                if excluded.is_empty() || !excluded.contains(&key_of(&p)) {
                    new_jobs.push(Job { node: i, path: p });
                }
            }
        }
        if !new_jobs.is_empty() {
            pending += new_jobs.len();
            let (lock, cv) = &*shared;
            lock.lock().unwrap_or_else(|e| e.into_inner()).jobs.extend(new_jobs);
            cv.notify_all();
        }
    }
    finish(&shared);
    for h in handles {
        let _ = h.join();
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    #[test]
    fn builds_tree_and_skips_excluded() {
        let t = TestDir::new("walk");
        for d in ["a", "a\\b", "a\\b\\c", "leer", "aus", "aus\\tief"] {
            std::fs::create_dir_all(t.path().join(d)).unwrap();
        }
        for f in ["eins.txt", "a\\zwei.txt", "a\\b\\c\\drei.pdf", "aus\\tief\\nicht.txt"] {
            std::fs::write(t.path().join(f), b"x").unwrap();
        }
        let opts = BuildOptions { threads: 3, exclude: vec![t.path().join("AUS")], ..Default::default() };
        let p = Progress::default();
        let ix = build(t.path(), &opts, &AtomicBool::new(false), &p).unwrap();
        let drei = ix.lookup("a\\b\\c\\drei.pdf").expect("tief verschachtelt");
        assert_eq!(ix.path(drei), t.path().join("a\\b\\c\\drei.pdf"));
        assert_eq!(ix.size(drei), 1);
        assert!(ix.lookup("aus").is_some(), "Ordner selbst bleibt sichtbar");
        assert!(ix.lookup("aus\\tief").is_none(), "Inhalt ausgelassen");
        // eins, a, leer, aus, zwei, b, c, drei
        assert_eq!(ix.live_len(), 8);
        assert_eq!(p.entries.load(Ordering::Relaxed), 8);
    }

    #[cfg(windows)]
    #[test]
    fn junction_loop_is_not_followed() {
        let t = TestDir::new("junction");
        std::fs::create_dir_all(t.path().join("echt\\unter")).unwrap();
        std::fs::write(t.path().join("echt\\unter\\datei.txt"), b"x").unwrap();
        // Junction, die auf den eigenen Elternordner zeigt (Schleife). mklink /J braucht keine Adminrechte.
        let link = t.path().join("echt\\unter\\schleife");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(t.path().join("echt"))
            .output()
            .expect("cmd starten");
        assert!(status.status.success(), "mklink /J: {}", String::from_utf8_lossy(&status.stderr));
        let ix = build(t.path(), &BuildOptions::default(), &AtomicBool::new(false), &Progress::default()).unwrap();
        let j = ix.lookup("echt\\unter\\schleife").expect("Junction selbst ist im Index");
        assert!(ix.is_dir(j));
        assert!(ix.lookup("echt\\unter\\schleife\\unter").is_none(), "nicht betreten");
        assert_eq!(ix.live_len(), 4);
        // Junction vor dem Aufräumen lösen, damit remove_dir_all nicht durchläuft.
        let _ = std::fs::remove_dir(&link);
    }

    #[test]
    fn cancel_returns_none() {
        let t = TestDir::new("walkcancel");
        std::fs::create_dir_all(t.path().join("x")).unwrap();
        assert!(build(t.path(), &BuildOptions::default(), &AtomicBool::new(true), &Progress::default()).is_none());
    }
}
