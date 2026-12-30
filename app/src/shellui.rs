//! Paket 6 in der App: echtes Rechtsklickmenü, Ziehen & Ablegen, Zwischenablage über die Shell,
//! Verknüpfungen auflösen, Öffnen mit / als Administrator, Dateiaufträge im Hintergrund.

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flink_shell::ctxmenu::OwnItem;
use flink_shell::fileop::{self, Job, Kind};
use flink_shell::open::{self, LinkTarget};
use flink_shell::{clipboard, props};

use crate::shellhost::{self, MenuKind, MenuReq, Outcome, Request};
use crate::{ops, sys, App};

/// IDs der eigenen Menüeinträge (1 ..= 0xFF).
mod id {
    pub const COPY: u32 = 1;
    pub const COPY_PATH: u32 = 2;
    pub const TERMINAL: u32 = 3;
    pub const SIZE: u32 = 4;
    pub const NEW_TAB: u32 = 5;
    pub const PIN: u32 = 6;
    pub const LNK_LOCATION: u32 = 7;
    pub const PASTE: u32 = 8;
    pub const NEW_FOLDER: u32 = 9;
    pub const OPEN_WITH: u32 = 10;
    pub const RUN_ADMIN: u32 = 11;
    pub const PROPERTIES: u32 = 12;
    pub const UNPIN: u32 = 13;
    pub const OPEN: u32 = 14;
    pub const COLOR: u32 = 15;
}

const OPEN_VERBS: [&str; 5] = ["open", "explore", "opennewwindow", "opennewtab", "opennewprocess"];

static OFFEN: AtomicUsize = AtomicUsize::new(0);

struct RunningJob {
    /// Rückgängig über Laufwerke: (vorher, jetzt), damit der Schritt bei einem Fehler nicht verloren geht.
    zurueck: Option<Vec<(PathBuf, PathBuf)>>,
    handle: fileop::Handle,
    kind: Kind,
    from_cut: bool,
    /// Stand der Zwischenablage beim Start: nur diesen Inhalt danach leeren.
    seq: u32,
    pane: usize,
    count: usize,
}

thread_local! {
    static JOBS: RefCell<Vec<RunningJob>> = const { RefCell::new(Vec::new()) };
}

fn item(id: u32, text: &str) -> Option<OwnItem> {
    Some(OwnItem::new(id, text))
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn target_name(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl App {
    fn pane_tab(&mut self, pane: usize) -> &mut crate::tab::Tab {
        let pane = pane.min(self.panes.len() - 1);
        let p = &mut self.panes[pane];
        &mut p.tabs[p.active]
    }

    /// Echtes Rechtsklickmenü für die Liste. `background`: freie Fläche. `at`: Position in egui-Punkten.
    pub fn open_list_menu(&mut self, pane: usize, background: bool, at: Option<egui::Pos2>, ctrl: bool) {
        // Das Windows-Menü fragt im Fensterfaden nach: auf einem toten Laufwerk stünde das Fenster
        if self.panes.get(pane).is_some_and(|p| p.tabs[p.active].antwortet_nicht()) {
            return self.pane_tab(pane).flash("Der Ordner antwortet nicht");
        }
        if shellhost::busy() {
            return;
        }
        self.active_pane = pane.min(self.panes.len() - 1);
        let sh = self.settings.show_hidden;
        let screen = at.map(shellhost::to_screen).unwrap_or_else(shellhost::cursor_screen);
        let (dir, paths, dirs) = {
            let t = self.tab();
            let dir = t.path().to_path_buf();
            let mut names: Vec<String> = t.sel.iter().cloned().collect();
            if names.is_empty() {
                if let Some(f) = &t.focus {
                    names.push(f.clone());
                }
            }
            names.sort();
            let dirs: Vec<bool> = names.iter().take(500).map(|n| t.is_dir_name(n, sh)).collect();
            let paths: Vec<PathBuf> = names.iter().map(|n| dir.join(n)).collect();
            (dir, paths, dirs)
        };
        let req = if background || paths.is_empty() {
            MenuReq {
                pane,
                kind: MenuKind::Background,
                targets: vec![target_name(&dir)],
                pidls: Vec::new(),
                dir: Some(dir.clone()),
                own: vec![item(id::NEW_FOLDER, "Neuer Ordner\tStrg+Umschalt+N"), item(id::PASTE, "Einfügen\tStrg+V").map(OwnItem::dedupe), item(id::TERMINAL, "In Terminal öffnen").map(OwnItem::dedupe), item(id::COPY_PATH, "Pfad kopieren")],
                fallback: vec![item(id::PROPERTIES, "Eigenschaften")],
                intercept: vec!["paste"],
                screen,
                extended: false,
                ctrl,
            }
        } else {
            let any_dir = dirs.iter().any(|d| *d);
            let single = paths.len() == 1;
            let single_dir = single && dirs.first().copied().unwrap_or(false);
            let single_lnk = single && !single_dir && ext_of(&paths[0]) == "lnk";
            let mut own = vec![item(id::COPY, "Kopieren\tStrg+C"), item(id::COPY_PATH, "Pfad kopieren"), item(id::TERMINAL, "In Terminal öffnen").map(OwnItem::dedupe)];
            if any_dir {
                own.push(item(id::COLOR, "Ordnerfarbe …"));
                own.push(item(id::SIZE, "Größe berechnen"));
            }
            if single_dir {
                own.push(None);
                own.push(item(id::NEW_TAB, "In neuem Tab öffnen"));
                own.push(if crate::settings::pinned(&self.settings.pins, &paths[0]) {
                    item(id::UNPIN, concat!("Aus ", flink_core::app_name!(), "-Schnellzugriff entfernen"))
                } else { item(id::PIN, concat!("An ", flink_core::app_name!(), "-Schnellzugriff anheften")) });
            }
            if single_lnk {
                own.push(item(id::LNK_LOCATION, "Dateispeicherort öffnen"));
            }
            let mut fallback = vec![item(id::OPEN, "Öffnen")];
            if single && !single_dir {
                fallback.push(item(id::OPEN_WITH, "Öffnen mit …"));
                if open::can_run_as_admin(&ext_of(&paths[0])) {
                    fallback.push(item(id::RUN_ADMIN, "Als Administrator ausführen"));
                }
            }
            fallback.push(item(id::PROPERTIES, "Eigenschaften"));
            let mut intercept = vec!["rename", "paste"];
            let any_lnk = paths.iter().any(|p| ext_of(p) == "lnk");
            if any_dir || any_lnk {
                intercept.extend(OPEN_VERBS);
            }
            MenuReq {
                pane,
                kind: MenuKind::Items,
                targets: paths.iter().map(|p| target_name(p)).collect(),
                pidls: Vec::new(),
                dir: Some(dir),
                own,
                fallback,
                intercept,
                screen,
                extended: false,
                ctrl,
            }
        };
        self.before_menu = (req.kind == MenuKind::Background).then(|| {
            let t = self.tab();
            let l = t.folder.listing();
            let names = t.view(sh).iter().map(|&i| l.name(i).to_string()).collect();
            (t.path().to_path_buf(), names)
        });
        if !shellhost::request(Request::Menu(req)) {
            self.tab().flash("Menü ist gerade nicht verfügbar");
        }
    }

    /// Rechtsklick auf einen Eintrag der Seitenleiste (Ordner, Laufwerk, Ort).
    pub fn open_side_menu(&mut self, path: PathBuf, pinned: bool, at: Option<egui::Pos2>) {
        if shellhost::busy() {
            return;
        }
        let screen = at.map(shellhost::to_screen).unwrap_or_else(shellhost::cursor_screen);
        let mut own = vec![item(id::NEW_TAB, "In neuem Tab öffnen"), item(id::TERMINAL, "In Terminal öffnen").map(OwnItem::dedupe), item(id::COPY_PATH, "Pfad kopieren")];
        if pinned || crate::settings::pinned(&self.settings.pins, &path) {
            own.push(item(id::UNPIN, concat!("Aus ", flink_core::app_name!(), "-Schnellzugriff entfernen")));
        } else if !crate::places::is_virtual(&path) {
            own.push(item(id::PIN, concat!("An ", flink_core::app_name!(), "-Schnellzugriff anheften")));
        }
        let req = MenuReq {
            pane: self.active_pane,
            kind: MenuKind::Side { pinned },
            targets: vec![target_name(&path)],
            pidls: Vec::new(),
            dir: Some(path.clone()),
            own,
            fallback: vec![item(id::OPEN, "Öffnen"), item(id::PROPERTIES, "Eigenschaften")],
            intercept: OPEN_VERBS.to_vec(),
            screen,
            extended: false,
            ctrl: false,
        };
        shellhost::request(Request::Menu(req));
    }

    /// Auswahl aus der Liste herausziehen (an Explorer, Desktop, andere Programme oder die andere Hälfte).
    pub fn start_drag(&mut self, pane: usize) {
        if shellhost::busy() {
            return;
        }
        self.active_pane = pane.min(self.panes.len() - 1);
        let paths = self.selected_or_focus();
        if paths.is_empty() {
            return;
        }
        let targets = paths.iter().map(|p| target_name(p)).collect();
        shellhost::request(Request::Drag { pane, targets });
    }

    /// Einmal pro Bild am Anfang von `ui()`: Ergebnisse von Menü/Ziehen, Tasten, Hintergrundaufträge.
    pub fn shell_frame(&mut self, ctx: &egui::Context) {
        shellhost::begin_frame();
        if shellhost::take_key_menu() && !ctx.egui_wants_keyboard_input() {
            let pane = self.active_pane;
            let (dir, has_sel) = {
                let t = self.tab();
                (t.path().to_path_buf(), !t.sel.is_empty() || t.focus.is_some())
            };
            let at = shellhost::focus_rect(&dir).filter(|_| has_sel).map(|r| r.left_bottom() + egui::vec2(24.0, 0.0));
            let at = at.or_else(|| Some(self.pane_rects_center(pane)));
            self.open_list_menu(pane, !has_sel, at, false);
        }
        for o in shellhost::take_results() {
            self.apply_outcome(ctx, o);
        }
        // Abgelegte Ordner verschiebt Windows im Hintergrund: Die Farbe wandert mit, sobald der Ordner
        // wirklich umgezogen ist (Abbruch und "Überspringen" lassen alles, wie es war).
        let now = std::time::Instant::now();
        let new = shellhost::take_moved();
        self.color_moves.extend(new.into_iter().filter(|(from, _)| self.colors.concerns(from)).map(|(a, b)| (a, b, now)));
        if !self.color_moves.is_empty() {
            let mut done = Vec::new();
            self.color_moves.retain(|(from, to, since)| {
                let there = to.is_dir() && !from.exists();
                if there {
                    done.push((from.clone(), to.clone()));
                }
                !there && since.elapsed() < Duration::from_secs(600)
            });
            self.colors.moved(&done);
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        if shellhost::take_colors_changed() {
            self.colors.reload();
        }
        // Laufwerk an-/abgesteckt: offene "Dieser PC"-Ansichten neu laden
        thread_local! {
            static DRIVES_SEEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        }
        let gen = shellhost::DRIVES_GEN.load(std::sync::atomic::Ordering::Relaxed);
        if DRIVES_SEEN.with(|s| s.replace(gen)) != gen {
            let this_pc = Path::new(flink_shell::pidl::THIS_PC);
            for p in &mut self.panes {
                for t in &mut p.tabs {
                    if let Some(v) = t.virt.as_mut().filter(|v| v.path == this_pc) {
                        v.reload_soon();
                    }
                }
            }
        }
        self.poll_jobs(ctx);
    }

    fn pane_rects_center(&self, pane: usize) -> egui::Pos2 {
        let r = self.pane_rects.get(pane).copied().unwrap_or(egui::Rect::NOTHING);
        if r.is_positive() {
            r.center()
        } else {
            egui::pos2(200.0, 200.0)
        }
    }

    fn apply_outcome(&mut self, ctx: &egui::Context, o: Outcome) {
        match o {
            Outcome::Own { id, req } => self.apply_own(ctx, id, &req),
            Outcome::Verb { verb, req } => self.apply_verb(&verb, &req),
            Outcome::Invoked { req, verb } => {
                // Nur „Neu“-Einträge; andere Befehle (VS Code, Git …) sollen nichts umbenennen
                let is_new = verb.is_some_and(|v| {
                    v.is_empty() || v.starts_with('.') || v.eq_ignore_ascii_case("newfolder") || v.eq_ignore_ascii_case("newlink")
                });
                if req.kind == MenuKind::Background && is_new {
                    self.new_watch = self.before_menu.take().map(|(d, n)| (d, n, std::time::Instant::now()));
                }
                self.reload_virtual(req.pane)
            }
            Outcome::VerbDone { pane } => self.reload_virtual(pane),
            Outcome::Failed { msg, pane } => self.pane_tab(pane).flash(msg),
            Outcome::DragDone => {
                for p in &mut self.panes {
                    for t in &mut p.tabs {
                        t.band = None;
                    }
                }
            }
        }
    }

    fn apply_own(&mut self, ctx: &egui::Context, which: u32, req: &MenuReq) {
        let paths: Vec<PathBuf> = req.targets.iter().map(PathBuf::from).collect();
        let first = paths.first().cloned();
        let hwnd = shellhost::hwnd();
        match which {
            id::COPY => self.copy_paths(&paths, false),
            id::COPY_PATH => {
                let p = if req.kind == MenuKind::Background { req.dir.iter().cloned().collect() } else { paths.clone() };
                ctx.copy_text(open::paths_as_text(&p));
                self.pane_tab(req.pane).flash("Pfad kopiert");
            }
            id::TERMINAL => {
                let dir = match (&req.kind, &first) {
                    (MenuKind::Items, Some(p)) if paths.len() == 1 && p.is_dir() => p.clone(),
                    (MenuKind::Side { .. }, Some(p)) => p.clone(),
                    _ => req.dir.clone().unwrap_or_default(),
                };
                if let Err(e) = open::open_terminal(&dir) {
                    self.pane_tab(req.pane).flash(format!("Terminal nicht gestartet: {e}"));
                }
            }
            id::SIZE => {
                for p in paths.iter().filter(|p| p.is_dir()) {
                    self.sizes.refresh(p);
                }
            }
            id::NEW_TAB => {
                for p in paths {
                    self.new_tab(req.pane.min(self.panes.len() - 1), p);
                }
            }
            id::PIN => {
                for p in paths {
                    self.change_pin(&p, true);
                }
            }
            id::UNPIN => {
                for p in paths {
                    self.change_pin(&p, false);
                }
            }
            id::LNK_LOCATION => {
                if let Some(LinkTarget::Path(t)) = first.as_deref().and_then(open::resolve_link) {
                    if let (Some(parent), Some(name)) = (t.parent(), t.file_name()) {
                        let name = name.to_string_lossy().into_owned();
                        let cache = &mut self.cache;
                        let pi = req.pane.min(self.panes.len() - 1);
                        let pn = &mut self.panes[pi];
                        let tab = &mut pn.tabs[pn.active];
                        tab.go(parent.to_path_buf(), cache, true);
                        tab.sel.clear();
                        tab.sel.insert(name.clone());
                        tab.anchor = Some(name.clone());
                        tab.focus = Some(name);
                    }
                } else {
                    self.pane_tab(req.pane).flash("Ziel der Verknüpfung nicht gefunden");
                }
            }
            id::COLOR => {
                let dirs: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_dir()).collect();
                if !dirs.is_empty() {
                    let at = ctx.input(|i| i.pointer.latest_pos()).unwrap_or_else(|| ctx.content_rect().center());
                    self.color_pick = Some((dirs, at));
                }
            }
            id::PASTE => self.do_paste(),
            id::NEW_FOLDER => self.new_folder(),
            id::OPEN => {
                for p in paths {
                    self.open_target(req.pane, p);
                }
            }
            id::OPEN_WITH => {
                if let Some(p) = first {
                    let _ = open::open_with(hwnd, &p);
                }
            }
            id::RUN_ADMIN => {
                if let Some(p) = first {
                    let _ = open::run_as_admin(hwnd, &p);
                }
            }
            id::PROPERTIES => {
                if let Some(p) = first.or(req.dir.clone()) {
                    let _ = props::show_properties(shellhost::hwnd_isize(), &p);
                }
            }
            _ => {}
        }
    }

    fn apply_verb(&mut self, verb: &str, req: &MenuReq) {
        let paths: Vec<PathBuf> = req.targets.iter().map(PathBuf::from).collect();
        let v = verb.to_ascii_lowercase();
        match v.as_str() {
            "rename" => {
                if let Some(name) = paths.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()) {
                    let t = self.pane_tab(req.pane);
                    t.sel.clear();
                    t.sel.insert(name.clone());
                    t.focus = Some(name);
                    self.start_rename();
                }
            }
            "paste" => self.do_paste(),
            _ if OPEN_VERBS.contains(&v.as_str()) => {
                let new_tabs = v != "open" && v != "explore" || paths.len() > 1;
                for p in paths {
                    if new_tabs && p.is_dir() {
                        self.new_tab(req.pane.min(self.panes.len() - 1), p);
                    } else {
                        self.open_target(req.pane, p);
                    }
                }
            }
            _ => {}
        }
    }

    /// Strg+Umschalt+Enter: markierte Datei als Administrator starten.
    pub fn run_focused_as_admin(&mut self) {
        let paths = self.selected_or_focus();
        let [p] = paths.as_slice() else { return };
        if p.is_dir() || !open::can_run_as_admin(&ext_of(p)) {
            self.tab().flash("Nur Programme lassen sich als Administrator starten");
            return;
        }
        if let Err(e) = open::run_as_admin(shellhost::hwnd(), p) {
            self.tab().flash(format!("Nicht gestartet: {}", e.message()));
        }
    }

    /// Nach Shell-Befehlen in virtuellen Orten (Papierkorb leeren, Laufwerk auswerfen …) neu laden.
    fn reload_virtual(&mut self, pane: usize) {
        if let Some(v) = self.pane_tab(pane).virt.as_mut() {
            v.reload_soon();
        }
    }

    /// Aktionen aus der Liste eines virtuellen Orts (Dieser PC, Netzwerk, Papierkorb).
    pub fn apply_virtual_acts(&mut self, pane: usize, acts: Vec<crate::places::VAct>, ctx: &egui::Context) {
        use crate::places::{self, VAct};
        if acts.is_empty() {
            return;
        }
        self.active_pane = pane.min(self.panes.len() - 1);
        for a in acts {
            match a {
                VAct::Open(it) => match places::open_target(&it) {
                    Some(dir) => {
                        let cache = &mut self.cache;
                        let pn = &mut self.panes[self.active_pane];
                        pn.tabs[pn.active].go(dir, cache, true);
                    }
                    None => {
                        // Datei im virtuellen Ort (z. B. im Papierkorb): Standard-Verb der Shell
                        if !shellhost::request(Request::Verb { pane, pidls: vec![it.pidl.clone()], verb: "open" }) {
                            self.pane_tab(pane).flash("Gerade nicht möglich");
                        }
                    }
                },
                VAct::Menu(background, at) => self.open_virtual_menu(pane, background, at, ctx.input(|i| i.modifiers.command)),
                VAct::Delete => {
                    let items = self.pane_tab(pane).virt.as_ref().map(|v| v.selected()).unwrap_or_default();
                    if items.is_empty() || shellhost::busy() {
                        continue;
                    }
                    let pidls = items.into_iter().map(|i| i.pidl).collect();
                    shellhost::request(Request::Verb { pane, pidls, verb: "delete" });
                }
            }
        }
    }

    fn open_virtual_menu(&mut self, pane: usize, background: bool, at: Option<egui::Pos2>, ctrl: bool) {
        if shellhost::busy() {
            return;
        }
        let screen = at.map(shellhost::to_screen).unwrap_or_else(shellhost::cursor_screen);
        let Some(v) = self.pane_tab(pane).virt.as_ref() else { return };
        let items = if background { Vec::new() } else { v.selected() };
        let req = if items.is_empty() {
            let Some(pidl) = v.pidl() else { return };
            MenuReq {
                pane,
                kind: MenuKind::Background,
                targets: vec![target_name(&v.path)],
                pidls: vec![pidl],
                dir: Some(v.path.clone()),
                own: Vec::new(),
                fallback: vec![item(id::PROPERTIES, "Eigenschaften")],
                intercept: Vec::new(),
                screen,
                extended: false,
                ctrl,
            }
        } else {
            let any_folder = items.iter().any(|i| i.is_folder);
            let single_folder = items.len() == 1 && any_folder;
            let mut own = Vec::new();
            if single_folder {
                own.push(item(id::NEW_TAB, "In neuem Tab öffnen"));
            }
            if items.iter().all(|i| i.fs_path.is_some()) {
                own.push(item(id::COPY_PATH, "Pfad kopieren"));
            }
            MenuReq {
                pane,
                kind: MenuKind::Items,
                targets: items.iter().map(crate::places::item_target).collect(),
                pidls: items.iter().map(|i| i.pidl.clone()).collect(),
                dir: None,
                own,
                fallback: vec![item(id::OPEN, "Öffnen"), item(id::PROPERTIES, "Eigenschaften")],
                intercept: if any_folder { OPEN_VERBS.to_vec() } else { Vec::new() },
                screen,
                extended: false,
                ctrl,
            }
        };
        if !shellhost::request(Request::Menu(req)) {
            self.pane_tab(pane).flash("Menü ist gerade nicht verfügbar");
        }
    }

    /// Öffnet Ordner in Flink, löst Verknüpfungen auf, alles andere mit dem Standardprogramm.
    pub fn open_target(&mut self, pane: usize, p: PathBuf) {
        let pane = pane.min(self.panes.len() - 1);
        let target = if ext_of(&p) == "lnk" { open::resolve_link(&p) } else { None };
        let nav = match target {
            Some(LinkTarget::Path(t)) if t.is_dir() => Some(t),
            Some(LinkTarget::Shell(s)) if crate::places::is_virtual(Path::new(&s)) => Some(PathBuf::from(s)),
            _ if p.is_dir() || crate::places::is_virtual(&p) => Some(p.clone()),
            _ => None,
        };
        match nav {
            Some(dir) => {
                let cache = &mut self.cache;
                let pn = &mut self.panes[pane];
                pn.tabs[pn.active].go(dir, cache, true);
            }
            None => {
                if self.picker.is_some() {
                    self.pick_file(p);
                } else if !sys::open_path(&p) {
                    let _ = open::open_with(shellhost::hwnd(), &p);
                }
            }
        }
    }

    // ---------- Zwischenablage und Dateiaufträge ----------

    /// Dateien in die echte Windows-Zwischenablage (austauschbar mit dem Explorer).
    pub fn copy_paths(&mut self, paths: &[PathBuf], cut: bool) {
        if paths.is_empty() {
            return;
        }
        match clipboard::set_files(paths, cut) {
            Ok(()) => {
                self.clipboard = Some((paths.to_vec(), cut));
                let n = paths.len();
                self.tab().flash(format!("{n} Element(e) {}", if cut { "ausgeschnitten" } else { "kopiert" }));
            }
            Err(e) => self.tab().flash(format!("Zwischenablage nicht verfügbar: {}", e.message())),
        }
    }

    /// Einfügen aus der Windows-Zwischenablage in den aktuellen Ordner (im Hintergrund).
    pub fn paste_into_current(&mut self) {
        let dir = self.tab().path().to_path_buf();
        if crate::places::is_virtual(&dir) {
            self.tab().flash("Hier kann nichts eingefügt werden");
            return;
        }
        match clipboard::paste_job(dir) {
            Ok(Some(job)) => {
                let cut = job.kind == Kind::Move;
                self.start_job(job, cut);
            }
            Ok(None) => self.tab().flash("Keine Dateien in der Zwischenablage"),
            Err(e) => self.tab().flash(format!("Einfügen nicht möglich: {}", e.message())),
        }
    }

    pub fn jobs_nach_links(&mut self) {
        JOBS.with(|j| j.borrow_mut().iter_mut().for_each(|x| x.pane = 0));
    }

    pub fn cancel_jobs(&mut self, pane: usize) {
        JOBS.with(|j| j.borrow().iter().filter(|x| x.pane == pane).for_each(|x| x.handle.ctrl.cancel()));
    }

    /// Auftrag im Hintergrund starten (Fortschritt in der Statuszeile, Rückgängig danach).
    pub fn start_job(&mut self, job: Job, from_cut: bool) {
        self.start_job_als(job, from_cut, None);
    }

    pub fn start_job_als(&mut self, mut job: Job, from_cut: bool, zurueck: Option<Vec<(PathBuf, PathBuf)>>) {
        if let Some(h) = shellhost::hwnd_isize() {
            job = job.owner(h);
        }
        let kind = job.kind;
        let count = job.sources.len();
        let seq = clipboard::sequence();
        let handle = fileop::spawn(job);
        let pane = self.active_pane;
        OFFEN.fetch_add(1, Ordering::Relaxed);
        JOBS.with(|j| j.borrow_mut().push(RunningJob { handle, kind, from_cut, seq, pane, count, zurueck }));
    }

    pub(crate) fn poll_jobs(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        let mut running = Vec::new();
        JOBS.with(|j| {
            let mut j = j.borrow_mut();
            let mut i = 0;
            while i < j.len() {
                if j[i].handle.is_finished() {
                    done.push(j.remove(i));
                } else {
                    running.push((j[i].pane, j[i].kind, j[i].handle.ctrl.fraction(), j[i].count));
                    i += 1;
                }
            }
        });
        self.job_progress = [None; 2];
        for &(pane, _, frac, _) in &running {
            if let Some(slot) = self.job_progress.get_mut(pane) {
                *slot = Some(slot.map_or(frac, |f: f32| f.min(frac)));
            }
        }
        for (pane, kind, frac, n) in running {
            let what = match kind {
                Kind::Copy => "Kopiere",
                Kind::Move => "Verschiebe",
                Kind::Recycle => "In den Papierkorb:",
                Kind::DeletePermanent => "Lösche",
            };
            self.pane_tab(pane).flash(format!("{what} {n} Element(e) … {:.0} %", frac * 100.0));
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        for j in done {
            OFFEN.fetch_sub(1, Ordering::Relaxed);
            let RunningJob { handle, kind, from_cut, seq, pane, count, zurueck } = j;
            let msg = match handle.wait() {
                Ok(out) => {
                    let halb = out.aborted;
                    // Strg+Z nur, wenn jedes Element sicher zurück kann; sonst tut es nichts und sagt das
                    let ganz = !halb && out.pairs.len() == count;
                    if kind == Kind::Move {
                        self.colors.moved(&out.pairs);
                    }
                    match kind {
                        // Rückgängig legt keinen neuen Schritt an, sonst pendelt Strg+Z
                        _ if zurueck.is_some() => {}
                        Kind::Move if ganz => self.undo.push(ops::Undo::Move { pairs: out.pairs }),
                        Kind::Copy if ganz => self.undo.push(ops::Undo::Copy { created: out.pairs.into_iter().map(|(_, d)| d).collect() }),
                        Kind::Move | Kind::Copy => self.undo.push(ops::Undo::Unklar),
                        _ => {}
                    }
                    if from_cut && !halb && clipboard::sequence() == seq {
                        let _ = clipboard::clear();
                        self.clipboard = None;
                    }
                    match kind {
                        Kind::Recycle if out.endgueltig && count == 1 => "1 Element endgültig gelöscht (nicht im Papierkorb)".to_string(),
                        Kind::Recycle if out.endgueltig => "Gelöscht, aber nicht alles liegt im Papierkorb".to_string(),
                        _ if halb => "Abgebrochen".to_string(),
                        Kind::Copy => format!("{count} Element(e) kopiert"),
                        Kind::Move => format!("{count} Element(e) verschoben"),
                        Kind::Recycle => format!("{count} Element(e) in den Papierkorb verschoben"),
                        Kind::DeletePermanent => format!("{count} Element(e) gelöscht"),
                    }
                }
                Err(e) => {
                    // Ein Teil kann schon geschehen sein
                    if zurueck.is_none() && matches!(kind, Kind::Copy | Kind::Move) {
                        self.undo.push(ops::Undo::Unklar);
                    }
                    format!("Fehler: {}", e.message())
                }
            };
            // Was noch am neuen Ort liegt, lässt sich später noch einmal zurücknehmen
            if let Some(pairs) = zurueck {
                self.undo_behalten(pairs);
            }
            let t = self.pane_tab(pane);
            if matches!(kind, Kind::Recycle | Kind::DeletePermanent) {
                t.sel.clear();
            }
            t.flash(msg);
        }
    }
}

/// Kopiert, verschiebt oder löscht Lunox Files gerade etwas?
pub fn jobs_running() -> bool {
    // Auch, was die Shell selbst im Fensterfaden kopiert: Beenden würde es abbrechen
    OFFEN.load(Ordering::Relaxed) > 0 || shellhost::shell_arbeitet()
}

/// Liegt der Ordner in einem Cloud-Sync-Ordner (OneDrive …)? Ergebnis wird je Ordner gemerkt.
pub fn in_cloud_root(dir: &std::path::Path) -> bool {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, bool>> = Default::default();
    }
    CACHE.with(|c| {
        if let Some(v) = c.borrow().get(dir) {
            return *v;
        }
        let v = flink_shell::cloud::in_sync_root(dir);
        c.borrow_mut().insert(dir.to_path_buf(), v);
        v
    })
}
