//! Ein Tab: geöffneter Ordner, Verlauf, Auswahl.

use crate::settings::TabState;
use flink_core::{Folder, FolderCache, FolderOptions, SortKey, SortSpec, Waker};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct PathEdit {
    pub text: String,
    pub first: bool,
    pub suggestions: Vec<String>,
    pub last_text: String,
    pub pending: Option<std::sync::mpsc::Receiver<(String, Vec<String>)>>,
    pub error: bool,
    pub sug_rect: egui::Rect,
}

pub struct Rename {
    pub orig: String,
    pub text: String,
    pub first: bool,
}

pub struct Band {
    /// Startpunkt in Inhaltskoordinaten (oben links der Liste = 0,0).
    pub start: egui::Pos2,
    pub active: bool,
    pub base: HashSet<String>,
}

/// Änderung statt bloßer Länge merken, auch bei einer neuen Einzelauswahl.
#[derive(Default)]
pub struct Selection {
    names: HashSet<String>,
    pub revision: u64,
}
impl std::ops::Deref for Selection {
    type Target = HashSet<String>;
    fn deref(&self) -> &Self::Target { &self.names }
}
impl std::ops::DerefMut for Selection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = self.revision.wrapping_add(1);
        &mut self.names
    }
}

pub struct Tab {
    pub folder: Folder,
    pub back: Vec<PathBuf>,
    pub fwd: Vec<PathBuf>,
    pub sel: Selection,
    pub anchor: Option<String>,
    pub focus: Option<String>,
    pub filter: String,
    pub local_query: Option<flink_search::Query>,
    vis_hidden: bool,
    pub path_edit: Option<PathEdit>,
    pub rename: Option<Rename>,
    pub want_offset: Option<f32>,
    pub pending_visible: Option<usize>,
    pub scroll_off: f32,
    pub viewport_h: f32,
    pub cols: usize,
    pub type_buf: String,
    pub type_at: Instant,
    pub sort: SortSpec,
    /// Zuletzt gewählte Sortierung außer Größe: gilt wieder, sobald der Ordner gewechselt wird.
    base_sort: SortSpec,
    /// Nach Klick auf „Größe“: neue Ordnergrößen einsortieren, bis die Maus in die Liste kommt.
    /// Danach steht die Reihenfolge fest, damit nichts unter dem Mauszeiger verrutscht.
    pub size_settling: bool,
    /// Bekannte Ordnergrößen einmal sofort einsortieren, auch wenn die Maus schon in der Liste steht
    /// (Auswahl im Sortier-Menü).
    pub size_apply: bool,
    /// Es gibt neuere Ordnergrößen, die die Reihenfolge ändern würden (Klick auf „Größe“ übernimmt sie).
    pub size_stale: bool,
    pub band: Option<Band>,
    pub band_end_frame: Option<u64>,
    pub pending_rename: Option<String>,
    /// Wurde das Umbenennen-Feld in diesem Bild gezeichnet?
    pub rename_gezeichnet: bool,
    pub message: Option<(String, Instant)>,
    pub size_cache: (u64, u64, u64),
    /// Größter Eintrag der Ansicht (für die Größenbalken): (Stand, Bytes).
    pub bar_max: (u64, u64),
    vis: Vec<u32>,
    vis_rev: u64,
    vis_valid: bool,
    pub waker: Waker,
    /// Virtueller Ort (Dieser PC, Netzwerk, Papierkorb …): dann zeigt der Tab diese Liste statt `folder`.
    pub virt: Option<crate::places::VirtualView>,
}

pub fn sort_from(key: u8, desc: bool) -> SortSpec {
    let k = match key {
        1 => SortKey::Type,
        2 => SortKey::Size,
        3 => SortKey::Modified,
        _ => SortKey::Name,
    };
    SortSpec::new(k, desc)
}

pub fn sort_to(s: &SortSpec) -> u8 {
    match s.key {
        SortKey::Name => 0,
        SortKey::Type => 1,
        SortKey::Size => 2,
        SortKey::Modified => 3,
    }
}

/// Nach Größe wird nur auf Klick und nur im gerade offenen Ordner sortiert.
fn lasting(sort: SortSpec) -> SortSpec {
    if sort.key == SortKey::Size { SortSpec::default() } else { sort }
}

impl Tab {
    pub fn open(path: PathBuf, sort: SortSpec, cache: &mut FolderCache, waker: Waker) -> Tab {
        let sort = lasting(sort);
        let virt = crate::places::is_virtual(&path).then(|| crate::places::VirtualView::open(path.clone(), waker.clone()));
        let folder = Folder::open_cached(path, cache, sort, FolderOptions::default(), Some(waker.clone()));
        Tab {
            folder,
            back: Vec::new(),
            fwd: Vec::new(),
            sel: Selection::default(),
            anchor: None,
            focus: None,
            filter: String::new(),
            local_query: None,
            vis_hidden: false,
            path_edit: None,
            rename: None,
            want_offset: None,
            pending_visible: None,
            scroll_off: 0.0,
            viewport_h: 400.0,
            cols: 1,
            type_buf: String::new(),
            type_at: Instant::now(),
            sort,
            base_sort: sort,
            size_settling: false,
            size_apply: false,
            size_stale: false,
            band: None,
            band_end_frame: None,
            pending_rename: None,
            rename_gezeichnet: false,
            message: None,
            size_cache: (u64::MAX, 0, 0),
            bar_max: (u64::MAX, 0),
            vis: Vec::new(),
            vis_rev: 0,
            vis_valid: false,
            waker,
            virt,
        }
    }

    pub fn from_state(s: &TabState, cache: &mut FolderCache, waker: Waker) -> Option<Tab> {
        let p = PathBuf::from(&s.path);
        // Kein is_dir(): Ein weggefallenes Netzlaufwerk hielte den Start an, und der Tab ginge verloren.
        // Gelesen wird im Hintergrund, der Tab zeigt dann selbst, wenn nichts antwortet.
        if s.path.is_empty() {
            return None;
        }
        Some(Tab::open(p, sort_from(s.sort_key, s.descending), cache, waker))
    }

    pub fn state(&self) -> TabState {
        TabState { path: self.path().to_string_lossy().into_owned(), sort_key: sort_to(&self.base_sort), descending: self.base_sort.descending }
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    pub fn title(&self) -> String {
        if let Some(v) = &self.virt {
            return v.title.clone();
        }
        let p = self.path();
        match p.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => p.to_string_lossy().trim_end_matches('\\').to_string(),
        }
    }

    /// Wechselt den Ordner. `history`: aktuellen Ordner in "Zurück" merken.
    pub fn go(&mut self, path: PathBuf, cache: &mut FolderCache, history: bool) {
        if path == self.path() {
            return;
        }
        cache.put(self.folder.snapshot());
        if history {
            self.back.push(self.path().to_path_buf());
            self.fwd.clear();
        }
        // Virtuelle Orte: der Kern-Ordner bleibt leer (Pfad ist kein Dateisystempfad), die Liste kommt aus der Shell
        self.virt = crate::places::is_virtual(&path).then(|| crate::places::VirtualView::open(path.clone(), self.waker.clone()));
        self.sort = self.base_sort;
        self.size_settling = false;
        self.size_apply = false;
        self.size_stale = false;
        self.folder = Folder::open_cached(path, cache, self.sort, FolderOptions::default(), Some(self.waker.clone()));
        self.reset_view();
    }

    fn reset_view(&mut self) {
        self.sel.clear();
        self.anchor = None;
        self.focus = None;
        self.filter.clear();
        self.local_query = None;
        self.rename = None;
        self.pending_rename = None;
        // Die alten Nummern zeigen sonst bis zum nächsten Bild in die neue, kürzere Liste
        self.vis.clear();
        self.pending_visible = None;
        self.band = None;
        self.vis_valid = false;
        self.want_offset = Some(0.0);
    }

    pub fn go_back(&mut self, cache: &mut FolderCache) {
        if let Some(p) = self.back.pop() {
            let cur = self.path().to_path_buf();
            self.go(p, cache, false);
            self.fwd.push(cur);
        }
    }

    pub fn go_forward(&mut self, cache: &mut FolderCache) {
        if let Some(p) = self.fwd.pop() {
            let cur = self.path().to_path_buf();
            self.go(p, cache, false);
            self.back.push(cur);
        }
    }

    pub fn go_up(&mut self, cache: &mut FolderCache) {
        // Laufwerk → Dieser PC, \\NAS\Freigabe → \\NAS, \\NAS → Netzwerk
        if let Some(vp) = crate::places::virtual_parent(self.path()) {
            self.go(vp, cache, true);
            return;
        }
        if self.virt.is_some() {
            return;
        }
        let child = self.path().file_name().map(|n| n.to_string_lossy().into_owned());
        if let Some(parent) = self.path().parent().map(|p| p.to_path_buf()) {
            self.go(parent, cache, true);
            if let Some(c) = child {
                self.sel.insert(c.clone());
                self.anchor = Some(c.clone());
                self.focus = Some(c);
            }
        }
    }

    pub fn set_sort(&mut self, spec: SortSpec) {
        self.sort = spec;
        self.size_stale = false;
        self.size_settling = spec.key == SortKey::Size;
        self.size_apply = self.size_settling;
        if !self.size_settling {
            self.base_sort = spec;
        }
        self.folder.set_sort(spec);
    }

    /// Für neue Tabs und die zweite Seite: die Sortierung, die dort gelten soll.
    pub fn base_sort(&self) -> SortSpec {
        self.base_sort
    }

    pub fn set_filter(&mut self) {
        self.local_query = self.filter.contains(':').then(|| flink_search::Query::parse(&self.filter));
        // Einfache Wörter behalten die inkrementelle Eingrenzung aus dem Ordnerkern.
        self.folder.set_filter(if self.local_query.is_some() { "" } else { &self.filter });
        self.vis_valid = false;
        self.want_offset = Some(0.0);
        self.size_cache.0 = u64::MAX;
    }

    pub fn reload(&mut self) {
        match self.virt.as_mut() {
            Some(v) => v.reload(),
            None => self.folder.reload(),
        }
    }

    /// Sichtbare Liste (ohne versteckte, wenn gewünscht) neu aufbauen, wenn sich etwas geändert hat.
    pub fn refresh_view(&mut self, show_hidden: bool) -> bool {
        let rev = self.folder.revision();
        let changed = !self.vis_valid || rev != self.vis_rev || self.vis_hidden != show_hidden;
        if changed {
            self.vis_hidden = show_hidden;
            if !show_hidden || self.local_query.is_some() {
                let l = self.folder.listing();
                let query = self.local_query.as_ref();
                self.vis.clear();
                self.vis.extend(self.folder.view().iter().copied().filter(|&i| {
                    let e = l.entry(i);
                    (show_hidden || !(e.is_hidden() || e.is_system())) && query.is_none_or(|q| {
                        q.problems.is_empty() && q.matches_entry(l.key(i), e.is_dir(), e.size, e.modified_unix())
                    })
                }));
            }
            self.vis_rev = rev;
            self.vis_valid = true;
            // Auswahl bereinigen: nur noch vorhandene Namen behalten (erst wenn fertig geladen)
            let ready = matches!(self.folder.status(), flink_core::Status::Ready);
            if ready {
                if let Some(f) = self.focus.clone() {
                    if self.pos_of(&f, show_hidden).is_none() {
                        self.focus = None;
                    }
                }
                if let Some(a) = self.anchor.clone() {
                    if self.pos_of(&a, show_hidden).is_none() {
                        self.anchor = None;
                    }
                }
            }
            if (ready || !self.filter.is_empty()) && !self.sel.is_empty() {
                let exist: HashSet<&str> = {
                    let l = self.folder.listing();
                    let v = self.view(show_hidden);
                    v.iter().map(|&i| l.name(i)).filter(|n| self.sel.contains(*n)).collect()
                };
                self.sel.retain(|n| exist.contains(n.as_str()));
            }
        }
        changed
    }

    pub fn invalidate_view(&mut self) {
        self.vis_valid = false;
    }

    pub fn view(&self, show_hidden: bool) -> &[u32] {
        if show_hidden && self.local_query.is_none() {
            self.folder.view()
        } else {
            &self.vis
        }
    }

    pub fn name_at(&self, pos: usize, show_hidden: bool) -> Option<String> {
        let v = self.view(show_hidden);
        v.get(pos).map(|&i| self.folder.listing().name(i).to_string())
    }

    pub fn pos_of(&self, name: &str, show_hidden: bool) -> Option<usize> {
        let l = self.folder.listing();
        self.view(show_hidden).iter().position(|&i| l.name(i) == name)
    }

    pub fn focus_pos(&self, show_hidden: bool) -> Option<usize> {
        self.focus.as_deref().and_then(|n| self.pos_of(n, show_hidden))
    }

    /// Fokus auf Position setzen. `extend`: Bereich ab Anker markieren; `keep`: Auswahl nicht ändern (Strg).
    pub fn move_focus(&mut self, pos: usize, extend: bool, keep: bool, show_hidden: bool) {
        let Some(name) = self.name_at(pos, show_hidden) else { return };
        if extend {
            let a = self.anchor.as_deref().and_then(|n| self.pos_of(n, show_hidden)).unwrap_or(pos);
            let (lo, hi) = (a.min(pos), a.max(pos));
            let l = self.folder.listing();
            let v = self.view(show_hidden);
            let set: HashSet<String> = v[lo..=hi].iter().map(|&i| l.name(i).to_string()).collect();
            *self.sel = set;
        } else if !keep {
            self.sel.clear();
            self.sel.insert(name.clone());
            self.anchor = Some(name.clone());
        }
        self.focus = Some(name);
        self.ensure_visible(pos, false);
    }

    /// Vorgemerkt: beim nächsten Zeichnen so scrollen, dass die Position sichtbar ist.
    pub fn ensure_visible(&mut self, pos: usize, tiles_h: bool) {
        let _ = tiles_h;
        self.pending_visible = Some(pos);
    }

    pub fn select_all(&mut self, show_hidden: bool) {
        let l = self.folder.listing();
        let set: HashSet<String> = self.view(show_hidden).iter().map(|&i| l.name(i).to_string()).collect();
        *self.sel = set;
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let dir = self.path();
        let mut v: Vec<PathBuf> = self.sel.iter().map(|n| dir.join(n)).collect();
        v.sort();
        v
    }

    pub fn antwortet_nicht(&self) -> bool {
        self.virt.is_none() && matches!(self.folder.status(), flink_core::Status::TimedOut)
    }

    pub fn flash(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), Instant::now()));
    }

    pub fn is_dir_name(&self, name: &str, show_hidden: bool) -> bool {
        self.pos_of(name, show_hidden).map(|p| {
            let i = self.view(show_hidden)[p];
            self.folder.listing().entry(i).is_dir()
        }).unwrap_or(false)
    }
}

#[test]
fn size_cache_invalidated_for_same_count() {
    let mut selected = Selection::default();
    selected.insert("a".into());
    let before = selected.revision;
    selected.clear();
    selected.insert("b".into());
    assert_eq!(selected.len(), 1);
    assert_ne!(before, selected.revision);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_sort_ends_with_the_folder() {
        let base = std::env::temp_dir().join("flink-test").join("tabsort");
        std::fs::create_dir_all(base.join("innen")).unwrap();
        let waker: Waker = std::sync::Arc::new(|| {});
        let mut cache = FolderCache::default();
        let date = SortSpec::new(SortKey::Modified, true);

        let old = TabState { path: base.to_string_lossy().into_owned(), sort_key: 2, descending: true };
        let mut t = Tab::from_state(&old, &mut cache, waker).unwrap();
        assert_eq!(t.sort, SortSpec::default(), "gespeicherte Größen-Sortierung gilt nicht weiter");

        t.set_sort(date);
        t.set_sort(SortSpec::new(SortKey::Size, true));
        assert!(t.size_settling);
        assert_eq!(t.state().sort_key, 3);
        t.go(base.join("innen"), &mut cache, true);
        assert_eq!(t.sort, date, "im nächsten Ordner wieder wie vorher");
        assert_eq!(t.folder.sort_spec(), date);
        assert!(!t.size_settling);
        t.set_sort(SortSpec::new(SortKey::Size, true));
        t.go_back(&mut cache);
        assert_eq!(t.sort, date);
        drop(t);
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod wechsel_tests {
    use super::*;

    #[test]
    fn nach_dem_ordnerwechsel_bleiben_keine_alten_nummern() {
        let mut cache = FolderCache::default();
        let waker: Waker = std::sync::Arc::new(|| {});
        let o = std::env::temp_dir().join("lunox-test-wechsel");
        std::fs::create_dir_all(&o).unwrap();
        let mut t = Tab::open(o.clone(), Default::default(), &mut cache, waker);
        t.vis = vec![99];
        t.focus = Some("x".into());
        t.go(std::env::temp_dir(), &mut cache, true);
        assert_eq!(t.focus_pos(false), None);
        assert!(t.view(false).is_empty());
        let _ = std::fs::remove_dir(&o);
    }
}
