//! Windows-Dialoge bleiben Eigentum der aufrufenden App. Nur bei einem erkannten
//! Dateidialog kommt Flink davor. Original, Dateitypprüfung und Rückfragen bleiben erhalten.
use std::cell::Cell;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::App;

pub fn filename_id() -> egui::Id { egui::Id::NULL.with("auswahl-dateiname") }

thread_local! {
    static WATCH: Cell<HWINEVENTHOOK> = Cell::new(HWINEVENTHOOK::default());
    static FOCUS: Cell<HWINEVENTHOOK> = Cell::new(HWINEVENTHOOK::default());
}
static OFFERED: Mutex<Vec<(isize,u32)>> = Mutex::new(Vec::new());
static DIALOGS: AtomicBool = AtomicBool::new(false);
static FOLDERS: AtomicBool = AtomicBool::new(false);
static READY: Mutex<Option<Child>> = Mutex::new(None);
static PENDING: Mutex<Option<String>> = Mutex::new(None);

// Ein vorbereitetes Fenster je Hauptinstanz. Über die private Pipe gehen nur
// Fensterkennung, Prozessnummer und Eingabefeld, niemals Dateiinhalte.
fn prepare() {
    let Ok(mut slot) = READY.lock() else { return };
    if !DIALOGS.load(Ordering::Acquire) {
        slot.take();
    } else if slot.is_none() {
        if let Ok(exe) = std::env::current_exe() {
            *slot = Command::new(exe).arg("--auswahl-bereit").stdin(Stdio::piped()).spawn().ok();
        }
    }
}

fn dispatch(dialog: isize, owner: u32, edit: isize) {
    if !DIALOGS.load(Ordering::Acquire) { return; }
    let child = READY.lock().ok().and_then(|mut slot| slot.take());
    let child = child.and_then(|mut c| {
        c.stdin.take().is_some_and(|mut pipe| writeln!(pipe, "{dialog} {owner} {edit}").is_ok()).then_some(c)
    }).or_else(|| {
        Command::new(std::env::current_exe().ok()?).arg("--auswahl").arg(dialog.to_string())
            .arg(owner.to_string()).arg(edit.to_string()).spawn().ok()
    });
    prepare();
    // Dieser Worker gehört der Hauptinstanz. Auch nach einem Absturz des
    // Auswahlfensters darf die aufrufende Anwendung nicht unsichtbar blockieren.
    if let Some(mut picker) = child {
        if picker.wait().is_ok_and(|status| !status.success()) {
            let h = HWND(dialog as *mut _);
            let field = HWND(edit as *mut _);
            if pid(h) == owner && pid(field) == owner && class_is(h, "#32770")
                && unsafe { GetAncestor(field, GA_ROOT) == h && !IsWindowVisible(h).as_bool() } {
                unsafe { let _ = ShowWindowAsync(h, SW_SHOW); }
            }
        }
    }
}

pub static STANDBY: AtomicBool = AtomicBool::new(false);

fn show_prepared(line: &str) -> Option<()> {
    let mut args = line.split_whitespace();
    let dialog = HWND(args.next()?.parse::<isize>().ok()? as *mut _);
    let process: u32 = args.next()?.parse().ok()?;
    let edit = HWND(args.next()?.parse::<isize>().ok()? as *mut _);
    let h = crate::shellhost::hwnd()?;
    let mut r = windows::Win32::Foundation::RECT::default();
    // Die Hauptinstanz hat den Dialog bereits erkannt. Nur das eigene Fenster
    // zeigen, bevor Ordnerzugriff und erneute Prüfung im UI-Thread beginnen.
    unsafe {
        if process == 0 || !can_deliver(process) || pid(dialog) != process || pid(edit) != process ||
            !class_is(dialog, "#32770") || (!class_is(edit, "Edit") && !class_is(edit,"ToolbarWindow32")) ||
            GetAncestor(edit, GA_ROOT) != dialog || !candidate(dialog) { return None; }
        GetWindowRect(dialog, &mut r).ok()?;
        if r.right <= r.left || r.bottom <= r.top { return None; }
        crate::tray::START_HIDDEN.store(false, Ordering::Relaxed);
        SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right-r.left, r.bottom-r.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS).ok()
    }
}

pub fn wait_for_dialog(ctx: egui::Context) {
    STANDBY.store(true, Ordering::Release);
    std::thread::spawn(move || {
        let mut line = String::new();
        if !matches!(std::io::stdin().read_line(&mut line), Ok(n) if n > 0) {
            // Hauptprogramm beendet oder Einstellung ausgeschaltet.
            std::process::exit(0);
        }
        let _ = show_prepared(&line);
        // Die Adressleiste existiert vor der Dateiliste. Erst nach vollständiger
        // Prüfung darf die Auswahl interaktiv werden. Kein Eingriff ins Original.
        let Some((head, raw)) = line.trim().rsplit_once(' ') else { std::process::exit(0) };
        let probe = HWND(raw.parse::<isize>().unwrap_or_default() as *mut _);
        let mut ready = line.clone();
        if class_is(probe, "ToolbarWindow32") {
            let mut ids = head.split_whitespace();
            let dialog = HWND(ids.next().and_then(|v| v.parse::<isize>().ok()).unwrap_or_default() as *mut _);
            let owner = ids.next().and_then(|v| v.parse().ok()).unwrap_or_default();
            let start = std::time::Instant::now();
            loop {
                if !candidate(dialog) || pid(dialog) != owner || start.elapsed() > Duration::from_millis(1300) {
                    std::process::exit(0);
                }
                if let Some(t) = Target::detect(dialog, owner) {
                    ready = format!("{head} {}", t.edit.0 as isize);
                    break;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        *PENDING.lock().unwrap() = Some(ready);
        ctx.request_repaint();
    });
}

pub fn activate(app: &mut App, ctx: &egui::Context) {
    let Some(line) = PENDING.lock().ok().and_then(|mut p| p.take()) else { return };
    let Some(p) = Picker::parse(line.split_whitespace().map(str::to_owned)) else {
        std::process::exit(0);
    };
    crate::tray::mark_secondary();
    let _ = app.settings.refresh_pins();
    app.settings.view = crate::settings::Settings::picker_view(app.settings.view);
    let dir = p.folder().unwrap_or_else(crate::home_dir);
    app.panes[0].tabs[0] = crate::Tab::open(dir, Default::default(), &mut app.cache, app.waker.clone());
    app.picker = Some(p);
    STANDBY.store(false, Ordering::Release);
    ctx.request_repaint();
}

/// Wird ausschließlich von der Hauptinstanz auf ihrem Fensterthread aufgerufen.
pub fn listen(dialogs: bool, folders: bool) -> Result<(), String> {
    let hook = WATCH.get();
    if (dialogs || folders) && hook.is_invalid() {
        let handle = unsafe {
            SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, None, Some(window_event),
                0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)
        };
        if handle.is_invalid() {
            return Err(concat!("Windows konnte ", flink_core::app_name!(), " nicht über neue Fenster informieren.").into());
        }
        WATCH.set(handle);
    } else if !dialogs && !folders && !hook.is_invalid() {
        unsafe { let _ = UnhookWinEvent(hook); }
        WATCH.set(HWINEVENTHOOK::default());
    }
    if dialogs && FOCUS.get().is_invalid() {
        let focus = unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND,
            None, Some(window_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        FOCUS.set(focus);
    } else if !dialogs && !FOCUS.get().is_invalid() {
        unsafe { let _ = UnhookWinEvent(FOCUS.get()); }
        FOCUS.set(HWINEVENTHOOK::default());
        if let Ok(mut seen) = OFFERED.lock() { seen.clear(); }
    }
    DIALOGS.store(dialogs, Ordering::Release);
    FOLDERS.store(folders, Ordering::Relaxed);
    prepare();
    Ok(())
}

unsafe extern "system" fn window_event(
    _: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, time: u32,
) {
    if object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    let raw = hwnd.0 as isize;
    if event != EVENT_SYSTEM_FOREGROUND && FOLDERS.load(Ordering::Relaxed) {
        crate::explorer::event(event, raw, time);
    }
    if event == EVENT_OBJECT_DESTROY {
        if let Ok(mut seen) = OFFERED.lock() { seen.retain(|(h,_)| *h != raw); }
        return;
    }
    if !matches!(event, EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW | EVENT_SYSTEM_FOREGROUND) || !DIALOGS.load(Ordering::Relaxed) || !class_is(hwnd, "#32770") {
        return;
    }
    // Nur ein Angebot je Dialog, auch wenn man über „Windows“ zurückwechselt.
    thread_local! { static LAST: Cell<(isize, u32)> = const { Cell::new((0, 0)) }; }
    let (prev, timestamp) = LAST.replace((raw, time));
    if event != EVENT_OBJECT_SHOW && prev == raw && time.wrapping_sub(timestamp) < 200 {
        return;
    }
    let owner = pid(hwnd);
    if OFFERED.lock().is_ok_and(|seen| seen.contains(&(raw,owner))) { return; }
    let _ = std::thread::Builder::new().name("Dateidialog".into()).spawn(move || {
        let h = HWND(raw as *mut _);
        // Windows blockiert die Pfadübergabe aus einem normalen Prozess an
        // eine erhöhte App. In dem Fall keinen zweiten Dialog anbieten.
        if !can_deliver(owner) { return; }
        // Schon während Windows die Steuerelemente anlegt, nicht erst nach dem
        // ersten Bild. SHOW bleibt unabhängig davon ein zweiter Einstieg.
        for ms in [0, 1, 2, 4, 8, 12, 24, 50, 100, 200, 400, 750] {
            if ms != 0 { std::thread::sleep(Duration::from_millis(ms)); }
            if !DIALOGS.load(Ordering::Relaxed) || pid(h) != owner { return; }
            if OFFERED.lock().is_ok_and(|seen| seen.contains(&(raw,owner))) { return; }
            if !candidate(h) { continue; }
            let Some(control) = early_address(h).or_else(|| Target::detect(h, owner).map(|t| t.edit)) else { continue };
            if !candidate(h) { continue; }
            {
                let Ok(mut seen) = OFFERED.lock() else { return };
                if seen.contains(&(raw,owner)) { return; }
                seen.push((raw,owner));
            }
            dispatch(raw, owner, control.0 as isize);
            break;
        }
    });
}

// Ein noch nicht eingeblendetes Fenster gehört nur dann zur aktuellen Aktion,
// wenn die gerade aktive Anwendung selbst seinen Besitzer stellt.
fn candidate(h: HWND) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        h == front || (!front.is_invalid() && GetWindow(h, GW_OWNER).ok() == Some(front))
    }
}

fn elevated(process: u32) -> Option<bool> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(handle, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(handle);
        opened.ok()?;
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0;
        let result = GetTokenInformation(token, TokenElevation,
            Some((&mut info as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len);
        let _ = CloseHandle(token);
        result.ok()?;
        Some(info.TokenIsElevated != 0)
    }
}

// Kein IPC mit der normalen Instanz. Der erhöhte Prozess hört ausschließlich
// auf Dialoge von ebenfalls erhöhten Apps im interaktiven Desktop.
fn can_deliver(owner: u32) -> bool {
    matches!((elevated(owner), elevated(std::process::id())),
        (Some(false), Some(false)) | (Some(true), Some(true)))
}

pub fn admin_dialogs() -> Result<(), ()> {
    if elevated(std::process::id()) != Some(true) { return Err(()); }
    let enabled = || crate::tray::find_running().is_some()
        && crate::Settings::read().is_ok_and(|s| s.file_dialogs);
    let mut running = false;
    unsafe {
        let timer = SetTimer(None, 0, 1500, None);
        if timer == 0 { return Err(()); }
        let mut msg = MSG::default();
        loop {
            let active = enabled();
            if active != running {
                listen(active, false).map_err(|_| ())?;
                running = active;
            }
            loop {
                if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                    let _ = KillTimer(None, timer);
                    let _ = listen(false, false);
                    return Ok(());
                }
                if msg.message == WM_TIMER && msg.wParam.0 == timer { break; }
                let _ = DispatchMessageW(&msg);
            }
        }
    }
}

#[test]
fn own_dialog_is_reachable() {
    assert!(can_deliver(std::process::id()));
    assert_eq!(elevated(0), None);
}

fn pid(h: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut id)); }
    id
}

fn class_is(h: HWND, name: &str) -> bool {
    let mut buf = [0; 80];
    let len = unsafe { GetClassNameW(h, &mut buf) } as usize;
    buf[..len].iter().copied().eq(name.encode_utf16())
}

/// Auch bei einer blockierten fremden Anwendung nie im Flink-Fenster hängen bleiben.
fn message(h: HWND, kind: u32, wp: usize, lp: isize) -> Option<usize> {
    let mut result = 0;
    let ok = unsafe { SendMessageTimeoutW(h, kind, WPARAM(wp), LPARAM(lp),
        SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 250, Some(&mut result)) };
    (ok.0 != 0).then_some(result)
}
fn read_text(h: HWND) -> Option<String> {
    let mut buf = vec![0u16; 32768];
    let len = message(h, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)?;
    String::from_utf16(buf.get(..len)?).ok()
}

#[derive(Default)]
struct Controls {
    building: bool,
    view: bool,
    name: Option<HWND>,
    address: Option<HWND>,
}

unsafe extern "system" fn inspect_child(h: HWND, lp: LPARAM) -> BOOL {
    let controls = unsafe { &mut *(lp.0 as *mut Controls) };
    if controls.building || unsafe { IsWindowVisible(h) }.as_bool() {
        let id = unsafe { GetDlgCtrlID(h) };
        if class_is(h, "SHELLDLL_DefView") {
            controls.view = true;
        } else if matches!(id, 1001 | 1148) && class_is(h, "Edit") {
            if unsafe { GetParent(h) }.is_ok_and(|p| class_is(p, "ComboBox")) {
                controls.name = Some(h);
            }
        } else if id == 1001 && class_is(h, "ToolbarWindow32") {
            controls.address = Some(h);
        }
    }
    BOOL(1)
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Mode { Open, Save, Folder }

// Frühes, rein visuelles Signal. GetWindowTextW liest die zwischengespeicherte
// Beschriftung fremder Fenster ohne auf deren Nachrichtenschleife zu warten.
fn early_address(dialog: HWND) -> Option<HWND> {
    unsafe {
        let ok = GetDlgItem(Some(dialog), 1).ok()?;
        if !class_is(ok, "Button") || !class_is(GetDlgItem(Some(dialog), 2).ok()?, "Button") { return None; }
        let mut title = [0u16; 96];
        let n = GetWindowTextW(ok, &mut title);
        button_mode(&String::from_utf16_lossy(&title[..n as usize]))?;
        let mut c = Controls { building: true, ..Default::default() };
        let _ = EnumChildWindows(Some(dialog), Some(inspect_child), LPARAM(&mut c as *mut _ as isize));
        let bar = c.address?;
        let mut parent = bar;
        for _ in 0..6 {
            parent = GetParent(parent).ok()?;
            if parent == dialog { break; }
            if class_is(parent, "Address Band Root") { return Some(bar); }
        }
        None
    }
}

fn button_mode(caption: &str) -> Option<Mode> {
    let normalized = caption.replace('&', "").trim().to_lowercase();
    match normalized.as_str() {
        "öffnen" | "open" | "hochladen" | "upload" | "auswählen" | "select" | "choose" |
        "datei auswählen" | "dateien auswählen" | "choose file" | "choose files" | "einfügen" | "insert" |
        "anhängen" | "attach" | "importieren" | "import" => Some(Mode::Open),
        "speichern" | "save" | "speichern unter" | "save as" | "herunterladen" | "download"
        | "exportieren" | "export" | "sichern" | "save file" | "datei speichern" => Some(Mode::Save),
        "ordner auswählen" | "select folder" | "choose folder" | "ordner wählen" => Some(Mode::Folder),
        _ => None,
    }
}

struct Target {
    dialog: HWND,
    process: u32,
    edit: HWND,
    ok: HWND,
    mode: Mode,
    address: Option<HWND>,
}

impl Target {
    #[cfg(test)]
    fn inspect(dialog: HWND, process: u32) -> Option<Self> {
        if !unsafe { IsWindowVisible(dialog).as_bool() } { return None; }
        Self::detect(dialog,process)
    }

    fn detect(dialog: HWND, process: u32) -> Option<Self> {
        if process == 0 || pid(dialog) != process || !class_is(dialog, "#32770") ||
            !unsafe { IsWindowEnabled(dialog).as_bool() } {
            return None;
        }
        let item = |n| unsafe { GetDlgItem(Some(dialog), n) }.ok();
        let ok = item(1)?;
        if !class_is(ok, "Button") || !class_is(item(2)?, "Button") { return None; }
        let mut mode = button_mode(&read_text(ok)?)?;
        let mut c = Controls { building: !unsafe { IsWindowVisible(dialog).as_bool() }, ..Default::default() };
        unsafe { let _ = EnumChildWindows(Some(dialog), Some(inspect_child), LPARAM(&mut c as *mut _ as isize)); }
        if !c.view && early_address(dialog).is_none() { return None; }
        let direct = item(1152).filter(|&e| class_is(e, "Edit") && (c.building || unsafe { IsWindowVisible(e).as_bool() }));
        let legacy = item(1148).and_then(|combo| unsafe { FindWindowExW(Some(combo), None, w!("Edit"), PCWSTR::null()) }.ok());
        let edit = c.name.or(direct).or(legacy)?;
        if direct == Some(edit) && mode == Mode::Open && item(1090).is_some_and(|label| {
            read_text(label).is_some_and(|s| matches!(s.replace('&', "").trim(), "Ordner:" | "Folder:"))
        }) { mode = Mode::Folder; }
        if pid(edit) != process || pid(ok) != process || !class_is(edit, "Edit") { return None; }
        if c.building {
            // Keine vermuteten Ziele und keinen leeren Dateinamen vorwegnehmen.
            if read_text(c.address?)?.is_empty() || (mode == Mode::Save && read_text(edit)?.is_empty()) { return None; }
        }
        Some(Self { dialog, process, edit, ok, mode, address: c.address })
    }

    fn alive(&self) -> bool {
        pid(self.dialog) == self.process && pid(self.edit) == self.process &&
            unsafe { GetAncestor(self.edit, GA_ROOT) == self.dialog }
    }

    fn hide(&self) -> bool {
        self.alive() && unsafe {
            IsWindowVisible(self.dialog).as_bool() && ShowWindowAsync(self.dialog, SW_HIDE).as_bool()
        }
    }

    // Einige Programme zeigen den Dialog nach dem Initialisieren der
    // Dateiliste nochmals an. Nur während einer laufenden Auswahl ausblenden.
    fn keep_hidden(&self) -> bool {
        if !self.alive() || !unsafe { IsWindowEnabled(self.dialog).as_bool() } { return false; }
        !unsafe { IsWindowVisible(self.dialog).as_bool() } || self.hide()
    }

    fn restore(&self) {
        if self.alive() {
            unsafe { let _ = ShowWindowAsync(self.dialog, SW_SHOW); }
        }
    }

    fn submit(&self, path: &str) -> Result<(), &'static str> {
        let err = "Dateidialog hat sich geändert. Bitte erneut auswählen.";
        // Die Shell blendet die Dateiliste nach dem Aufbau teilweise aus.
        // Die bereits erkannten Steuerelemente direkt auf Identität prüfen.
        if !self.alive() || !class_is(self.dialog, "#32770") || !class_is(self.edit, "Edit")
            || pid(self.ok) != self.process || !class_is(self.ok, "Button")
            || unsafe { GetDlgItem(Some(self.dialog), 1) }.ok() != Some(self.ok)
            || read_text(self.ok).and_then(|s| button_mode(&s)).is_none_or(|m| m != self.mode && !(m == Mode::Open && self.mode == Mode::Folder))
        { return Err(err); }
        let buf: Vec<_> = path.encode_utf16().chain([0]).collect();
        // Manche Shell-Edits liefern trotz übernommener Eingabe 0. Den tatsächlichen
        // Text prüfen und der ComboBox Zeit für die Aktivierung von IDOK lassen.
        if buf.len() >= 32768 || message(self.edit, WM_SETTEXT, 0, buf.as_ptr() as isize).is_none() {
            return Err("Dateiname konnte nicht übertragen werden.");
        }
        for _ in 0..15 {
            if !self.alive() || pid(self.ok) != self.process { return Err(err); }
            unsafe {
                if IsWindowEnabled(self.ok).as_bool() && IsWindowEnabled(self.dialog).as_bool()
                    && GetDlgItem(Some(self.dialog), 1).ok() == Some(self.ok)
                    && read_text(self.edit).as_deref() == Some(path) {
                    // Genau eine Bestätigung, auch ohne Vordergrundfokus. Die App
                    // führt ihre eigene Typ-, Rechte- und Überschreibprüfung aus.
                    return PostMessageW(Some(self.dialog), WM_COMMAND, WPARAM(1), LPARAM(self.ok.0 as isize)).map_err(|_| err);
                }
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        Err("Die App akzeptiert diesen Dateinamen nicht.")
    }

}

pub struct Picker {
    since: std::time::Instant,
    target: Target,
    file_name: String,
    prev: Option<PathBuf>,
    done: bool,
    first: bool,
    raised: bool,
    hidden: bool,
    submitted: Option<std::time::Instant>,
    error: Option<&'static str>,
    view_error: Option<String>,
}

impl Drop for Picker {
    fn drop(&mut self) {
        if self.hidden { self.target.restore(); }
    }
}

impl Picker {
    pub fn from_args() -> Option<Self> {
        Self::parse(std::env::args().skip(2))
    }

    fn parse(mut args: impl Iterator<Item=String>) -> Option<Self> {
        let hwnd = HWND(args.next()?.parse::<isize>().ok()? as *mut _);
        let process = args.next()?.parse().ok()?;
        let edit = args.next()?.parse::<isize>().ok()?;
        if !candidate(hwnd) || !can_deliver(process) { return None; }
        let target = Target::detect(hwnd, process)?;
        if target.edit.0 as isize != edit { return None; }
        let file_name = if target.mode == Mode::Save { read_text(target.edit)? } else { String::new() };
        Some(Self { target, file_name, prev: None, done: false, first: true, raised: false, hidden: false, submitted: None, error: None, view_error: None, since: std::time::Instant::now() })
    }

    pub fn save_view(&mut self, mode: crate::settings::ViewMode) {
        self.view_error = crate::settings::Settings::save_picker_view(mode).err();
    }

    pub fn folder(&self) -> Option<PathBuf> {
        let value = read_text(self.target.address?)?;
        let path = value.split_once(": ").map_or(value.as_str(), |(_, p)| p);
        // Browser zeigen für bekannte Orte oft nur „Downloads“ statt des Pfads an.
        let p = if Path::new(path).is_absolute() { PathBuf::from(path) } else {
            let name = match path {
                "Documents" => "Dokumente", "Pictures" => "Bilder", "Music" => "Musik", _ => path,
            };
            crate::sys::places().into_iter().find(|(n,_)| n.eq_ignore_ascii_case(name))?.1
        };
        if !p.is_absolute() || !p.is_dir() { return None; }
        if self.target.mode == Mode::Folder {
            if let Some(name) = read_text(self.target.edit) {
                let selected = p.join(name);
                if selected.is_dir() { return Some(selected); }
            }
        }
        Some(p)
    }

    pub fn title(&self) -> &'static str {
        match self.target.mode {
            Mode::Open => "Datei auswählen",
            Mode::Save => "Speichern unter",
            Mode::Folder => "Ordner auswählen",
        }
    }

    fn finish(&mut self, paths: &[PathBuf]) {
        if self.done || self.submitted.is_some() { return; }
        match selection_text(self.target.mode, paths).and_then(|s| self.target.submit(&s)) {
            Ok(()) => self.submitted = Some(std::time::Instant::now()),
            Err(e) => self.error = Some(e),
        }
    }
}

fn selection_text(mode: Mode, paths: &[PathBuf]) -> Result<String, &'static str> {
    if paths.is_empty() || (mode != Mode::Open && paths.len() != 1) { return Err("Bitte einen Eintrag auswählen."); }
    let mut values = Vec::new();
    for p in paths {
        let s = p.to_str().ok_or("Bitte den Windows-Dialog verwenden.")?;
        if !p.is_absolute() || s.contains(['"', '\0']) { return Err("Ungültiger Pfad."); }
        match mode {
            Mode::Open if !p.is_file() => return Err("Bitte nur Dateien auswählen."),
            Mode::Folder if !p.is_dir() => return Err("Bitte einen Ordner auswählen."),
            Mode::Save if p.is_dir() || !p.parent().is_some_and(Path::is_dir) => return Err("Bitte den Namen und Zielordner prüfen."),
            _ => {}
        }
        values.push(if paths.len() > 1 { format!("\"{s}\"") } else { s.to_string() });
    }
    Ok(values.join(" "))
}

impl App {
    pub fn pick_many(&mut self, paths: &[PathBuf]) -> bool {
        if let Some(p) = &mut self.picker {
            if paths.len() > 1 {
                p.finish(paths);
                return true;
            }
        }
        false
    }

    pub fn pick_file(&mut self, path: PathBuf) {
        let Some(p) = self.picker.as_mut() else { return };
        match p.target.mode {
            Mode::Open => p.finish(&[path]),
            Mode::Save => p.file_name = path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            Mode::Folder => p.error = Some("Bitte einen Ordner auswählen."),
        }
    }

    pub fn picker_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let pane = self.active_pane;
        let dir = self.tab().path().to_path_buf();
        let searching = self.search.active(pane);
        let mut selected = if searching { self.search.selection(pane) } else { self.tab().selected_paths() };
        let Some(p) = self.picker.as_mut() else { return };
        ctx.request_repaint_after(Duration::from_millis(350));
        let preparing = p.first && p.since.elapsed() < Duration::from_millis(1200)
            && pid(p.target.dialog) == p.target.process && candidate(p.target.dialog);
        if (!p.target.alive() && !preparing) || p.done {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let Some(sent) = p.submitted {
            // Rückfragen (z.B. Überschreiben) und app-eigene Prüfungen freigeben.
            if !unsafe { IsWindowEnabled(p.target.dialog).as_bool() } || sent.elapsed() > Duration::from_secs(2) {
                if p.hidden { p.target.restore(); p.hidden = false; }
                p.done = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(20));
            }
            return;
        }
        if !p.first {
            if !p.target.keep_hidden() {
                p.target.restore();
                p.hidden = false;
                p.done = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            p.hidden = true;
            if p.since.elapsed() < Duration::from_secs(2) {
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        }
        let foreground = unsafe { GetForegroundWindow() };
        if p.first {
            if p.target.mode == Mode::Save && p.file_name.is_empty() {
                p.file_name = read_text(p.target.edit).unwrap_or_default();
            }
            if foreground == p.target.dialog || preparing {
                if let Some(h) = crate::shellhost::hwnd() {
                    use windows::Win32::Foundation::RECT;
                    use windows::Win32::UI::HiDpi::GetDpiForWindow;
                    unsafe {
                        let mut r = RECT::default();
                        if GetWindowRect(p.target.dialog, &mut r).is_ok() {
                            let dpi = GetDpiForWindow(p.target.dialog) as i32;
                            let width = (r.right - r.left).max(900 * dpi / 96);
                            let height = (r.bottom - r.top).max(520 * dpi / 96);
                            if r.right > r.left && r.bottom > r.top {
                                // Nur das eigene Flink-Fenster nach vorne stellen. Der
                                // Windows-Dialog bleibt als sicherer Rückweg unverändert.
                                crate::tray::START_HIDDEN.store(false, Ordering::Relaxed);
                                p.raised = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, width, height,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW).is_ok();
                            }
                        }
                    }
                }
                if !p.target.alive() || !unsafe { IsWindowVisible(p.target.dialog).as_bool() } || foreground != p.target.dialog {
                    ctx.request_repaint_after(Duration::from_millis(5));
                    return;
                }
                p.first = false;
                crate::tray::show_main();
                p.hidden = p.target.hide();
                ctx.request_repaint_after(Duration::from_millis(32));
                // Windows kann Hintergrundprogrammen den Tastaturfokus verweigern.
                // Das Auswahlfenster nur bis zum ersten Fokuswechsel davor anzeigen.
                if let Some(h) = crate::shellhost::hwnd() {
                    if unsafe { GetForegroundWindow() } == p.target.dialog {
                        p.raised = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.is_ok();
                    }
                }
            } else {
                // Fokus inzwischen gewechselt. Kein späteres Hochspringen.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        } else if p.raised && foreground != p.target.dialog {
            if let Some(h) = crate::shellhost::hwnd() {
                unsafe { let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
            }
            p.raised = false;
        }
        let mode = p.target.mode;
        let single = if selected.len() == 1 { selected.first().cloned() } else { None };
        if single != p.prev {
            p.error = None;
            if mode == Mode::Save {
                if let Some(name) = single.as_ref().filter(|s| s.is_file()).and_then(|s| s.file_name()) {
                    p.file_name = name.to_string_lossy().into_owned();
                }
            }
            p.prev = single.clone();
        }
        let label = match mode { Mode::Open => "Öffnen", Mode::Save => "Speichern", Mode::Folder => "Ordner auswählen" };
        if mode == Mode::Folder && selected.is_empty() { selected.push(dir.clone()); }
        let mut frame = egui::Frame::side_top_panel(ui.style());
        if crate::grund::an() {
            frame = frame.fill(crate::theme::pal().surface);
        }
        egui::Panel::bottom("dateiauswahl").frame(frame).show(ui, |ui| {
            ui.add_space(6.0);
            if let Some(e) = p.error { ui.colored_label(ui.visuals().warn_fg_color, e); }
            if let Some(e) = &p.view_error {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Ansicht konnte nicht gespeichert werden. {e}"));
            }
            ui.horizontal(|ui| {
                ui.strong(p.title());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let allowed = if mode == Mode::Save { !p.file_name.trim().is_empty() } else { !selected.is_empty() };
                    let confirm = ui.add_enabled_ui(allowed, |ui| crate::relief::knopf(ui, label, true)).inner.clicked();
                    let cancel = crate::relief::knopf(ui, "Abbrechen", false).clicked();
                    let original = crate::relief::knopf(ui, "Windows-Dialog", false).clicked();
                    let mut enter = false;
                    if mode == Mode::Save {
                        let edit = ui.add(egui::TextEdit::singleline(&mut p.file_name).id(filename_id()).hint_text("Dateiname").desired_width(ui.available_width()));
                        enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    } else {
                        let text = if let Some(path) = selected.first().filter(|_| selected.len() == 1) {
                            path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
                        } else if selected.is_empty() { String::new() } else { format!("{} ausgewählt", selected.len()) };
                        ui.add(egui::Label::new(text).truncate());
                    }
                    if original || cancel {
                        if p.hidden && !cancel { p.target.restore(); p.hidden = false; }
                        unsafe {
                            if !cancel { let _ = SetForegroundWindow(p.target.dialog); }
                            if cancel && p.target.alive() {
                                if PostMessageW(Some(p.target.dialog), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok() {
                                    p.submitted = Some(std::time::Instant::now());
                                    ctx.request_repaint();
                                    return;
                                }
                            }
                        }
                        p.done = true;
                    } else if confirm || enter {
                        if mode == Mode::Save {
                            let name = p.file_name.trim();
                            if name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
                                p.error = Some("Bitte einen gültigen Dateinamen eingeben.");
                                return;
                            }
                            let folder = if searching {
                                let Some(dest) = single.as_deref().and_then(|path| if path.is_dir() { Some(path) } else { path.parent() }) else {
                                    p.error = Some("Bitte den Zielordner öffnen.");
                                    return;
                                };
                                dest
                            } else { dir.as_path() };
                            selected = vec![folder.join(name)];
                        }
                        p.finish(&selected);
                    }
                });
            });
            ui.add_space(6.0);
        });
        if p.submitted.is_some() { ctx.request_repaint(); }
        if p.done { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_actions() {
        assert_eq!(button_mode("Ö&ffnen"), Some(Mode::Open));
        assert_eq!(button_mode("Save &As"), Some(Mode::Save));
        assert_eq!(button_mode("Ordner auswählen"), Some(Mode::Folder));
        assert_eq!(button_mode("Ausführen"), None);
        assert_eq!(button_mode("OK"), None);
    }
    #[test]
    fn validate_and_quote() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().to_path_buf();
        let paths = vec![exe.clone(), exe.clone()];
        assert!(selection_text(Mode::Folder, &paths).is_err());
        assert_eq!(selection_text(Mode::Open, &paths).unwrap(), format!("\"{}\" \"{}\"", exe.display(), exe.display()));
        assert!(selection_text(Mode::Open, &[dir.clone()]).is_err());
        assert!(selection_text(Mode::Save, &[PathBuf::from("relativ.txt")]).is_err());
        assert!(selection_text(Mode::Folder, &[dir]).is_ok());
    }
}

#[cfg(test)]
#[test]
#[ignore = "Öffnet eigene Windows-Testdialoge auf dem Desktop"]
fn native_roundtrip() {
    let root = std::env::temp_dir().join("flink-test").join(format!("dialog-{}",std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    for kind in ["Open","Save"] {
        let path = root.join(format!("Prüfung {kind}.txt"));
        if kind == "Open" { std::fs::write(&path, "test").unwrap(); }
        let title = format!("Flink-Test-{}-{kind}",std::process::id());
        let script = format!(r#"Add-Type -AssemblyName System.Windows.Forms
$d=New-Object System.Windows.Forms.{kind}FileDialog
$d.Title='{title}'
$d.InitialDirectory=$env:TESTROOT
if ('{kind}' -eq 'Save') {{ $d.FileName="Vorschlag.txt" }}
if ($d.ShowDialog() -eq 'OK' -and $d.FileName -ceq $env:EXPECTED) {{ exit 0 }}
exit 1"#);
        let mut child = Command::new("powershell.exe").args(["-NoProfile","-STA","-Command",&script])
            .env("EXPECTED",&path).env("TESTROOT",&root).spawn().unwrap();
        let wide:Vec<_> = title.encode_utf16().chain([0]).collect();
        let result=std::panic::catch_unwind(||{
            let target=(0..100).find_map(|_| {
                std::thread::sleep(Duration::from_millis(60));
                let h=unsafe{FindWindowW(w!("#32770"),PCWSTR(wide.as_ptr()))}.ok()?;
                Target::inspect(h,child.id())
            }).expect("Erkennung");
            for _ in 0..25 {
                assert!(target.keep_hidden());
                std::thread::sleep(Duration::from_millis(32));
            }
            assert!(!unsafe{IsWindowVisible(target.dialog).as_bool()});
            target.submit(path.to_str().unwrap()).unwrap();
            for _ in 0..60 {
                if !target.alive() { return; }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("Dialog blieb offen: {kind}");
        });
        if result.is_err() { let _=child.kill(); }
        let status=child.wait().unwrap();
        result.unwrap();
        assert!(status.success(),"{kind}: {status}");
    }
    std::fs::remove_file(root.join("Prüfung Open.txt")).unwrap();
    std::fs::remove_dir(root).unwrap();
}
