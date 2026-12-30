//! Eine Hauptinstanz je Benutzer für Infobereich, Win+E und weitere Fenster.
//!
//! - Ein zweiter Start (Doppelklick auf Ordner, Win+E, Startmenü) findet die laufende Instanz über ein
//!   unsichtbares Fenster mit fester Klasse, schickt ihr den Auftrag per `WM_COPYDATA` und beendet sich.
//! - Nur das Hauptfenster kann sich im Infobereich verstecken. Ein weiterer Start bei sichtbarem
//!   Fenster öffnet ein eigenständiges Zusatzfenster. Ordner und Suchen bleiben neue Tabs.
//! - Klasse und Sperre hängen am Einstellungsordner: Testläufe mit eigenem `APPDATA` stören die echte
//!   Instanz nicht.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, FindWindowW,
    GetCursorPos, GetSystemMetrics, GetWindowThreadProcessId, IsIconic, IsWindowVisible, LoadIconW, LoadImageW,
    PostMessageW, RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW, SetForegroundWindow, SetMenuDefaultItem,
    ShowWindow, TrackPopupMenu, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING,
    SMTO_ABORTIFHUNG, SM_CXSMICON, SM_CYSMICON, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOWPOS, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_COPYDATA,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_POPUP, CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_QUIT,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_RWIN, VK_SHIFT,
};

/// Kennung in `COPYDATASTRUCT.dwData` ("FL").
const COPY_ID: usize = 0x464C;
const TRAY_MSG: u32 = WM_APP + 0x46;
const TRAY_UID: u32 = 1;
/// Win+E wurde gedrückt (vom Tastatur-Haken an das unsichtbare Fenster geschickt).
const WIN_E_MSG: u32 = WM_APP + 0x47;
static HOTKEY_THREAD: Mutex<Option<(u32, std::thread::JoinHandle<()>)>> = Mutex::new(None);
static E_SWALLOWED: AtomicBool = AtomicBool::new(false);
static WIN_KEYS: AtomicU32 = AtomicU32::new(0);

static MAIN: AtomicIsize = AtomicIsize::new(0);
static IPC: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static CTX: OnceLock<egui::Context> = OnceLock::new();
static INBOX: Mutex<Vec<Cmd>> = Mutex::new(Vec::new());
/// Schließen versteckt nur (Einstellung "im Infobereich weiterlaufen").
pub static TRAY_MODE: AtomicBool = AtomicBool::new(true);
/// "Beenden" gewählt: Schließen wirklich durchlassen.
pub static QUIT: AtomicBool = AtomicBool::new(false);
/// Start mit `--tray`: das erste Zeigen (eframe nach dem ersten Bild) unterdrücken.
pub static START_HIDDEN: AtomicBool = AtomicBool::new(false);
/// Fenster wurde per Schließen versteckt: Einstellungen speichern.
pub static HIDDEN_NOW: AtomicBool = AtomicBool::new(false);
static ICON_ON: AtomicBool = AtomicBool::new(false);

/// Auftrag an die laufende Instanz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Ordner (oder virtueller Ort wie `::{…}`) in neuem Tab öffnen.
    Open(String),
    /// Einzelnen Eintrag im übergeordneten Ordner markieren (Explorer /select).
    Reveal(String),
    /// Mit "Überall"-Suche öffnen.
    Search(String),
    /// Zahnrad im Zusatzfenster: zentrale Einstellungen der Hauptinstanz.
    Settings,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// FNV-1a über den Einstellungsordner (klein geschrieben).
fn instance_tag() -> String {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    let s = base.to_string_lossy().to_lowercase();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn class_name() -> Vec<u16> {
    wide(&format!("{}Ipc-{}", flink_core::name::ID, instance_tag()))
}

/// Nachricht als Text: "open\t<pfad>", "reveal\t<pfad>", "suche\t<text>", "settings", "show", "quit".
pub fn encode(cmd: Option<&Cmd>) -> String {
    match cmd {
        Some(Cmd::Open(p)) => format!("open\t{p}"),
        Some(Cmd::Reveal(p)) => format!("reveal\t{p}"),
        Some(Cmd::Search(q)) => format!("suche\t{q}"),
        Some(Cmd::Settings) => "settings".to_string(),
        None => "show".to_string(),
    }
}

fn decode(s: &str) -> Option<Option<Cmd>> {
    let (k, v) = s.split_once('\t').unwrap_or((s, ""));
    match k {
        "open" if !v.is_empty() => Some(Some(Cmd::Open(v.to_string()))),
        "reveal" if !v.is_empty() => Some(Some(Cmd::Reveal(v.to_string()))),
        "suche" => Some(Some(Cmd::Search(v.to_string()))),
        "settings" => Some(Some(Cmd::Settings)),
        "show" => Some(None),
        _ => None,
    }
}

/// Fester Name, an dem das Setup merkt, dass Files läuft. Jeder Prozess mit Fenster hält ihn bis zum Ende.
pub fn setup_sperre(kennung: &str) {
    let name = wide(&format!("Local\\{kennung}"));
    unsafe {
        let _ = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
    }
}

/// Sperre für "nur eine Instanz". `false`: es läuft (oder startet gerade) schon eine.
pub fn claim() -> bool {
    let name = instanz_name();
    unsafe {
        match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
            // Griff bleibt bis zum Prozessende offen (gehört der Instanz)
            Ok(h) if GetLastError() == ERROR_ALREADY_EXISTS => {
                let _ = CloseHandle(h);
                false
            }
            Ok(_) => true,
            Err(_) => true,
        }
    }
}

fn instanz_name() -> Vec<u16> {
    wide(&format!("Local\\{}-{}", flink_core::name::ID, instance_tag()))
}

fn mutex_da(name: &[u16]) -> bool {
    unsafe {
        let Ok(h) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) else { return false };
        let _ = CloseHandle(h);
        true
    }
}

/// Läuft eine Instanz? Die Sperre aus claim() steht schon, bevor es das Fenster gibt.
pub fn laeuft() -> bool {
    mutex_da(&instanz_name()) || find_running().is_some()
}

/// Neue Fassung nach einem Wechsel: die alte läuft noch kurz, deshalb die Sperre nur mithalten.
pub fn claim_after_update() {
    let name = instanz_name();
    unsafe {
        // Griff bleibt bis zum Prozessende offen
        let _ = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
    }
}

pub(crate) fn find_running() -> Option<HWND> {
    let cls = class_name();
    unsafe { FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

fn secondary_name() -> Vec<u16> {
    wide(&format!("Local\\{}-Fenster-{}", flink_core::name::ID, instance_tag()))
}

/// Jedes Zusatzfenster hält den gleichen, separaten Mutex bis zum Prozessende offen.
/// Der Installer kann so vor dem Beenden der Hauptinstanz auf offene Fenster hinweisen.
pub fn secondary_running() -> bool {
    mutex_da(&secondary_name())
}

pub fn init_secondary(main: isize, ctx: &egui::Context) {
    MAIN.store(main, Ordering::Relaxed);
    let _ = CTX.set(ctx.clone());
    TRAY_MODE.store(false, Ordering::Relaxed);
    if !START_HIDDEN.load(Ordering::Relaxed) {
        mark_secondary();
    }
}

pub fn mark_secondary() {
    let name = secondary_name();
    unsafe {
        let _ = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
    }
}

/// Eigenständiges Fenster ohne zweiten Tastatur-Haken und ohne weiteres Symbol im Infobereich.
pub fn new_window(path: Option<&Path>) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut launch = Command::new(exe);
    launch.arg("--fenster");
    if let Some(p) = path {
        launch.arg(p);
    }
    let Ok(child) = launch.spawn() else { return false };
    unsafe {
        let _ = AllowSetForegroundWindow(child.id());
    }
    true
}

fn open_window() {
    if !main_visible() || !new_window(None) {
        show_main();
    }
}

/// Schickt einen Text an die laufende Instanz. `true` = angekommen und verstanden.
pub fn send(text: &str) -> bool {
    senden(text) == Some(true)
}

/// Nimmt die laufende Instanz gerade Nachrichten an? Beim Starten gibt es das Fenster schon, bevor sie zuhört.
pub fn antwortet() -> bool {
    let Some(h) = find_running() else { return false };
    unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None).0 != 0 }
}

/// `None`: keine Antwort (noch kein Fenster oder beschäftigt), sonst Ja oder Nein der Instanz.
fn senden(text: &str) -> Option<bool> {
    let h = find_running()?;
    let data: Vec<u16> = text.encode_utf16().collect();
    let cds = COPYDATASTRUCT { dwData: COPY_ID, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as *mut _ };
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // sonst blinkt das Fenster nur in der Taskleiste
        let _ = AllowSetForegroundWindow(pid);
        let mut res = 0usize;
        let ok = SendMessageTimeoutW(
            h,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const _ as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut res),
        );
        (ok.0 != 0).then_some(res == 1)
    }
}

/// So lange warten Setup, Zurücksetzen und Entfernen: ein schwacher PC braucht nach dem Start lange.
pub const ENDE_FRIST_MS: u64 = 60_000;

/// Bittet die laufende Instanz, sich zu beenden, und wartet bis zu `ms` darauf. `true` = keine läuft mehr.
pub fn quit_running(ms: u64) -> bool {
    warte_auf_ende(std::time::Duration::from_millis(ms), laeuft, || senden("quit"))
}

/// Bittet wiederholt, bis die Instanz antwortet. Ihr Nein (es wird noch kopiert) gilt sofort.
fn warte_auf_ende(frist: std::time::Duration, laeuft: impl Fn() -> bool, mut bitten: impl FnMut() -> Option<bool>) -> bool {
    let t = std::time::Instant::now();
    let mut zugesagt = false;
    loop {
        if !laeuft() {
            return true;
        }
        if t.elapsed() >= frist {
            return false;
        }
        if !zugesagt {
            match bitten() {
                Some(false) => return false,
                a => zugesagt = a.is_some(),
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Aufträge seit dem letzten Bild.
pub fn take_inbox() -> Vec<Cmd> {
    std::mem::take(&mut *INBOX.lock().unwrap())
}

fn main_hwnd() -> Option<HWND> {
    let h = MAIN.load(Ordering::Relaxed);
    (h != 0).then_some(HWND(h as *mut _))
}

fn repaint() {
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

/// Hauptfenster zeigen und nach vorne holen.
pub fn show_main() {
    // Wer das Fenster wieder öffnet, will es behalten
    BEENDEN_OFFEN.store(false, Ordering::Relaxed);
    START_HIDDEN.store(false, Ordering::Relaxed);
    if let Some(h) = main_hwnd() {
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            } else {
                // auch wenn schon "sichtbar": kostet nichts und repariert jeden Zwischenzustand
                let _ = ShowWindow(h, SW_SHOW);
            }
            let _ = SetForegroundWindow(h);
        }
    }
    repaint();
}

pub fn main_visible() -> bool {
    main_hwnd().is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
}

/// Versteckt oder minimiert.
pub fn fenster_weg() -> bool {
    !main_visible() || main_hwnd().is_some_and(|h| unsafe { IsIconic(h).as_bool() })
}

fn minimize_main() {
    if let Some(h) = main_hwnd() {
        unsafe {
            let _ = ShowWindow(h, SW_MINIMIZE);
        }
    }
}

pub fn hide_main() {
    if let Some(h) = main_hwnd() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    HIDDEN_NOW.store(true, Ordering::Relaxed);
    repaint();
}

/// "Beenden" oder Schließen, während noch Aufträge laufen: wird nach dem letzten nachgeholt.
pub static BEENDEN_OFFEN: AtomicBool = AtomicBool::new(false);

#[derive(Debug, PartialEq)]
enum Schliessen {
    Verstecken,
    SpaeterBeenden,
    Durchlassen,
}

fn beim_schliessen(tray: bool, arbeitet: bool) -> Schliessen {
    match (tray, arbeitet) {
        (true, _) => Schliessen::Verstecken,
        (false, true) => Schliessen::SpaeterBeenden,
        (false, false) => Schliessen::Durchlassen,
    }
}

/// "Beenden": Schließen durchlassen. Falls eframe bei verstecktem Fenster nicht mehr dazu kommt,
/// endet der Prozess nach 3 s von selbst (Einstellungen sind beim Verstecken schon gespeichert).
pub fn quit() {
    // Sonst bräche das Ende ein laufendes Kopieren oder Verschieben mittendrin ab
    if crate::shellui::jobs_running() {
        BEENDEN_OFFEN.store(true, Ordering::Relaxed);
        if TRAY_MODE.load(Ordering::Relaxed) {
            hide_main();
        } else {
            minimize_main();
        }
        return;
    }
    QUIT.store(true, Ordering::Relaxed);
    remove_icon();
    if let Some(h) = main_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    repaint();
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        std::process::exit(0);
    });
}

/// Vom Fenster-Unterklassen-Verfahren (shellhost) zuerst aufgerufen.
pub fn main_hook(msg: u32, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_CLOSE if !QUIT.load(Ordering::Relaxed) => match beim_schliessen(TRAY_MODE.load(Ordering::Relaxed), crate::shellui::jobs_running()) {
            Schliessen::Durchlassen => None,
            Schliessen::SpaeterBeenden => {
                BEENDEN_OFFEN.store(true, Ordering::Relaxed);
                minimize_main();
                Some(LRESULT(0))
            }
            Schliessen::Verstecken => {
                hide_main();
                Some(LRESULT(0))
            }
        },
        WM_WINDOWPOSCHANGING if START_HIDDEN.load(Ordering::Relaxed) => {
            // Start im Hintergrund: eframe zeigt das Fenster nach dem ersten Bild. Das Zeigen hier
            // abfangen; Windows setzt den Sichtbar-Stil trotzdem, den nimmt WM_WINDOWPOSCHANGED zurück.
            let wp = lp.0 as *mut WINDOWPOS;
            if !wp.is_null() {
                unsafe {
                    (*wp).flags &= !SWP_SHOWWINDOW;
                }
            }
            None
        }
        WM_WINDOWPOSCHANGED if START_HIDDEN.load(Ordering::Relaxed) => {
            if let Some(h) = main_hwnd() {
                if unsafe { IsWindowVisible(h).as_bool() } {
                    unsafe {
                        let _ = ShowWindow(h, SW_HIDE);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn load_icon() -> HICON {
    unsafe {
        let inst = GetModuleHandleW(PCWSTR::null()).ok();
        let cx = GetSystemMetrics(SM_CXSMICON);
        let cy = GetSystemMetrics(SM_CYSMICON);
        // Symbol 1 aus der exe (app/build.rs)
        if let Some(i) = inst {
            if let Ok(h) = LoadImageW(Some(i.into()), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
                return HICON(h.0);
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

fn icon_data() -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(IPC.load(Ordering::Relaxed) as *mut _),
        uID: TRAY_UID,
        ..Default::default()
    };
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = TRAY_MSG;
    nid.hIcon = load_icon();
    let tip: Vec<u16> = flink_core::name::APP.encode_utf16().collect();
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

pub fn add_icon() {
    if IPC.load(Ordering::Relaxed) == 0 || ICON_ON.load(Ordering::Relaxed) {
        return;
    }
    let nid = icon_data();
    if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
        ICON_ON.store(true, Ordering::Relaxed);
    }
}

pub fn remove_icon() {
    if !ICON_ON.swap(false, Ordering::Relaxed) {
        return;
    }
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(IPC.load(Ordering::Relaxed) as *mut _),
        uID: TRAY_UID,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// Infobereich an/aus (Einstellung).
pub fn set_tray_mode(on: bool) {
    TRAY_MODE.store(on, Ordering::Relaxed);
    if on {
        add_icon();
    } else {
        remove_icon();
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}

/// Eine unbelegte Taste antippen, damit Windows nach dem Loslassen von Win nicht das Startmenü öffnet
/// (und Flink dadurch auch das Recht bekommt, in den Vordergrund zu gehen).
fn tap_dummy_key() {
    let k = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
    };
    let inputs = [k(Default::default()), k(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Genau ein Fenster je Tastendruck, auch wenn Windows mehrere KEYDOWNs hintereinander liefert.
/// Nur nach angenommenem Auftrag unterdrücken wir Wiederholungen und das zugehörige KEYUP.
fn filter_e(held: &AtomicBool, msg: u32, accept: impl FnOnce() -> bool) -> bool {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if held.load(Ordering::Relaxed) {
                return true;
            }
            let accepted = accept();
            held.store(accepted, Ordering::Relaxed);
            accepted
        }
        WM_KEYUP | WM_SYSKEYUP => held.swap(false, Ordering::Relaxed),
        _ => false,
    }
}

fn post_win_e() -> bool {
    let win = WIN_KEYS.load(Ordering::Relaxed) != 0 || key_down(VK_LWIN.0 as i32) || key_down(VK_RWIN.0 as i32);
    let other = key_down(VK_CONTROL.0 as i32) || key_down(VK_MENU.0 as i32) || key_down(VK_SHIFT.0 as i32);
    let ipc = IPC.load(Ordering::Relaxed);
    if !win || other || ipc == 0 || QUIT.load(Ordering::Relaxed) {
        return false;
    }
    if unsafe { PostMessageW(Some(HWND(ipc as *mut _)), WIN_E_MSG, WPARAM(0), LPARAM(0)) }.is_err() {
        return false;
    }
    true
}

/// Tastatur-Haken: nur Win+E, alle Fensterarbeit übernimmt die Hauptinstanz asynchron.
unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        // GetAsyncKeyState kann im Hook noch den alten Zustand liefern.
        if kb.vkCode == VK_LWIN.0 as u32 || kb.vkCode == VK_RWIN.0 as u32 {
            let bit = if kb.vkCode == VK_LWIN.0 as u32 { 1 } else { 2 };
            if matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                WIN_KEYS.fetch_or(bit, Ordering::Relaxed);
            } else {
                WIN_KEYS.fetch_and(!bit, Ordering::Relaxed);
            }
        }
        if kb.vkCode == 0x45 && filter_e(&E_SWALLOWED, wp.0 as u32, post_win_e) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Windows entfernt einen zu langsamen Tastatur-Haken still. Daher eine eigene Nachrichtenschleife,
/// unabhängig von Ordnerzugriffen, Shell-Menüs und Grafiktreiber im UI-Thread.
fn hotkey_loop(ready: std::sync::mpsc::SyncSender<Result<u32, String>>) {
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let hook = GetModuleHandleW(PCWSTR::null())
            .and_then(|inst| SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), Some(inst.into()), 0));
        let hook = match hook {
            Ok(h) => h,
            Err(e) => {
                let _ = ready.send(Err(format!("Win+E konnte nicht aktiviert werden: {e}")));
                return;
            }
        };
        if ready.send(Ok(GetCurrentThreadId())).is_ok() {
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = DispatchMessageW(&msg);
            }
        }
        let _ = UnhookWindowsHookEx(hook);
        WIN_KEYS.store(0, Ordering::Relaxed);
        E_SWALLOWED.store(false, Ordering::Relaxed);
    }
}

fn local_hotkey(on: bool) -> Result<(), String> {
    let mut slot = HOTKEY_THREAD.lock().map_err(|_| "Win+E ist nicht verfügbar")?;
    if let Some((id, thread)) = slot.as_ref() {
        if !thread.is_finished() {
            if on {
                return Ok(());
            }
            unsafe { PostThreadMessageW(*id, WM_QUIT, WPARAM(0), LPARAM(0)) }
                .map_err(|e| format!("Win+E konnte nicht ausgeschaltet werden: {e}"))?;
        }
        if let Some((_, thread)) = slot.take() {
            let _ = thread.join();
        }
    }
    if on {
        if IPC.load(Ordering::Relaxed) == 0 {
            return Err(concat!("Für Win+E muss das ", flink_core::app_name!(), "-Hauptfenster laufen.").into());
        }
        let (ready, rx) = std::sync::mpsc::sync_channel(1);
        let thread = std::thread::Builder::new().name("Win+E".into()).spawn(move || hotkey_loop(ready))
            .map_err(|e| format!("Win+E konnte nicht gestartet werden: {e}"))?;
        let id = rx.recv().map_err(|_| "Win+E konnte nicht gestartet werden")??;
        *slot = Some((id, thread));
    }
    Ok(())
}

// Ein eigener Nachrichtenprozess bleibt unabhängig davon, welches Flink-Fenster
// gerade den Fokus hat. Die Pipe endet auch bei unerwartetem Ende der Hauptinstanz.
pub fn hotkey_service() {
    use std::io::{Read, Write};
    let Some(hwnd) = find_running() else { return };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)); }
    if std::env::args().nth(2).and_then(|s| s.parse().ok()) != Some(pid) { return; }
    IPC.store(hwnd.0 as isize, Ordering::Relaxed);
    if local_hotkey(true).is_err() { return; }
    let mut out = std::io::stdout();
    if out.write_all(&[1]).and_then(|_| out.flush()).is_ok() {
        let _ = std::io::stdin().read(&mut [0u8]);
    }
    let _ = local_hotkey(false);
}

pub fn set_win_e(on: bool) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Child, Stdio};
    use std::os::windows::process::CommandExt;
    static SERVICE: Mutex<Option<Child>> = Mutex::new(None);
    let mut slot = SERVICE.lock().map_err(|_| "Win+E ist nicht verfügbar")?;
    if let Some(mut child) = slot.take() {
        if on && matches!(child.try_wait(), Ok(None)) {
            *slot = Some(child);
            return Ok(());
        }
        drop(child.stdin.take());
        let _ = child.wait();
    }
    if !on { return Ok(()); }
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("--win-e-dienst").arg(std::process::id().to_string())
        .creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped())
        .spawn().map_err(|e| e.to_string())?;
    let mut ready = [0u8];
    if child.stdout.take().is_none_or(|mut out| out.read_exact(&mut ready).is_err()) || ready != [1] {
        drop(child.stdin.take());
        let _ = child.wait();
        return Err("Win+E konnte nicht gestartet werden.".into());
    }
    *slot = Some(child);
    Ok(())
}

fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let open = wide(concat!(flink_core::app_name!(), " öffnen"));
        let quit_txt = wide("Beenden");
        let _ = AppendMenuW(m, MF_STRING, 1, PCWSTR(open.as_ptr()));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, 2, PCWSTR(quit_txt.as_ptr()));
        let _ = SetMenuDefaultItem(m, 1, 0);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // ohne Vordergrund schließt das Menü nicht beim Klick daneben
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        match cmd.0 {
            1 => show_main(),
            2 => quit(),
            _ => {}
        }
    }
}

unsafe extern "system" fn ipc_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let tb = TASKBAR_CREATED.load(Ordering::Relaxed);
    if tb != 0 && msg == tb {
        // Explorer neu gestartet: Symbol neu anmelden
        ICON_ON.store(false, Ordering::Relaxed);
        if TRAY_MODE.load(Ordering::Relaxed) {
            add_icon();
        }
        return LRESULT(0);
    }
    match msg {
        WM_COPYDATA => {
            let cds = lp.0 as *const COPYDATASTRUCT;
            if cds.is_null() {
                return LRESULT(0);
            }
            let (id, len, ptr) = unsafe { ((*cds).dwData, (*cds).cbData as usize / 2, (*cds).lpData as *const u16) };
            if id != COPY_ID || ptr.is_null() || len > 32 * 1024 {
                return LRESULT(0);
            }
            let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) });
            if text == "quit" {
                // Setup und Entfernen bekommen ein Nein statt eines späteren Endes
                if crate::shellui::jobs_running() {
                    return LRESULT(0);
                }
                quit();
                return LRESULT(1);
            }
            match decode(&text) {
                Some(Some(c)) => {
                    INBOX.lock().unwrap().push(c);
                    show_main();
                    LRESULT(1)
                }
                Some(None) => {
                    open_window();
                    LRESULT(1)
                }
                None => LRESULT(0),
            }
        }
        WIN_E_MSG => {
            // SendInput im Hook selbst kann die Eingabeschleife bis zum Windows-Timeout blockieren.
            tap_dummy_key();
            open_window();
            LRESULT(0)
        }
        TRAY_MSG => {
            match (lp.0 as u32) & 0xFFFF {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_main(),
                WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Startet die Empfangsseite: unsichtbares Fenster (bekommt Aufträge, Infobereich-Klicks und die
/// Meldung "Taskleiste neu erstellt") und auf Wunsch das Symbol.
pub fn start(main: isize, ctx: &egui::Context, tray: bool) -> Result<(), String> {
    MAIN.store(main, Ordering::Relaxed);
    let _ = CTX.set(ctx.clone());
    TRAY_MODE.store(tray, Ordering::Relaxed);
    let cls = class_name();
    unsafe {
        let inst = GetModuleHandleW(PCWSTR::null()).map_err(|e| e.message())?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(ipc_proc),
            hInstance: inst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("Fensterklasse nicht anlegbar".into());
        }
        // Oberstes, nie gezeigtes Fenster (kein HWND_MESSAGE: das bekäme "TaskbarCreated" nicht)
        let title = wide(flink_core::name::APP);
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW | WINDOW_EX_STYLE(0),
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .map_err(|e| e.message())?;
        IPC.store(h.0 as isize, Ordering::Relaxed);
        let tbname = wide("TaskbarCreated");
        TASKBAR_CREATED.store(RegisterWindowMessageW(PCWSTR(tbname.as_ptr())), Ordering::Relaxed);
    }
    if tray {
        add_icon();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_roundtrip() {
        for c in [Cmd::Open("C:\\Users".into()), Cmd::Open("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".into()), Cmd::Search("foto 12".into())] {
            assert_eq!(decode(&encode(Some(&c))), Some(Some(c)));
        }
        assert_eq!(decode("show"), Some(None));
        assert_eq!(decode(&encode(Some(&Cmd::Settings))), Some(Some(Cmd::Settings)));
        let reveal = Cmd::Reveal(r"C:\Bilder\Mein Foto.png".to_string());
        assert_eq!(decode(&encode(Some(&reveal))), Some(Some(reveal)));
        assert_eq!(decode("reveal\t"), None);
        assert_eq!(decode("open\t"), None);
        assert_eq!(decode("irgendwas"), None);
    }

    #[test]
    fn win_e_opens_once_per_press() {
        let held = AtomicBool::new(false);
        let mut calls = 0;
        for _ in 0..2 {
            for msg in [WM_KEYDOWN, WM_KEYDOWN, WM_SYSKEYDOWN] {
                assert!(filter_e(&held, msg, || { calls += 1; true }));
            }
            assert!(filter_e(&held, WM_KEYUP, || unreachable!()));
        }
        assert_eq!(calls, 2);
        assert!(!filter_e(&held, WM_SYSKEYDOWN, || false));
        assert!(!filter_e(&held, WM_SYSKEYUP, || unreachable!()));
    }
}

#[cfg(test)]
mod ende_tests {
    use super::{mutex_da, warte_auf_ende, wide};
    use std::cell::Cell;
    use std::time::Duration;

    /// Ohne echte Namen und Nachrichten: die träfen ein laufendes Programm.
    fn lauf(ms: u64, antworten: &[Option<bool>], weg_nach: usize) -> (bool, usize) {
        let gefragt = Cell::new(0);
        let geschaut = Cell::new(0);
        let ende = warte_auf_ende(
            Duration::from_millis(ms),
            || geschaut.replace(geschaut.get() + 1) < weg_nach,
            || antworten[gefragt.replace(gefragt.get() + 1)],
        );
        (ende, gefragt.get())
    }

    #[test]
    fn bitte_wird_wiederholt_und_ein_nein_gilt_sofort() {
        assert_eq!(lauf(5000, &[None, None, Some(true)], 5), (true, 3));
        assert_eq!(lauf(5000, &[Some(false)], 9), (false, 1));
        assert_eq!(lauf(5000, &[], 0), (true, 0));
        assert_eq!(lauf(0, &[], 9), (false, 0));
    }

    #[test]
    fn sperre_wird_erkannt() {
        use windows::Win32::System::Threading::CreateMutexW;
        let name = wide(&format!("Local\\flink-test-sperre-{}", std::process::id()));
        assert!(!mutex_da(&name));
        let h = unsafe { CreateMutexW(None, false, windows::core::PCWSTR(name.as_ptr())) }.unwrap();
        assert!(mutex_da(&name));
        unsafe { windows::Win32::Foundation::CloseHandle(h) }.unwrap();
        assert!(!mutex_da(&name));
    }
}

#[cfg(test)]
mod schliess_tests {
    use super::{beim_schliessen, Schliessen};
    #[test]
    fn auftraege_halten_das_ende_auf() {
        assert_eq!(beim_schliessen(true, true), Schliessen::Verstecken);
        assert_eq!(beim_schliessen(false, true), Schliessen::SpaeterBeenden);
        assert_eq!(beim_schliessen(false, false), Schliessen::Durchlassen);
    }
}
