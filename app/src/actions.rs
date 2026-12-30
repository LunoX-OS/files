//! Aktionen auf dem aktiven Tab: Kopieren, Einfügen, Löschen, Umbenennen, Öffnen …

use crate::tab::Rename;
use crate::view::Act;
use crate::{ops, sys, App};
use std::path::PathBuf;

impl App {
    pub fn selected_or_focus(&mut self) -> Vec<PathBuf> {
        let t = self.tab();
        if t.virt.is_some() {
            // virtuelle Orte haben eigene Auswahl (places.rs)
            return Vec::new();
        }
        let mut v = t.selected_paths();
        if v.is_empty() {
            if let Some(f) = &t.focus {
                v.push(t.path().join(f));
            }
        }
        v
    }

    /// Ausgeschnittene Dateien aus der Zwischenablage merken (auch im Explorer ausgeschnittene).
    pub fn track_cut(&mut self) {
        let seq = flink_shell::clipboard::sequence();
        if seq == self.cut_seq {
            return;
        }
        // Ist die Zwischenablage gerade belegt, beim nächsten Bild noch einmal
        let Ok(files) = flink_shell::clipboard::get_files() else { return };
        self.cut_seq = seq;
        self.cut_set = files
            .filter(|c| c.cut)
            .map(|c| c.paths.iter().map(|p| p.to_string_lossy().to_lowercase()).collect())
            .unwrap_or_default();
    }

    /// Strg+C / Strg+X: Dateien in die Windows-Zwischenablage (Paket 6, austauschbar mit dem Explorer).
    pub fn do_copy(&mut self, _ctx: &egui::Context, cut: bool) {
        // Ausschneiden trifft nur, was sichtbar ausgewählt ist, nicht den bloßen Rahmen
        let paths = if cut { self.selected() } else { self.selected_or_focus() };
        self.copy_paths(&paths, cut);
    }

    /// Strg+V: aus der Windows-Zwischenablage einfügen (im Hintergrund, mit Fortschritt).
    pub fn do_paste(&mut self) {
        self.paste_into_current();
    }

    /// Nur die Auswahl: Nach Strg+Leertaste oder Strg+Klick bleibt der Rahmen auf der abgewählten Datei.
    fn selected(&mut self) -> Vec<PathBuf> {
        let t = self.tab();
        if t.virt.is_some() { Vec::new() } else { t.selected_paths() }
    }

    /// Entf: in den Papierkorb (im Hintergrund über die Shell).
    pub fn do_recycle(&mut self) {
        let paths = self.selected();
        if paths.is_empty() {
            return;
        }
        self.start_job(flink_shell::fileop::Job::recycle(paths), false);
    }

    pub fn do_undo(&mut self) {
        match self.undo.pop() {
            Some(ops::Undo::Move { pairs }) if pairs.iter().any(|(a, b)| ops::anderes_laufwerk(a, b)) => self.undo_ueber_laufwerke(pairs),
            Some(u) => {
                // Bei einem Fehler bleibt der Schritt für das, was noch am neuen Ort liegt
                let verschoben = match &u {
                    ops::Undo::Move { pairs } => pairs.clone(),
                    _ => Vec::new(),
                };
                let mut pairs = Vec::new();
                let result = ops::undo(u, &mut |a, b| pairs.push((a.to_path_buf(), b.to_path_buf())));
                self.colors.moved(&pairs);
                let msg = match result {
                    Ok(m) => m,
                    Err(e) => {
                        self.undo_behalten(verschoben);
                        format!("Rückgängig fehlgeschlagen: {e}")
                    }
                };
                self.tab().flash(msg);
            }
            None => self.tab().flash("Nichts zum Rückgängigmachen (Gelöschtes liegt im Papierkorb)"),
        }
    }

    pub(crate) fn undo_behalten(&mut self, pairs: Vec<(PathBuf, PathBuf)>) {
        let rest: Vec<_> = pairs.into_iter().filter(|(_, jetzt)| jetzt.symlink_metadata().is_ok()).collect();
        if !rest.is_empty() {
            self.undo.insert(0, ops::Undo::Move { pairs: rest });
        }
    }

    /// Über Laufwerke kann nicht umbenannt werden: je Zielordner ein Verschiebe-Auftrag im Hintergrund.
    /// Ersetzt wird nichts. Belegtes bleibt für später, inzwischen anders Benanntes bleibt, wo es ist.
    fn undo_ueber_laufwerke(&mut self, pairs: Vec<(PathBuf, PathBuf)>) {
        let (gruppen, liegen, umbenannt) = ops::rueckweg(pairs);
        if !liegen.is_empty() || umbenannt > 0 {
            self.tab().flash(format!("{} Element(e) bleiben am neuen Ort (Platz belegt oder Name geändert)", liegen.len() + umbenannt));
            self.undo_behalten(liegen);
        }
        for (ordner, pairs) in gruppen {
            let quellen = pairs.iter().map(|(_, jetzt)| jetzt.clone()).collect();
            self.start_job_als(flink_shell::fileop::Job::mv(quellen, ordner), false, Some(pairs));
        }
    }

    pub fn start_rename(&mut self) {
        let sh = self.settings.show_hidden;
        let t = self.tab();
        let name = if t.sel.len() == 1 { t.sel.iter().next().cloned() } else { t.focus.clone() };
        if let Some(name) = name {
            // F2 bei weggescrollter Datei: erst hinscrollen, sonst gibt es kein Feld
            if let Some(pos) = t.pos_of(&name, sh) {
                t.ensure_visible(pos, false);
            }
            t.rename = Some(Rename { orig: name.clone(), text: name, first: true });
        }
    }

    pub fn new_folder(&mut self) {
        if self.tab().virt.is_some() {
            return;
        }
        if self.tab().antwortet_nicht() {
            return self.tab().flash("Der Ordner antwortet nicht");
        }
        let dir = self.tab().path().to_path_buf();
        let base = dir.join("Neuer Ordner");
        let p = if !base.exists() {
            base
        } else {
            (2..).map(|i| dir.join(format!("Neuer Ordner ({i})"))).find(|c| !c.exists()).unwrap()
        };
        match std::fs::create_dir(&p) {
            Ok(()) => {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                self.undo.push(ops::Undo::NewFolder { path: p });
                let t = self.tab();
                t.sel.clear();
                t.sel.insert(name.clone());
                t.anchor = Some(name.clone());
                t.focus = Some(name.clone());
                t.pending_rename = Some(name);
            }
            Err(e) => self.tab().flash(format!("Ordner konnte nicht angelegt werden: {e}")),
        }
    }

    pub fn commit_rename(&mut self, orig: String, new: String) {
        let new = new.trim().to_string();
        let t = self.tab();
        if new.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            t.flash("Name enthält ungültige Zeichen");
            return;
        }
        if new != orig && new.ends_with('.') {
            t.flash("Ein Name darf nicht auf einen Punkt enden");
            return;
        }
        let from = t.path().join(&orig);
        let to = t.path().join(&new);
        match ops::rename_frei(&from, &to) {
            Ok(()) => {
                t.sel.clear();
                t.sel.insert(new.clone());
                t.anchor = Some(new.clone());
                t.focus = Some(new);
                self.colors.moved(&[(from.clone(), to.clone())]);
                self.undo.push(ops::Undo::Rename { from, to });
            }
            Err(e) => t.flash(format!("Umbenennen fehlgeschlagen: {e}")),
        }
    }

    pub fn open_selection(&mut self) {
        if self.picker.is_some() {
            let selected = self.selected_or_focus();
            if self.pick_many(&selected) { return; }
        }
        let sh = self.settings.show_hidden;
        let cache = &mut self.cache;
        let pane = &mut self.panes[self.active_pane];
        let t = &mut pane.tabs[pane.active];
        let mut names: Vec<String> = t.sel.iter().cloned().collect();
        if names.is_empty() {
            if let Some(f) = &t.focus {
                names.push(f.clone());
            }
        }
        names.sort();
        if names.len() == 1 && t.is_dir_name(&names[0], sh) {
            let p = t.path().join(&names[0]);
            t.go(p, cache, true);
            return;
        }
        let files: Vec<PathBuf> = names.iter().take(12).filter(|n| !t.is_dir_name(n, sh)).map(|n| t.path().join(n)).collect();
        let pane = self.active_pane;
        for f in files {
            // Verknüpfungen auf Ordner öffnen in Flink, nicht im Explorer
            self.open_target(pane, f);
        }
    }

    pub fn go_path(&mut self, text: String) {
        let raw = text.trim().trim_matches('"').replace('/', "\\");
        let mut p = PathBuf::from(&raw);
        if raw.len() == 2 && raw.ends_with(':') {
            p = PathBuf::from(format!("{raw}\\"));
        }
        // Virtuelle Orte: Namen, "shell:…", "::{…}", Netzwerkrechner "\\\\NAS"
        if let Some(v) = crate::places::resolve_typed(&raw) {
            p = v;
        }
        let cache = &mut self.cache;
        let pane = &mut self.panes[self.active_pane];
        let t = &mut pane.tabs[pane.active];
        // (Ordner, vorhanden). Im Netz nur kurz warten: Ein totes Laufwerk hielte sonst das Fenster an.
        // Ohne Antwort gilt es als Ordner, der Tab meldet sich dann selbst.
        let (ordner, da) = if crate::places::is_virtual(&p) {
            (true, true)
        } else if crate::places::netz(&p) {
            let (tx, rx) = std::sync::mpsc::channel();
            let q = p.clone();
            std::thread::spawn(move || {
                let _ = tx.send((q.is_dir(), q.exists()));
            });
            rx.recv_timeout(std::time::Duration::from_millis(700)).unwrap_or((true, true))
        } else {
            (p.is_dir(), p.exists())
        };
        if ordner {
            t.go(p, cache, true);
            t.path_edit = None;
        } else if da {
            t.path_edit = None;
            if self.picker.is_some() {
                self.pick_file(p);
            } else {
                sys::open_path(&p);
            }
        } else if let Some(pe) = t.path_edit.as_mut() {
            pe.error = true;
        }
    }

    pub fn apply_list_acts(&mut self, pane: usize, acts: Vec<Act>, ctx: &egui::Context) {
        if acts.is_empty() {
            return;
        }
        self.active_pane = pane;
        for a in acts {
            match a {
                Act::Navigate(p) => {
                    let cache = &mut self.cache;
                    let pn = &mut self.panes[pane];
                    pn.tabs[pn.active].go(p, cache, true);
                }
                Act::NewTab(p) => self.new_tab(pane, p),
                Act::OpenFile(p) => self.open_target(pane, p),
                Act::CommitRename(o, n) => self.commit_rename(o, n),
                Act::ShellMenu { background, at } => {
                    let ctrl = ctx.input(|i| i.modifiers.command);
                    self.open_list_menu(pane, background, at, ctrl);
                }
                Act::StartDrag => self.start_drag(pane),
            }
        }
    }
}
