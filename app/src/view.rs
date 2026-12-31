//! Zeichnen der Dateiliste: Detailansicht und Kacheln, virtuell (nur sichtbare Zeilen).

use crate::icons::{self, Icons};
use crate::settings::ViewMode;
use crate::sys;
use crate::tab::{Band, Tab};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
};
use flink_core::{Entry, SortKey, SortSpec, Status};
use std::collections::HashSet;
use std::path::PathBuf;

pub use crate::theme::accent;
static COMPACT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Zeilenhöhe der Listen (Kompaktmodus: enger).
pub fn row_h() -> f32 {
    if COMPACT.load(std::sync::atomic::Ordering::Relaxed) { 23.0 } else { 29.0 }
}

pub fn set_compact(on: bool) {
    COMPACT.store(on, std::sync::atomic::Ordering::Relaxed);
}
const HEADER_H: f32 = 28.0;
const SIDE_SPACE: f32 = 36.0;
const BOTTOM_SPACE: f32 = 28.0;

pub enum Act {
    Navigate(PathBuf),
    NewTab(PathBuf),
    OpenFile(PathBuf),
    CommitRename(String, String),
    /// Echtes Windows-Rechtsklickmenü (Paket 6). `background`: freie Fläche.
    ShellMenu { background: bool, at: Option<Pos2> },
    /// Auswahl herausziehen (OLE, Paket 6).
    StartDrag,
}

/// Nimmt dieser Eintrag Ablagen an? Ordner, Archive, Programme, Verknüpfungen (wie im Explorer).
fn accepts_drop(row: &Row) -> bool {
    row.e.is_dir() || matches!(row.ext.to_ascii_lowercase().as_str(), "zip" | "exe" | "lnk" | "bat" | "cmd" | "com")
}

/// OneDrive-Status als kleines Zeichen (Wolke / Haken).
fn paint_cloud_badge(p: &egui::Painter, center: Pos2, state: flink_shell::cloud::CloudState) {
    use flink_shell::cloud::CloudState;
    let green = Color32::from_rgb(70, 180, 95);
    match state {
        CloudState::None => {}
        CloudState::OnlineOnly => {
            p.text(center, Align2::CENTER_CENTER, "\u{2601}", FontId::proportional(14.0), Color32::from_rgb(110, 165, 255));
        }
        CloudState::Local => {
            p.circle_stroke(center, 5.5, Stroke::new(1.3, green));
            p.text(center + vec2(0.0, 0.5), Align2::CENTER_CENTER, "\u{2713}", FontId::proportional(9.0), green);
        }
        CloudState::Pinned => {
            p.circle_filled(center, 6.0, green);
            p.text(center + vec2(0.0, 0.5), Align2::CENTER_CENTER, "\u{2713}", FontId::proportional(9.0), Color32::WHITE);
        }
    }
}

pub struct ListCtx<'a> {
    pub show_hidden: bool,
    pub widths: &'a mut [f32; 4],
    pub mode: ViewMode,
    pub icons: &'a mut Icons,
    pub sizes: &'a crate::dirsize::DirSizes,
    /// Git-Markierungen der Einträge (nur in Git-Projekten).
    pub git: Option<&'a crate::gitstat::DirMarks>,
    /// Ausgeschnittene Pfade (klein geschrieben): werden blass gezeichnet.
    pub cut: &'a HashSet<String>,
    pub colors: &'a crate::foldercolor::FolderColors,
    /// Farbauswahl ist offen: keine Ordner-Infokarte darüberlegen.
    pub picking: bool,
}

impl ListCtx<'_> {
    fn is_cut(&self, dir: &std::path::Path, name: &str) -> bool {
        !self.cut.is_empty() && self.cut.contains(&dir.join(name).to_string_lossy().to_lowercase())
    }
}

struct Row {
    pos: usize,
    name: String,
    ext: String,
    e: Entry,
}

fn tile_dims(mode: ViewMode) -> (f32, f32) {
    match mode {
        ViewMode::TilesLarge => (118.0, 118.0),
        _ => (230.0, 48.0),
    }
}

pub fn type_name(ext: &str, is_dir: bool) -> String {
    if is_dir {
        return "Ordner".into();
    }
    if ext.is_empty() {
        return "Datei".into();
    }
    let e = ext.to_lowercase();
    let known = match e.as_str() {
        "txt" => "Textdokument",
        "md" => "Markdown-Datei",
        "pdf" => "PDF-Dokument",
        "doc" | "docx" => "Word-Dokument",
        "xls" | "xlsx" => "Excel-Tabelle",
        "ppt" | "pptx" => "PowerPoint-Folien",
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" => {
            return format!("{}-Bild", e.to_uppercase());
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => {
            return format!("{}-Audio", e.to_uppercase());
        }
        "mp4" | "mkv" | "avi" | "mov" | "webm" => {
            return format!("{}-Video", e.to_uppercase());
        }
        "zip" | "7z" | "rar" | "tar" | "gz" => {
            return format!("{}-Archiv", e.to_uppercase());
        }
        "exe" => "Anwendung",
        "dll" => "Anwendungserweiterung",
        "lnk" => "Verknüpfung",
        "json" => "JSON-Datei",
        _ => "",
    };
    if known.is_empty() {
        format!("{}-Datei", e.to_uppercase())
    } else {
        known.to_string()
    }
}

pub fn fmt_size(bytes: u64) -> String {
    let kb = bytes.div_ceil(1024);
    let s = kb.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    format!("{out} KB")
}

pub fn fmt_bytes_long(bytes: u64) -> String {
    const U: [&str; 5] = ["Bytes", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} Bytes")
    } else {
        format!("{:.1} {}", v, U[i]).replace('.', ",")
    }
}

/// Farbe je Dateiart (Punkt in der Typ-Spalte, Band im Ersatzsymbol). Bewusst weg von Orange
/// (Auswahl) und Rot (Fehler).
pub fn category_color(ext: &str) -> Color32 {
    match ext.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" => Color32::from_rgb(38, 166, 154),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => Color32::from_rgb(236, 64, 122),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => Color32::from_rgb(142, 92, 214),
        "zip" | "7z" | "rar" | "tar" | "gz" => Color32::from_rgb(201, 168, 64),
        "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "java" | "cs" | "lua" | "luau" | "go" | "html" | "css" | "json" | "toml" | "cmd" | "ps1" | "bat" => {
            Color32::from_rgb(102, 187, 106)
        }
        "doc" | "docx" | "pdf" | "txt" | "md" | "xls" | "xlsx" | "ppt" | "pptx" => Color32::from_rgb(66, 133, 244),
        "exe" | "msi" | "dll" | "lnk" | "appx" | "msix" => Color32::from_rgb(34, 184, 207),
        _ => Color32::from_rgb(130, 140, 155),
    }
}

/// Einfaches Symbol (echte Windows-Symbole kommen in Paket 5).
pub fn draw_icon(p: &egui::Painter, center: Pos2, size: f32, is_dir: bool, ext: &str, dim: bool) {
    let a = if dim { 150 } else { 255 };
    if is_dir {
        let w = size;
        let h = size * 0.78;
        let r = Rect::from_center_size(center + vec2(0.0, size * 0.04), vec2(w, h));
        let col = Color32::from_rgba_unmultiplied(244, 190, 70, a);
        let back = Color32::from_rgba_unmultiplied(214, 152, 40, a);
        let tab = Rect::from_min_size(r.min, vec2(w * 0.42, h * 0.22));
        p.rect_filled(tab, CornerRadius::same((size * 0.08) as u8), back);
        let body = Rect::from_min_max(pos2(r.min.x, r.min.y + h * 0.14), r.max);
        p.rect_filled(body, CornerRadius::same((size * 0.1).max(2.0) as u8), col);
    } else {
        let w = size * 0.74;
        let h = size;
        let r = Rect::from_center_size(center, vec2(w, h));
        let base = category_color(ext);
        let page = Color32::from_rgba_unmultiplied(236, 239, 244, a);
        p.rect_filled(r, CornerRadius::same((size * 0.1).max(2.0) as u8), page);
        let band = Rect::from_min_max(pos2(r.min.x, r.max.y - h * 0.3), r.max);
        p.rect_filled(
            band,
            CornerRadius { nw: 0, ne: 0, sw: (size * 0.1).max(2.0) as u8, se: (size * 0.1).max(2.0) as u8 },
            Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a),
        );
        if size >= 40.0 && !ext.is_empty() {
            let t: String = ext.chars().take(4).collect::<String>().to_uppercase();
            p.text(band.center(), Align2::CENTER_CENTER, t, FontId::proportional(size * 0.2), Color32::WHITE);
        }
    }
}

/// Echtes Symbol (oder Miniatur) zeichnen; bis es geladen ist, kommt das gezeichnete Ersatzsymbol.
fn paint_icon(ui: &Ui, icons: &mut Icons, dir: &std::path::Path, row: &Row, center: Pos2, size: f32, thumb: bool, cut: bool, color: u8) {
    let is_dir = row.e.is_dir();
    let dim = row.e.is_hidden() || cut;
    let tint = if cut { Color32::from_white_alpha(90) } else if dim { Color32::from_white_alpha(150) } else { Color32::WHITE };
    let p = ui.painter();
    if thumb && !is_dir && icons::has_thumb(&row.ext) {
        let path = dir.join(&row.name);
        let px = ((size + 14.0) * ui.ctx().pixels_per_point()).ceil().clamp(48.0, 256.0) as i32;
        if let Some(t) = icons.get_thumb(&path, row.e.modified, px) {
            let sz = t.size_vec2();
            let boxs = vec2(size + 14.0, size + 4.0);
            let k = (boxs.x / sz.x).min(boxs.y / sz.y);
            let r = Rect::from_center_size(center, sz * k);
            p.rect_filled(r.translate(vec2(0.0, 1.5)).expand(1.0), CornerRadius::same(6), Color32::from_black_alpha(if crate::theme::is_dark() { 90 } else { 18 }));
            p.add(egui::Shape::Rect(egui::epaint::RectShape::filled(r, CornerRadius::same(5), tint).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)))));
            return;
        }
    }
    let tex = if is_dir && color != 0 {
        icons.get_folder(color, size)
    } else if !is_dir && icons::per_file_icon(&row.ext) {
        icons.get_file(&dir.join(&row.name), size)
    } else {
        icons.get_type(&row.ext, is_dir, size)
    };
    match tex {
        Some(t) => {
            let r = Rect::from_center_size(center, vec2(size, size));
            p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
        }
        None => draw_icon(p, center, size, is_dir, &row.ext, dim),
    }
}

/// Zelltext, der nicht passt, endet mit "…" statt mitten im Buchstaben abgeschnitten zu werden.
fn cell_text(p: &egui::Painter, cell: Rect, pos_x: f32, text: &str, color: Color32, align_right: bool) {
    let clipped = p.with_clip_rect(cell);
    let font = FontId::proportional(14.0);
    let max_w = if align_right { cell.width() - 8.0 } else { cell.right() - pos_x - 6.0 };
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(8.0));
    let g = p.layout_job(job);
    let y = cell.center().y - g.size().y / 2.0;
    let x = if align_right { cell.right() - 8.0 - g.size().x } else { pos_x };
    clipped.galley(pos2(x, y), g, color);
}

/// Spaltenbreiten für die Anzeige: Ist die Hälfte zu schmal, wird zuerst "Name" schmaler,
/// dann Datum und Typ, damit alle vier Spalten sichtbar bleiben. Gespeichert bleiben die Wunschbreiten.
fn fit_widths(w: &[f32; 4], avail: f32) -> [f32; 4] {
    let mut min: [f32; 4] = [140.0, 112.0, 72.0, 64.0];
    let mut out = *w;
    let target = (avail - SIDE_SPACE).max(0.0);
    // Zu schmal (zwei Bereiche): lieber eine Spalte weglassen als alle abschneiden, erst Typ, dann Datum
    for i in [2, 1] {
        if min.iter().sum::<f32>() > target {
            (min[i], out[i]) = (0.0, 0.0);
        }
    }
    let mut over = out.iter().sum::<f32>() - target;
    for i in [0usize, 1, 2, 3] {
        if over <= 0.0 {
            break;
        }
        let can = (out[i] - min[i]).max(0.0);
        let take = can.min(over);
        out[i] -= take;
        over -= take;
    }
    // Auch bei sehr schmalen Fenstern bleibt rechts ein freier Streifen.
    if over > 0.0 {
        let scale = target / out.iter().sum::<f32>();
        out.iter_mut().for_each(|width| *width *= scale);
    }
    out
}

fn click_select(tab: &mut Tab, pos: usize, name: &str, mods: egui::Modifiers, show_hidden: bool) {
    if mods.shift {
        tab.move_focus(pos, true, false, show_hidden);
    } else if mods.command {
        if !tab.sel.remove(name) {
            tab.sel.insert(name.to_string());
        }
        tab.anchor = Some(name.to_string());
        tab.focus = Some(name.to_string());
    } else {
        tab.sel.clear();
        tab.sel.insert(name.to_string());
        tab.anchor = Some(name.to_string());
        tab.focus = Some(name.to_string());
    }
}

/// Eine Zeile / Kachel: Klicks, Kontextmenü, Umbenennen.
#[allow(clippy::too_many_arguments)]
fn row_interaction(
    ui: &mut Ui,
    tab: &mut Tab,
    cx: &ListCtx,
    acts: &mut Vec<Act>,
    row: &Row,
    rect: Rect,
    name_rect: Rect,
    suppress: bool,
    clicked_any: &mut bool,
) {
    let id = ui.scope_id().with(("row", row.pos));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let dir_path = tab.path().join(&row.name);
    let renaming = tab.rename.as_ref().is_some_and(|r| r.orig == row.name);
    // Ziehen & Ablegen (Paket 6): Ablage-Zone, Hervorhebung beim Darüberziehen
    let target = dir_path.to_string_lossy().into_owned();
    if accepts_drop(row) {
        crate::shellhost::add_zone(rect.intersect(ui.clip_rect()), target.clone(), 2);
        if crate::shellhost::is_hover(&target) {
            crate::theme::drop_bg(ui.painter(), rect);
        }
    }
    if tab.focus.as_deref() == Some(row.name.as_str()) {
        crate::shellhost::set_focus_rect(tab.path(), rect);
    }
    if !suppress && !renaming && resp.dragged_by(egui::PointerButton::Primary) {
        let moved = ui.input(|i| match (i.pointer.press_origin(), i.pointer.latest_pos()) {
            (Some(a), Some(b)) => (a - b).length() > 6.0,
            _ => false,
        });
        if moved && !crate::shellhost::busy() && tab.band.as_ref().is_none_or(|b| !b.active) {
            if !tab.sel.contains(&row.name) {
                tab.sel.clear();
                tab.sel.insert(row.name.clone());
                tab.anchor = Some(row.name.clone());
                tab.focus = Some(row.name.clone());
            }
            *clicked_any = true;
            acts.push(Act::StartDrag);
        }
    }
    if !suppress && !renaming {
        if resp.clicked() {
            let mods = ui.input(|i| i.modifiers);
            click_select(tab, row.pos, &row.name, mods, cx.show_hidden);
            *clicked_any = true;
        }
        if resp.double_clicked() {
            *clicked_any = true;
            if row.e.is_dir() {
                acts.push(Act::Navigate(dir_path.clone()));
            } else {
                acts.push(Act::OpenFile(dir_path.clone()));
            }
        }
        if resp.middle_clicked() && row.e.is_dir() {
            acts.push(Act::NewTab(dir_path.clone()));
        }
    }
    if resp.secondary_clicked() {
        if !tab.sel.contains(&row.name) {
            tab.sel.clear();
            tab.sel.insert(row.name.clone());
            tab.anchor = Some(row.name.clone());
            tab.focus = Some(row.name.clone());
        }
        *clicked_any = true;
        // Echtes Windows-Menü (mit Einträgen von 7-Zip, VS Code …) – läuft nach diesem Bild
        acts.push(Act::ShellMenu { background: false, at: resp.interact_pointer_pos() });
    }

    // Ordner: Größe sofort beim Drüberfahren (wird bei Bedarf vorgezogen und gerechnet)
    if row.e.is_dir() && !renaming && !suppress && !cx.picking && resp.hovered() {
        cx.sizes.hover(&dir_path);
        let info = cx.sizes.get(&dir_path);
        let modified = row.e.modified;
        let _ = resp.on_hover_ui(|ui| folder_tip(ui, &row.name, info, modified));
    }

    if renaming {
        rename_edit(ui, tab, acts, name_rect, &row.name);
    }
}

/// 12.345 statt 12345.
pub fn fmt_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

fn folder_tip(ui: &mut Ui, name: &str, info: Option<crate::dirsize::Info>, modified: u64) {
    let pal = crate::theme::pal();
    ui.set_min_width(190.0);
    ui.label(egui::RichText::new(name).font(crate::theme::semibold(13.5)).color(pal.strong));
    ui.add_space(2.0);
    match info {
        Some(i) => {
            let big = if i.done { fmt_bytes_long(i.bytes) } else { format!("{} …", fmt_bytes_long(i.bytes)) };
            ui.label(egui::RichText::new(big).font(crate::theme::semibold(19.0)).color(if i.done { crate::theme::accent_text() } else { pal.weak }));
            ui.label(egui::RichText::new(format!("{} Dateien  ·  {} Ordner", fmt_count(i.files), fmt_count(i.dirs))).size(12.0).color(pal.weak));
            if !i.done {
                ui.label(egui::RichText::new("wird noch gezählt").size(11.5).color(pal.faint));
            }
        }
        None => {
            ui.label(egui::RichText::new("Größe wird berechnet …").size(13.0).color(pal.weak));
        }
    }
    ui.label(egui::RichText::new(format!("Geändert {}", sys::fmt_filetime_rel(modified))).size(11.5).color(pal.faint));
}

/// Größter Eintrag der Ansicht (Dateien und schon bekannte Ordner); gemerkt, bis sich etwas ändert.
fn bar_max(tab: &mut Tab, cx: &ListCtx) -> u64 {
    let key = tab.folder.revision().wrapping_mul(31).wrapping_add(cx.sizes.revision()).wrapping_mul(31).wrapping_add(tab.view(cx.show_hidden).len() as u64);
    if tab.bar_max.0 == key {
        return tab.bar_max.1;
    }
    let l = tab.folder.listing();
    let mut max = 0u64;
    let mut dirs = Vec::new();
    for &i in tab.view(cx.show_hidden) {
        let e = l.entry(i);
        if e.is_dir() {
            dirs.push(tab.path().join(l.name(i)));
        } else {
            max = max.max(e.size);
        }
    }
    for i in cx.sizes.get_many(dirs.iter().map(|p| p.as_path())).into_iter().flatten() {
        max = max.max(i.bytes);
    }
    tab.bar_max = (key, max);
    max
}

fn rename_edit(ui: &mut Ui, tab: &mut Tab, acts: &mut Vec<Act>, rect: Rect, orig: &str) {
    tab.rename_gezeichnet = true;
    let Some(ren) = tab.rename.as_mut() else { return };
    let id = ui.scope_id().with("rename_edit");
    let mut te = egui::TextEdit::singleline(&mut ren.text).id(id).desired_width(rect.width()).margin(vec2(4.0, 2.0));
    te = te.font(FontId::proportional(14.0));
    let out = te.show(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect)));
    let resp = out.response;
    let erstes_bild = ren.first;
    if ren.first {
        ren.first = false;
        resp.request_focus();
        let stem = if orig.rfind('.').is_some_and(|i| i > 0) { orig.rfind('.').unwrap() } else { orig.len() };
        let chars = orig[..stem].chars().count();
        let mut st = out.state;
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(chars),
        )));
        st.store(ui.ctx(), id);
    }
    let esc = ui.input(|i| i.key_pressed(Key::Escape));
    if esc {
        tab.rename = None;
    // Ohne Fokus abschließen: Nach Tab-Wechsel oder Befehlsfeld meldet egui den Verlust nie
    } else if resp.lost_focus() || (!erstes_bild && !resp.has_focus()) {
        let ren = tab.rename.take().unwrap();
        if ren.text != ren.orig && !ren.text.trim().is_empty() {
            acts.push(Act::CommitRename(ren.orig, ren.text));
        }
    }
}

fn details_header(ui: &mut Ui, tab: &mut Tab, cx: &mut ListCtx, fitted: [f32; 4]) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, HEADER_H), Sense::hover());
    let p = ui.painter();
    let v = ui.visuals().clone();
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, crate::theme::pal().line));
    let labels = ["Name", "Änderungsdatum", "Typ", "Größe"];
    let keys = [SortKey::Name, SortKey::Modified, SortKey::Type, SortKey::Size];
    let mut x = rect.left();
    for i in 0..4 {
        let cw = fitted[i];
        let col = Rect::from_min_size(pos2(x, rect.top()), vec2(cw, HEADER_H));
        let id = ui.scope_id().with(("hdr", i));
        let resp = ui.interact(Rect::from_min_max(col.min, pos2(col.max.x - 6.0, col.max.y)), id, Sense::click());
        let hovered = resp.hovered();
        let ht = crate::theme::hover_t(ui.ctx(), id.with("h"), hovered);
        if ht > 0.0 {
            p.rect_filled(col.shrink2(vec2(2.0, 3.0)), CornerRadius::same(6), crate::theme::fade(crate::theme::pal().hover, ht * 1.5));
        }
        let label = labels[i];
        let sorted = tab.sort.key == keys[i];
        let right = i == 3;
        let c = if right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
        let tx = if right { col.right() - 12.0 } else { col.left() + if i == 0 { 34.0 } else { 10.0 } };
        let pl = crate::theme::pal();
        let font = if sorted { crate::theme::semibold(12.5) } else { FontId::proportional(12.5) };
        let r = p.with_clip_rect(col).text(pos2(tx, col.center().y), c, label, font, if sorted { pl.text } else { pl.weak });
        if sorted {
            let gx = if right { r.left() - 9.0 } else { r.right() + 9.0 };
            crate::theme::glyph(&p.with_clip_rect(col), pos2(gx, col.center().y), 8.0,
                if tab.sort.descending { crate::theme::Glyph::ChevronDown } else { crate::theme::Glyph::ChevronUp }, crate::theme::accent());
        }
        let stale = sorted && keys[i] == SortKey::Size && tab.size_stale;
        if stale {
            p.with_clip_rect(col).circle_filled(pos2(r.left() - 20.0, col.center().y), 3.0, crate::theme::accent());
        }
        let resp = if stale { resp.on_hover_text("Neue Ordnergrößen fertig. Klicken sortiert sie ein.") } else { resp };
        if stale && resp.clicked() {
            tab.size_settling = true;
        } else if resp.clicked() {
            let desc = if tab.sort.key == keys[i] {
                !tab.sort.descending
            } else {
                matches!(keys[i], SortKey::Modified | SortKey::Size)
            };
            tab.set_sort(SortSpec::new(keys[i], desc));
        }
        // Griff zum Verändern der Breite
        let grip = Rect::from_min_max(pos2(col.max.x - 6.0, col.min.y), pos2(col.max.x + 3.0, col.max.y));
        let gresp = ui.interact(grip, ui.scope_id().with(("grip", i)), Sense::click_and_drag());
        if gresp.hovered() || gresp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            p.line_segment([pos2(col.max.x, col.min.y + 4.0), pos2(col.max.x, col.max.y - 4.0)], Stroke::new(2.0, accent()));
        } else {
            let _ = &v;
            p.line_segment(
                [pos2(col.max.x, col.min.y + 9.0), pos2(col.max.x, col.max.y - 9.0)],
                Stroke::new(1.0, crate::theme::pal().line),
            );
        }
        // Ein bloßer Klick zählt auch als Ziehen und speicherte die gestauchte Breite
        if gresp.dragged() && gresp.drag_delta().x != 0.0 {
            // von der angezeigten Breite aus, sonst reagiert eine gestauchte Spalte erst spät
            cx.widths[i] = (cw + gresp.drag_delta().x).clamp(50.0, 900.0);
        }
        x += cw;
    }
}

fn row_for(tab: &Tab, pos: usize, show_hidden: bool) -> Option<Row> {
    let i = *tab.view(show_hidden).get(pos)?;
    let l = tab.folder.listing();
    Some(Row { pos, name: l.name(i).to_string(), ext: l.ext(i).to_string(), e: *l.entry(i) })
}

pub fn list_ui(ui: &mut Ui, tab: &mut Tab, cx: &mut ListCtx, acts: &mut Vec<Act>) {
    let details = cx.mode == ViewMode::Details;
    let avail_w = ui.available_width();
    let widths = fit_widths(cx.widths, avail_w);
    let details_width = widths.iter().sum::<f32>();
    if details {
        details_header(ui, tab, cx, widths);
    }
    // Maus in der Liste oder Taste gedrückt: ab jetzt darf sich nichts mehr von selbst verschieben.
    if tab.size_settling {
        let list = ui.available_rect_before_wrap();
        if ui.input(|i| {
            i.pointer.hover_pos().is_some_and(|m| list.contains(m)) || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        }) {
            tab.size_settling = false;
        }
    }
    let n = tab.view(cx.show_hidden).len();
    let (tw, th) = tile_dims(cx.mode);
    let cols = if details { 1 } else { ((avail_w - 14.0) / (tw + 4.0)).floor().max(1.0) as usize };
    tab.cols = cols;
    let line_h = if details { row_h() } else { th + 4.0 };
    let nrows = n.div_ceil(cols);

    // gewünschte Scrollposition
    let mut want = tab.want_offset.take();
    if let Some(pos) = tab.pending_visible.take() {
        let top = (pos / cols) as f32 * line_h;
        let bottom = top + line_h;
        if top < tab.scroll_off {
            want = Some(top);
        } else if bottom > tab.scroll_off + tab.viewport_h {
            want = Some(bottom - tab.viewport_h);
        }
    }

    let frame = ui.ctx().cumulative_frame_nr();
    let suppress = tab.band.as_ref().is_some_and(|b| b.active) || tab.band_end_frame.is_some_and(|f| f + 1 >= frame);
    let mut clicked_any = false;
    let show_hidden = cx.show_hidden;
    let accent_fill = crate::theme::accent_a(if crate::theme::is_dark() { 44 } else { 50 });

    let bg_rect = ui.available_rect_before_wrap();
    let bg = ui.interact(bg_rect, ui.scope_id().with("list_bg"), Sense::click());
    let maximized = ui.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true));
    let bottom_space = if maximized { 0.0 } else { BOTTOM_SPACE.min(bg_rect.height() * 0.25) };
    let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("list_scroll");
    if bottom_space > 0.0 {
        sa = sa.max_height((bg_rect.height() - bottom_space).max(1.0));
    }
    if let Some(o) = want {
        sa = sa.vertical_scroll_offset(o.max(0.0));
    }
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let dirp = tab.path().to_path_buf();
    // Ablegen auf freie Fläche = in diesen Ordner; OneDrive-Ordner einmal pro Ordner erkennen
    crate::shellhost::add_zone(bg_rect, dirp.to_string_lossy(), 1);
    let in_cloud = crate::shellui::in_cloud_root(&dirp);
    let bar_max = if details { bar_max(tab, cx) } else { 0 };
    let el = reveal_elapsed(ui, &dirp);
    let glass = crate::grund::an();
    tab.rename_gezeichnet = false;
    let out = sa.show_rows(ui, line_h, nrows, |ui, range| {
        let vis = ui.visuals().clone();
        let first = range.start;
        for r in range {
            if glass {
                // Glas lässt sich nicht mit einer Farbe zudecken: hier blenden die Zeilen selbst ein
                ui.set_opacity(reveal_t(el, r - first));
            }
            if details {
                let Some(row) = row_for(tab, r, show_hidden) else { continue };
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h()), Sense::hover());
                let rect = Rect::from_min_size(rect.min, vec2(details_width, row_h()));
                let selected = tab.sel.contains(&row.name);
                let hovered = ui.rect_contains_pointer(rect) && !suppress;
                {
                    let p = ui.painter();
                    let inner = rect.shrink2(vec2(2.0, 1.0));
                    let focused = tab.focus.as_deref() == Some(row.name.as_str());
                    if selected {
                        if crate::theme::look() == 0 {
                            p.rect_filled(inner, CornerRadius::same(7), accent_fill);
                            p.rect_filled(Rect::from_min_size(pos2(inner.left(), inner.top() + 6.0), vec2(3.0, inner.height() - 12.0)), CornerRadius::same(2), accent());
                        } else {
                            crate::theme::paint_selection(p, inner, 0.0);
                        }
                    } else if hovered {
                        p.rect_filled(inner, CornerRadius::same(7), if vis.dark_mode { Color32::from_white_alpha(10) } else { Color32::from_black_alpha(9) });
                    }
                    if focused && !selected {
                        p.rect_stroke(inner, CornerRadius::same(7), Stroke::new(1.0, crate::theme::accent_a(150)), StrokeKind::Inside);
                    }
                }
                let (cut, color) = (cx.is_cut(&dirp, &row.name), if row.e.is_dir() { cx.colors.get(&dirp.join(&row.name)) } else { 0 });
                paint_icon(ui, cx.icons, &dirp, &row, pos2(rect.left() + 16.0, rect.center().y), 16.0, false, cut, color);
                let mut x = rect.left();
                let w = widths;
                let text_col = if cut { crate::theme::fade(vis.text_color(), 0.45) } else { vis.text_color() };
                let weak = if cut { crate::theme::fade(vis.weak_text_color(), 0.45) } else { vis.weak_text_color() };
                let name_cell = Rect::from_min_size(pos2(x, rect.top()), vec2(w[0], row_h()));
                let renaming = tab.rename.as_ref().is_some_and(|rn| rn.orig == row.name);
                if !renaming {
                    cell_text(ui.painter(), name_cell, x + 32.0, &row.name, if selected && !cut { crate::theme::pal().strong } else { text_col }, false);
                    let cs = flink_shell::cloud::state(row.e.attrs, in_cloud);
                    paint_cloud_badge(ui.painter(), pos2(name_cell.right() - 12.0, rect.center().y), cs);
                    // Git: Buchstabe bei Dateien, Punkt bei Ordnern mit Änderungen darin
                    if let Some(m) = cx.git.and_then(|g| g.marks.get(&row.name.to_lowercase())) {
                        let at = pos2(name_cell.right() - if cs == flink_shell::cloud::CloudState::None { 14.0 } else { 30.0 }, rect.center().y);
                        if row.e.is_dir() {
                            ui.painter().circle_filled(at, 3.5, m.color());
                        } else {
                            ui.painter().text(at, Align2::CENTER_CENTER, m.letter(), crate::theme::semibold(11.5), m.color());
                        }
                    }
                }
                x += w[0];
                let c1 = Rect::from_min_size(pos2(x, rect.top()), vec2(w[1], row_h()));
                cell_text(ui.painter(), c1, x + 10.0, &sys::fmt_filetime_rel(row.e.modified), weak, false);
                x += w[1];
                let c2 = Rect::from_min_size(pos2(x, rect.top()), vec2(w[2], row_h()));
                if row.e.is_dir() {
                    cell_text(ui.painter(), c2, x + 10.0, &type_name(&row.ext, true), weak, false);
                } else {
                    // Farbpunkt je Dateiart
                    if c2.width() > 40.0 {
                        ui.painter().circle_filled(pos2(x + 14.0, rect.center().y), 3.5, category_color(&row.ext));
                    }
                    cell_text(ui.painter(), c2, x + 24.0, &type_name(&row.ext, false), weak, false);
                }
                x += w[2];
                let c3 = Rect::from_min_size(pos2(x, rect.top()), vec2(w[3], row_h()));
                let (bytes, partial) = if row.e.is_dir() {
                    match cx.sizes.get(&dirp.join(&row.name)) {
                        Some(i) => (Some(i.bytes), !i.done),
                        None => (None, false),
                    }
                } else {
                    (Some(row.e.size), false)
                };
                if let Some(b) = bytes {
                    // Größenbalken: Anteil am größten Eintrag dieses Ordners
                    if bar_max > 0 && b > 0 && c3.width() > 50.0 {
                        let frac = (b as f32 / bar_max as f32).clamp(0.03, 1.0);
                        let len = (c3.width() - 8.0) * frac;
                        let bar = Rect::from_min_max(pos2(c3.right() - 2.0 - len, rect.top() + 5.0), pos2(c3.right() - 2.0, rect.bottom() - 5.0));
                        let col = if row.e.is_dir() { crate::theme::accent_a(if partial { 20 } else { 46 }) } else { crate::theme::fade(weak, 0.14) };
                        ui.painter().rect_filled(bar, CornerRadius::same(5), col);
                    }
                    let shown = if row.e.is_dir() { fmt_bytes_long(b) } else { fmt_size(b) };
                    let t = if partial { format!("{shown} …") } else { shown };
                    let col = if partial { crate::theme::pal().faint } else { crate::theme::num_color(if row.e.is_dir() { text_col } else { weak }) };
                    cell_text(ui.painter(), c3, x, &t, col, true);
                }
                let name_edit = Rect::from_min_size(pos2(rect.left() + 28.0, rect.top() + 1.0), vec2((w[0] - 32.0).max(80.0), row_h() - 2.0));
                row_interaction(ui, tab, cx, acts, &row, rect, name_edit, suppress, &mut clicked_any);
            } else {
                // eine Reihe Kacheln
                let (rrect, _) = ui.allocate_exact_size(vec2(ui.available_width(), line_h), Sense::hover());
                for c in 0..cols {
                    let pos = r * cols + c;
                    let Some(row) = row_for(tab, pos, show_hidden) else { break };
                    let rect = Rect::from_min_size(pos2(rrect.left() + 4.0 + c as f32 * (tw + 4.0), rrect.top() + 2.0), vec2(tw, th));
                    let selected = tab.sel.contains(&row.name);
                    let hovered = ui.rect_contains_pointer(rect) && !suppress;
                    let renaming = tab.rename.as_ref().is_some_and(|rn| rn.orig == row.name);
                    {
                        let p = ui.painter();
                        if selected {
                            p.rect_filled(rect, CornerRadius::same(10), accent_fill);
                            p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, crate::theme::accent_a(170)), StrokeKind::Inside);
                        } else if hovered {
                            p.rect_filled(rect, CornerRadius::same(10), if vis.dark_mode { Color32::from_white_alpha(10) } else { Color32::from_black_alpha(9) });
                        } else if tab.focus.as_deref() == Some(row.name.as_str()) {
                            p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, crate::theme::accent_a(150)), StrokeKind::Inside);
                        }
                    }
                    let (cut, color) = (cx.is_cut(&dirp, &row.name), if row.e.is_dir() { cx.colors.get(&dirp.join(&row.name)) } else { 0 });
                    let text_col = if cut { crate::theme::fade(vis.text_color(), 0.45) } else { vis.text_color() };
                    let weak = if cut { crate::theme::fade(vis.weak_text_color(), 0.45) } else { vis.weak_text_color() };
                    let name_edit;
                    if cx.mode == ViewMode::TilesLarge {
                        let photo = !row.e.is_dir() && icons::has_thumb(&row.ext);
                        paint_icon(ui, cx.icons, &dirp, &row, pos2(rect.center().x, rect.top() + 41.0), if photo { 68.0 } else { 48.0 }, true, cut, color);
                        paint_cloud_badge(ui.painter(), pos2(rect.right() - 13.0, rect.top() + 65.0), flink_shell::cloud::state(row.e.attrs, in_cloud));
                        name_edit = Rect::from_min_size(pos2(rect.left() + 2.0, rect.top() + 81.0), vec2(tw - 4.0, 24.0));
                        if !renaming {
                            let mut job = egui::text::LayoutJob::simple(
                                row.name.clone(),
                                FontId::proportional(13.0),
                                text_col,
                                tw - 10.0,
                            );
                            job.wrap.max_rows = 2;
                            job.wrap.break_anywhere = true;
                            job.wrap.overflow_character = Some('…');
                            job.halign = egui::Align::Center;
                            let g = ui.painter().layout_job(job);
                            let p = ui.painter().with_clip_rect(rect);
                            p.galley(pos2(rect.center().x, rect.top() + 81.0), g, text_col);
                        }
                    } else {
                        paint_icon(ui, cx.icons, &dirp, &row, pos2(rect.left() + 22.0, rect.center().y), 25.0, true, cut, color);
                        paint_cloud_badge(ui.painter(), pos2(rect.left() + 34.0, rect.center().y + 11.0), flink_shell::cloud::state(row.e.attrs, in_cloud));
                        name_edit = Rect::from_min_size(pos2(rect.left() + 42.0, rect.top() + 4.0), vec2(tw - 48.0, 22.0));
                        if !renaming {
                            let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(4.0, 0.0)));
                            clip.text(pos2(rect.left() + 42.0, rect.top() + 15.0), Align2::LEFT_CENTER, &row.name, FontId::proportional(13.5), text_col);
                            if row.e.is_dir() {
                                let sub = match cx.sizes.get(&dirp.join(&row.name)) {
                                    Some(i) if i.done => format!("{}  ·  {}", type_name("", true), fmt_size(i.bytes)),
                                    Some(i) => format!("{}  ·  {} …", type_name("", true), fmt_size(i.bytes)),
                                    None => type_name("", true),
                                };
                                clip.text(pos2(rect.left() + 42.0, rect.top() + 33.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.5), weak);
                            } else {
                                clip.circle_filled(pos2(rect.left() + 45.0, rect.top() + 33.0), 3.0, category_color(&row.ext));
                                let sub = format!("{}  ·  {}", type_name(&row.ext, false), fmt_size(row.e.size));
                                clip.text(pos2(rect.left() + 53.0, rect.top() + 33.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.5), weak);
                            }
                        }
                    }
                    row_interaction(ui, tab, cx, acts, &row, rect, name_edit, suppress, &mut clicked_any);
                }
            }
        }
    });

    tab.scroll_off = out.state.clamped_offset().y;
    tab.viewport_h = out.inner_rect.height();
    reveal(ui, el, out.inner_rect, line_h, tab.scroll_off, nrows);

    // Weggescrollt: Das Feld gibt es nicht mehr, sonst wirkten Entf und Tippen unbemerkt auf die Liste
    if !tab.rename_gezeichnet && tab.rename.as_ref().is_some_and(|r| !r.first) {
        if let Some(r) = tab.rename.take().filter(|r| r.text != r.orig && !r.text.trim().is_empty()) {
            acts.push(Act::CommitRename(r.orig, r.text));
        }
    }

    // Leere Meldungen
    let body = out.inner_rect;
    if n == 0 {
        let (msg, col) = match tab.folder.status() {
            Status::Loading => ("Lade …".to_string(), ui.visuals().weak_text_color()),
            Status::Failed(m) => (format!("Ordner kann nicht gelesen werden: {m}"), crate::theme::danger()),
            Status::TimedOut => ("Keine Antwort (Netzlaufwerk?)".to_string(), crate::theme::danger()),
            _ if !tab.filter.is_empty() => ("Keine Treffer".to_string(), ui.visuals().weak_text_color()),
            _ => ("Dieser Ordner ist leer".to_string(), ui.visuals().weak_text_color()),
        };
        ui.painter().text(body.center_top() + vec2(0.0, 40.0), Align2::CENTER_CENTER, msg, FontId::proportional(15.0), col);
    }

    let area = Rect::from_min_max(body.min, pos2((body.right() - 14.0).max(body.left()), bg_rect.bottom()));
    band_logic(ui, tab, cx, body, area, out.state.clamped_offset().y, line_h, tw, th, cols, n, details_width, clicked_any, frame);

    // Rechtsklick auf leere Fläche: echtes Windows-Menü ("Neu", "Einfügen", "Eigenschaften" …)
    if bg.secondary_clicked() && !clicked_any {
        tab.sel.clear();
        acts.push(Act::ShellMenu { background: true, at: bg.interact_pointer_pos() });
    }
}

/// Kurzes Einblenden nach einem Ordnerwechsel: Zeile für Zeile von oben, zusammen ~0,3 s.
/// Sekunden seit dem Wechsel in diesen Ordner.
fn reveal_elapsed(ui: &Ui, dir: &std::path::Path) -> f32 {
    use std::cell::RefCell;
    use std::time::Instant;
    thread_local! {
        static SEEN: RefCell<std::collections::HashMap<egui::Id, (PathBuf, Instant)>> = RefCell::new(Default::default());
    }
    let key = ui.scope_id();
    let started = SEEN.with(|s| {
        let mut s = s.borrow_mut();
        match s.get(&key) {
            Some((p, at)) if p == dir => *at,
            _ => {
                let now = Instant::now();
                s.insert(key, (dir.to_path_buf(), now));
                now
            }
        }
    });
    started.elapsed().as_secs_f32()
}
const REVEAL_STEP: f32 = 0.016;
const REVEAL_DUR: f32 = 0.14;
/// Wie weit die k-te sichtbare Zeile eingeblendet ist.
fn reveal_t(el: f32, k: usize) -> f32 {
    let t = ((el - REVEAL_STEP * k.min(18) as f32) / REVEAL_DUR).clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t)
}
/// Nur eine Abdeckung in Flächenfarbe, die ausgeblendet wird; danach kein Aufwand mehr.
fn reveal(ui: &Ui, el: f32, body: Rect, row_h: f32, off: f32, nrows: usize) {
    let first = (off / row_h).floor().max(0.0) as usize;
    let count = ((body.height() / row_h).ceil() as usize + 1).min(nrows.saturating_sub(first));
    if count == 0 || el > REVEAL_DUR + REVEAL_STEP * count.min(18) as f32 {
        return;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(8));
    if crate::grund::an() {
        return;
    }
    let p = ui.painter().with_clip_rect(body);
    let cover = crate::theme::pal().surface;
    for k in 0..count {
        let e = reveal_t(el, k);
        if e >= 1.0 {
            continue;
        }
        let y = body.top() + (first + k) as f32 * row_h - off;
        let r = Rect::from_min_max(pos2(body.left(), y), pos2(body.right(), y + row_h + 0.5));
        p.rect_filled(r, 0, crate::theme::fade(cover, 1.0 - e));
    }
}

#[allow(clippy::too_many_arguments)]
fn band_logic(
    ui: &mut Ui,
    tab: &mut Tab,
    cx: &ListCtx,
    body: Rect,
    area: Rect,
    off: f32,
    row_h: f32,
    tw: f32,
    th: f32,
    cols: usize,
    n: usize,
    details_width: f32,
    clicked_any: bool,
    frame: u64,
) {
    let details = cx.mode == ViewMode::Details;
    let (pressed, down, released, mods, ptr) = ui.input(|i| {
        (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.modifiers, i.pointer.interact_pos())
    });
    let to_content = |p: Pos2| pos2(p.x - body.min.x, p.y - body.min.y + off);
    // Druck auf einen Eintrag startet Ziehen (Paket 6), kein Auswahlrechteck
    let on_item = |p: Pos2| -> bool {
        if !body.contains(p) {
            return false;
        }
        let c = to_content(p);
        if n == 0 || c.y < 0.0 || c.x < 0.0 {
            return false;
        }
        if details {
            return c.x < details_width && c.y < n as f32 * row_h;
        }
        let rr = (c.y / row_h).floor() as usize;
        let cc = ((c.x - 4.0) / (tw + 4.0)).floor() as usize;
        if cc >= cols || rr * cols + cc >= n {
            return false;
        }
        Rect::from_min_size(pos2(4.0 + cc as f32 * (tw + 4.0), rr as f32 * row_h + 2.0), vec2(tw, th)).contains(c)
    };
    if pressed {
        if let Some(p) = ptr {
            if area.contains(p) && ui.rect_contains_pointer(area) && tab.rename.is_none() && !egui::Popup::is_any_open(ui.ctx()) && !on_item(p) && !crate::chrome::on_action_bar(ui.ctx(), p) {
                let base = if mods.command || mods.shift { tab.sel.clone() } else { HashSet::new() };
                tab.band = Some(Band { start: to_content(p), active: false, base });
            }
        }
    }
    if let (Some(band), Some(p)) = (tab.band.as_mut(), ptr) {
        if down {
            let cur = to_content(p);
            if !band.active && (cur - band.start).length() > 5.0 {
                band.active = true;
            }
            if band.active {
                let r = Rect::from_two_pos(band.start, cur);
                let mut set = band.base.clone();
                let l = tab.folder.listing();
                let v = tab.view(cx.show_hidden);
                if details {
                    if n > 0 && r.max.y >= 0.0 && r.min.x < details_width && r.max.x > 0.0 {
                        let lo = (r.min.y.max(0.0) / row_h).floor() as usize;
                        let hi = ((r.max.y / row_h).floor() as usize).min(n - 1);
                        if lo <= hi {
                            for &i in &v[lo..=hi] {
                                set.insert(l.name(i).to_string());
                            }
                        }
                    }
                } else if n > 0 && r.max.y >= 0.0 && r.max.x >= 0.0 {
                    let r1 = (r.min.y.max(0.0) / row_h).floor() as usize;
                    let r2 = ((r.max.y / row_h).floor() as usize).min(n.div_ceil(cols) - 1);
                    let c1 = ((r.min.x - 4.0).max(0.0) / (tw + 4.0)).floor() as usize;
                    let c2 = (((r.max.x - 4.0) / (tw + 4.0)).floor() as usize).min(cols - 1);
                    for rr in r1..=r2 {
                        for cc in c1..=c2 {
                            let pos = rr * cols + cc;
                            if pos < n {
                                // genauer Treffer auf der Kachel
                                let tile = Rect::from_min_size(pos2(4.0 + cc as f32 * (tw + 4.0), rr as f32 * row_h + 2.0), vec2(tw, th));
                                if tile.intersects(r) {
                                    set.insert(l.name(v[pos]).to_string());
                                }
                            }
                        }
                    }
                }
                *tab.sel = set;
                let screen = Rect::from_min_max(
                    pos2(r.min.x + body.min.x, r.min.y + body.min.y - off),
                    pos2(r.max.x + body.min.x, r.max.y + body.min.y - off),
                )
                .intersect(area);
                let pr = ui.painter().with_clip_rect(area);
                pr.rect_filled(screen, CornerRadius::same(2), Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), 40));
                pr.rect_stroke(screen, CornerRadius::same(2), Stroke::new(1.0, accent()), StrokeKind::Inside);
                // am Rand automatisch scrollen
                let dy = if p.y < body.min.y + 20.0 { -14.0 } else if p.y > body.max.y - 20.0 { 14.0 } else { 0.0 };
                if dy != 0.0 {
                    tab.want_offset = Some((off + dy).max(0.0));
                    ui.ctx().request_repaint();
                }
            }
        }
    }
    if released {
        if let Some(b) = tab.band.take() {
            if b.active {
                tab.band_end_frame = Some(frame);
            } else if !clicked_any {
                // Klick auf freie Fläche: Auswahl aufheben
                if let Some(p) = ptr {
                    if area.contains(p) && !(mods.command || mods.shift) && tab.rename.is_none() {
                        if !on_item(p) {
                            tab.sel.clear();
                            tab.focus = None;
                            tab.anchor = None;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod spalten {
    #[test]
    fn schmal_laesst_spalten_weg_statt_alle_zu_kuerzen() {
        let w = [568.0, 150.0, 130.0, 90.0];
        let weit = super::fit_widths(&w, 1000.0);
        assert!(weit.iter().all(|x| *x > 0.0));
        let schmal = super::fit_widths(&w, 360.0);
        assert!(schmal[2] == 0.0 && schmal[1] >= 112.0 && schmal[0] >= 140.0, "{schmal:?}");
        let eng = super::fit_widths(&w, 260.0);
        assert!(eng[1] == 0.0 && eng[2] == 0.0, "{eng:?}");
    }
}
