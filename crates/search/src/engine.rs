//! Die Suchmaschine für die App: je Laufwerk ein Index-Faden, der
//! 1. den gespeicherten Index lädt (sofort suchbar),
//! 2. die Laufwerksüberwachung startet (Änderungen sammeln sich im Kanal),
//! 3. im Hintergrund neu durchläuft (Stufe A hat kein Änderungsjournal) und dann austauscht,
//! 4. danach Änderungen live einarbeitet, regelmäßig speichert und bei Überlauf gedrosselt neu durchläuft.

use crate::index::{mtime_of, relative_to, Index};
use crate::live::{watch_tree, LiveEvent};
use crate::query::{run, Query, RunOptions};
use crate::store;
use crate::walk::{build, BuildOptions, Progress};
use flink_core::Waker;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Einstellungen der Suchmaschine.
#[derive(Clone)]
pub struct EngineOptions {
    /// Zu indizierende Wurzeln (Laufwerke oder Ordner).
    pub roots: Vec<PathBuf>,
    /// Ablage für die Indexdateien.
    pub index_dir: PathBuf,
    pub waker: Option<Waker>,
    /// Niedrige Priorität für Aufbau und Einarbeiten.
    pub background: bool,
    /// Änderungen live einarbeiten.
    pub live: bool,
    /// Gespeicherten Index beim Start laden.
    pub load_saved: bool,
    /// Index speichern (nach dem Aufbau, regelmäßig, beim Beenden).
    pub save: bool,
    pub save_every: Duration,
    /// Frühestens so lange nach dem letzten Aufbau wieder komplett durchlaufen (nach Überlauf).
    pub rescan_pause: Duration,
    /// Änderungen so lange bündeln.
    pub debounce: Duration,
    /// Lese-Fäden pro Aufbau; 0 = automatisch.
    pub threads: usize,
}

impl EngineOptions {
    /// Für die App: alle festen Laufwerke, Index in `%LOCALAPPDATA%\flink\index`.
    pub fn for_app(waker: Option<Waker>) -> Self {
        EngineOptions {
            roots: crate::sys::fixed_drives(),
            index_dir: crate::sys::default_index_dir(),
            waker,
            background: true,
            live: true,
            load_saved: true,
            save: true,
            save_every: Duration::from_secs(10 * 60),
            rescan_pause: Duration::from_secs(5 * 60),
            debounce: Duration::from_millis(400),
            threads: 0,
        }
    }

    /// Für Tests und Messungen: bestimmte Wurzeln, Index in `index_dir`.
    pub fn for_roots(roots: Vec<PathBuf>, index_dir: PathBuf) -> Self {
        EngineOptions { roots, index_dir, background: false, debounce: Duration::from_millis(100), ..Self::for_app(None) }
    }
}

/// Zustand eines Laufwerks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    Scanning,
    Ready,
    Failed(String),
}

/// Anzeige für die Oberfläche.
#[derive(Clone, Debug)]
pub struct VolumeStatus {
    pub root: PathBuf,
    pub phase: Phase,
    /// Einträge im aktuell suchbaren Index (0 = noch keiner).
    pub entries: usize,
    /// Fortschritt des laufenden Durchlaufs.
    pub scanned_dirs: usize,
    pub scanned_entries: usize,
    pub memory: usize,
    /// Suchbar ist noch der gespeicherte Stand, frischer Durchlauf läuft.
    pub stale: bool,
    /// Änderungen werden live eingearbeitet.
    pub live: bool,
    pub last_build: Option<Duration>,
}

struct Vol {
    root: PathBuf,
    index: RwLock<Option<Index>>,
    phase: Mutex<Phase>,
    stale: AtomicBool,
    live: AtomicBool,
    progress: Progress,
    last_build: Mutex<Option<Duration>>,
}

/// Ein Treffer, fertig für die Anzeige.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub attrs: u32,
    pub size: u64,
    /// Unix-Sekunden.
    pub modified: i64,
}

/// Ergebnis einer Suche.
#[derive(Clone, Debug, Default)]
pub struct SearchResult {
    pub hits: Vec<Hit>,
    /// Alle Treffer (auch über das Limit hinaus).
    pub total: usize,
    pub elapsed: Duration,
    /// Alle Laufwerke haben einen Index (sonst fehlen evtl. Treffer).
    pub complete: bool,
    /// Nicht verstandene Filter.
    pub problems: Vec<String>,
}

/// Einstellungen einer Suche.
#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub limit: usize,
    pub show_hidden: bool,
    /// Nur unterhalb dieses Ordners.
    pub scope: Option<PathBuf>,
    /// Bei mehr Treffern als `limit`: je Laufwerk die vordersten nach dieser Ordnung (`true` = absteigend),
    /// sonst die ersten im Index.
    pub order: Option<(Order, bool)>,
}

#[derive(Clone, Copy, Debug)]
pub enum Order {
    Name,
    Modified,
    /// Ordner zuerst, dann nach Größe.
    Size,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions { limit: 5_000, show_hidden: true, scope: None, order: None }
    }
}

/// Die Suchmaschine. Fallenlassen stoppt die Hintergrundfäden (ohne zu warten).
pub struct Engine {
    vols: Vec<Arc<Vol>>,
    stop: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
    /// Laufende Index-Fäden.
    running: Arc<AtomicUsize>,
}

impl Engine {
    pub fn start(opts: EngineOptions) -> Engine {
        let stop = Arc::new(AtomicBool::new(false));
        let revision = Arc::new(AtomicU64::new(0));
        let running = Arc::new(AtomicUsize::new(0));
        let opts = Arc::new(opts);
        let vols: Vec<Arc<Vol>> = opts
            .roots
            .iter()
            .map(|r| {
                Arc::new(Vol {
                    root: r.clone(),
                    index: RwLock::new(None),
                    phase: Mutex::new(Phase::Loading),
                    stale: AtomicBool::new(false),
                    live: AtomicBool::new(false),
                    progress: Progress::default(),
                    last_build: Mutex::new(None),
                })
            })
            .collect();
        for v in &vols {
            let (v, o, s, rev, run) = (v.clone(), opts.clone(), stop.clone(), revision.clone(), running.clone());
            run.fetch_add(1, Ordering::SeqCst);
            let spawned = std::thread::Builder::new().name("flink-index-verwalter".into()).spawn(move || {
                struct Done(Arc<AtomicUsize>);
                impl Drop for Done {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _done = Done(run);
                manage(v, o, s, rev);
            });
            if spawned.is_err() {
                running.fetch_sub(1, Ordering::SeqCst);
            }
        }
        Engine { vols, stop, revision, running }
    }

    /// Ändert sich bei jedem neuen Indexstand (dann lohnt es, die Suche neu auszuführen).
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub fn status(&self) -> Vec<VolumeStatus> {
        self.vols
            .iter()
            .map(|v| {
                let (entries, memory) = v
                    .index
                    .read()
                    .ok()
                    .and_then(|g| g.as_ref().map(|ix| (ix.live_len(), ix.memory_bytes())))
                    .unwrap_or((0, 0));
                VolumeStatus {
                    root: v.root.clone(),
                    phase: v.phase.lock().map(|p| p.clone()).unwrap_or(Phase::Loading),
                    entries,
                    scanned_dirs: v.progress.dirs.load(Ordering::Relaxed),
                    scanned_entries: v.progress.entries.load(Ordering::Relaxed),
                    memory,
                    stale: v.stale.load(Ordering::Relaxed),
                    live: v.live.load(Ordering::Relaxed),
                    last_build: v.last_build.lock().ok().and_then(|b| *b),
                }
            })
            .collect()
    }

    /// Haben alle Laufwerke einen suchbaren Index?
    pub fn is_ready(&self) -> bool {
        self.vols.iter().all(|v| v.index.read().map(|g| g.is_some()).unwrap_or(false))
    }

    /// Alle Laufwerke fertig durchlaufen (nicht nur geladen)?
    pub fn is_fresh(&self) -> bool {
        self.vols.iter().all(|v| {
            matches!(*v.phase.lock().unwrap_or_else(|e| e.into_inner()), Phase::Ready | Phase::Failed(_))
        })
    }

    /// Wartet (für Tests und Messungen), bis alle Laufwerke frisch durchlaufen sind.
    pub fn wait_fresh(&self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if self.is_fresh() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Sucht über alle Laufwerke.
    pub fn search(&self, text: &str, o: &SearchOptions) -> SearchResult {
        let t0 = Instant::now();
        let q = Query::parse(text);
        let mut out = SearchResult { complete: true, problems: q.problems.clone(), ..Default::default() };
        for v in &self.vols {
            let guard = v.index.read().unwrap_or_else(|e| e.into_inner());
            let Some(ix) = guard.as_ref() else {
                out.complete = false;
                continue;
            };
            let scope = match &o.scope {
                Some(p) => match relative_to(ix.root(), p) {
                    Some(rel) => match ix.lookup(&rel) {
                        Some(n) => Some(n),
                        None => continue,
                    },
                    None => continue,
                },
                None => None,
            };
            let room = o.limit.saturating_sub(out.hits.len());
            let limit = if o.order.is_some() { usize::MAX } else { room };
            let mut h = run(ix, &q, &RunOptions { limit, show_hidden: o.show_hidden, scope, threads: 0 });
            if let Some((order, desc)) = o.order {
                if h.ids.len() > o.limit {
                    h.ids.select_nth_unstable_by(o.limit, |&a, &b| {
                        let c = match order {
                            Order::Name => flink_core::natural_cmp(ix.name(a), ix.name(b)),
                            Order::Modified => ix.mtime(a).cmp(&ix.mtime(b)),
                            Order::Size => (!ix.is_dir(a), ix.size(a)).cmp(&(!ix.is_dir(b), ix.size(b))),
                        };
                        if desc { c.reverse() } else { c }
                    });
                    h.ids.truncate(o.limit);
                }
            }
            out.total += h.total;
            out.hits.extend(h.ids.iter().map(|&i| Hit {
                path: ix.path(i),
                name: ix.name(i).to_string(),
                is_dir: ix.is_dir(i),
                attrs: ix.attrs(i),
                size: ix.size(i),
                modified: ix.mtime(i),
            }));
        }
        out.elapsed = t0.elapsed();
        out
    }

    /// Hintergrundfäden stoppen; sie speichern geänderte Indizes noch. Wartet höchstens `wait`.
    /// Die App muss nicht warten: Wird das Speichern abgeschnitten, bleibt der alte Stand
    /// (Schreiben über `.tmp` + Umbenennen), und beim nächsten Start wird ohnehin neu durchlaufen.
    pub fn shutdown(&self, wait: Duration) -> bool {
        self.stop.store(true, Ordering::Relaxed);
        let until = Instant::now() + wait;
        while self.running.load(Ordering::SeqCst) > 0 {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Standardmäßig ausgelassen: Papierkorb, Systemordner, der Index selbst.
fn default_excludes(root: &Path, index_dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![root.join("$Recycle.Bin"), root.join("System Volume Information"), index_dir.to_path_buf()];
    v.retain(|p| relative_to(root, p).is_some());
    v
}

fn set_phase(v: &Vol, p: Phase) {
    *v.phase.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

fn manage(vol: Arc<Vol>, o: Arc<EngineOptions>, stop: Arc<AtomicBool>, revision: Arc<AtomicU64>) {
    if o.background {
        crate::sys::background_thread();
    }
    let wake = || {
        revision.fetch_add(1, Ordering::Relaxed);
        if let Some(w) = &o.waker {
            w();
        }
    };
    let file = o.index_dir.join(store::file_name(&vol.root));
    let excludes = default_excludes(&vol.root, &o.index_dir);
    let ex_rel: Vec<String> =
        excludes.iter().filter_map(|p| relative_to(&vol.root, p)).map(|s| s.to_lowercase()).collect();

    if o.load_saved {
        if let Ok(ix) = store::load(&file) {
            if ix.root() == vol.root {
                *vol.index.write().unwrap_or_else(|e| e.into_inner()) = Some(ix);
                vol.stale.store(true, Ordering::Relaxed);
                wake();
            }
        }
    }

    // Überwachung zuerst: was während des Durchlaufs passiert, wartet im Kanal.
    let (tx, rx) = channel();
    let _watch = if o.live { watch_tree(vol.root.clone(), tx).ok() } else { None };
    vol.live.store(_watch.is_some(), Ordering::Relaxed);

    let bopts = BuildOptions { threads: o.threads, background: o.background, exclude: excludes };
    let rebuild = || -> bool {
        set_phase(&vol, Phase::Scanning);
        vol.progress.dirs.store(0, Ordering::Relaxed);
        vol.progress.entries.store(0, Ordering::Relaxed);
        let t0 = Instant::now();
        let Some(ix) = build(&vol.root, &bopts, &stop, &vol.progress) else { return false };
        *vol.last_build.lock().unwrap_or_else(|e| e.into_inner()) = Some(t0.elapsed());
        if ix.live_len() == 0 && !vol.root.is_dir() {
            set_phase(&vol, Phase::Failed("Laufwerk nicht lesbar".into()));
            return true;
        }
        // Alten Index erst nach dem Loslassen der Sperre freigeben (das dauert bei C: spürbar).
        let old = vol.index.write().unwrap_or_else(|e| e.into_inner()).replace(ix);
        drop(old);
        vol.stale.store(false, Ordering::Relaxed);
        set_phase(&vol, Phase::Ready);
        wake();
        true
    };
    let save = |vol: &Vol| {
        if o.save {
            let g = vol.index.read().unwrap_or_else(|e| e.into_inner());
            if let Some(ix) = g.as_ref() {
                let _ = store::save(ix, &file);
            }
        }
    };

    if !rebuild() {
        return;
    }
    save(&vol);
    let mut last_build = Instant::now();
    let mut last_save = Instant::now();
    let mut dirty = false;
    let mut rescan_at: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        let (paths, overflow, stopped) = gather(&rx, o.debounce, &stop);
        if stopped.is_some() {
            vol.live.store(false, Ordering::Relaxed);
        }
        if overflow {
            let earliest = last_build + o.rescan_pause;
            rescan_at = Some(rescan_at.map_or(earliest, |r| r.min(earliest)).max(Instant::now()));
        }
        if !paths.is_empty() && rescan_at.is_none()
            && apply_paths(&vol, &paths, &ex_rel, &bopts, &stop) {
                dirty = true;
                wake();
            }
        let compact = vol.index.read().map(|g| g.as_ref().is_some_and(|ix| ix.needs_compaction())).unwrap_or(false);
        if compact && rescan_at.is_none() {
            rescan_at = Some((last_build + o.rescan_pause).max(Instant::now()));
        }
        if rescan_at.is_some_and(|r| Instant::now() >= r) {
            rescan_at = None;
            if !rebuild() {
                break;
            }
            last_build = Instant::now();
            save(&vol);
            last_save = Instant::now();
            dirty = false;
            continue;
        }
        if dirty && last_save.elapsed() >= o.save_every {
            save(&vol);
            last_save = Instant::now();
            dirty = false;
        }
    }
    if dirty {
        save(&vol);
    }
}

/// Wartet auf Änderungen und bündelt sie: bis `debounce` lang Ruhe ist, höchstens 2 Sekunden.
/// Gibt (Pfade ohne Doppelte, Überlauf, Überwachung beendet) zurück.
fn gather(rx: &Receiver<LiveEvent>, debounce: Duration, stop: &AtomicBool) -> (Vec<String>, bool, Option<String>) {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    let mut overflow = false;
    let mut stopped = None;
    let mut first: Option<Instant> = None;
    loop {
        let wait = if first.is_some() { debounce } else { Duration::from_millis(500) };
        match rx.recv_timeout(wait) {
            Ok(LiveEvent::Paths(p)) => {
                first.get_or_insert_with(Instant::now);
                for s in p {
                    if seen.insert(s.to_lowercase()) {
                        paths.push(s);
                    }
                }
            }
            Ok(LiveEvent::Overflow) => {
                overflow = true;
                first.get_or_insert_with(Instant::now);
            }
            Ok(LiveEvent::Stopped(m)) => {
                stopped = Some(m);
                break;
            }
            // Ruhe (oder gar nichts los): zurück, damit die Schleife einarbeiten/speichern kann.
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(200));
                break;
            }
        }
        if first.is_some_and(|f| f.elapsed() >= Duration::from_secs(2)) || stop.load(Ordering::Relaxed) {
            break;
        }
    }
    (paths, overflow, stopped)
}

fn excluded(rel_lower: &str, ex: &[String]) -> bool {
    ex.iter().any(|e| {
        !e.is_empty() && rel_lower.starts_with(e.as_str()) && matches!(rel_lower.as_bytes().get(e.len()), None | Some(b'\\'))
    })
}

fn split_rel(rel: &str) -> (&str, &str) {
    match rel.rfind('\\') {
        Some(i) => (&rel[..i], &rel[i + 1..]),
        None => ("", rel),
    }
}

/// Geänderte Pfade nachsehen und einarbeiten. `true`, wenn sich der Index geändert hat.
fn apply_paths(vol: &Vol, paths: &[String], ex: &[String], bopts: &BuildOptions, stop: &AtomicBool) -> bool {
    // 1. Ohne Sperre: jeden Pfad frisch nachsehen (öffnet keine Dateien).
    let mut stats = Vec::with_capacity(paths.len());
    for rel in paths {
        let rel = rel.trim_matches('\\');
        if rel.is_empty() || excluded(&rel.to_lowercase(), ex) {
            continue;
        }
        let (parent, name) = split_rel(rel);
        let st = flink_core::stat_one(&vol.root.join(parent), name).ok().flatten();
        stats.push((rel.to_string(), st));
    }
    if stats.is_empty() {
        return false;
    }

    // 2. Kurz lesend: welche Ordner sind neu und brauchen einen eigenen Durchlauf?
    let mut new_dirs: Vec<String> = Vec::new();
    {
        let g = vol.index.read().unwrap_or_else(|e| e.into_inner());
        let Some(ix) = g.as_ref() else { return false };
        for (rel, st) in &stats {
            let Some((real, attrs, _, _)) = st else { continue };
            if attrs & 0x10 == 0 || attrs & 0x400 != 0 {
                continue;
            }
            let (parent, _) = split_rel(rel);
            let known = ix
                .lookup(parent)
                .filter(|&p| ix.descend(p))
                .and_then(|p| ix.find_child(p, real))
                .is_some_and(|c| ix.name(c) == real && ix.is_dir(c));
            if !known {
                new_dirs.push(rel.clone());
            }
        }
    }
    // 3. Ohne Sperre: neue Ordner durchlaufen (z. B. hineinkopierter Ordner).
    let mut subs: HashMap<String, Index> = HashMap::new();
    for rel in new_dirs {
        let p = vol.root.join(&rel);
        if let Some(sub) = build(&p, &BuildOptions { threads: 2, ..bopts.clone() }, stop, &Progress::default()) {
            subs.insert(rel.to_lowercase(), sub);
        }
    }

    // 4. Schreibend einarbeiten.
    let mut g = vol.index.write().unwrap_or_else(|e| e.into_inner());
    let Some(ix) = g.as_mut() else { return false };
    let mut changed = false;
    for (rel, st) in stats {
        let (parent_rel, name) = split_rel(&rel);
        let Some(parent) = ix.lookup(parent_rel) else { continue };
        if !ix.descend(parent) {
            continue;
        }
        match st {
            Some((real, attrs, size, ft)) => {
                let is_dir = attrs & 0x10 != 0;
                let existing = ix.find_child(parent, &real);
                match existing {
                    Some(c) if ix.name(c) == real && ix.is_dir(c) == is_dir => {
                        ix.set_meta(c, attrs, size, mtime_of(ft));
                    }
                    _ => {
                        if let Some(c) = existing {
                            ix.kill(c);
                        }
                        let c = ix.add_child(parent, &real, attrs, size, mtime_of(ft));
                        if let Some(sub) = subs.get(&rel.to_lowercase()) {
                            if ix.descend(c) {
                                ix.graft(c, sub);
                            }
                        }
                    }
                }
                changed = true;
            }
            None => {
                if let Some(c) = ix.find_child(parent, name) {
                    ix.kill(c);
                    changed = true;
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    fn wait_for(e: &Engine, q: &str, want: usize) -> SearchResult {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            let r = e.search(q, &SearchOptions::default());
            if r.total == want || Instant::now() > until {
                return r;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn builds_searches_and_follows_changes() {
        let t = TestDir::new("engine");
        let root = t.path().join("daten");
        std::fs::create_dir_all(root.join("projekt\\alt")).unwrap();
        std::fs::write(root.join("projekt\\alt\\plan.pdf"), b"x").unwrap();
        std::fs::write(root.join("notiz.txt"), b"hallo").unwrap();
        let idx = t.path().join("index");
        let e = Engine::start(EngineOptions::for_roots(vec![root.clone()], idx.clone()));
        assert!(e.wait_fresh(Duration::from_secs(10)));
        let r = e.search("plan", &SearchOptions::default());
        assert_eq!(r.total, 1);
        assert_eq!(r.hits[0].path, root.join("projekt\\alt\\plan.pdf"));
        assert!(r.complete);

        // Neue Datei, neuer Ordner mit Inhalt (in einem Schritt verschoben), Löschen, Umbenennen.
        std::fs::write(root.join("neu-plan.txt"), b"abc").unwrap();
        assert_eq!(wait_for(&e, "plan", 2).total, 2, "neue Datei");
        let draussen = t.path().join("vorbereitet");
        std::fs::create_dir_all(draussen.join("tief")).unwrap();
        std::fs::write(draussen.join("tief\\plan-b.md"), b"x").unwrap();
        std::fs::rename(&draussen, root.join("vorbereitet")).unwrap();
        let r = wait_for(&e, "plan", 3);
        assert_eq!(r.total, 3, "verschobener Ordner wird durchlaufen: {:?}", r.hits);
        std::fs::rename(root.join("projekt"), root.join("projekt-neu")).unwrap();
        assert_eq!(wait_for(&e, "projekt-neu", 1).total, 1, "umbenannter Ordner");
        let r = e.search("plan.pdf", &SearchOptions::default());
        assert_eq!(r.hits.first().map(|h| h.path.clone()), Some(root.join("projekt-neu\\alt\\plan.pdf")), "{r:?}");
        std::fs::remove_dir_all(root.join("projekt-neu")).unwrap();
        assert_eq!(wait_for(&e, "plan", 2).total, 2, "gelöschter Ordner samt Inhalt");
        assert_eq!(wait_for(&e, "projekt", 0).total, 0);

        // Bereich: nur unterhalb eines Ordners.
        let o = SearchOptions { scope: Some(root.join("vorbereitet")), ..Default::default() };
        assert_eq!(e.search("plan", &o).total, 1);

        // Beenden speichert; neuer Start lädt sofort (noch bevor neu durchlaufen ist).
        assert!(e.shutdown(Duration::from_secs(10)), "Fäden enden und speichern");
        drop(e);
        let saved = store::load(&idx.join(store::file_name(&root))).unwrap();
        assert!(saved.lookup("vorbereitet\\tief\\plan-b.md").is_some());
        assert!(saved.lookup("projekt-neu").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn only_local_ntfs_drives() {
        let d = crate::sys::fixed_drives();
        assert!(d.iter().any(|p| p == Path::new("C:\\")), "{d:?}");
        // Google Drive (FAT32, virtuell) wird nicht indiziert.
        assert!(d.iter().all(|p| p != Path::new("G:\\")), "{d:?}");
    }

    #[test]
    fn excludes_and_prefixes() {
        assert!(excluded("$recycle.bin\\s-1\\x", &["$recycle.bin".into()]));
        assert!(!excluded("$recycle.binx", &["$recycle.bin".into()]));
        assert_eq!(split_rel("a\\b\\c"), ("a\\b", "c"));
        assert_eq!(split_rel("c"), ("", "c"));
        let ex = default_excludes(Path::new("C:\\"), Path::new("C:\\Users\\x\\AppData\\Local\\flink\\index"));
        assert_eq!(ex.len(), 3);
        let ex = default_excludes(Path::new("D:\\"), Path::new("C:\\idx"));
        assert_eq!(ex.len(), 2, "Index liegt auf einem anderen Laufwerk");
    }
}

#[cfg(test)]
mod ordnung_tests {
    use super::*;

    #[test]
    fn bei_zu_vielen_treffern_kommen_die_groessten() {
        let t = std::env::temp_dir().join("lunox-test-ordnung");
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("daten")).unwrap();
        for (n, len) in [("a.bin", 1), ("b.bin", 900), ("c.bin", 5)] {
            std::fs::write(t.join("daten").join(n), vec![0u8; len]).unwrap();
        }
        let e = Engine::start(EngineOptions { live: false, save: false, ..EngineOptions::for_roots(vec![t.join("daten")], t.join("index")) });
        let until = Instant::now() + Duration::from_secs(20);
        while !e.is_ready() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let r = e.search("bin", &SearchOptions { limit: 1, order: Some((Order::Size, true)), ..Default::default() });
        assert_eq!(r.hits.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["b.bin"]);
        let _ = std::fs::remove_dir_all(&t);
    }
}
