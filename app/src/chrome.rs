//! Tabs, Werkzeugleiste, Pfadleiste, Seitenleiste, Statusleiste.

use crate::settings::ViewMode;
use crate::sys::Drive;
use crate::tab::{PathEdit, Tab};
use crate::theme::{self, accent, accent_a, pal, Glyph};
use crate::view::fmt_bytes_long;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, Sense, Stroke, StrokeKind, Ui};
use std::path::{Path, PathBuf};

pub enum TabAct {
    Activate(usize),
    Close(usize),
    New,
}

/// Tabs in der oberen Fensterleiste (wie im Explorer): der gewählte Tab hat die Farbe der Fläche
/// darunter und geht nahtlos in die Werkzeugleiste über. `band` = ganze Leiste dieser Spalte,
/// `reserve` = Platz rechts für die Fensterknöpfe. Freie Stellen ziehen das Fenster.
pub fn tab_bar(ui: &mut Ui, titles: &[String], active: usize, band: Rect, reserve: f32, progress: Option<f32>, acts: &mut Vec<TabAct>) {
    crate::titlebar::paint_bar(ui, band);
    let n = titles.len();
    let row = ui.max_rect();
    let tab_h = 32.0;
    // Auf dem Hintergrund stehen die Tabs als Tasten frei über der Tafel
    let frei = crate::grund::an();
    let top = band.bottom() - tab_h - if frei { 4.0 } else { 0.0 };
    let avail = (row.right() - reserve - row.left()) - 40.0;
    let visible = n.min(((avail / 96.0) as usize).max(1));
    let start = active.saturating_sub(visible - 1);
    let w = ((avail - if visible < n { 36.0 } else { 0.0 }) / visible as f32 - 2.0).clamp(48.0, 220.0);
    let v = ui.visuals().clone();
    let mut x = row.left();
    for (i, title) in titles.iter().enumerate().skip(start).take(visible) {
        let rect = Rect::from_min_size(pos2(x, top), vec2(w, tab_h));
        x += w + 2.0;
        let resp = ui.interact(rect, ui.scope_id().with(("tab", i)), Sense::click());
        let sel = i == active;
        let pl = pal();
        let t = theme::hover_t(ui.ctx(), ui.scope_id().with(("tabh", i)), resp.hovered() && !sel);
        let p = ui.painter();
        let r9 = CornerRadius { nw: 9, ne: 9, sw: 0, se: 0 };
        if sel && frei {
            let face = rect.shrink2(vec2(0.0, 1.0));
            crate::relief::taste(p, face, 0.0, 0.0, false, 1.0);
            if let Some(f) = progress {
                let line = Rect::from_min_size(pos2(rect.left() + 12.0, face.bottom() - 4.0), vec2(rect.width() - 24.0, 3.0));
                p.rect_filled(line, CornerRadius::same(1), accent_a(55));
                p.rect_filled(line.with_max_x(line.left() + line.width() * f.clamp(0.02, 1.0)), CornerRadius::same(1), accent());
            }
        } else if sel {
            p.rect_filled(rect, r9, pl.surface);
            // weiche Innenecken unten, damit der Tab in die Fläche übergeht
            for (x, dir) in [(rect.left(), -1.0f32), (rect.right(), 1.0)] {
                let c = pos2(x + dir * 6.0, rect.bottom() - 6.0);
                let sq = Rect::from_min_max(pos2(x.min(x + dir * 6.0), rect.bottom() - 6.0), pos2(x.max(x + dir * 6.0), rect.bottom()));
                p.rect_filled(sq, 0, pl.surface);
                p.circle_filled(c, 6.0, pl.base);
            }
            let line = Rect::from_min_size(pos2(rect.left() + 12.0, rect.top()), vec2(rect.width() - 24.0, 2.0));
            match progress {
                // Kopieren/Verschieben läuft: die Linie wird zum Fortschrittsbalken
                Some(f) => {
                    let line = line.with_max_y(line.max.y + 1.0);
                    p.rect_filled(line, CornerRadius::same(1), accent_a(55));
                    p.rect_filled(line.with_max_x(line.left() + line.width() * f.clamp(0.02, 1.0)), CornerRadius::same(1), accent());
                }
                None => {
                    p.rect_filled(line, CornerRadius::same(1), accent());
                }
            }
        } else if t > 0.0 {
            p.rect_filled(rect.shrink2(vec2(1.0, 4.0)).translate(vec2(0.0, if frei { 0.0 } else { -2.0 })), CornerRadius::same(7), theme::fade(pl.hover, t * 1.6));
        } else if i + 1 != active && i + 1 < n {
            // feiner Trenner zwischen nicht gewählten Tabs
            let sx = rect.right() + 1.0;
            p.line_segment([pos2(sx, rect.top() + 10.0), pos2(sx, rect.bottom() - 10.0)], Stroke::new(1.0, pl.line));
        }
        let close = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(20.0, 20.0));
        let over_close = ui.rect_contains_pointer(close);
        if over_close && n > 1 {
            p.rect_filled(close, CornerRadius::same(5), if theme::is_dark() { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(16) });
        }
        if n > 1 && (sel || resp.hovered()) {
            theme::glyph(p, close.center(), 9.0, Glyph::Close, if over_close { pl.strong } else { pl.weak });
        }
        theme::glyph(p, pos2(rect.left() + 19.0, rect.center().y), 13.0, Glyph::Folder, if sel { accent() } else { pl.faint });
        let (col, font) = if sel { (pl.strong, theme::semibold(13.0)) } else { (pl.weak.lerp_to_gamma(pl.text, t), FontId::proportional(13.0)) };
        gekuerzt(p, pos2(rect.left() + 32.0, rect.center().y), rect.right() - 28.0, title, font, col);
        if resp.clicked() {
            if over_close && n > 1 {
                acts.push(TabAct::Close(i));
            } else {
                acts.push(TabAct::Activate(i));
            }
        }
        if resp.middle_clicked() && n > 1 {
            acts.push(TabAct::Close(i));
        }
        resp.on_hover_text(title);
    }
    if visible < n {
        let more = Rect::from_min_size(pos2(x,top+2.0),vec2(34.0,28.0));
        let mut menu = ui.new_child(egui::UiBuilder::new().max_rect(more));
        menu.menu_button("…", |ui| {
            egui::ScrollArea::vertical().max_height(350.0).show(ui, |ui| {
                for (i,t) in titles.iter().enumerate() {
                    if ui.selectable_label(i==active,t).clicked() {
                        acts.push(TabAct::Activate(i));
                        ui.close();
                    }
                }
            });
        });
        x += 36.0;
    }
    let plus = Rect::from_min_size(pos2(x + 4.0, top + 3.0), vec2(28.0, tab_h - 8.0));
    let pr = ui.interact(plus, ui.scope_id().with("plus"), Sense::click()).on_hover_text("Neuer Tab (Strg+T)");
    let pt = theme::hover_t(ui.ctx(), ui.scope_id().with("plush"), pr.hovered());
    if pt > 0.0 {
        ui.painter().rect_filled(plus, CornerRadius::same(7), theme::fade(if theme::is_dark() { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(14) }, pt));
    }
    let _ = &v;
    theme::glyph(ui.painter(), plus.center(), 12.0, Glyph::Plus, pal().weak.lerp_to_gamma(pal().strong, pt));
    if pr.clicked() {
        acts.push(TabAct::New);
    }
    // freie Stellen: rechts neben "+" und der Streifen über den Tabs
    crate::titlebar::drag_area(Rect::from_min_max(pos2(plus.right() + 2.0, band.top()), pos2(band.right() - reserve, band.bottom())));
    crate::titlebar::drag_area(Rect::from_min_max(band.min, pos2(plus.right() + 2.0, top)));
    crate::titlebar::drag_area(Rect::from_min_max(pos2(band.left(), top), pos2(row.left(), band.bottom())));
}

pub enum ToolAct {
    Back,
    Forward,
    Up,
    Reload,
    GoPath(String),
    SetMode(ViewMode),
}

pub fn toolbar(ui: &mut Ui, pane: usize, tab: &mut Tab, mode: &mut ViewMode, focus_filter: &mut bool, acts: &mut Vec<ToolAct>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let bs = vec2(32.0, 32.0);
        let up_ok = tab.path().parent().is_some() || crate::places::virtual_parent(tab.path()).is_some();
        for (g, tip, ok, act) in [
            (Glyph::Back, "Zurück (Alt+Pfeil links)", !tab.back.is_empty(), 0),
            (Glyph::Forward, "Vor (Alt+Pfeil rechts)", !tab.fwd.is_empty(), 1),
            (Glyph::Up, "Nach oben (Alt+Pfeil hoch)", up_ok, 2),
            (Glyph::Reload, "Neu laden (F5)", true, 3),
        ] {
            if theme::icon_button(ui, ("nav", pane, act), g, bs, ok, false).on_hover_text(tip).clicked() {
                acts.push(match act {
                    0 => ToolAct::Back,
                    1 => ToolAct::Forward,
                    2 => ToolAct::Up,
                    _ => ToolAct::Reload,
                });
            }
        }
        ui.add_space(6.0);
        let avail = ui.available_width();
        let narrow = avail < 600.0;
        let filter_w = if narrow { (avail * 0.22).clamp(if avail < 290.0 { 66.0 } else { 80.0 }, 130.0) } else { 200.0 };
        // In sehr schmalen Hälften weicht der Ansicht-Umschalter dem Pfad
        let tight = avail < 290.0;
        let ctrl_w = if tight { 0.0 } else { 3.0 * 30.0 + 8.0 };
        // Sortieren ohne Spaltenköpfe: nur in den Kachelansichten
        let sort_w = if *mode != ViewMode::Details && tab.virt.is_none() { 34.0 } else { 0.0 };
        let bar_w = (avail - filter_w - ctrl_w - sort_w - 20.0).max(60.0);
        path_bar(ui, pane, tab, bar_w, acts);
        ui.add_space(6.0);
        // Filterfeld mit Lupe
        let fid = egui::Id::NULL.with(("filter", pane));
        let (frect, _) = ui.allocate_exact_size(vec2(filter_w, 32.0), Sense::hover());
        let focused = ui.memory(|m| m.has_focus(fid));
        let pl = pal();
        theme::field_bg(ui.painter(), frect);
        if focused {
            ui.painter().rect_stroke(frect, theme::field_radius(frect), Stroke::new(1.5, accent()), StrokeKind::Inside);
        }
        theme::glyph(ui.painter(), pos2(frect.left() + 16.0, frect.center().y), 13.0, Glyph::Search, if focused { accent() } else { pl.weak });
        let clearable = !tab.filter.is_empty();
        let inner = Rect::from_min_max(pos2(frect.left() + 28.0, frect.top() + 1.0), pos2(frect.right() - if clearable { 27.0 } else { 4.0 }, frect.bottom() - 1.0));
        let te = egui::TextEdit::singleline(&mut tab.filter)
            .id(fid)
            .frame(egui::Frame::NONE)
            .hint_text(if narrow { "Filter" } else { "Suchen   Strg+F" })
            .desired_width(inner.width())
            .margin(vec2(4.0, 6.0))
            .align(egui::Align2::LEFT_CENTER);
        let r = ui.put(inner, te);
        if *focus_filter {
            r.request_focus();
            *focus_filter = false;
        }
        if clearable {
            let clear = Rect::from_center_size(pos2(frect.right()-14.0, frect.center().y), vec2(24.0, 24.0));
            let x = ui.interact(clear, fid.with("clear"), Sense::click()).on_hover_text("Suche leeren (Esc)");
            theme::glyph(ui.painter(), clear.center(), 11.0, Glyph::Close, if x.hovered() { pl.strong } else { pl.weak });
            if x.clicked() {
                tab.filter.clear();
                tab.set_filter();
                r.request_focus();
            }
        }
        if r.changed() {
            tab.set_filter();
        }
        if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            tab.filter.clear();
            tab.set_filter();
            r.surrender_focus();
        }
        ui.add_space(6.0);
        if sort_w > 0.0 {
            let r = theme::icon_button(ui, ("sort", pane), Glyph::Sort, vec2(32.0, 32.0), true, false).on_hover_text("Sortieren");
            if tab.sort.key == flink_core::SortKey::Size && tab.size_stale {
                ui.painter().circle_filled(r.rect.right_top() + vec2(-6.0, 6.0), 3.0, accent());
            }
            egui::Popup::menu(&r).show(|ui| sort_menu(ui, tab));
        }
        if tight {
            return;
        }
        // Ansicht als Umschalter mit drei Symbolen
        let (seg, _) = ui.allocate_exact_size(vec2(ctrl_w, 32.0), Sense::hover());
        theme::field_bg(ui.painter(), seg);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(seg.shrink(3.0)).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.spacing_mut().item_spacing.x = 2.0;
        for (m, g, tip) in [
            (ViewMode::Details, Glyph::List, "Details"),
            (ViewMode::TilesLarge, Glyph::GridLarge, "Kacheln groß"),
            (ViewMode::TilesMedium, Glyph::GridSmall, "Kacheln mittel"),
        ] {
            let on = *mode == m;
            let cap = on && crate::relief::an();
            let r = theme::icon_button(&mut child, ("mode", pane, tip), g, vec2(30.0, 26.0), true, on && !cap);
            if cap {
                // Helle Kappe in der Mulde, Symbol dunkel darauf
                crate::relief::malen(child.painter(), r.rect, crate::relief::Art::Kappe, crate::relief::radius(26.0), 1.0);
                theme::glyph(child.painter(), r.rect.center(), 13.0, g, crate::relief::auf_kappe());
            }
            if r.on_hover_text(tip).clicked() && *mode != m {
                *mode = m;
                acts.push(ToolAct::SetMode(m));
            }
        }
    });
}

fn sort_menu(ui: &mut Ui, tab: &mut Tab) {
    use flink_core::{SortKey, SortSpec};
    ui.set_min_width(170.0);
    for (key, name) in [(SortKey::Name, "Name"), (SortKey::Modified, "Änderungsdatum"), (SortKey::Type, "Typ"), (SortKey::Size, "Größe")] {
        if ui.selectable_label(tab.sort.key == key, name).clicked() {
            if tab.sort.key != key {
                tab.set_sort(SortSpec::new(key, matches!(key, SortKey::Modified | SortKey::Size)));
            } else if tab.size_stale {
                tab.size_apply = true;
            }
        }
    }
    ui.separator();
    for (desc, name) in [(false, "Aufsteigend"), (true, "Absteigend")] {
        if ui.selectable_label(tab.sort.descending == desc, name).clicked() && tab.sort.descending != desc {
            tab.set_sort(SortSpec::new(tab.sort.key, desc));
        }
    }
}

fn crumbs(path: &Path) -> Vec<(String, PathBuf)> {
    // Virtuelle Orte (Dieser PC, Netzwerk, Papierkorb, Netzwerkrechner): eigener Name, davor der Ort darüber
    if crate::places::is_virtual(path) {
        let mut v = Vec::new();
        if let Some(parent) = crate::places::virtual_parent(path) {
            v.push((crate::places::title(&parent), parent));
        }
        v.push((crate::places::title(path), path.to_path_buf()));
        return v;
    }
    let mut v: Vec<(String, PathBuf)> = path
        .ancestors()
        .map(|a| {
            let label = match a.file_name() {
                Some(n) => n.to_string_lossy().into_owned(),
                None => a.to_string_lossy().trim_end_matches('\\').to_string(),
            };
            (label, a.to_path_buf())
        })
        .filter(|(l, _)| !l.is_empty())
        .collect();
    v.reverse();
    // Laufwerke und Netzwerkfreigaben hängen wie im Explorer unter "Dieser PC" / dem Netzwerkrechner
    if let Some(top) = v.first().map(|(_, p)| p.clone()) {
        if let Some(parent) = crate::places::virtual_parent(&top) {
            v.insert(0, (crate::places::title(&parent), parent));
        }
    }
    v
}

type SubList = std::sync::Arc<std::sync::Mutex<Option<Vec<String>>>>;

/// Unterordner von `dir` im Klappmenü. Gelesen wird in einem eigenen Faden (langsame
/// Netzlaufwerke frieren das Fenster nicht ein); höchstens 400 Einträge.
fn subfolder_menu(ui: &mut Ui, dir: &Path, current: Option<&str>) -> Option<PathBuf> {
    let id = egui::Id::NULL.with(("unterordner", dir));
    let list: SubList = ui.ctx().data_mut(|d| d.get_temp::<SubList>(id)).unwrap_or_else(|| {
        let l: SubList = Default::default();
        ui.ctx().data_mut(|d| d.insert_temp(id, l.clone()));
        let (l2, ctx, d) = (l.clone(), ui.ctx().clone(), dir.to_path_buf());
        std::thread::spawn(move || {
            let mut v: Vec<String> = match flink_core::read_dir(&d) {
                Ok(listing) => listing
                    .live_indices()
                    .filter(|&i| {
                        let e = listing.entry(i);
                        e.is_dir() && !e.is_hidden()
                    })
                    .map(|i| listing.name(i).to_string())
                    .collect(),
                Err(_) => Vec::new(),
            };
            v.sort_by_key(|s| s.to_lowercase());
            v.truncate(400);
            *l2.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
            ctx.request_repaint();
        });
        l
    });
    let names = list.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let pl = pal();
    ui.set_min_width(200.0);
    let mut out = None;
    match names {
        None => {
            ui.label(egui::RichText::new("lädt …").color(pl.weak));
        }
        Some(v) if v.is_empty() => {
            ui.label(egui::RichText::new("keine Unterordner").color(pl.weak));
        }
        Some(v) => {
            egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for n in v {
                    let on = current == Some(n.as_str());
                    let text = egui::RichText::new(&n).size(13.0);
                    let text = if on { text.color(theme::accent_text()).family(egui::FontFamily::Name("semibold".into())) } else { text };
                    if ui.add(egui::Button::new(text).frame(false).min_size(vec2(ui.available_width(), 24.0))).clicked() {
                        out = Some(dir.join(&n));
                        ui.close();
                    }
                }
            });
        }
    }
    // Beim nächsten Öffnen neu lesen
    if out.is_some() {
        ui.ctx().data_mut(|d| d.remove::<SubList>(id));
    }
    out
}

fn suggestions(text: &str) -> Vec<String> {
    let (parent, prefix) = if text.ends_with('\\') || text.ends_with('/') {
        (text.to_string(), String::new())
    } else {
        match text.rfind(['\\', '/']) {
            Some(i) => (text[..=i].to_string(), text[i + 1..].to_string()),
            None => return Vec::new(),
        }
    };
    let Ok(rd) = std::fs::read_dir(&parent) else { return Vec::new() };
    let pl = prefix.to_lowercase();
    let mut v: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.to_lowercase().starts_with(&pl))
        .collect();
    v.sort_by_cached_key(|a| a.to_lowercase());
    v.truncate(8);
    v.into_iter().map(|n| format!("{parent}{n}")).collect()
}

fn path_bar(ui: &mut Ui, pane: usize, tab: &mut Tab, width: f32, acts: &mut Vec<ToolAct>) {
    let (rect, bar) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let v = ui.visuals().clone();
    let editing = tab.path_edit.is_some();
    let pl = pal();
    let ht = theme::hover_t(ui.ctx(), egui::Id::NULL.with(("pbh", pane)), bar.hovered() && !editing);
    theme::field_bg(ui.painter(), rect);
    if editing {
        ui.painter().rect_stroke(rect, theme::field_radius(rect), Stroke::new(1.5, accent()), StrokeKind::Inside);
    } else if ht > 0.0 {
        ui.painter().rect_stroke(rect, theme::field_radius(rect), Stroke::new(1.0, theme::fade(pl.line, ht * 1.5)), StrokeKind::Inside);
    }
    if !editing {
        // Ort-Symbol vorne
        let lead = pos2(rect.left() + 17.0, rect.center().y);
        let place = crate::places::title(tab.path());
        // Ist es eng, zählt der Name mehr als das Symbol
        let badge = rect.width() >= 130.0;
        if badge {
            theme::badge(ui.painter(), lead, 20.0, match theme::place_glyph(&place) {
                Glyph::Folder if tab.path().parent().is_none() => Glyph::Drive,
                g => g,
            }, false);
        }
        let rect = Rect::from_min_max(pos2(rect.left() + if badge { 28.0 } else { 0.0 }, rect.top()), rect.max);
        let mut start_edit = bar.clicked();
        let items = crumbs(tab.path());
        // Teilstücke von rechts her einpassen
        let est = |s: &str| s.chars().count() as f32 * 7.6 + 16.0 + 16.0;
        let mut total = 0.0;
        let mut first = items.len();
        for (i, (l, _)) in items.iter().enumerate().rev() {
            let w = est(l);
            if total + w > rect.width() - 28.0 && first < items.len() {
                break;
            }
            total += w;
            first = i;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.shrink_clip_rect(rect);
        child.spacing_mut().item_spacing.x = 0.0;
        if first > 0 {
            child.menu_button("…",|ui| {
                for (name,path) in items.iter().take(first) {
                    if ui.button(name).clicked() {
                        acts.push(ToolAct::GoPath(path.to_string_lossy().into_owned()));
                        ui.close();
                    }
                }
            });
            child.add_space(7.0);
        }
        for (i, (label, path)) in items.iter().enumerate().skip(first) {
            let last = i + 1 == items.len();
            let text = egui::RichText::new(label).size(13.5);
            let text = if last { text.color(pl.strong).family(egui::FontFamily::Name("semibold".into())) } else { text.color(pl.weak) };
            let r = child.add(egui::Button::new(text).frame(false).corner_radius(6).min_size(vec2(0.0, 24.0)));
            if r.clicked() {
                start_edit = false;
                if path != tab.path() {
                    acts.push(ToolAct::GoPath(path.to_string_lossy().into_owned()));
                }
            }
            if i + 1 < items.len() {
                // Pfeil: klickbar, zeigt die Unterordner dieses Teilstücks zum Hinspringen
                let real = !crate::places::is_virtual(path);
                let (r, resp) = child.allocate_exact_size(vec2(18.0, 22.0), if real { Sense::click() } else { Sense::hover() });
                let open = egui::Popup::is_id_open(child.ctx(), egui::Popup::default_response_id(&resp));
                let hot = real && (resp.hovered() || open);
                if hot {
                    child.painter().rect_filled(r, CornerRadius::same(5), pl.hover);
                }
                let g = if open { Glyph::ChevronDown } else { Glyph::Forward };
                theme::glyph(child.painter(), r.center(), 8.0, g, if hot { pl.strong } else { pl.faint });
                if resp.clicked() {
                    start_edit = false;
                }
                if real && !open {
                    // zu: gemerkte Liste vergessen, beim nächsten Öffnen frisch lesen
                    child.ctx().data_mut(|d| d.remove::<SubList>(egui::Id::NULL.with(("unterordner", path.as_path()))));
                }
                if real {
                    let next = items.get(i + 1).map(|(l, _)| l.clone());
                    egui::Popup::menu(&resp).show(|ui| {
                        if let Some(go) = subfolder_menu(ui, path, next.as_deref()) {
                            acts.push(ToolAct::GoPath(go.to_string_lossy().into_owned()));
                        }
                    });
                }
            }
        }
        if start_edit {
            let text = tab.path().to_string_lossy().into_owned();
            tab.path_edit = Some(PathEdit { text, first: true, suggestions: Vec::new(), last_text: String::new(), pending: None, error: false, sug_rect: Rect::NOTHING });
        }
        return;
    }
    // Eintippen
    let mut pe = tab.path_edit.take().unwrap();
    let id = egui::Id::NULL.with(("pathedit", pane));
    let inner = rect.shrink2(vec2(2.0, 2.0));
    let tab_pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab));
    let te = egui::TextEdit::singleline(&mut pe.text)
        .id(id)
        .frame(egui::Frame::NONE)
        .desired_width(inner.width())
        .margin(vec2(8.0, 6.0))
        .text_color(if pe.error { theme::danger() } else { v.text_color() });
    let out = te.show(&mut ui.new_child(egui::UiBuilder::new().max_rect(inner)));
    let resp = out.response;
    if pe.first {
        pe.first = false;
        resp.request_focus();
        let mut st = out.state;
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(pe.text.chars().count()),
        )));
        st.store(ui.ctx(), id);
    }
    if resp.changed() {
        pe.error = false;
    }
    // Maximal eine laufende Abfrage je Pfadeingabe. Zwischenstände überspringen.
    if pe.text != pe.last_text {
        pe.suggestions.clear();
    }
    if let Some(rx) = &pe.pending {
        match rx.try_recv() {
            Ok((text, choices)) => {
                if text == pe.text { pe.suggestions = choices; }
                pe.pending = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => pe.pending = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
    if pe.pending.is_none() && pe.text != pe.last_text {
        pe.last_text.clone_from(&pe.text);
        let text = pe.text.clone();
        let wake = tab.waker.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        pe.pending = Some(rx);
        std::thread::spawn(move || {
            let choices = suggestions(&text);
            if tx.send((text, choices)).is_ok() { wake(); }
        });
    }
    if tab_pressed {
        if let Some(s) = pe.suggestions.first() {
            pe.text = format!("{s}\\");
            resp.request_focus();
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                let n = pe.text.chars().count();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(n))));
                st.store(ui.ctx(), id);
            }
        }
    }
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    let esc = ui.input(|i| i.key_pressed(Key::Escape));
    let mut picked: Option<String> = None;
    if resp.has_focus() && !pe.suggestions.is_empty() {
        let area = egui::Area::new(egui::Id::NULL.with(("pathsug", pane)))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.left_bottom() + vec2(0.0, 3.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(rect.width().min(420.0));
                    for s in &pe.suggestions {
                        let name = s.rsplit(['\\', '/']).next().unwrap_or(s);
                        if ui.selectable_label(false, name).clicked() {
                            picked = Some(s.clone());
                        }
                    }
                });
            });
        pe.sug_rect = area.response.rect;
    }
    if let Some(s) = picked {
        acts.push(ToolAct::GoPath(s));
        tab.path_edit = None;
        return;
    }
    if esc {
        tab.path_edit = None;
        return;
    }
    if enter && resp.lost_focus() {
        acts.push(ToolAct::GoPath(pe.text.clone()));
        resp.request_focus();
        tab.path_edit = Some(pe);
        return;
    }
    if resp.lost_focus() {
        let over = ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| pe.sug_rect.contains(p));
        if !over {
            tab.path_edit = None;
            return;
        }
    }
    tab.path_edit = Some(pe);
}

pub enum SideAct {
    Pin(PathBuf, bool),
    Go(PathBuf),
    NewTab(PathBuf),
    /// Echtes Rechtsklickmenü (Pfad, angepinnt?, Mausposition).
    Menu(PathBuf, bool, Option<egui::Pos2>),
    /// Laufwerk (Wurzel) in der Seitenleiste um eine Stelle verschieben (−1 nach oben, +1 nach unten).
    MoveDrive(String, i32),
}

/// Eine Zeile der Seitenleiste. `badge`: Symbol links, `tint`: eigene Ordnerfarbe, `number`: Taste Alt+Zahl (Schnellzugriff).
/// Eine Zeile ab `links` bis `bis`; was nicht passt, endet in „…" statt mitten im Zeichen.
fn gekuerzt(p: &egui::Painter, links: egui::Pos2, bis: f32, text: &str, font: FontId, farbe: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, farbe);
    job.wrap = egui::text::TextWrapping::truncate_at_width((bis - links.x).max(0.0));
    let g = p.layout_job(job);
    p.galley(links - vec2(0.0, g.size().y / 2.0), g, farbe);
}

#[allow(clippy::too_many_arguments)]
fn side_item(ui: &mut Ui, label: &str, is_current: bool, subtitle: Option<(&str, f32)>, acts: &mut Vec<SideAct>, path: &Path, pinned: bool, badge: Glyph, tint: Option<Color32>, number: Option<usize>) {
    let h = if subtitle.is_some() { 50.0 } else { 30.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let mut body = rect;
    if pinned { body.max.x -= 27.0; }
    let tip = match number {
        Some(n) => format!("{}\nAlt+{n} öffnet den Ordner · Mittelklick: neuer Tab", path.display()),
        None => format!("{}\nMittelklick öffnet einen neuen Tab", path.display()),
    };
    let resp = ui.interact(body, ui.auto_id_with(("open",path,pinned)), Sense::click()).on_hover_text(tip);
    let pl = pal();
    let row_hover = ui.rect_contains_pointer(rect);
    let t = theme::hover_t(ui.ctx(), ui.auto_id_with(("sh", path, pinned)), row_hover && !is_current);
    // Ablegen auf Ordner, Laufwerk oder Papierkorb der Seitenleiste
    let target = path.to_string_lossy();
    crate::shellhost::add_zone(rect.intersect(ui.clip_rect()), target.as_ref(), 3);
    let drop_hover = crate::shellhost::is_hover(&target);
    let p = ui.painter();
    if is_current {
        theme::paint_selection(p, rect, if subtitle.is_some() { 16.0 } else { h - 14.0 });
    } else if t > 0.0 || drop_hover {
        p.rect_filled(rect, CornerRadius::same(8), theme::fade(if theme::is_dark() { Color32::from_white_alpha(12) } else { Color32::from_black_alpha(10) }, if drop_hover { 1.0 } else { t }));
    }
    if drop_hover {
        p.rect_stroke(rect.shrink(1.0), CornerRadius::same(8), egui::Stroke::new(1.5, accent()), egui::StrokeKind::Inside);
    }
    let center = pos2(rect.left() + 15.0, rect.top() + 15.0);
    theme::badge_in(p, center, 22.0, badge, tint, false);
    let text_area = body.intersect(ui.clip_rect());
    let (col, font) = if is_current { (pl.strong, theme::semibold(13.5)) } else { (pl.text, FontId::proportional(13.5)) };
    gekuerzt(&p.with_clip_rect(text_area), pos2(rect.left() + 34.0, rect.top() + 15.0), body.right() - 2.0, label, font, col);
    if pinned {
        let close = Rect::from_center_size(pos2(rect.right()-13.5,rect.center().y),vec2(22.0,22.0));
        let remove = ui.interact(close,ui.auto_id_with(("unpin",path)),Sense::click())
            .on_hover_text("Nur aus Schnellzugriff entfernen");
        if remove.hovered() { p.rect_filled(close,CornerRadius::same(6),if theme::is_dark() { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(16) }); }
        if row_hover {
            theme::glyph(p, close.center(), 9.0, Glyph::Close, if remove.hovered() { pl.strong } else { pl.weak });
        } else if let Some(n) = number {
            p.text(close.center(), Align2::CENTER_CENTER, n.to_string(), FontId::proportional(11.5), pl.faint);
        }
        if remove.clicked() { acts.push(SideAct::Pin(path.to_path_buf(),false)); }
    }
    if let Some((text, frac)) = subtitle {
        let bar = Rect::from_min_size(pos2(rect.left() + 34.0, rect.top() + 28.0), vec2(rect.width() - 44.0, 4.0));
        p.rect_filled(bar, CornerRadius::same(2), if theme::is_dark() { Color32::from_white_alpha(16) } else { Color32::from_black_alpha(18) });
        let full = frac > 0.9;
        // „Polarlicht“: Messwerte in Mint, Rot erst als Warnung
        let col = if full { theme::danger() } else if theme::polar() { crate::theme::messfarbe() } else { accent() };
        let fill = Rect::from_min_size(bar.min, vec2(bar.width() * frac.clamp(0.0, 1.0), 4.0));
        p.rect_filled(fill, CornerRadius::same(2), col);
        // hellerer Kopf am Ende des Balkens
        if fill.width() > 8.0 {
            p.rect_filled(Rect::from_min_max(pos2(fill.right() - 8.0, fill.top()), fill.max), CornerRadius::same(2), col.lerp_to_gamma(Color32::WHITE, 0.3));
        }
        p.with_clip_rect(rect.intersect(ui.clip_rect())).text(pos2(rect.left() + 34.0, rect.top() + 41.0), Align2::LEFT_CENTER, text, FontId::proportional(11.5), if full { theme::danger() } else { theme::num_color(pl.weak) });
    }
    if resp.clicked() {
        acts.push(SideAct::Go(path.to_path_buf()));
    }
    if resp.middle_clicked() {
        acts.push(SideAct::NewTab(path.to_path_buf()));
    }
    if resp.secondary_clicked() {
        acts.push(SideAct::Menu(path.to_path_buf(), pinned, resp.interact_pointer_pos()));
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(title.to_uppercase()).size(10.5).family(egui::FontFamily::Name("semibold".into())).extra_letter_spacing(0.9).color(pal().faint));
    });
    ui.add_space(5.0);
}

pub fn sidebar(ui: &mut Ui, pins: &[String], places: &[(&'static str, PathBuf)], drives: &[Drive], cur: &Path, recent: &[PathBuf], colors: &crate::foldercolor::FolderColors, acts: &mut Vec<SideAct>) {
    let tint = |p: &Path| crate::foldercolor::rgb(colors.get(p));
    let aus = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            section_inline(ui, "Schnellzugriff");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let fixed = crate::settings::pinned(pins, cur);
                let virtual_folder = crate::places::is_virtual(cur);
                let enabled = !virtual_folder || fixed;
                let r = theme::icon_button(ui, "anheften", if fixed { Glyph::Check } else { Glyph::Plus }, vec2(26.0, 24.0), enabled, fixed)
                    .on_hover_text(if fixed { "Aktuellen Ordner lösen (Strg+D)" } else { concat!("Aktuellen Ordner in allen ", flink_core::app_name!(), "-Fenstern anheften (Strg+D)") });
                if r.clicked() {
                    acts.push(SideAct::Pin(cur.to_owned(), !fixed));
                }
            });
        });
        ui.add_space(3.0);
        for (i,p) in pins.iter().enumerate() {
            let path = PathBuf::from(p);
            let mut name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
            if pins.iter().filter(|s| Path::new(s).file_name()==path.file_name()).count()>1 {
                if let Some(parent) = path.parent() {
                    name.push_str(&format!(" · {}",parent.file_name().unwrap_or(parent.as_os_str()).to_string_lossy()));
                }
            }
            let g = places.iter().find(|(_, pp)| *pp == path).map(|(n, _)| theme::place_glyph(n)).unwrap_or(Glyph::Folder);
            side_item(ui, &name, path == cur, None, acts, &path, true, g, tint(&path), (i < 9).then_some(i + 1));
        }
        if pins.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Mit + den aktuellen Ordner anheften").size(12.0).color(pal().faint));
            });
        }
        let last: Vec<_> = recent.iter().filter(|p| p.as_path()!=cur && !crate::settings::pinned(pins,p)
            && !places.iter().any(|(_,place)| place==*p) && p.parent().is_some()).take(3).collect();
        if !last.is_empty() {
            section(ui,"Zuletzt besucht");
            for path in last {
                side_item(ui,&crate::places::title(path),false,None,acts,path,false,Glyph::Clock,tint(path),None);
            }
        }
        section(ui, "Orte");
        for (name, path) in places {
            if !crate::settings::pinned(pins,path) {
                side_item(ui, name, path == cur, None, acts, path, false, theme::place_glyph(name), tint(path), None);
            }
        }
        section(ui, "Laufwerke");
        for (di, d) in drives.iter().enumerate() {
            let path = PathBuf::from(&d.root);
            let row_top = ui.cursor().top();
            let label = if d.label.is_empty() { d.root.trim_end_matches('\\').to_string() } else { format!("{} ({})", d.label, d.root.trim_end_matches('\\')) };
            let (text, frac) = if d.total > 0 {
                (format!("{} frei von {}", fmt_bytes_long(d.free), fmt_bytes_long(d.total)), 1.0 - d.free as f32 / d.total as f32)
            } else {
                (String::new(), 0.0)
            };
            let is_cur = cur == path;
            side_item(ui, &label, is_cur, Some((&text, frac)), acts, &path, false, Glyph::Drive, None, None);
            // Pfeile zum Umsortieren, nur beim Darüberfahren (zählt als Teil der Zeile)
            let row = Rect::from_min_size(pos2(ui.max_rect().left(), row_top), vec2(ui.max_rect().width(), 50.0));
            if ui.rect_contains_pointer(row) && drives.len() > 1 {
                for (k, (g, delta)) in [(Glyph::ChevronUp, -1), (Glyph::ChevronDown, 1)].into_iter().enumerate() {
                    let ok = if delta < 0 { di > 0 } else { di + 1 < drives.len() };
                    if !ok { continue; }
                    let r = Rect::from_center_size(pos2(row.right() - 13.0, row.top() + 12.0 + k as f32 * 24.0), vec2(20.0, 20.0));
                    let resp = ui.interact(r, ui.auto_id_with(("drvmv", &d.root, k)), Sense::click())
                        .on_hover_text(if delta < 0 { "Laufwerk nach oben" } else { "Laufwerk nach unten" });
                    let p = ui.painter();
                    if resp.hovered() { p.rect_filled(r, CornerRadius::same(5), if theme::is_dark() { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(18) }); }
                    theme::glyph(p, r.center(), 9.0, g, if resp.hovered() { pal().strong } else { pal().weak });
                    if resp.clicked() { acts.push(SideAct::MoveDrive(d.root.clone(), delta)); }
                }
            }
        }
        ui.add_space(6.0);
        // Unterkante der ganzen Liste, auch des verdeckten Teils
        ui.min_rect().bottom()
    });
    // Geht die Liste unten weiter, läuft sie weich aus, statt mitten in der Schrift abzubrechen
    if aus.inner > aus.inner_rect.bottom() + 1.0 {
        let ton = if theme::neu().is_some() || (theme::polar() && ui.visuals().dark_mode) { pal().side } else if ui.visuals().dark_mode { Color32::from_rgb(0x17, 0x16, 0x19) } else { Color32::from_rgb(0xf4, 0xf0, 0xee) };
        let r = aus.inner_rect.with_min_y(aus.inner_rect.bottom() - 28.0);
        let mut m = egui::Mesh::default();
        for (q, farbe) in [(r.left_top(), Color32::TRANSPARENT), (r.right_top(), Color32::TRANSPARENT), (r.right_bottom(), ton), (r.left_bottom(), ton)] {
            m.colored_vertex(q, farbe);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        ui.painter().add(m);
    }
}

fn section_inline(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title.to_uppercase()).size(10.5).family(egui::FontFamily::Name("semibold".into())).extra_letter_spacing(0.9).color(pal().faint));
}

/// Knöpfe der Aktionsleiste (erscheint unten, sobald etwas markiert ist).
pub enum BarAct {
    Copy,
    Cut,
    Rename,
    CopyPath,
    Delete,
    Clear,
}

fn bar_key() -> egui::Id {
    egui::Id::new("flink_aktionsleiste_rects")
}

fn note_bar_rect(ctx: &egui::Context, r: Rect) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_default::<Vec<(u64, Rect)>>(bar_key());
        v.retain(|(f, _)| *f + 1 >= frame);
        v.push((frame, r));
    });
}

/// Liegt der Punkt auf der Aktionsleiste (des letzten Bildes)?
pub fn on_action_bar(ctx: &egui::Context, p: egui::Pos2) -> bool {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<Vec<(u64, Rect)>>(bar_key()).is_some_and(|v| v.iter().any(|(f, r)| *f + 1 >= frame && r.contains(p))))
}

/// Schwebende Leiste über dem unteren Listenrand. Liegt über der Liste (nichts verrutscht),
/// blendet in 0,14 s ein und ist beim Umbenennen und Aufziehen einer Auswahl weg.
pub fn action_bar(ui: &mut Ui, tab: &Tab) -> Option<BarAct> {
    let show = !tab.sel.is_empty() && tab.rename.is_none() && tab.band.as_ref().is_none_or(|b| !b.active) && !ui.ctx().dragged_id().is_some();
    let id = ui.scope_id().with("aktionsleiste");
    // Sonst trifft der zweite Klick eines Doppelklicks auf eine der unteren Zeilen die eben erschienene Leiste
    let seit_id = id.with("seit");
    let show = if show {
        let jetzt = ui.input(|i| i.time);
        let seit = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(seit_id, || jetzt));
        let rest = ui.ctx().options(|o| o.input_options.max_double_click_delay) - (jetzt - seit);
        if rest > 0.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(rest));
        }
        rest <= 0.0
    } else {
        ui.data_mut(|d| d.remove::<f64>(seit_id));
        false
    };
    let t = ui.ctx().animate_bool_with_time(id, show, crate::theme::dauer(ui.ctx(), 0.14));
    if !show || t <= 0.0 {
        return None;
    }
    // Dem Auswahlrechteck der Liste sagen, wo die Leiste liegt (sonst löscht ein Klick darauf die Auswahl)
    let area = ui.max_rect();
    let p = pal();
    let n = tab.sel.len();
    let font = FontId::proportional(13.0);
    let mut items: Vec<(&str, BarAct, Option<Glyph>, &str)> = vec![
        ("Kopieren", BarAct::Copy, None, "Strg+C"),
        ("Ausschneiden", BarAct::Cut, None, "Strg+X"),
    ];
    if n == 1 {
        items.push(("Umbenennen", BarAct::Rename, None, "F2"));
    }
    items.push(("Pfad", BarAct::CopyPath, None, "Vollständigen Pfad kopieren"));
    items.push(("Löschen", BarAct::Delete, Some(Glyph::Trash), "In den Papierkorb (Entf)"));
    let label = if n == 1 { "1 markiert".to_string() } else { format!("{n} markiert") };
    let measure = |s: &str, f: &FontId| ui.painter().layout_no_wrap(s.to_string(), f.clone(), Color32::WHITE).size().x;
    let label_font = theme::semibold(13.0);
    let chip_w = measure(&label, &label_font) + 20.0;
    let widths: Vec<f32> = items.iter().map(|(s, _, g, _)| measure(s, &font) + 22.0 + if g.is_some() { 18.0 } else { 0.0 }).collect();
    let h = 40.0;
    let w = 6.0 + chip_w + 10.0 + widths.iter().sum::<f32>() + 4.0 + 30.0 + 6.0;
    if area.width() < w + 24.0 {
        return None;
    }
    let lift = (1.0 - t) * 8.0;
    let rect = Rect::from_center_size(pos2(area.center().x, area.bottom() - 16.0 - h / 2.0 + lift), vec2(w, h));
    note_bar_rect(ui.ctx(), rect.expand(4.0));
    let mut painter = ui.painter().clone();
    painter.set_opacity(t);
    let shadow = egui::epaint::Shadow { offset: [0, 8], blur: 22, spread: 0, color: Color32::from_black_alpha(if theme::is_dark() { 120 } else { 45 }) };
    painter.add(shadow.as_shape(rect, CornerRadius::same(13)));
    painter.rect(rect, CornerRadius::same(13), p.raised, Stroke::new(1.0, p.line), StrokeKind::Inside);
    // Fläche selbst schluckt Klicks, damit nichts in der Liste darunter ankommt
    let _ = ui.interact(rect, id.with("flaeche"), Sense::click());

    let mut x = rect.left() + 6.0;
    let inner_h = h - 12.0;
    let chip = Rect::from_min_size(pos2(x, rect.center().y - inner_h / 2.0), vec2(chip_w, inner_h));
    painter.rect_filled(chip, CornerRadius::same(8), accent_a(40));
    painter.text(chip.center(), Align2::CENTER_CENTER, &label, label_font, theme::accent_text());
    x += chip_w + 5.0;
    painter.vline(x, (rect.top() + 11.0)..=(rect.bottom() - 11.0), Stroke::new(1.0, p.line));
    x += 5.0;
    let mut out = None;
    for (i, (text, act, g, tip)) in items.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.center().y - inner_h / 2.0), vec2(widths[i], inner_h));
        let resp = ui.interact(r, id.with(i), Sense::click()).on_hover_text(tip);
        let danger = matches!(act, BarAct::Delete);
        let hov = theme::hover_t(ui.ctx(), id.with(("h", i)), resp.hovered());
        if hov > 0.0 {
            painter.rect_filled(r, CornerRadius::same(8), theme::fade(if danger { theme::danger().gamma_multiply(0.22) } else { p.hover }, hov));
        }
        let col = if danger && resp.hovered() { theme::danger() } else { p.text };
        let mut tx = r.left() + 11.0;
        if let Some(g) = g {
            theme::glyph(&painter, pos2(tx + 7.0, r.center().y), 14.0, g, col);
            tx += 18.0;
        }
        painter.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, text, font.clone(), col);
        if resp.clicked() {
            out = Some(act);
        }
        x += widths[i];
    }
    // Auswahl aufheben
    let r = Rect::from_center_size(pos2(rect.right() - 6.0 - 15.0, rect.center().y), vec2(28.0, inner_h));
    let resp = ui.interact(r, id.with("weg"), Sense::click()).on_hover_text("Auswahl aufheben (Esc)");
    if resp.hovered() {
        painter.rect_filled(r, CornerRadius::same(8), p.hover);
    }
    theme::glyph(&painter, r.center(), 12.0, Glyph::Close, if resp.hovered() { p.strong } else { p.weak });
    if resp.clicked() {
        out = Some(BarAct::Clear);
    }
    out
}
