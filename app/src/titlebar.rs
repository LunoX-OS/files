//! Eigene Titelleiste wie im Windows-Explorer: keine abgetrennte Windows-Zeile mehr, die Tabs sitzen
//! ganz oben, daneben Logo und Fensterknöpfe.
//!
//! Das Fenster behält seinen echten Rahmen (Schatten, runde Ecken, Größe ändern, Einrasten); nur die
//! Titelzeile wird per `WM_NCCALCSIZE` zur Fläche der App. Leere Stellen in der oberen Leiste melden
//! sich bei `WM_NCHITTEST` als Titelzeile: Ziehen, Doppelklick, Einrasten laufen also wie gewohnt.

use std::cell::{Cell, RefCell};

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::DefSubclassProc;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, IsZoomed, PostMessageW, SetWindowPos, HTCAPTION, HTCLIENT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_CLOSE, WM_NCCALCSIZE, WM_NCHITTEST,
};

/// Höhe der oberen Leiste (Logo, Tabs, Fensterknöpfe) in Punkten.
pub const BAR_H: f32 = 40.0;
/// Breite eines Fensterknopfs.
const BTN_W: f32 = 46.0;
/// Platz, den die drei Fensterknöpfe rechts oben brauchen.
pub const BUTTONS_W: f32 = BTN_W * 3.0;

thread_local! {
    /// Freie Stellen der oberen Leiste in Punkten (Fensterinnenkoordinaten), dieses und letztes Bild.
    static DRAG: RefCell<(Vec<Rect>, Vec<Rect>)> = const { RefCell::new((Vec::new(), Vec::new())) };
    static PPP: Cell<f32> = const { Cell::new(1.0) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static VOLL: Cell<bool> = const { Cell::new(false) };
}

/// Vollbild ohne Taskleiste (F11). Der Merker muss vor dem Befehl stehen, denn `hook` fragt ihn gleich ab.
pub fn vollbild(ctx: &egui::Context, an: bool) {
    VOLL.set(an);
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(an));
}
pub fn ist_vollbild() -> bool {
    VOLL.get()
}

/// Windows-Meldung für Läufe ohne eigenes Fenster.
pub fn meldung(text: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(flink_core::name::APP), MB_OK | MB_ICONWARNING);
    }
}

fn frame_size(hwnd: HWND) -> (i32, i32) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad)
    }
}

/// Titelzeile entfernen, Innengröße dabei gleich lassen (sonst wächst das Fenster bei jedem Start).
pub fn install(hwnd: HWND) {
    ACTIVE.set(true);
    unsafe {
        let mut before = RECT::default();
        let _ = GetClientRect(hwnd, &mut before);
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
        if !IsZoomed(hwnd).as_bool() {
            let mut after = RECT::default();
            let _ = GetClientRect(hwnd, &mut after);
            let grow = (after.bottom - after.top) - (before.bottom - before.top);
            if grow > 0 {
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    wr.right - wr.left,
                    wr.bottom - wr.top - grow,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
}

/// Passt das Fenster nicht auf den freien Platz des Bildschirms (ohne Taskleiste), wird es kleiner.
/// Gibt dann die neue Innengröße in Bildpunkten zurück.
pub fn einpassen(hwnd: HWND) -> Option<[f32; 2]> {
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            return None;
        }
        let mut wr = RECT::default();
        GetWindowRect(hwnd, &mut wr).ok()?;
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return None;
        }
        let frei = mi.rcWork;
        let (b, h) = (wr.right - wr.left, wr.bottom - wr.top);
        let (nb, nh) = (b.min(frei.right - frei.left), h.min(frei.bottom - frei.top));
        if (nb, nh) == (b, h) {
            return None;
        }
        let (x, y) = (wr.left.clamp(frei.left, frei.right - nb), wr.top.clamp(frei.top, frei.bottom - nh));
        SetWindowPos(hwnd, None, x, y, nb, nh, SWP_NOZORDER | SWP_NOACTIVATE).ok()?;
        let mut innen = RECT::default();
        GetClientRect(hwnd, &mut innen).ok()?;
        Some([innen.right as f32, innen.bottom as f32])
    }
}

/// Darf diese Innengröße (Bildpunkte) die gemerkte ersetzen? Nach dem Einpassen erst, wenn jemand das Fenster
/// wirklich kleiner gezogen hat. Alles ab der eingepassten Größe stammt vom Bildschirm, auch ein noch altes Bild davor.
pub fn merken(px: [f32; 2], eingepasst: Option<[f32; 2]>) -> bool {
    eingepasst.is_none_or(|[b, h]| px[0] < b - 3.0 || px[1] < h - 3.0)
}

/// Aus dem Fenster-Unterklassen-Verfahren (shellhost).
pub fn hook(hwnd: HWND, msg: u32, wp: windows::Win32::Foundation::WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !ACTIVE.get() {
        return None;
    }
    match msg {
        // Im Vollbild gehört das ganze Fenster der App, ohne Rand
        WM_NCCALCSIZE if wp.0 != 0 && VOLL.get() => Some(LRESULT(0)),
        WM_NCHITTEST if VOLL.get() => Some(LRESULT(HTCLIENT as isize)),
        WM_NCCALCSIZE if wp.0 != 0 => {
            let (fx, fy) = frame_size(hwnd);
            unsafe {
                let p = lp.0 as *mut NCCALCSIZE_PARAMS;
                let r = &mut (*p).rgrc[0];
                r.left += fx;
                r.right -= fx;
                r.bottom -= fy;
                // maximiert ragt das Fenster rundum um den Rahmen über den Bildschirm hinaus
                if IsZoomed(hwnd).as_bool() {
                    r.top += fy;
                }
            }
            Some(LRESULT(0))
        }
        WM_NCHITTEST => {
            let r = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            if r.0 as u32 != HTCLIENT {
                return Some(r);
            }
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
            if !zoomed {
                // oberer Rand liegt jetzt in der App-Fläche: Größe ändern selbst melden
                let (fx, fy) = frame_size(hwnd);
                let mut wr = RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut wr) };
                if y < wr.top + fy {
                    return Some(LRESULT(if x < wr.left + 2 * fx {
                        HTTOPLEFT
                    } else if x >= wr.right - 2 * fx {
                        HTTOPRIGHT
                    } else {
                        HTTOP
                    } as isize));
                }
            }
            let mut pt = POINT { x, y };
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let ppp = PPP.get();
            let pos = Pos2::new(pt.x as f32 / ppp, pt.y as f32 / ppp);
            let free = DRAG.with(|d| d.try_borrow().map(|d| d.1.iter().any(|r| r.contains(pos))).unwrap_or(false));
            Some(LRESULT(if free { HTCAPTION } else { HTCLIENT } as isize))
        }
        _ => None,
    }
}

/// Zu Beginn jedes Bildes.
pub fn begin_frame(ppp: f32) {
    PPP.set(ppp);
    DRAG.with(|d| d.borrow_mut().0.clear());
}

/// Am Ende jedes Bildes: die gesammelten freien Stellen gelten ab jetzt.
pub fn end_frame() {
    DRAG.with(|d| {
        let mut d = d.borrow_mut();
        let cur = std::mem::take(&mut d.0);
        d.1 = cur;
    });
}

/// Freie Stelle der oberen Leiste: hier zieht man das Fenster.
pub fn drag_area(r: Rect) {
    if r.width() > 1.0 && r.height() > 1.0 {
        DRAG.with(|d| d.borrow_mut().0.push(r));
    }
}

/// Farbe der oberen Leiste: etwas dunkler (bzw. im hellen Design etwas grauer) als die Flächen darunter.
pub fn bar_fill(_v: &egui::Visuals) -> Color32 {
    crate::theme::pal().base
}

/// Leiste in `rect` malen (über Ränder hinweg, deshalb eigener Ausschnitt).
pub fn paint_bar(ui: &Ui, rect: Rect) {
    if crate::grund::an() {
        return;
    }
    let fill = bar_fill(ui.visuals());
    ui.painter().with_clip_rect(rect).rect_filled(rect, 0, fill);
}

/// Minimieren, Maximieren/Wiederherstellen, Schließen ganz rechts oben.
pub fn window_buttons(ctx: &egui::Context, hwnd: Option<HWND>) {
    let screen = ctx.content_rect();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    egui::Area::new(egui::Id::NULL.with("fensterknoepfe"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(screen.right() - BUTTONS_W, screen.top()))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let fg = ui.visuals().text_color();
                for k in 0..3 {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(BTN_W, BAR_H - 6.0), Sense::click());
                    let hover = resp.hovered();
                    let (bg, col) = match (k, hover) {
                        (2, true) => (Color32::from_rgb(196, 43, 28), Color32::WHITE),
                        (_, true) => (ui.visuals().widgets.hovered.weak_bg_fill, fg),
                        _ => (Color32::TRANSPARENT, fg),
                    };
                    let p = ui.painter();
                    let rounding = if k == 2 && !maximized { CornerRadius { ne: 7, ..Default::default() } } else { CornerRadius::ZERO };
                    p.rect_filled(rect, rounding, bg);
                    let c = rect.center();
                    let s = Stroke::new(1.0, col);
                    let h = 5.0;
                    match k {
                        0 => {
                            p.line_segment([c + Vec2::new(-h, 0.0), c + Vec2::new(h, 0.0)], s);
                        }
                        1 if maximized => {
                            let back = Rect::from_center_size(c + Vec2::new(1.5, -1.5), Vec2::splat(2.0 * h - 2.0));
                            let front = Rect::from_center_size(c + Vec2::new(-1.0, 1.0), Vec2::splat(2.0 * h - 2.0));
                            if crate::grund::an() {
                                // Auf dem Bild gibt es keine Farbe zum Verdecken: nur die sichtbare Ecke zeichnen
                                p.line(vec![back.left_top() + Vec2::new(0.5, 0.0), back.right_top(), back.right_bottom() - Vec2::new(0.0, 0.5)], s);
                            } else {
                                p.rect_stroke(back, 1.5, s, egui::StrokeKind::Inside);
                                p.rect_filled(front, 1.5, if hover { bg } else { bar_fill(ui.visuals()) });
                            }
                            p.rect_stroke(front, 1.5, s, egui::StrokeKind::Inside);
                        }
                        1 => {
                            p.rect_stroke(Rect::from_center_size(c, Vec2::splat(2.0 * h)), 1.5, s, egui::StrokeKind::Inside);
                        }
                        _ => {
                            p.line_segment([c + Vec2::new(-h, -h), c + Vec2::new(h, h)], s);
                            p.line_segment([c + Vec2::new(-h, h), c + Vec2::new(h, -h)], s);
                        }
                    }
                    let tip = ["Minimieren", if maximized { "Verkleinern" } else { "Maximieren" }, "Schließen"][k];
                    if resp.on_hover_text(tip).clicked() {
                        match k {
                            0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            1 if ist_vollbild() => vollbild(&ctx, false),
                            1 => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized)),
                            // wie Alt+F4: bei "im Infobereich weiterlaufen" nur verstecken
                            _ => {
                                if let Some(h) = hwnd {
                                    unsafe {
                                        let _ = PostMessageW(
                                            Some(h),
                                            WM_CLOSE,
                                            windows::Win32::Foundation::WPARAM(0),
                                            LPARAM(0),
                                        );
                                    }
                                } else {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        }
                    }
                }
            });
        });
}

/// Logo und Name oben in der Seitenleiste; die ganze Zeile zieht das Fenster.
pub fn sidebar_header(ui: &mut Ui, logo: &egui::TextureHandle, x: &[egui::TextureHandle; 2], top: f32) {
    let w = ui.available_width();
    let row = Rect::from_min_size(Pos2::new(ui.max_rect().left(), top), Vec2::new(w, BAR_H));
    let full = Rect::from_min_max(Pos2::new(ui.clip_rect().left(), top), Pos2::new(ui.clip_rect().right(), top + BAR_H));
    let p = ui.painter();
    if let Some((vorn, zusatz)) = flink_core::name::APP.split_once('x').filter(|_| crate::grund::an()) {
        // Schriftzug wie in Lunox OS: das X ist das Logo, der Zusatz steht in der Farbe des Looks
        let y = row.center().y;
        let a = p.text(Pos2::new(full.left() + 16.0, y), egui::Align2::LEFT_CENTER, vorn, crate::theme::semibold(16.5), crate::theme::pal().strong);
        let q = Rect::from_min_size(Pos2::new(a.right() + 1.0, y - 7.5), Vec2::new(16.0 * 152.0 / 172.0, 16.0));
        let bild = &x[!crate::theme::is_dark() as usize];
        p.image(bild.id(), q, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        p.text(Pos2::new(q.right() + 5.0, y), egui::Align2::LEFT_CENTER, zusatz.trim(), egui::FontId::proportional(16.5), crate::theme::accent_text());
        drag_area(full);
        ui.allocate_rect(Rect::from_min_max(row.min, Pos2::new(row.right(), row.bottom())), Sense::hover());
        return;
    }
    p.with_clip_rect(full).rect_filled(full, 0, crate::theme::pal().side);
    let icon = Rect::from_min_size(Pos2::new(row.left() + 2.0, row.center().y - 11.0), Vec2::splat(22.0));
    p.image(logo.id(), icon, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
    p.text(
        Pos2::new(icon.right() + 10.0, row.center().y),
        egui::Align2::LEFT_CENTER,
        flink_core::name::APP,
        crate::theme::semibold(15.5),
        ui.visuals().strong_text_color(),
    );
    drag_area(full);
    ui.allocate_rect(Rect::from_min_max(row.min, Pos2::new(row.right(), row.bottom())), Sense::hover());
}

#[cfg(test)]
mod tests {
    use super::merken;
    #[test]
    fn die_gemerkte_groesse_ueberlebt_einen_kleinen_bildschirm() {
        let klein = Some([1024.0, 720.0]);
        assert!(merken([4000.0, 3000.0], None));
        assert!(!merken([4000.0, 3000.0], klein), "Bild von vor dem Einpassen");
        assert!(!merken([1024.0, 720.0], klein));
        assert!(!merken([1022.0, 719.0], klein), "Rundung");
        assert!(merken([900.0, 720.0], klein), "selbst kleiner gezogen");
    }
}
