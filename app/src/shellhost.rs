//! Brücke zwischen dem egui-Fenster und der Windows-Shell (Paket 6).
//!
//! Modale Windows-Schleifen (Rechtsklickmenü, Ziehen) laufen **nie** innerhalb von eframes `ui()`:
//! `ui()` legt einen Auftrag ab ([`request`]) und schickt eine Fensternachricht. Der Fensterprozedur-Haken
//! (Unterklasse des winit-Fensters) führt den Auftrag danach aus – dabei zeichnet egui ganz normal weiter –
//! und legt das Ergebnis für das nächste `ui()` ab ([`take_results`]).
//! Der Haken reicht außerdem Menü-Nachrichten an das Shell-Menü weiter (Untermenüs "Senden an",
//! "Öffnen mit", "Neu"), meldet Laufwerksänderungen und die Kontextmenü-Taste.
//!
//! Alles hier lebt im UI-Thread (thread_local); keine Ausleihe wird über eine modale Schleife gehalten.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use flink_shell::ctxmenu::{self, Choice, Options, OwnItem, Target};
use flink_shell::dnd;
use flink_shell::pidl::Pidl;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::SystemServices::{APPCOMMAND_BROWSER_BACKWARD, APPCOMMAND_BROWSER_FORWARD, APPCOMMAND_ID};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_BROWSER_BACK, VK_BROWSER_FORWARD};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, HWND_BROADCAST, PostMessageW, RegisterWindowMessageW, FAPPCOMMAND_MASK, WM_APPCOMMAND, WM_CONTEXTMENU,
    WM_DEVICECHANGE, WM_KEYDOWN, WM_KEYUP, WM_NCXBUTTONDBLCLK, WM_NCXBUTTONDOWN, WM_NCXBUTTONUP,
    WM_XBUTTONDBLCLK, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1, XBUTTON2,
};

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static MSG_RUN: AtomicU32 = AtomicU32::new(0);
static MSG_COLORS: AtomicU32 = AtomicU32::new(0);
/// Laufwerk eingesteckt/ausgeworfen (WM_DEVICECHANGE): Laufwerksliste sofort neu lesen.
pub static DEVICES_CHANGED: AtomicBool = AtomicBool::new(false);
/// Zählt geänderte Laufwerkslisten (an-/abgesteckt); offene "Dieser PC"-Ansichten laden dann neu.
pub static DRIVES_GEN: AtomicU64 = AtomicU64::new(0);

/// Wofür ein Menü ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// Auswahl in der Liste.
    Items,
    /// Freie Fläche der Liste.
    Background,
    /// Eintrag der Seitenleiste.
    Side { pinned: bool },
}

/// Menü-Auftrag. `targets` sind Parsing-Namen (Pfad oder `::{…}`).
#[derive(Clone, Debug)]
pub struct MenuReq {
    pub pane: usize,
    pub kind: MenuKind,
    pub targets: Vec<String>,
    /// Statt `targets`: echte Shell-Adressen (für Einträge virtueller Orte wie dem Papierkorb,
    /// deren Parsing-Name auf eine andere Datei zeigen würde).
    pub pidls: Vec<Pidl>,
    /// Ordner, in dem das Menü geöffnet wurde.
    pub dir: Option<PathBuf>,
    pub own: Vec<Option<OwnItem>>,
    pub fallback: Vec<Option<OwnItem>>,
    /// Verben, die die App selbst erledigt.
    pub intercept: Vec<&'static str>,
    pub screen: (i32, i32),
    pub extended: bool,
    pub ctrl: bool,
}

pub enum Request {
    Menu(MenuReq),
    Drag { pane: usize, targets: Vec<String> },
    /// Shell-Verb ohne Menü ausführen (z. B. "delete" im Papierkorb; zeigt eigene Rückfragen).
    Verb { pane: usize, pidls: Vec<Pidl>, verb: &'static str },
}

pub enum Outcome {
    Own { id: u32, req: MenuReq },
    Verb { verb: String, req: MenuReq },
    /// `verb` = ausgeführter Windows-Befehl, `None` bei Abbruch.
    Invoked { req: MenuReq, verb: Option<String> },
    Failed { msg: String, pane: usize },
    DragDone,
    VerbDone { pane: usize },
}

struct Zone {
    rect: egui::Rect,
    target: String,
    prio: u8,
}

thread_local! {
    static CTX: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
    static PENDING: RefCell<Option<Request>> = const { RefCell::new(None) };
    static RESULTS: RefCell<Vec<Outcome>> = const { RefCell::new(Vec::new()) };
    static MOVED: RefCell<Vec<(PathBuf, PathBuf)>> = const { RefCell::new(Vec::new()) };
    static COLORS_CHANGED: Cell<bool> = const { Cell::new(false) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static ZONES: RefCell<Vec<Zone>> = const { RefCell::new(Vec::new()) };
    static ZONES_NEXT: RefCell<Vec<Zone>> = const { RefCell::new(Vec::new()) };
    static PPP: Cell<f32> = const { Cell::new(1.0) };
    static HOVER: RefCell<Option<String>> = const { RefCell::new(None) };
    static DRAGGING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static RELEASE: Cell<bool> = const { Cell::new(false) };
    static KEY_MENU: Cell<bool> = const { Cell::new(false) };
    /// Nach Menü/Ziehen: winit hat die Maus als "draußen" vermerkt, kennt aber noch die alte Position.
    static POS_STALE: Cell<bool> = const { Cell::new(false) };
    static PASTE_KEY: Cell<bool> = const { Cell::new(false) };
    static HISTORY: RefCell<Vec<History>> = const { RefCell::new(Vec::new()) };
    static LAST_HISTORY: Cell<Option<(History, u32, Instant)>> = const { Cell::new(None) };
    static FOCUS_RECTS: RefCell<HashMap<PathBuf, egui::Rect>> = RefCell::new(HashMap::new());
}

fn repaint() {
    CTX.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            c.request_repaint();
        }
    });
}

pub fn hwnd() -> Option<HWND> {
    let h = HWND_RAW.load(Ordering::Relaxed);
    (h != 0).then_some(HWND(h as *mut _))
}

pub fn hwnd_isize() -> Option<isize> {
    let h = HWND_RAW.load(Ordering::Relaxed);
    (h != 0).then_some(h)
}

/// Einmal beim Start (UI-Thread, nach dem Anlegen des Fensters).
pub fn install(hwnd_raw: isize, ctx: &egui::Context) -> Result<(), String> {
    if hwnd_raw == 0 {
        return Err("kein Fenster".into());
    }
    HWND_RAW.store(hwnd_raw, Ordering::Relaxed);
    CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
    let h = HWND(hwnd_raw as *mut _);
    unsafe {
        let id = RegisterWindowMessageW(w!("LunoxFiles.Shell.Run"));
        MSG_RUN.store(id, Ordering::Relaxed);
        if !SetWindowSubclass(h, Some(subclass_proc), 0x464C, 0).as_bool() {
            return Err("Fenster-Haken fehlgeschlagen".into());
        }
        MSG_COLORS.store(RegisterWindowMessageW(w!("LunoxFiles.Ordnerfarben")), Ordering::Relaxed);
    }
    let hit: dnd::HitTest = Box::new(hit_test);
    let hover: dnd::HoverNotify = Box::new(|t| {
        HOVER.with(|h| *h.borrow_mut() = t);
        repaint();
    });
    let moving: dnd::MoveNotify = Box::new(|paths, target| {
        let dir = PathBuf::from(target);
        MOVED.with(|m| m.borrow_mut().extend(paths.into_iter().filter_map(|p| Some((p.clone(), dir.join(p.file_name()?))))));
        repaint();
    });
    dnd::register(h, hit, hover, moving).map_err(|e| format!("Ablegen nicht verfügbar: {e}"))
}

/// Seit dem letzten Bild abgelegte Einträge, die Windows gerade verschiebt (alt, neu).
pub fn take_moved() -> Vec<(PathBuf, PathBuf)> {
    MOVED.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

/// Hat ein anderes Fenster Ordnerfarben geändert?
pub fn take_colors_changed() -> bool {
    COLORS_CHANGED.replace(false)
}

/// Allen Fenstern sagen, dass sich Ordnerfarben geändert haben.
pub fn announce_colors() {
    let id = MSG_COLORS.load(Ordering::Relaxed);
    if id != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND_BROADCAST), id, WPARAM(0), LPARAM(0));
        }
    }
}

/// Auftrag ablegen; läuft gleich nach diesem Bild. `false`, wenn gerade schon etwas läuft.
pub fn request(r: Request) -> bool {
    let Some(h) = hwnd() else { return false };
    if BUSY.get() || PENDING.with(|p| p.borrow().is_some()) {
        return false;
    }
    PENDING.with(|p| *p.borrow_mut() = Some(r));
    unsafe { PostMessageW(Some(h), MSG_RUN.load(Ordering::Relaxed), WPARAM(0), LPARAM(0)).is_ok() }
}

/// Läuft gerade ein Menübefehl oder Ziehen? Für jeden Faden lesbar, anders als `busy()`.
static IN_ARBEIT: AtomicBool = AtomicBool::new(false);

/// Kopiert oder verschiebt Windows noch im Auftrag dieses Fensters (Ablegen, "Einfügen" im Windows-Menü)?
pub fn shell_arbeitet() -> bool {
    IN_ARBEIT.load(Ordering::Relaxed) || dnd::legt_ab()
}

pub fn busy() -> bool {
    BUSY.get() || PENDING.with(|p| p.borrow().is_some())
}

pub fn take_results() -> Vec<Outcome> {
    RESULTS.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

// ---------- Ablage-Zonen (für Ziehen & Ablegen) ----------

/// Zu Beginn jedes Bildes.
pub fn begin_frame() {
    ZONES_NEXT.with(|z| z.borrow_mut().clear());
}

/// Am Ende jedes Bildes: gesammelte Zonen werden aktiv.
pub fn end_frame(ppp: f32) {
    PPP.set(ppp.max(0.25));
    ZONES_NEXT.with(|n| ZONES.with(|z| std::mem::swap(&mut *z.borrow_mut(), &mut *n.borrow_mut())));
}

/// Fläche, auf die man ablegen kann (`target` = Ordnerpfad oder Parsing-Name). Höhere `prio` gewinnt.
pub fn add_zone(rect: egui::Rect, target: impl Into<String>, prio: u8) {
    if rect.is_positive() {
        let target = target.into();
        ZONES_NEXT.with(|z| z.borrow_mut().push(Zone { rect, target, prio }));
    }
}

/// Wird gerade etwas über diesem Ziel gezogen?
pub fn is_hover(target: &str) -> bool {
    HOVER.with(|h| h.borrow().as_deref().is_some_and(|t| t.eq_ignore_ascii_case(target)))
}

fn hit_test(x: i32, y: i32) -> Option<String> {
    let h = hwnd()?;
    let mut pt = POINT { x, y };
    unsafe {
        let _ = ScreenToClient(h, &mut pt);
    }
    let ppp = PPP.get();
    let p = egui::pos2(pt.x as f32 / ppp, pt.y as f32 / ppp);
    let dragging = DRAGGING.with(|d| d.borrow().clone());
    ZONES.with(|z| {
        let z = z.borrow();
        let mut best: Option<&Zone> = None;
        for zone in z.iter() {
            if !zone.rect.contains(p) {
                continue;
            }
            if dragging.iter().any(|d| d.eq_ignore_ascii_case(&zone.target)) {
                continue;
            }
            if best.is_none_or(|b| zone.prio > b.prio) {
                best = Some(zone);
            }
        }
        best.map(|b| b.target.clone())
    })
}

// ---------- Koordinaten ----------

/// egui-Punkt (Fenster) → Bildschirmpixel.
pub fn to_screen(p: egui::Pos2) -> (i32, i32) {
    let ppp = PPP.get();
    let mut pt = POINT { x: (p.x * ppp).round() as i32, y: (p.y * ppp).round() as i32 };
    if let Some(h) = hwnd() {
        unsafe {
            let _ = ClientToScreen(h, &mut pt);
        }
    }
    (pt.x, pt.y)
}

pub fn cursor_screen() -> (i32, i32) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (pt.x, pt.y)
}

/// Mauszeiger in egui-Punkten (auch außerhalb des Fensters).
pub fn cursor_points() -> egui::Pos2 {
    let (x, y) = cursor_screen();
    let mut pt = POINT { x, y };
    if let Some(h) = hwnd() {
        unsafe {
            let _ = ScreenToClient(h, &mut pt);
        }
    }
    let ppp = PPP.get();
    egui::pos2(pt.x as f32 / ppp, pt.y as f32 / ppp)
}

/// Zeile mit dem Fokus merken (für die Kontextmenü-Taste).
pub fn set_focus_rect(dir: &std::path::Path, rect: egui::Rect) {
    FOCUS_RECTS.with(|f| {
        let mut f = f.borrow_mut();
        if f.len() > 64 {
            f.clear();
        }
        f.insert(dir.to_path_buf(), rect);
    });
}

pub fn focus_rect(dir: &std::path::Path) -> Option<egui::Rect> {
    FOCUS_RECTS.with(|f| f.borrow().get(dir).copied())
}

// ---------- Ereignisse aus dem Haken ----------

/// Nach einem Ziehen: Maustaste in egui loslassen (OLE hat das Loslassen geschluckt).
/// Aktuell gedrückte Umschalt-/Strg-/Alt-Tasten (für nachgereichte Maus-Ereignisse).
pub fn modifiers() -> egui::Modifiers {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
    let down = |vk: i32| unsafe { GetKeyState(vk) } < 0;
    let ctrl = down(0x11);
    egui::Modifiers { alt: down(0x12), ctrl, shift: down(0x10), mac_cmd: false, command: ctrl }
}

pub fn take_release() -> bool {
    RELEASE.replace(false)
}

/// Kontextmenü-Taste oder Umschalt+F10 gedrückt.
pub fn take_key_menu() -> bool {
    KEY_MENU.replace(false)
}

/// Strg+V gedrückt (egui meldet das nur, wenn Text in der Zwischenablage liegt).
pub fn take_paste_key() -> bool {
    PASTE_KEY.replace(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum History {
    Back,
    Forward,
}

pub fn take_history() -> Vec<History> {
    HISTORY.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

// Die Seitentasten können auch als Browser-Tasten oder Anwendungsbefehl ankommen.
// Beide Flanken behandeln, damit DefWindowProc keinen zweiten Befehl erzeugt.
fn history_message(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let (direction, source, result) = match msg {
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP | WM_NCXBUTTONDOWN | WM_NCXBUTTONDBLCLK | WM_NCXBUTTONUP => {
            let dir = match (wp.0 >> 16) as u16 {
                XBUTTON1 => History::Back,
                XBUTTON2 => History::Forward,
                _ => return None,
            };
            if matches!(msg, WM_XBUTTONUP | WM_NCXBUTTONUP) {
                return Some(LRESULT(1));
            }
            (dir, WM_XBUTTONDOWN, LRESULT(1))
        }
        WM_APPCOMMAND => {
            let dir = match APPCOMMAND_ID((lp.0 as u32 >> 16) & !FAPPCOMMAND_MASK) {
                APPCOMMAND_BROWSER_BACKWARD => History::Back,
                APPCOMMAND_BROWSER_FORWARD => History::Forward,
                _ => return None,
            };
            (dir, msg, LRESULT(1))
        }
        WM_KEYDOWN | WM_KEYUP => {
            let dir = match VIRTUAL_KEY(wp.0 as u16) {
                VK_BROWSER_BACK => History::Back,
                VK_BROWSER_FORWARD => History::Forward,
                _ => return None,
            };
            if msg == WM_KEYUP || lp.0 & (1 << 30) != 0 {
                return Some(LRESULT(0));
            }
            (dir, msg, LRESULT(0))
        }
        _ => return None,
    };
    // Manche Treiber schicken zusätzlich einen zweiten Nachrichtentyp. Zwei echte
    // Klicks derselben Art dagegen auch im selben Bild in Reihenfolge abarbeiten.
    let duplicate = LAST_HISTORY.get().is_some_and(|(d, s, t)| {
        d == direction && s != source && t.elapsed() < Duration::from_millis(50)
    });
    if !duplicate && !busy() {
        LAST_HISTORY.set(Some((direction, source, Instant::now())));
        HISTORY.with(|queue| queue.borrow_mut().push(direction));
        repaint();
    }
    Some(result)
}

unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    // Paket 8: Schließen = verstecken (Infobereich), Start im Hintergrund
    if let Some(r) = crate::tray::main_hook(msg, lp) {
        return r;
    }
    if let Some(r) = crate::titlebar::hook(hwnd, msg, wp, lp) {
        return r;
    }
    if let Some(r) = ctxmenu::handle_menu_msg(msg, wp, lp) {
        return r;
    }
    if let Some(r) = history_message(msg, wp, lp) {
        return r;
    }
    let run = MSG_RUN.load(Ordering::Relaxed);
    if run != 0 && msg == run {
        let _ = catch_unwind(AssertUnwindSafe(|| run_pending(hwnd)));
        return LRESULT(0);
    }
    if msg != 0 && msg == MSG_COLORS.load(Ordering::Relaxed) {
        COLORS_CHANGED.set(true);
        repaint();
        return LRESULT(0);
    }
    match msg {
        WM_DEVICECHANGE => {
            DEVICES_CHANGED.store(true, Ordering::Relaxed);
            repaint();
        }
        WM_CONTEXTMENU if (lp.0 as u32) == u32::MAX => {
            // Kontextmenü-Taste / Umschalt+F10 (bei Mausklick ist lParam die Position)
            KEY_MENU.set(true);
            repaint();
            return LRESULT(0);
        }
        // WM_MOUSELEAVE (auch beim Öffnen eines Shell-Menüs): egui verwirft die Mausposition.
        // Kommt die Maus an genau derselben Stelle zurück, meldet winit keine Bewegung (es vergleicht mit der
        // alten Position), und egui-winit verwirft den nächsten Klick. Deshalb danach einmal eine Bewegung
        // um 1 px und zurück nachreichen.
        0x02A3 => POS_STALE.set(true),
        0x0200 | 0x0201 | 0x0204 | 0x0207 if POS_STALE.get() => {
            POS_STALE.set(false);
            let x = (lp.0 & 0xFFFF) as u16 as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let nudged = LPARAM(((y as isize & 0xFFFF) << 16) | ((x + 1) as isize & 0xFFFF));
            unsafe {
                DefSubclassProc(hwnd, 0x0200, wp, nudged);
                if msg != 0x0200 {
                    DefSubclassProc(hwnd, 0x0200, wp, lp);
                }
            }
        }
        WM_KEYDOWN if wp.0 == 'V' as usize => {
            let ctrl = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) } < 0;
            let alt = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x12) } < 0;
            if ctrl && !alt {
                PASTE_KEY.set(true);
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

fn run_pending(hwnd: HWND) {
    let Some(req) = PENDING.with(|p| p.borrow_mut().take()) else { return };
    BUSY.set(true);
    IN_ARBEIT.store(true, Ordering::Relaxed);
    let out = match req {
        Request::Menu(m) => run_menu(hwnd, m),
        Request::Verb { pane, pidls, verb } => match ctxmenu::invoke_verb(hwnd, &Target::Items(&pidls), verb) {
            Ok(()) => Outcome::VerbDone { pane },
            Err(e) => Outcome::Failed { msg: format!("Befehl fehlgeschlagen: {}", e.message()), pane },
        },
        Request::Drag { pane, targets } => {
            let pidls: Vec<Pidl> = targets.iter().filter_map(|t| Pidl::parse(t).ok()).collect();
            DRAGGING.with(|d| *d.borrow_mut() = targets.clone());
            let r = if pidls.is_empty() { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)) } else { dnd::drag(hwnd, &pidls) };
            DRAGGING.with(|d| d.borrow_mut().clear());
            HOVER.with(|h| *h.borrow_mut() = None);
            RELEASE.set(true);
            match r {
                Ok(_) => Outcome::DragDone,
                Err(e) => Outcome::Failed { msg: format!("Ziehen nicht möglich: {}", e.message()), pane },
            }
        }
    };
    BUSY.set(false);
    IN_ARBEIT.store(false, Ordering::Relaxed);
    POS_STALE.set(true);
    RESULTS.with(|r| r.borrow_mut().push(out));
    repaint();
}

fn run_menu(hwnd: HWND, m: MenuReq) -> Outcome {
    let pidls: Vec<Pidl> = if m.pidls.is_empty() { m.targets.iter().filter_map(|t| Pidl::parse(t).ok()).collect() } else { m.pidls.clone() };
    let target = if m.kind == MenuKind::Background && !pidls.is_empty() {
        Target::Background(&pidls[0])
    } else {
        Target::Items(&pidls)
    };
    let shift = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) } < 0;
    let opt = Options {
        hwnd,
        x: m.screen.0,
        y: m.screen.1,
        extended: m.extended || shift,
        dir: m.dir.as_deref(),
        ctrl: m.ctrl,
        shift,
        umbenennen: !matches!(m.kind, MenuKind::Side { .. }),
    };
    let intercept = |v: &str| m.intercept.iter().any(|x| x.eq_ignore_ascii_case(v));
    match ctxmenu::show(&target, &m.own, &m.fallback, &opt, &intercept) {
        Ok(Choice::Own(id)) => Outcome::Own { id, req: m },
        Ok(Choice::Verb(verb)) => Outcome::Verb { verb, req: m },
        Ok(Choice::Invoked(verb)) => Outcome::Invoked { req: m, verb: Some(verb) },
        Ok(Choice::Cancel) => Outcome::Invoked { req: m, verb: None },
        Err(e) => Outcome::Failed { msg: format!("Menü-Befehl fehlgeschlagen: {}", e.message()), pane: m.pane },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::FAPPCOMMAND_MOUSE;

    #[test]
    fn side_buttons_navigate_once_per_click_in_order() {
        let back = WPARAM((XBUTTON1 as usize) << 16);
        let forward = WPARAM((XBUTTON2 as usize) << 16);
        for msg in [WM_XBUTTONDOWN, WM_XBUTTONUP, WM_XBUTTONDBLCLK, WM_XBUTTONUP] {
            assert_eq!(history_message(msg, back, LPARAM(0)), Some(LRESULT(1)));
        }
        history_message(WM_NCXBUTTONDOWN, forward, LPARAM(0));
        history_message(WM_NCXBUTTONUP, forward, LPARAM(0));
        assert_eq!(take_history(), [History::Back, History::Back, History::Forward]);
        assert!(take_history().is_empty());
    }

    #[test]
    fn browser_commands_and_driver_duplicates() {
        let cmd = LPARAM(((FAPPCOMMAND_MOUSE | APPCOMMAND_BROWSER_BACKWARD.0) << 16) as isize);
        assert_eq!(history_message(WM_APPCOMMAND, WPARAM(0), cmd), Some(LRESULT(1)));
        assert_eq!(take_history(), [History::Back]);
        let key = WPARAM(VK_BROWSER_FORWARD.0 as usize);
        history_message(WM_KEYDOWN, key, LPARAM(0));
        history_message(WM_KEYDOWN, key, LPARAM(1 << 30));
        history_message(WM_KEYUP, key, LPARAM(0));
        assert_eq!(take_history(), [History::Forward]);
        LAST_HISTORY.set(Some((History::Back, WM_XBUTTONDOWN, Instant::now())));
        history_message(WM_APPCOMMAND, WPARAM(0), cmd);
        assert!(take_history().is_empty());
        assert_eq!(history_message(WM_APPCOMMAND, WPARAM(0), LPARAM(3 << 16)), None);
        assert_eq!(history_message(WM_KEYDOWN, WPARAM(0x56), LPARAM(0)), None);
    }
}
