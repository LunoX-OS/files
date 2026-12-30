//! Befehlsfeld (Strg+K): Ordner, Orte und Befehle per Tastatur finden und ausführen.
//!
//! Tippen filtert unscharf (Buchstaben in Reihenfolge, Wortanfänge zählen mehr), Pfeile wählen,
//! Enter führt aus, Esc schließt. Ein Pfad (z. B. `C:\Spiele`) springt direkt dorthin.

use crate::settings::ViewMode;
use crate::theme::{self, accent_a, pal, Glyph};
use crate::App;
use egui::{pos2, vec2, Align2, CornerRadius, FontId, Key, Modifiers, Rect, Sense, Stroke};
use std::path::PathBuf;

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    query: String,
    sel: usize,
    first: bool,
}

#[derive(Clone)]
enum Act {
    Go(PathBuf),
    NewTab,
    NewWindow,
    RestoreTab,
    NewFolder,
    Split,
    Preview,
    Hidden,
    Light,
    Compact,
    Settings,
    View(ViewMode),
    Reload,
    Pin,
    SearchAll(String),
    Accent(u8),
}

struct Item {
    label: String,
    hint: String,
    glyph: Glyph,
    act: Act,
    /// Gruppe für die Reihenfolge bei leerer Eingabe.
    group: u8,
}

/// Unscharfer Vergleich: alle Zeichen der Eingabe in Reihenfolge. Höher = besser, `None` = passt nicht.
fn score(query: &str, label: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let l: Vec<char> = label.to_lowercase().chars().collect();
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let lq = query.to_lowercase();
    let ll = label.to_lowercase();
    let mut s = 0;
    if ll.starts_with(lq.trim()) {
        s += 120;
    } else if ll.contains(lq.trim()) {
        s += 70;
    }
    let mut qi = 0;
    let mut prev = usize::MAX;
    for (i, c) in l.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            let word_start = i == 0 || !l[i - 1].is_alphanumeric();
            s += if word_start { 12 } else { 3 };
            if prev != usize::MAX && prev + 1 == i {
                s += 6;
            }
            prev = i;
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    Some(s - l.len() as i32 / 4)
}

impl App {
    pub fn open_palette(&mut self) {
        self.palette = Palette { open: true, query: String::new(), sel: 0, first: true };
    }

    /// Für Bildschirmfotos: mit vorgegebenem Text öffnen.
    pub fn open_palette_with(&mut self, q: String) {
        self.palette = Palette { open: true, query: q, sel: 0, first: true };
    }

    fn palette_items(&mut self) -> Vec<Item> {
        let mut v = Vec::new();
        let cmd = |label: &str, hint: &str, glyph: Glyph, act: Act| Item { label: label.into(), hint: hint.into(), glyph, act, group: 2 };
        // Orte
        for p in &self.settings.pins {
            let path = PathBuf::from(p);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
            v.push(Item { label: name, hint: "Schnellzugriff".into(), glyph: Glyph::Pin, act: Act::Go(path), group: 0 });
        }
        for (name, path) in &self.places {
            v.push(Item { label: (*name).into(), hint: "Ort".into(), glyph: theme::place_glyph(name), act: Act::Go(path.clone()), group: 1 });
        }
        for d in self.drives.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let label = if d.label.is_empty() { d.root.clone() } else { format!("{} ({})", d.label, d.root.trim_end_matches('\\')) };
            v.push(Item { label, hint: "Laufwerk".into(), glyph: Glyph::Drive, act: Act::Go(PathBuf::from(&d.root)), group: 1 });
        }
        for r in self.recent.iter().take(12) {
            let name = r.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.to_string_lossy().into_owned());
            let parent = r.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            v.push(Item { label: name, hint: format!("Zuletzt · {parent}"), glyph: Glyph::Clock, act: Act::Go(r.clone()), group: 0 });
        }
        // Unterordner des aktuellen Ordners
        let show_hidden = self.settings.show_hidden;
        let t = self.tab();
        if t.virt.is_none() {
            let l = t.folder.listing();
            let base = t.path().to_path_buf();
            for i in l.live_indices().take(2000) {
                let e = l.entry(i);
                if e.is_dir() && (show_hidden || !(e.is_hidden() || e.is_system())) {
                    v.push(Item { label: l.name(i).to_string(), hint: "Unterordner".into(), glyph: Glyph::Folder, act: Act::Go(base.join(l.name(i))), group: 3 });
                }
            }
        }
        // Befehle
        v.extend([
            cmd("Neuer Tab", "Strg+T", Glyph::Plus, Act::NewTab),
            cmd("Neues Fenster", "Strg+N", Glyph::Plus, Act::NewWindow),
            cmd("Geschlossenen Tab wieder öffnen", "Strg+Umschalt+T", Glyph::Reload, Act::RestoreTab),
            cmd("Neuer Ordner", "Strg+Umschalt+N", Glyph::Folder, Act::NewFolder),
            cmd("Zwei Bereiche an/aus", "F3", Glyph::Layout, Act::Split),
            cmd("Vorschau an/aus", "Alt+P", Glyph::Document, Act::Preview),
            cmd("Versteckte Dateien an/aus", "", Glyph::Check, Act::Hidden),
            cmd("Helles / dunkles Design", "", Glyph::Sun, Act::Light),
            cmd("Kompakt an/aus", "engere Zeilen", Glyph::List, Act::Compact),
            cmd("Einstellungen", "", Glyph::Gear, Act::Settings),
            cmd("Ansicht: Details", "", Glyph::List, Act::View(ViewMode::Details)),
            cmd("Ansicht: Große Kacheln", "", Glyph::GridLarge, Act::View(ViewMode::TilesLarge)),
            cmd("Ansicht: Mittlere Kacheln", "", Glyph::GridSmall, Act::View(ViewMode::TilesMedium)),
            cmd("Aktualisieren", "F5", Glyph::Reload, Act::Reload),
            cmd("Ordner anheften / lösen", "Strg+D", Glyph::Pin, Act::Pin),
        ]);
        for (i, (name, _)) in theme::ACCENTS.iter().enumerate() {
            v.push(cmd(&format!("Akzentfarbe: {name}"), "", Glyph::Sun, Act::Accent(i as u8)));
        }
        v
    }

    /// Zeichnet das Befehlsfeld (falls offen) und führt die Auswahl aus.
    pub fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
                self.open_palette();
            } else {
                return;
            }
        }
        let query = self.palette.query.clone();
        let mut items: Vec<(i32, Item)> = self.palette_items().into_iter().filter_map(|it| score(&query, &it.label).map(|s| (s, it))).collect();
        if query.trim().is_empty() {
            items.sort_by_key(|(_, it)| it.group);
        } else {
            items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.group.cmp(&b.1.group)));
        }
        let mut items: Vec<Item> = items.into_iter().map(|(_, it)| it).take(10).collect();
        let q = query.trim();
        // Getippter Pfad: direkt hin
        if q.len() > 2 && (q.contains(":\\") || q.starts_with("\\\\")) {
            // Ungeprüft anbieten: is_dir() hielte bei einem Netzpfad in jedem Bild das Fenster an
            items.insert(0, Item { label: q.into(), hint: "Pfad öffnen".into(), glyph: Glyph::Folder, act: Act::Go(PathBuf::from(q)), group: 0 });
        } else if !q.is_empty() {
            items.push(Item { label: format!("Überall suchen nach „{q}“"), hint: "alle Laufwerke".into(), glyph: Glyph::Search, act: Act::SearchAll(q.into()), group: 9 });
        }
        let n = items.len();
        let (esc, enter, down, up) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::COMMAND, Key::K),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::ArrowDown) || i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::ArrowUp) || i.consume_key(Modifiers::SHIFT, Key::Tab),
            )
        });
        if esc {
            self.palette.open = false;
            return;
        }
        if n > 0 {
            if down {
                self.palette.sel = (self.palette.sel + 1) % n;
            }
            if up {
                self.palette.sel = (self.palette.sel + n - 1) % n;
            }
        }
        self.palette.sel = self.palette.sel.min(n.saturating_sub(1));

        // Abdunkeln + Feld
        let screen = ctx.content_rect();
        let dim = egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL.with("befehlsfeld_dim"));
        ctx.layer_painter(dim).rect_filled(screen, 0, egui::Color32::from_black_alpha(if theme::is_dark() { 110 } else { 50 }));
        let w = (screen.width() - 80.0).clamp(320.0, 620.0);
        let mut chosen: Option<Act> = if enter { items.get(self.palette.sel).map(|it| it.act.clone()) } else { None };
        let mut close = false;
        let p = pal();
        let area = egui::Area::new(egui::Id::NULL.with("befehlsfeld"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(screen.center().x - w / 2.0, screen.top() + 90.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.raised)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(14)
                    .shadow(egui::epaint::Shadow { offset: [0, 14], blur: 40, spread: 0, color: egui::Color32::from_black_alpha(if theme::is_dark() { 140 } else { 60 }) })
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.set_width(w - 16.0);
                        // Eingabe
                        let (row, _) = ui.allocate_exact_size(vec2(w - 16.0, 40.0), Sense::hover());
                        theme::glyph(ui.painter(), pos2(row.left() + 18.0, row.center().y), 16.0, Glyph::Search, p.weak);
                        let id = egui::Id::NULL.with("befehlsfeld_text");
                        let te = egui::TextEdit::singleline(&mut self.palette.query)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .hint_text("Ordner, Ort oder Befehl …")
                            .font(FontId::proportional(16.0))
                            .desired_width(row.width() - 44.0);
                        let r = ui.put(Rect::from_min_max(pos2(row.left() + 36.0, row.top() + 6.0), pos2(row.right() - 6.0, row.bottom() - 6.0)), te);
                        if self.palette.first {
                            self.palette.first = false;
                            r.request_focus();
                        } else if !r.has_focus() {
                            r.request_focus();
                        }
                        if r.changed() {
                            self.palette.sel = 0;
                        }
                        ui.painter().hline(row.x_range(), row.bottom() + 3.0, Stroke::new(1.0, p.line));
                        ui.add_space(8.0);
                        if items.is_empty() {
                            ui.label(egui::RichText::new("Nichts gefunden").color(p.weak));
                        }
                        for (i, it) in items.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(vec2(w - 16.0, 34.0), Sense::click());
                            let on = i == self.palette.sel;
                            if resp.hovered() && ui.input(|inp| inp.pointer.delta().length() > 0.0) {
                                self.palette.sel = i;
                            }
                            if on {
                                ui.painter().rect_filled(r, CornerRadius::same(8), accent_a(40));
                                ui.painter().rect_filled(Rect::from_min_size(pos2(r.left(), r.top() + 8.0), vec2(3.0, r.height() - 16.0)), CornerRadius::same(2), theme::accent());
                            }
                            theme::glyph(ui.painter(), pos2(r.left() + 20.0, r.center().y), 14.0, it.glyph, if on { theme::accent() } else { p.weak });
                            let clip = ui.painter().with_clip_rect(r.shrink2(vec2(8.0, 0.0)));
                            let font = if on { theme::semibold(14.0) } else { FontId::proportional(14.0) };
                            clip.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, &it.label, font, if on { p.strong } else { p.text });
                            clip.text(pos2(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, &it.hint, FontId::proportional(12.0), p.faint);
                            if resp.clicked() {
                                chosen = Some(it.act.clone());
                            }
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("↑↓ wählen   Enter ausführen   Esc schließen").size(11.5).color(p.faint));
                        });
                    });
            });
        // Klick daneben schließt
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if !area.response.rect.contains(pos) {
                    close = true;
                }
            }
        }
        if let Some(a) = chosen {
            self.palette.open = false;
            self.run_palette(a, ctx);
        } else if close {
            self.palette.open = false;
        }
    }

    fn run_palette(&mut self, a: Act, ctx: &egui::Context) {
        let p = self.active_pane;
        match a {
            Act::Go(path) => self.visit(path),
            Act::NewTab => {
                let path = self.tab().path().to_path_buf();
                self.new_tab(p, path);
            }
            Act::NewWindow => {
                if !crate::tray::new_window(Some(self.tab().path())) {
                    self.tab().flash("Neues Fenster konnte nicht geöffnet werden.");
                }
            }
            Act::RestoreTab => self.restore_tab(),
            Act::NewFolder => self.new_folder(),
            Act::Split => self.toggle_split(),
            Act::Preview => self.settings.preview = !self.settings.preview,
            Act::Hidden => self.settings.show_hidden = !self.settings.show_hidden,
            Act::Light => {
                let on = !self.is_light();
                self.set_light(ctx, on);
            }
            Act::Compact => self.settings.compact = !self.settings.compact,
            Act::Settings => self.open_sys_panel(),
            Act::View(m) => {
                self.settings.view = m;
                if let Some(picker) = &mut self.picker {
                    picker.save_view(m);
                }
            }
            Act::Reload => {
                let path = self.tab().path().to_path_buf();
                self.git.forget(&path);
                self.tab().reload();
            }
            Act::Pin => {
                let path = self.tab().path().to_path_buf();
                let add = !crate::settings::pinned(&self.settings.pins, &path);
                if !add || !crate::places::is_virtual(&path) {
                    self.change_pin(&path, add);
                }
            }
            Act::SearchAll(q) => self.search.start_with(q),
            Act::Accent(i) => {
                self.set_accent(ctx, i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn fuzzy_order() {
        assert!(score("dl", "Downloads").is_some());
        assert!(score("xyz", "Downloads").is_none());
        assert!(score("down", "Downloads").unwrap() > score("down", "Dokumente und Downloads").unwrap());
        assert!(score("nt", "Neuer Tab").unwrap() > score("nt", "Einstellungen").unwrap_or(-999));
    }
}
