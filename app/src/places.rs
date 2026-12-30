//! Virtuelle Orte als eigene Liste: Dieser PC, Netzwerk, Papierkorb und Netzwerkrechner (`\\NAS`).
//! Gelesen über den Shell-Namensraum im Hintergrund (das Netzwerk braucht oft Sekunden).
//! Rechtsklick zeigt das echte Menü der Shell-Einträge (Papierkorb: "Wiederherstellen", Laufwerke:
//! "Auswerfen", freie Fläche im Papierkorb: "Papierkorb leeren").

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, Sense, Ui};
use flink_shell::namespace::{self, VItem};
use flink_shell::pidl::{self, Pidl};

use crate::icons::Icons;
use crate::view::{draw_icon, fmt_bytes_long, fmt_size, accent, row_h};

pub fn is_virtual(p: &Path) -> bool {
    pidl::is_virtual_name(&p.to_string_lossy())
}

/// Einträge für die Seitenleiste (Abschnitt "Orte").
pub fn sidebar_places() -> Vec<(&'static str, PathBuf)> {
    vec![
        ("Dieser PC", PathBuf::from(pidl::THIS_PC)),
        ("Netzwerk", PathBuf::from(pidl::NETWORK)),
        ("Papierkorb", PathBuf::from(pidl::RECYCLE_BIN)),
    ]
}

thread_local! {
    static TITLES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// Anzeigename eines virtuellen Orts.
pub fn title(p: &Path) -> String {
    let s = p.to_string_lossy();
    if s.eq_ignore_ascii_case(pidl::THIS_PC) {
        return "Dieser PC".into();
    }
    if s.eq_ignore_ascii_case(pidl::NETWORK) {
        return "Netzwerk".into();
    }
    if s.eq_ignore_ascii_case(pidl::RECYCLE_BIN) {
        return "Papierkorb".into();
    }
    if let Some(rest) = s.strip_prefix("\\\\") {
        return rest.trim_end_matches('\\').to_string();
    }
    if !is_virtual(p) {
        return match p.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => s.trim_end_matches('\\').to_string(),
        };
    }
    TITLES.with(|t| {
        if let Some(v) = t.borrow().get(s.as_ref()) {
            return v.clone();
        }
        let name = Pidl::parse(&s).ok().and_then(|p| p.display_name()).unwrap_or_else(|| s.to_string());
        t.borrow_mut().insert(s.to_string(), name.clone());
        name
    })
}

/// Ort darüber wie im Explorer: Laufwerk → Dieser PC, `\\NAS\Freigabe` → `\\NAS`, `\\NAS` → Netzwerk.
pub fn virtual_parent(p: &Path) -> Option<PathBuf> {
    let s = p.to_string_lossy();
    let t = s.trim_end_matches('\\');
    let b = t.as_bytes();
    if b.len() == 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return Some(PathBuf::from(pidl::THIS_PC));
    }
    if let Some(rest) = t.strip_prefix("\\\\") {
        if rest.is_empty() || rest.starts_with('?') || rest.starts_with('.') {
            return None;
        }
        let parts: Vec<&str> = rest.split('\\').collect();
        return match parts.len() {
            1 => Some(PathBuf::from(pidl::NETWORK)),
            2 => Some(PathBuf::from(format!("\\\\{}", parts[0]))),
            _ => None,
        };
    }
    None
}

enum Load {
    Loading,
    Ready(Vec<VItem>),
    Failed(String),
}

/// Zustand einer virtuellen Liste in einem Tab.
pub struct VirtualView {
    pub path: PathBuf,
    pub title: String,
    state: Arc<Mutex<Load>>,
    pub sel: HashSet<usize>,
    pub focus: Option<usize>,
    anchor: Option<usize>,
    waker: flink_core::Waker,
    reload_at: Option<Instant>,
    is_bin: bool,
}

fn sort_items(v: &mut [VItem], is_bin: bool) {
    if is_bin {
        v.sort_by(|a, b| b.date_deleted.cmp(&a.date_deleted).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        return;
    }
    let group = |i: &VItem| -> u8 {
        let drive = i.fs_path.as_ref().is_some_and(|p| p.to_string_lossy().len() <= 3 && p.to_string_lossy().ends_with(":\\"));
        if drive {
            1
        } else if i.is_folder {
            0
        } else {
            2
        }
    };
    v.sort_by(|a, b| group(a).cmp(&group(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
}

impl VirtualView {
    pub fn open(path: PathBuf, waker: flink_core::Waker) -> VirtualView {
        let is_bin = path.to_string_lossy().eq_ignore_ascii_case(pidl::RECYCLE_BIN);
        let mut v = VirtualView {
            title: title(&path),
            path,
            state: Arc::new(Mutex::new(Load::Loading)),
            sel: HashSet::new(),
            focus: None,
            anchor: None,
            waker,
            reload_at: None,
            is_bin,
        };
        v.reload();
        v
    }

    /// Im Hintergrund neu lesen.
    pub fn reload(&mut self) {
        // Die Markierung zählt Plätze; nach dem Neulesen stünden dort andere Einträge
        self.sel.clear();
        let state = self.state.clone();
        let waker = self.waker.clone();
        let name = self.path.to_string_lossy().into_owned();
        let is_bin = self.is_bin;
        if matches!(*state.lock().unwrap(), Load::Failed(_)) {
            *state.lock().unwrap() = Load::Loading;
        }
        std::thread::spawn(move || {
            namespace::init_thread();
            let r = Pidl::parse(&name).and_then(|p| namespace::list(&p, false));
            let new = match r {
                Ok(mut v) => {
                    sort_items(&mut v, is_bin);
                    Load::Ready(v)
                }
                Err(e) => Load::Failed(e.message()),
            };
            *state.lock().unwrap() = new;
            waker();
        });
    }

    /// Nach einer Aktion (Wiederherstellen, Löschen, Auswerfen) kurz danach noch einmal lesen.
    pub fn reload_soon(&mut self) {
        self.reload();
        self.reload_at = Some(Instant::now() + Duration::from_millis(1200));
    }

    pub fn len(&self) -> usize {
        match &*self.state.lock().unwrap() {
            Load::Ready(v) => v.len(),
            _ => 0,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(*self.state.lock().unwrap(), Load::Loading)
    }

    /// Ausgewählte Einträge (oder der mit dem Fokus).
    pub fn selected(&self) -> Vec<VItem> {
        let st = self.state.lock().unwrap();
        let Load::Ready(v) = &*st else { return Vec::new() };
        let mut idx: Vec<usize> = self.sel.iter().copied().filter(|&i| i < v.len()).collect();
        if idx.is_empty() {
            idx.extend(self.focus.filter(|&i| i < v.len()));
        }
        idx.sort_unstable();
        idx.into_iter().map(|i| v[i].clone()).collect()
    }

    pub fn pidl(&self) -> Option<Pidl> {
        Pidl::parse(&self.path.to_string_lossy()).ok()
    }
}

/// Was die Liste von der App will.
pub enum VAct {
    /// Eintrag öffnen (Ordner/Laufwerk/Rechner: hineingehen, Datei: Standardprogramm).
    Open(Box<VItem>),
    /// Rechtsklickmenü (`true` = freie Fläche).
    Menu(bool, Option<egui::Pos2>),
    /// Entf: Shell-Verb "delete" auf die Auswahl.
    Delete,
}

pub fn item_target(i: &VItem) -> String {
    match &i.fs_path {
        Some(p) => p.to_string_lossy().into_owned(),
        None => i.parsing.clone(),
    }
}

/// Zeichnet die Liste eines virtuellen Orts.
pub fn list_ui(ui: &mut Ui, v: &mut VirtualView, icons: &mut Icons, focused_pane: bool, acts: &mut Vec<VAct>) {
    if v.reload_at.is_some_and(|t| Instant::now() >= t) {
        v.reload_at = None;
        v.reload();
    }
    if v.reload_at.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(300));
    }
    let st = v.state.clone();
    let guard = st.lock().unwrap();
    let items: &[VItem] = match &*guard {
        Load::Ready(x) => x,
        _ => &[],
    };
    let n = items.len();
    let vis = ui.visuals().clone();
    let full = ui.available_rect_before_wrap();
    let bg = ui.interact(full, ui.scope_id().with("vlist_bg"), Sense::click());
    // Ablegen auf freie Fläche: Papierkorb nimmt Dateien an, andere Orte meist nicht
    crate::shellhost::add_zone(full, v.path.to_string_lossy(), 1);

    // Kopfzeile
    let w = full.width();
    let cols: [(&str, f32); 4] = if v.is_bin {
        [("Name", 0.34), ("Ursprünglicher Ort", 0.34), ("Gelöscht am", 0.18), ("Größe", 0.14)]
    } else {
        [("Name", 0.40), ("Typ", 0.22), ("Speicher / Info", 0.24), ("Größe", 0.14)]
    };
    let (hrect, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let mut x = hrect.left();
    for (i, (label, f)) in cols.iter().enumerate() {
        let cw = w * f;
        let (pos, al) = if i == 3 { (pos2(x + cw - 12.0, hrect.center().y), Align2::RIGHT_CENTER) } else { (pos2(x + if i == 0 { 34.0 } else { 10.0 }, hrect.center().y), Align2::LEFT_CENTER) };
        ui.painter().text(pos, al, *label, FontId::proportional(13.0), vis.weak_text_color());
        x += cw;
    }

    let mut clicked_row = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("vlist_scroll").show_rows(ui, row_h(), n, |ui, range| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for r in range {
            let it = &items[r];
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h()), Sense::click());
            let selected = v.sel.contains(&r);
            let target = item_target(it);
            if it.is_folder {
                crate::shellhost::add_zone(rect.intersect(ui.clip_rect()), target.clone(), 2);
            }
            let drop_hover = crate::shellhost::is_hover(&target);
            let p = ui.painter();
            if drop_hover {
                crate::theme::drop_bg(p, rect);
            } else {
                crate::theme::row_bg(p, rect, selected, resp.hovered(), v.focus == Some(r) && focused_pane);
            }
            // Symbol
            let c = pos2(rect.left() + 16.0, rect.center().y);
            let tex = match &it.fs_path {
                Some(fp) if !v.is_bin => icons.get_file(fp, 16.0).map(|t| t.id()),
                _ => None,
            };
            match tex {
                Some(id) => {
                    ui.painter().image(id, Rect::from_center_size(c, vec2(16.0, 16.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    let ext = Path::new(&it.name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                    draw_icon(ui.painter(), c, 16.0, it.is_folder, &ext, false);
                }
            }
            let p = ui.painter();
            let text = vis.text_color();
            let weak = vis.weak_text_color();
            let font = FontId::proportional(14.0);
            let mut x = rect.left();
            let c0 = Rect::from_min_size(pos2(x, rect.top()), vec2(w * cols[0].1, row_h()));
            p.with_clip_rect(c0).text(pos2(x + 32.0, rect.center().y), Align2::LEFT_CENTER, &it.name, font.clone(), text);
            x += c0.width();
            let c1 = Rect::from_min_size(pos2(x, rect.top()), vec2(w * cols[1].1, row_h()));
            let c2 = Rect::from_min_size(pos2(c1.right(), rect.top()), vec2(w * cols[2].1, row_h()));
            let c3 = Rect::from_min_size(pos2(c2.right(), rect.top()), vec2(w * cols[3].1, row_h()));
            if v.is_bin {
                let from = it.deleted_from.clone().unwrap_or_default();
                p.with_clip_rect(c1).text(pos2(c1.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, from, font.clone(), weak);
                p.with_clip_rect(c2).text(pos2(c2.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, crate::sys::fmt_filetime(it.date_deleted), font.clone(), weak);
            } else {
                p.with_clip_rect(c1).text(pos2(c1.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, &it.type_text, font.clone(), weak);
                if let Some((free, total)) = it.space {
                    let frac = 1.0 - free as f32 / total.max(1) as f32;
                    let bar = Rect::from_min_size(pos2(c2.left() + 10.0, rect.center().y - 3.0), vec2((c2.width() * 0.35).min(90.0), 6.0));
                    p.rect_filled(bar, CornerRadius::same(3), vis.widgets.inactive.bg_fill);
                    // „Polarlicht“: Messwerte in Mint, Rot erst als Warnung
                    let col = if frac > 0.9 { crate::theme::danger() } else if crate::theme::polar() { crate::theme::messfarbe() } else { accent() };
                    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac.clamp(0.0, 1.0), 6.0)), CornerRadius::same(3), col);
                    p.with_clip_rect(c2).text(
                        pos2(bar.right() + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{} frei von {}", fmt_bytes_long(free), fmt_bytes_long(total)),
                        FontId::proportional(12.0),
                        crate::theme::num_color(weak),
                    );
                }
            }
            if let Some(sz) = it.size {
                p.with_clip_rect(c3).text(pos2(c3.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, fmt_size(sz), font, crate::theme::num_color(weak));
            }

            if resp.clicked() {
                clicked_row = true;
                let m = ui.input(|i| i.modifiers);
                if m.command {
                    if !v.sel.remove(&r) {
                        v.sel.insert(r);
                    }
                    v.anchor = Some(r);
                } else if m.shift {
                    let a = v.anchor.unwrap_or(r);
                    v.sel = (a.min(r)..=a.max(r)).collect();
                } else {
                    v.sel.clear();
                    v.sel.insert(r);
                    v.anchor = Some(r);
                }
                v.focus = Some(r);
            }
            if resp.double_clicked() {
                clicked_row = true;
                acts.push(VAct::Open(Box::new(it.clone())));
            }
            if resp.secondary_clicked() {
                clicked_row = true;
                if !v.sel.contains(&r) {
                    v.sel.clear();
                    v.sel.insert(r);
                    v.anchor = Some(r);
                }
                v.focus = Some(r);
                acts.push(VAct::Menu(false, resp.interact_pointer_pos()));
            }
        }
    });

    if n == 0 {
        let (msg, col) = match &*guard {
            Load::Loading => ("Lade …".to_string(), vis.weak_text_color()),
            Load::Failed(m) => (format!("Kann nicht gelesen werden: {m}"), crate::theme::danger()),
            Load::Ready(_) if v.is_bin => ("Der Papierkorb ist leer".to_string(), vis.weak_text_color()),
            Load::Ready(_) => ("Keine Einträge".to_string(), vis.weak_text_color()),
        };
        ui.painter().text(full.center_top() + vec2(0.0, 70.0), Align2::CENTER_CENTER, msg, FontId::proportional(15.0), col);
    }
    drop(guard);

    if !clicked_row {
        if bg.clicked() {
            v.sel.clear();
        }
        if bg.secondary_clicked() {
            v.sel.clear();
            acts.push(VAct::Menu(true, bg.interact_pointer_pos()));
        }
    }

    // Tasten (nur in der aktiven Hälfte, nicht beim Tippen)
    if focused_pane && !ui.ctx().egui_wants_keyboard_input() && n > 0 {
        let (down, up, home, end, enter, del) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Home),
                i.key_pressed(Key::End),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Delete),
            )
        });
        let cur = v.focus.filter(|&f| f < n);
        let next = if down {
            Some(cur.map_or(0, |c| (c + 1).min(n - 1)))
        } else if up {
            Some(cur.map_or(0, |c| c.saturating_sub(1)))
        } else if home {
            Some(0)
        } else if end {
            Some(n - 1)
        } else {
            None
        };
        if let Some(k) = next {
            v.focus = Some(k);
            v.sel.clear();
            v.sel.insert(k);
            v.anchor = Some(k);
        }
        if enter {
            if let Some(it) = v.selected().into_iter().next() {
                acts.push(VAct::Open(Box::new(it)));
            }
        }
        if del && !v.sel.is_empty() {
            acts.push(VAct::Delete);
        }
    }
}

/// Wohin "Öffnen" führt: Ordner-artige Einträge in Flink, sonst `None` (Datei → Standardprogramm).
pub fn open_target(it: &VItem) -> Option<PathBuf> {
    if !it.is_folder {
        return None;
    }
    Some(PathBuf::from(item_target(it)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parents() {
        assert_eq!(virtual_parent(Path::new("C:\\")), Some(PathBuf::from(pidl::THIS_PC)));
        assert_eq!(virtual_parent(Path::new("d:")), Some(PathBuf::from(pidl::THIS_PC)));
        assert_eq!(virtual_parent(Path::new("C:\\Windows")), None);
        assert_eq!(virtual_parent(Path::new("\\\\NAS")), Some(PathBuf::from(pidl::NETWORK)));
        assert_eq!(virtual_parent(Path::new("\\\\NAS\\Fotos\\")), Some(PathBuf::from("\\\\NAS")));
        assert_eq!(virtual_parent(Path::new("\\\\NAS\\Fotos\\2024")), None);
        assert!(is_virtual(Path::new(pidl::RECYCLE_BIN)));
        assert_eq!(title(Path::new(pidl::RECYCLE_BIN)), "Papierkorb");
        assert_eq!(title(Path::new("\\\\NAS")), "NAS");
    }
}

/// Liegt der Pfad im Netz? Fragt nur Windows nach der Art des Laufwerks, nicht das Laufwerk selbst.
pub fn netz(p: &std::path::Path) -> bool {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\") {
        return true;
    }
    let Some(wurzel) = s.get(..2).filter(|k| k.ends_with(':')) else { return false };
    let w: Vec<u16> = format!("{wurzel}\\").encode_utf16().chain([0]).collect();
    const DRIVE_REMOTE: u32 = 4;
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(windows::core::PCWSTR(w.as_ptr())) == DRIVE_REMOTE }
}

/// Ein Pfad von außen ohne Anführungszeichen. Aus `"C:\"` macht die Befehlszeile `C:"`: Ein Laufwerk braucht seinen Schrägstrich.
pub fn sauber(raw: &str) -> String {
    let t = raw.trim().trim_matches('"');
    if t.len() == 2 && t.ends_with(':') {
        format!("{t}\\")
    } else {
        t.to_string()
    }
}

/// Eingabe in der Pfadleiste: Namen virtueller Orte, "::{…}" und "shell:…" (Paket 6).
pub fn resolve_typed(raw: &str) -> Option<PathBuf> {
    let low = raw.trim().to_lowercase();
    let p = match low.as_str() {
        "dieser pc" | "this pc" | "arbeitsplatz" => pidl::THIS_PC,
        "netzwerk" | "network" => pidl::NETWORK,
        "papierkorb" | "recycle bin" => pidl::RECYCLE_BIN,
        _ if low.starts_with("::{") => return Some(PathBuf::from(raw.trim())),
        _ if low.starts_with("shell:") => {
            let pd = Pidl::parse(raw.trim()).ok()?;
            return pd.fs_path().or_else(|| pd.parsing_name().map(PathBuf::from));
        }
        _ => return None,
    };
    Some(PathBuf::from(p))
}

#[cfg(test)]
mod pfad_tests {
    #[test]
    fn laufwerk_behaelt_seinen_schraegstrich() {
        for (roh, soll) in [(r#"C:""#, r"C:\"), (r"D:", r"D:\"), (r#""C:\Ordner""#, r"C:\Ordner"), (r"C:\", r"C:\"), ("", "")] {
            assert_eq!(super::sauber(roh), soll, "{roh}");
        }
    }
}
