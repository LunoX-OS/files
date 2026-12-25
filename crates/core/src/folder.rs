//! [`Folder`]: ein geöffneter Ordner für die Oberfläche. Lädt im Hintergrund, hält Sortierung und
//! Filter aktuell, übernimmt Live-Änderungen. Die Oberfläche ruft pro Bild [`Folder::poll`] und
//! zeichnet [`Folder::view`] (Indizes in [`Folder::listing`]).

use crate::cache::{FolderCache, Snapshot};
use crate::filter::Filter;
use crate::loader::{spawn_load, LoadEvent, LoadHandle, LoadOptions, Waker};
use crate::model::Listing;
use crate::sort::{insert_sorted, merge_sorted, sort_indices, SortKey, SortSpec};
use crate::watch::{watch, Update, WatchEvent, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Einstellungen für [`Folder`].
#[derive(Clone, Debug)]
pub struct FolderOptions {
    pub load: LoadOptions,
    /// Live-Änderungen bündeln.
    pub debounce: Duration,
    /// Live-Aktualisierung an/aus.
    pub watch: bool,
}

impl Default for FolderOptions {
    fn default() -> Self {
        FolderOptions { load: LoadOptions::default(), debounce: Duration::from_millis(100), watch: true }
    }
}

/// Ladezustand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Erstes Laden läuft, Einträge kommen stückweise.
    Loading,
    /// Alte Daten (Zwischenspeicher oder vor Neu-Lesen) sichtbar, frische kommen.
    Refreshing,
    /// Vollständig.
    Ready,
    /// Fehler beim Lesen (z. B. kein Zugriff, Ordner weg).
    Failed(String),
    /// Nichts Neues mehr gekommen (Netzlaufwerk hängt); angezeigt bleibt, was da ist.
    TimedOut,
}

/// Ab so vielen Änderungen in einem Bündel wird komplett neu sortiert statt einzeln eingefügt.
const BULK_UPDATE: usize = 200;

struct ActiveLoad {
    handle: LoadHandle,
    /// `true`: Ergebnis ersetzt am Ende die sichtbaren Daten (Neu-Lesen); `false`: Stücke
    /// werden sofort angezeigt (erstes Laden).
    replace: bool,
    incoming: Listing,
    last_progress: Instant,
}

/// Ein geöffneter Ordner.
pub struct Folder {
    path: PathBuf,
    opts: FolderOptions,
    waker: Option<Waker>,
    listing: Listing,
    sorted: Vec<u32>,
    filtered: Vec<u32>,
    sort: SortSpec,
    filter: Filter,
    status: Status,
    load: Option<ActiveLoad>,
    watcher: Option<Watcher>,
    watch_rx: Option<Receiver<WatchEvent>>,
    held: Vec<Update>,
    held_rescan: bool,
    index: Option<HashMap<String, u32>>,
    live_error: Option<String>,
    revision: u64,
    load_time: Option<Duration>,
}

impl Folder {
    /// Öffnet `path`: Überwachung starten, dann im Hintergrund lesen. Kehrt sofort zurück.
    pub fn open(path: impl Into<PathBuf>, sort: SortSpec, opts: FolderOptions, waker: Option<Waker>) -> Self {
        let mut f = Folder::empty(path.into(), sort, opts, waker);
        f.start_watch();
        f.start_load(false);
        f
    }

    /// Wie [`open`](Self::open), zeigt aber einen vorhandenen Stand aus dem Zwischenspeicher
    /// sofort an und liest im Hintergrund frisch nach.
    pub fn open_cached(
        path: impl Into<PathBuf>,
        cache: &mut FolderCache,
        sort: SortSpec,
        opts: FolderOptions,
        waker: Option<Waker>,
    ) -> Self {
        let path = path.into();
        match cache.get(&path) {
            Some(snap) => Folder::from_snapshot(&snap, sort, opts, waker),
            None => Folder::open(path, sort, opts, waker),
        }
    }

    /// Startet mit einem Stand aus dem Zwischenspeicher und liest frisch nach.
    pub fn from_snapshot(snap: &Snapshot, sort: SortSpec, opts: FolderOptions, waker: Option<Waker>) -> Self {
        let mut f = Folder::empty(snap.path.clone(), sort, opts, waker);
        f.listing = snap.listing.clone();
        f.resort_all();
        f.start_watch();
        f.start_load(true);
        f
    }

    fn empty(path: PathBuf, sort: SortSpec, opts: FolderOptions, waker: Option<Waker>) -> Self {
        Folder {
            path,
            opts,
            waker,
            listing: Listing::new(),
            sorted: Vec::new(),
            filtered: Vec::new(),
            sort,
            filter: Filter::default(),
            status: Status::Loading,
            load: None,
            watcher: None,
            watch_rx: None,
            held: Vec::new(),
            held_rescan: false,
            index: None,
            live_error: None,
            revision: 0,
            load_time: None,
        }
    }

    /// Stand für den Zwischenspeicher (beim Verlassen des Ordners ablegen).
    pub fn snapshot(&self) -> Snapshot {
        Snapshot { path: self.path.clone(), listing: self.listing.compacted(), taken: Instant::now() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    /// Sichtbare Einträge in Anzeigereihenfolge (sortiert und gefiltert).
    pub fn view(&self) -> &[u32] {
        if self.filter.is_empty() {
            &self.sorted
        } else {
            &self.filtered
        }
    }

    /// Anzahl aller Einträge (ohne Filter).
    pub fn total(&self) -> usize {
        self.sorted.len()
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn is_loading(&self) -> bool {
        self.load.is_some()
    }

    /// Dauer des letzten vollständigen Ladens.
    pub fn load_time(&self) -> Option<Duration> {
        self.load_time
    }

    /// Meldung, falls die Live-Aktualisierung nicht läuft.
    pub fn live_error(&self) -> Option<&str> {
        self.live_error.as_deref()
    }

    /// Zählt bei jeder sichtbaren Änderung hoch (zum Zwischenspeichern in der Oberfläche).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn sort_spec(&self) -> SortSpec {
        self.sort
    }

    /// Neu lesen (F5). Die alten Daten bleiben sichtbar, bis die neuen da sind.
    pub fn reload(&mut self) {
        self.start_load(true);
        if self.watcher.is_none() && self.opts.watch {
            self.start_watch();
        }
    }

    pub fn set_sort(&mut self, spec: SortSpec) {
        if spec != self.sort {
            self.sort = spec;
            self.resort_all();
            self.revision += 1;
        }
    }

    /// Ordnergrößen (Index, Bytes) melden. Sortiert neu, wenn nach Größe sortiert wird
    /// und sich etwas geändert hat; `true` = Ansicht hat sich geändert.
    pub fn set_dir_sizes(&mut self, items: &[(u32, u64)]) -> bool {
        let mut changed = false;
        for &(i, b) in items {
            if self.listing.is_alive(i) {
                changed |= self.listing.set_dir_size(i, b);
            }
        }
        if changed && self.sort.key == SortKey::Size {
            self.resort_all();
            self.revision += 1;
            return true;
        }
        false
    }

    /// Würden diese Ordnergrößen die Reihenfolge ändern? Ändert selbst nichts.
    pub fn dir_sizes_reorder(&self, items: &[(u32, u64)]) -> bool {
        if self.sort.key != SortKey::Size {
            return false;
        }
        let new: HashMap<u32, u64> = items.iter().copied().collect();
        let size = |i: u32| new.get(&i).copied().unwrap_or_else(|| self.listing.dir_size(i));
        let dirs: Vec<u64> = self.sorted.iter().filter(|&&i| self.listing.entry(i).is_dir()).map(|&i| size(i)).collect();
        dirs.windows(2).any(|w| if self.sort.descending { w[0] < w[1] } else { w[0] > w[1] })
    }

    /// Filter-als-du-tippst. Beim Weitertippen wird nur die bisherige Trefferliste eingegrenzt.
    pub fn set_filter(&mut self, text: &str) {
        let new = Filter::new(text);
        if new == self.filter {
            return;
        }
        self.filtered = if new.is_empty() {
            Vec::new()
        } else if new.refines(&self.filter) {
            new.apply(&self.listing, &self.filtered)
        } else {
            new.apply(&self.listing, &self.sorted)
        };
        self.filter = new;
        self.revision += 1;
    }

    /// Neue Ergebnisse übernehmen. Pro Bild aufrufen; `true` = Ansicht hat sich geändert.
    pub fn poll(&mut self) -> bool {
        let before = self.revision;
        self.poll_load();
        self.poll_watch();
        self.revision != before
    }

    fn start_watch(&mut self) {
        if !self.opts.watch {
            return;
        }
        let (tx, rx) = channel();
        match watch(self.path.clone(), self.opts.debounce, tx, self.waker.clone()) {
            Ok(w) => {
                self.watcher = Some(w);
                self.watch_rx = Some(rx);
                self.live_error = None;
            }
            Err(e) => self.live_error = Some(e.to_string()),
        }
    }

    fn start_load(&mut self, replace: bool) {
        let handle = spawn_load(self.path.clone(), &self.opts.load, self.waker.clone());
        self.load = Some(ActiveLoad { handle, replace, incoming: Listing::new(), last_progress: Instant::now() });
        self.status = if replace { Status::Refreshing } else { Status::Loading };
        self.held.clear();
        self.held_rescan = false;
    }

    fn poll_load(&mut self) {
        let Some(load) = self.load.as_mut() else { return };
        let mut chunks = Vec::new();
        let mut finished: Option<Result<(), String>> = None;
        while let Some(ev) = load.handle.try_recv() {
            match ev {
                LoadEvent::Chunk(c) => {
                    load.last_progress = Instant::now();
                    if load.replace {
                        load.incoming.append(&c);
                    } else {
                        chunks.push(c);
                    }
                }
                LoadEvent::Done { .. } => {
                    finished = Some(Ok(()));
                    break;
                }
                LoadEvent::Failed(e) => {
                    finished = Some(Err(e.to_string()));
                    break;
                }
            }
        }
        let stalled = finished.is_none() && load.last_progress.elapsed() > self.opts.load.stall_timeout;
        for c in chunks {
            self.merge_chunk(&c);
        }
        if stalled {
            self.load = None; // bricht ab; der Faden läuft im Hintergrund aus
            self.status = Status::TimedOut;
            self.revision += 1;
            return;
        }
        let Some(result) = finished else { return };
        let load = self.load.take().expect("Laden aktiv");
        match result {
            Ok(()) => {
                if load.replace {
                    let mut fresh = load.incoming;
                    fresh.carry_dir_sizes(&self.listing);
                    self.listing = fresh;
                    self.index = None;
                    self.resort_all();
                }
                self.load_time = Some(load.handle.started().elapsed());
                self.status = Status::Ready;
                if std::mem::take(&mut self.held_rescan) {
                    self.held.clear();
                    self.start_load(true);
                } else {
                    let held = std::mem::take(&mut self.held);
                    if !held.is_empty() {
                        self.apply_updates(held);
                    }
                }
            }
            Err(msg) => self.status = Status::Failed(msg),
        }
        self.revision += 1;
    }

    fn poll_watch(&mut self) {
        let Some(rx) = self.watch_rx.as_ref() else { return };
        let events: Vec<WatchEvent> = rx.try_iter().collect();
        for ev in events {
            match ev {
                WatchEvent::Changes(u) => {
                    if self.load.is_some() {
                        self.held.extend(u);
                    } else {
                        self.apply_updates(u);
                    }
                }
                WatchEvent::Rescan => {
                    if self.load.is_some() {
                        self.held_rescan = true;
                    } else {
                        self.start_load(true);
                        self.revision += 1;
                    }
                }
                WatchEvent::Stopped(msg) => {
                    self.live_error = Some(msg);
                    self.watcher = None;
                    self.watch_rx = None;
                    self.revision += 1;
                    return;
                }
            }
        }
    }

    /// Ein Stück beim ersten Laden: sortieren und in die sichtbare Liste einmischen.
    fn merge_chunk(&mut self, c: &Listing) {
        let range = self.listing.append(c);
        let mut run: Vec<u32> = range.filter(|&i| self.listing.is_alive(i)).collect();
        sort_indices(&self.listing, &mut run, &self.sort);
        if !self.filter.is_empty() {
            let hits = self.filter.apply(&self.listing, &run);
            self.filtered = merge_sorted(&self.listing, &self.sort, &self.filtered, &hits);
        }
        self.sorted = if self.sorted.is_empty() {
            run
        } else {
            merge_sorted(&self.listing, &self.sort, &self.sorted, &run)
        };
        self.index = None;
        self.revision += 1;
    }

    fn resort_all(&mut self) {
        let mut v: Vec<u32> = self.listing.live_indices().collect();
        sort_indices(&self.listing, &mut v, &self.sort);
        self.sorted = v;
        self.filtered = if self.filter.is_empty() { Vec::new() } else { self.filter.apply(&self.listing, &self.sorted) };
    }

    fn ensure_index(&mut self) {
        if self.index.is_none() {
            let mut m = HashMap::with_capacity(self.listing.live_len());
            for i in self.listing.live_indices() {
                m.insert(self.listing.name(i).to_lowercase(), i);
            }
            self.index = Some(m);
        }
    }

    /// Live-Änderungen übernehmen (Name → Eintrag über das Namensverzeichnis).
    fn apply_updates(&mut self, updates: Vec<Update>) {
        self.ensure_index();
        let bulk = updates.len() > BULK_UPDATE;
        for u in updates {
            match u {
                Update::Upsert { name, attrs, size, modified } => {
                    let key = name.to_lowercase();
                    let existing = self.index.as_ref().and_then(|m| m.get(&key).copied());
                    let i = match existing {
                        Some(i) => {
                            if !bulk {
                                self.remove_from_views(i);
                            }
                            self.listing.update(i, &name, attrs, size, modified);
                            i
                        }
                        None => {
                            let i = self.listing.push(&name, attrs, size, modified);
                            self.index.as_mut().expect("Index").insert(key, i);
                            i
                        }
                    };
                    if !bulk {
                        self.insert_into_views(i);
                    }
                }
                Update::Remove(name) => {
                    let removed = self.index.as_mut().and_then(|m| m.remove(&name.to_lowercase()));
                    if let Some(i) = removed {
                        if !bulk {
                            self.remove_from_views(i);
                        }
                        self.listing.kill(i);
                    }
                }
            }
        }
        if self.listing.needs_compaction() {
            self.listing = self.listing.compacted();
            self.index = None;
            self.resort_all();
        } else if bulk {
            self.resort_all();
        }
        self.revision += 1;
    }

    fn remove_from_views(&mut self, i: u32) {
        if let Some(p) = self.sorted.iter().position(|&x| x == i) {
            self.sorted.remove(p);
        }
        if let Some(p) = self.filtered.iter().position(|&x| x == i) {
            self.filtered.remove(p);
        }
    }

    fn insert_into_views(&mut self, i: u32) {
        insert_sorted(&self.listing, &self.sort, &mut self.sorted, i);
        if !self.filter.is_empty() && self.filter.matches_key(self.listing.key(i)) {
            insert_sorted(&self.listing, &self.sort, &mut self.filtered, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sort::SortKey;
    use crate::testdir::TestDir;

    fn wait(f: &mut Folder, mut cond: impl FnMut(&Folder) -> bool) {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            f.poll();
            if cond(f) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Bedingung nicht erreicht, Status {:?}, {} Einträge", f.status(), f.total());
    }

    fn names(f: &Folder) -> Vec<String> {
        f.view().iter().map(|&i| f.listing().name(i).to_string()).collect()
    }

    fn opts() -> FolderOptions {
        FolderOptions {
            load: LoadOptions { first_chunk: 8, chunk: 50, ..Default::default() },
            debounce: Duration::from_millis(30),
            watch: true,
        }
    }

    #[test]
    fn loads_sorted_in_chunks() {
        let t = TestDir::new("folder");
        for i in (0..200).rev() {
            t.touch(&format!("Datei {i}.txt"), i);
        }
        std::fs::create_dir(t.path().join("zzz ordner")).unwrap();
        let mut f = Folder::open(t.path(), SortSpec::default(), opts(), None);
        wait(&mut f, |f| *f.status() == Status::Ready);
        let n = names(&f);
        assert_eq!(n.len(), 201);
        assert_eq!(n[0], "zzz ordner", "Ordner zuerst");
        assert_eq!(n[1], "Datei 0.txt");
        assert_eq!(n[3], "Datei 2.txt");
        assert_eq!(n[11], "Datei 10.txt");

        f.set_sort(SortSpec::new(SortKey::Size, true));
        assert_eq!(names(&f)[1], "Datei 199.txt");

        f.set_filter("datei 1");
        // Mehrere Wörter: alle müssen vorkommen (hier "datei" und "1").
        assert!(names(&f).iter().all(|n| n.to_lowercase().contains("datei") && n.contains('1')));
        let narrowed = names(&f).len();
        f.set_filter("datei 19");
        assert!(names(&f).len() < narrowed);
        assert_eq!(names(&f).len(), 12); // 19, 119, 190..199
        f.set_filter("");
        assert_eq!(names(&f).len(), 201);
    }

    #[test]
    fn folder_size_order_survives_reload() {
        let t = TestDir::new("folder-dirsize");
        for d in ["a", "b", "c"] {
            std::fs::create_dir(t.path().join(d)).unwrap();
        }
        let mut f = Folder::open(t.path(), SortSpec::new(SortKey::Size, true), opts(), None);
        wait(&mut f, |f| *f.status() == Status::Ready);
        let idx = |f: &Folder, n: &str| f.listing().live_indices().find(|&i| f.listing().name(i) == n).unwrap();
        let items = [(idx(&f, "a"), 10), (idx(&f, "b"), 500), (idx(&f, "c"), 90)];
        let before = names(&f);
        assert!(f.dir_sizes_reorder(&items));
        assert_eq!(names(&f), before, "Prüfen verschiebt nichts");
        f.set_dir_sizes(&items);
        assert_eq!(names(&f), ["b", "c", "a"]);
        assert!(!f.dir_sizes_reorder(&items));
        f.reload();
        wait(&mut f, |f| *f.status() == Status::Ready);
        assert_eq!(names(&f), ["b", "c", "a"], "Neulesen behält die Reihenfolge");
        let small = f.listing().compacted();
        let b = small.live_indices().find(|&i| small.name(i) == "b").unwrap();
        assert_eq!(small.dir_size(b), 500, "Verdichten behält die Größen");
    }

    #[test]
    fn live_updates_keep_order_and_filter() {
        let t = TestDir::new("folder-live");
        t.touch("b.txt", 1);
        t.touch("d.txt", 1);
        let mut f = Folder::open(t.path(), SortSpec::default(), opts(), None);
        wait(&mut f, |f| *f.status() == Status::Ready);
        f.set_filter("txt");

        t.touch("c.txt", 1);
        t.touch("a.log", 1);
        wait(&mut f, |f| f.total() == 4);
        assert_eq!(names(&f), ["b.txt", "c.txt", "d.txt"], "Filter gilt auch für neue Dateien");
        f.set_filter("");
        assert_eq!(names(&f), ["a.log", "b.txt", "c.txt", "d.txt"]);

        std::fs::rename(t.path().join("d.txt"), t.path().join("0.txt")).unwrap();
        wait(&mut f, |f| names(f).first().map(|s| s.as_str()) == Some("0.txt"));
        assert_eq!(names(&f), ["0.txt", "a.log", "b.txt", "c.txt"]);

        std::fs::write(t.path().join("b.txt"), b"vergroessert").unwrap();
        wait(&mut f, |f| {
            f.view().iter().any(|&i| f.listing().name(i) == "b.txt" && f.listing().entry(i).size == 12)
        });

        std::fs::remove_file(t.path().join("c.txt")).unwrap();
        wait(&mut f, |f| f.total() == 3);
        assert_eq!(names(&f), ["0.txt", "a.log", "b.txt"]);
    }

    #[test]
    fn cache_shows_instantly_then_refreshes() {
        let t = TestDir::new("folder-cache");
        t.touch("alt.txt", 0);
        let mut cache = FolderCache::default();
        let mut f = Folder::open(t.path(), SortSpec::default(), opts(), None);
        wait(&mut f, |f| *f.status() == Status::Ready);
        cache.put(f.snapshot());
        drop(f);

        t.touch("neu.txt", 0);
        let mut g = Folder::open_cached(t.path(), &mut cache, SortSpec::default(), opts(), None);
        assert_eq!(names(&g), ["alt.txt"], "sofort aus dem Zwischenspeicher");
        assert_eq!(*g.status(), Status::Refreshing);
        wait(&mut g, |g| *g.status() == Status::Ready);
        assert_eq!(names(&g), ["alt.txt", "neu.txt"]);
    }

    #[test]
    fn failed_folder_reports_error() {
        let t = TestDir::new("folder-fail");
        let mut f = Folder::open(t.path().join("weg"), SortSpec::default(), opts(), None);
        wait(&mut f, |f| matches!(f.status(), Status::Failed(_)));
    }

    #[test]
    fn rescan_after_mass_change() {
        let t = TestDir::new("folder-mass");
        let mut f = Folder::open(t.path(), SortSpec::default(), opts(), None);
        wait(&mut f, |f| *f.status() == Status::Ready);
        for i in 0..800 {
            t.touch(&format!("m{i}.tmp"), 0);
        }
        wait(&mut f, |f| f.total() == 800 && *f.status() == Status::Ready);
    }
}
