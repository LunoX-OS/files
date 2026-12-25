//! Ordnergrößen im Hintergrund: wie viel Platz ein Ordner samt allen Unterordnern belegt.
//!
//! - Wenige feste Fäden (niedrige Priorität) teilen sich eine Warteschlange aus einzelnen
//!   Verzeichnissen. So zählen auch bei einem einzigen Riesenordner alle Fäden mit.
//!   Im Leerlauf schlafen sie; es läuft nichts.
//! - Gelesen wird mit `flink_core::read_dir` (öffnet keine Dateien, lädt keine OneDrive-Platzhalter).
//!   Verknüpfungen (Junctions, Symlinks) werden nie betreten, sonst zählt man Dateien doppelt.
//! - Ergebnisse bleiben gemerkt, auch die Unterordner bis zwei Ebenen tief, die beim selben Lauf
//!   mitgezählt wurden. Ein alter Wert bleibt sichtbar, während er neu gerechnet wird.
//! - Während ein großer Ordner läuft, gibt es höchstens alle 120 ms einen Zwischenstand.
//! - Neue Aufträge kommen oben auf den Stapel: der Ordner unter der Maus ist sofort dran.

use flink_core::Waker;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const WORKERS: usize = 4;
/// So tief werden Unterordner beim selben Lauf mitgemerkt (1 = direkte Unterordner).
const KEEP_DEPTH: usize = 2;
/// Nach dieser Zeit gilt ein Wert als alt und wird beim nächsten Anzeigen neu gerechnet.
const FRESH: Duration = Duration::from_secs(90);
/// Was lange zählt, gilt länger: sonst beginnt ein offenes `C:\` gleich wieder von vorn und die Platte steht nie still.
fn frisch(alter: Duration, dauer: Duration) -> bool {
    alter < FRESH.max(dauer * 30)
}
const REPARSE: u32 = 0x400;

#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    /// Fertig gezählt (sonst Zwischenstand).
    pub done: bool,
}

struct Entry {
    info: Info,
    at: Instant,
    /// So lange hat das Zählen gebraucht.
    dauer: Duration,
}

/// Ein Ordner, dessen Größe gesucht ist (samt Zwischensummen).
struct Job {
    key: String,
    cancel: AtomicBool,
    /// Noch nicht fertig gelesene Verzeichnisse dieses Auftrags.
    pending: AtomicUsize,
    /// Summen je Ordner bis `KEEP_DEPTH`; Eintrag 0 = der gesuchte Ordner.
    frames: Mutex<Vec<Frame>>,
    bytes: AtomicU64,
    files: AtomicU64,
    dirs: AtomicU64,
    last_publish: Mutex<Instant>,
    start: Instant,
}

struct Frame {
    parent: usize,
    path: PathBuf,
    bytes: u64,
    files: u64,
    dirs: u64,
}

/// Ein einzelnes Verzeichnis zum Lesen.
struct Task {
    job: Arc<Job>,
    path: PathBuf,
    /// Frame, in den die Zahlen fließen.
    owner: usize,
    depth: usize,
}

#[derive(Default)]
struct State {
    cache: HashMap<String, Entry>,
    /// Stapel: hinten = als Nächstes.
    queue: Vec<Task>,
    /// Laufende und wartende Aufträge.
    active: HashMap<String, Arc<Job>>,
    started: bool,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    rev: AtomicU64,
    waker: Waker,
}

#[derive(Clone)]
pub struct DirSizes(Arc<Shared>);

pub fn key_of(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

/// Netzlaufwerk oder UNC-Pfad: dort nur auf Wunsch rechnen.
pub fn is_remote(p: &Path) -> bool {
    let s = p.to_string_lossy();
    if s.starts_with("\\\\") {
        return true;
    }
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDriveTypeW;
        if let Some(root) = s.get(..3) {
            let w: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            return unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) } == 4;
        }
    }
    false
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl DirSizes {
    pub fn new(waker: Waker) -> DirSizes {
        DirSizes(Arc::new(Shared { state: Mutex::new(State::default()), cv: Condvar::new(), rev: AtomicU64::new(0), waker }))
    }

    /// Ändert sich bei jedem neuen Wert.
    pub fn revision(&self) -> u64 {
        self.0.rev.load(Ordering::Relaxed)
    }

    pub fn get(&self, p: &Path) -> Option<Info> {
        lock(&self.0.state).cache.get(&key_of(p)).map(|e| e.info)
    }

    /// Mehrere auf einmal (ein Sperren für eine ganze Liste).
    pub fn get_many<'a>(&self, paths: impl Iterator<Item = &'a Path>) -> Vec<Option<Info>> {
        let st = lock(&self.0.state);
        paths.map(|p| st.cache.get(&key_of(p)).map(|e| e.info)).collect()
    }

    /// Die angezeigten Ordner: diese werden gerechnet (falls nicht frisch), alle anderen
    /// laufenden Aufträge abgebrochen. Der erste Ordner der Liste ist zuerst dran.
    pub fn set_wanted(&self, dirs: Vec<PathBuf>, auto: bool) {
        let mut st = lock(&self.0.state);
        let keys: HashSet<String> = dirs.iter().map(|d| key_of(d)).collect();
        let gone: Vec<String> = st.active.keys().filter(|k| !keys.contains(*k)).cloned().collect();
        for k in gone {
            if let Some(j) = st.active.remove(&k) {
                j.cancel.store(true, Ordering::Relaxed);
            }
            if st.cache.get(&k).is_some_and(|e| !e.info.done) {
                st.cache.remove(&k);
            }
        }
        st.queue.retain(|t| !t.job.cancel.load(Ordering::Relaxed));
        if auto {
            for d in dirs.into_iter().rev() {
                Self::enqueue(&mut st, d, false);
            }
        }
        self.kick(st);
    }

    /// Mauszeiger über einem Ordner: sofort vorziehen.
    pub fn hover(&self, dir: &Path) {
        let mut st = lock(&self.0.state);
        let k = key_of(dir);
        if st.active.contains_key(&k) {
            // Noch nicht angefangen? Dann nach oben auf den Stapel.
            if let Some(pos) = st.queue.iter().position(|t| t.job.key == k && t.depth == 0) {
                if pos + 1 != st.queue.len() {
                    let t = st.queue.remove(pos);
                    st.queue.push(t);
                }
            }
            return;
        }
        if Self::enqueue(&mut st, dir.to_path_buf(), false) {
            self.kick(st);
        }
    }

    /// Ausdrücklich neu rechnen (Kontextmenü „Größe berechnen").
    pub fn refresh(&self, dir: &Path) {
        let mut st = lock(&self.0.state);
        if Self::enqueue(&mut st, dir.to_path_buf(), true) {
            self.kick(st);
        }
    }

    /// Fenster versteckt: alles anhalten.
    pub fn pause(&self) {
        self.set_wanted(Vec::new(), false);
    }

    /// `true`, wenn ein Auftrag neu angelegt wurde.
    fn enqueue(st: &mut State, path: PathBuf, force: bool) -> bool {
        let key = key_of(&path);
        if st.active.contains_key(&key) {
            return false;
        }
        if let Some(e) = st.cache.get(&key) {
            if !force && e.info.done && frisch(e.at.elapsed(), e.dauer) {
                return false;
            }
        }
        let job = Arc::new(Job {
            key: key.clone(),
            cancel: AtomicBool::new(false),
            pending: AtomicUsize::new(1),
            frames: Mutex::new(vec![Frame { parent: usize::MAX, path: path.clone(), bytes: 0, files: 0, dirs: 0 }]),
            bytes: AtomicU64::new(0),
            files: AtomicU64::new(0),
            dirs: AtomicU64::new(0),
            last_publish: Mutex::new(Instant::now()),
            start: Instant::now(),
        });
        st.active.insert(key, job.clone());
        st.queue.push(Task { job, path, owner: 0, depth: 0 });
        true
    }

    fn kick(&self, mut st: std::sync::MutexGuard<'_, State>) {
        let start = !st.queue.is_empty() && !st.started;
        if start {
            st.started = true;
        }
        drop(st);
        if start {
            for _ in 0..WORKERS {
                let sh = self.0.clone();
                let _ = std::thread::Builder::new().name("flink-ordnergroesse".into()).spawn(move || worker(sh));
            }
        }
        self.0.cv.notify_all();
    }
}

fn worker(sh: Arc<Shared>) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    loop {
        let task = {
            let mut st = lock(&sh.state);
            loop {
                if let Some(t) = st.queue.pop() {
                    break t;
                }
                st = sh.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        if task.job.cancel.load(Ordering::Relaxed) {
            continue;
        }
        run_task(&sh, task);
    }
}

fn run_task(sh: &Shared, task: Task) {
    let job = &task.job;
    let (mut b, mut f, mut d) = (0u64, 0u64, 0u64);
    let mut subdirs: Vec<PathBuf> = Vec::new();
    // Kein Zugriff, gelöscht: als leer zählen.
    if let Ok(l) = flink_core::read_dir(&task.path) {
        for i in l.live_indices() {
            let e = l.entry(i);
            if e.is_dir() {
                d += 1;
                if e.attrs & REPARSE == 0 {
                    subdirs.push(task.path.join(l.name(i)));
                }
            } else {
                f += 1;
                b += e.size;
            }
        }
    }
    // Zahlen eintragen; Unterordner bis KEEP_DEPTH bekommen eigene Frames.
    let mut new_tasks = Vec::with_capacity(subdirs.len());
    {
        let mut frames = lock(&job.frames);
        let fr = &mut frames[task.owner];
        fr.bytes += b;
        fr.files += f;
        fr.dirs += d;
        for p in subdirs {
            let owner = if task.depth < KEEP_DEPTH {
                frames.push(Frame { parent: task.owner, path: p.clone(), bytes: 0, files: 0, dirs: 0 });
                frames.len() - 1
            } else {
                task.owner
            };
            new_tasks.push(Task { job: job.clone(), path: p, owner, depth: task.depth + 1 });
        }
    }
    job.bytes.fetch_add(b, Ordering::Relaxed);
    job.files.fetch_add(f, Ordering::Relaxed);
    job.dirs.fetch_add(d, Ordering::Relaxed);
    if !new_tasks.is_empty() {
        job.pending.fetch_add(new_tasks.len(), Ordering::AcqRel);
        let n = new_tasks.len();
        lock(&sh.state).queue.extend(new_tasks);
        if n > 1 {
            sh.cv.notify_all();
        } else {
            sh.cv.notify_one();
        }
    }
    if job.pending.fetch_sub(1, Ordering::AcqRel) == 1 {
        finish(sh, job);
        return;
    }
    // Zwischenstand höchstens alle 120 ms
    let due = job.last_publish.try_lock().ok().is_some_and(|mut t| {
        if t.elapsed() >= Duration::from_millis(120) {
            *t = Instant::now();
            true
        } else {
            false
        }
    });
    if due && !job.cancel.load(Ordering::Relaxed) {
        let mut st = lock(&sh.state);
        // Ein alter fertiger Wert bleibt stehen, bis der neue fertig ist.
        if !st.cache.get(&job.key).is_some_and(|e| e.info.done) {
            let info = Info { bytes: job.bytes.load(Ordering::Relaxed), files: job.files.load(Ordering::Relaxed), dirs: job.dirs.load(Ordering::Relaxed), done: false };
            st.cache.insert(job.key.clone(), Entry { info, at: Instant::now(), dauer: Duration::ZERO });
            drop(st);
            sh.rev.fetch_add(1, Ordering::Relaxed);
            (sh.waker)();
        }
    }
}

/// Alle Verzeichnisse gelesen: Summen nach oben tragen und merken.
fn finish(sh: &Shared, job: &Arc<Job>) {
    let mut frames = std::mem::take(&mut *lock(&job.frames));
    // Kinder stehen immer hinter ihren Eltern.
    for i in (1..frames.len()).rev() {
        let p = frames[i].parent;
        let (b, f, d) = (frames[i].bytes, frames[i].files, frames[i].dirs);
        frames[p].bytes += b;
        frames[p].files += f;
        frames[p].dirs += d;
    }
    let mut st = lock(&sh.state);
    if st.active.get(&job.key).is_some_and(|j| Arc::ptr_eq(j, job)) {
        st.active.remove(&job.key);
    }
    if job.cancel.load(Ordering::Relaxed) {
        return;
    }
    let now = Instant::now();
    for (i, fr) in frames.into_iter().enumerate() {
        let k = key_of(&fr.path);
        // Unterordner mit eigenem laufendem Auftrag nicht überschreiben
        if i > 0 && st.active.contains_key(&k) {
            continue;
        }
        st.cache.insert(k, Entry { info: Info { bytes: fr.bytes, files: fr.files, dirs: fr.dirs, done: true }, at: now, dauer: now - job.start });
    }
    drop(st);
    sh.rev.fetch_add(1, Ordering::Relaxed);
    (sh.waker)();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grosse_ordner_werden_seltener_neu_gezaehlt() {
        let s = Duration::from_secs;
        assert!(frisch(s(60), s(1)) && !frisch(s(100), s(1)));
        assert!(frisch(s(3000), s(120)) && !frisch(s(3700), s(120)));
    }

    fn wait_done(s: &DirSizes, p: &Path, rx: &std::sync::mpsc::Receiver<()>) {
        let until = Instant::now() + Duration::from_secs(10);
        while !s.get(p).is_some_and(|i| i.done) && Instant::now() < until {
            let _ = rx.recv_timeout(Duration::from_millis(50));
        }
    }

    #[test]
    fn counts_nested_folders() {
        let base = std::env::temp_dir().join("flink-test").join("dirsize");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("a/b/c/d")).unwrap();
        std::fs::create_dir_all(base.join("e")).unwrap();
        std::fs::write(base.join("x.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(base.join("a/y.bin"), vec![0u8; 50]).unwrap();
        std::fs::write(base.join("a/b/c/d/z.bin"), vec![0u8; 7]).unwrap();
        std::fs::write(base.join("e/w.bin"), vec![0u8; 3]).unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let tx = Mutex::new(tx);
        let s = DirSizes::new(Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        }));
        s.set_wanted(vec![base.clone()], true);
        wait_done(&s, &base, &rx);
        let i = s.get(&base).unwrap();
        assert_eq!((i.bytes, i.files, i.dirs), (160, 4, 5));
        let a = s.get(&base.join("a")).unwrap();
        assert_eq!((a.bytes, a.files, a.dirs), (57, 2, 3));
        let b = s.get(&base.join("a/b")).unwrap();
        assert_eq!((b.bytes, b.files), (7, 1));
        assert!(s.get(&base.join("a/b/c")).is_none());
        // gemerkt: kein neuer Auftrag
        s.hover(&base);
        assert!(lock(&s.0.state).active.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
