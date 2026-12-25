//! Direkte Explorer-Starts, die die Ordnerzuordnung umgehen (etwa /select).
//! Nur das erste SHOW nach einem selbst beobachteten CREATE kommt infrage.
//! Unbekannte Fenster, virtuelle Orte und mehrere Tabs bleiben unangetastet.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemInformation::{GetTickCount, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::Shell::{Folder2, FolderItem, IShellFolderViewDual, IShellWindows, IWebBrowserApp, ShellWindows};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
    EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW,
};

use crate::tray::{self, Cmd};

const MAX_AGE_MS: u32 = 1600;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Fresh {
    hwnd: isize,
    created: u32,
    seen: bool,
}

static FRESH: Mutex<Vec<Fresh>> = Mutex::new(Vec::new());

fn cabinet(h: HWND) -> bool {
    let mut name = [0; 32];
    let len = unsafe { GetClassNameW(h, &mut name) };
    name[..len as usize].iter().copied().eq("CabinetWClass".encode_utf16())
}

fn admit(entries: &mut Vec<Fresh>, event: u32, hwnd: isize, event_time: u32) -> Option<Fresh> {
    entries.retain(|e| event_time.wrapping_sub(e.created) <= MAX_AGE_MS);
    match event {
        EVENT_OBJECT_CREATE if !entries.iter().any(|e| e.hwnd == hwnd) => {
            entries.push(Fresh { hwnd, created: event_time, seen: false });
        }
        EVENT_OBJECT_DESTROY => entries.retain(|e| e.hwnd != hwnd),
        EVENT_OBJECT_SHOW => {
            let entry = entries.iter_mut().find(|e| e.hwnd == hwnd && !e.seen)?;
            entry.seen = true;
            return Some(*entry);
        }
        _ => {}
    }
    None
}

/// Aufruf nur für OBJID_WINDOW / CHILDID_SELF. Keine COM-Aufrufe im Ereignis-Thread.
pub fn event(event: u32, hwnd: isize, event_time: u32) {
    if hwnd == 0 || (event == EVENT_OBJECT_CREATE && !cabinet(HWND(hwnd as *mut _))) {
        return;
    }
    let Ok(mut entries) = FRESH.lock() else { return };
    let Some(ticket) = admit(&mut entries, event, hwnd, event_time) else { return };
    drop(entries);
    let _ = std::thread::Builder::new().name("Ordner öffnen".into()).spawn(move || {
        // Kurz warten, bis der Explorer den Ordner und ggf. die Auswahl registriert hat.
        std::thread::sleep(Duration::from_millis(240));
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok() {
            let _ = redirect(ticket);
            unsafe { CoUninitialize() };
        }
    });
}

fn explorer_process(h: HWND) -> Option<u32> {
    let mut pid = 0;
    let mut image = [0u16; 512];
    let mut dir = [0u16; 512];
    let mut size = image.len() as u32;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(image.as_mut_ptr()), &mut size);
        let _ = CloseHandle(process);
        result.ok()?;
        let n = GetWindowsDirectoryW(Some(&mut dir)) as usize;
        if n == 0 || n >= dir.len() {
            return None;
        }
        let expected = format!(r"{}\explorer.exe", String::from_utf16(&dir[..n]).ok()?);
        String::from_utf16(&image[..size as usize]).ok()?.eq_ignore_ascii_case(&expected).then_some(pid)
    }
}

fn fresh(ticket: Fresh, h: HWND, pid: u32) -> bool {
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut owner));
        owner == pid && cabinet(h) && IsWindowVisible(h).as_bool() && IsWindowEnabled(h).as_bool()
            && GetTickCount().wrapping_sub(ticket.created) <= MAX_AGE_MS
            && FRESH.lock().is_ok_and(|entries| entries.contains(&ticket))
    }
}

/// Auf Windows 11 können mehrere registrierte Shell-Ansichten ein HWND teilen.
/// Zusätzlich genau ein physisches Tab-Fenster verlangen, auch während eines Tab-Wechsels.
fn single_tab(windows: &IShellWindows, h: HWND) -> Option<IWebBrowserApp> {
    unsafe {
        let class = w!("ShellTabWindowClass");
        let tab = FindWindowExW(Some(h), None, class, PCWSTR::null()).ok()?;
        if !IsWindowVisible(tab).as_bool() || FindWindowExW(Some(h), Some(tab), class, PCWSTR::null()).is_ok() {
            return None;
        }
        let mut found = None;
        let count = windows.Count().ok()?;
        for i in 0..count {
            let app: IWebBrowserApp = windows.Item(&VARIANT::from(i)).ok()?.cast().ok()?;
            if app.HWND().ok()?.0 == h.0 as isize {
                if found.is_some() {
                    return None;
                }
                found = Some(app);
            }
        }
        (windows.Count().ok()? == count).then_some(found).flatten()
    }
}

fn physical_path(item: &FolderItem) -> Option<String> {
    unsafe {
        if !item.IsFileSystem().ok()?.as_bool() {
            return None;
        }
        let path = String::from_utf16(&item.Path().ok()?).ok()?;
        let b = path.as_bytes();
        if b.len() < 3 || !b[0].is_ascii_alphabetic() || &b[1..3] != b":\\" || path.chars().any(char::is_control) {
            return None;
        }
        let drive = [b[0] as u16, b':' as u16, b'\\' as u16, 0];
        // Nur lokale Festplatten und Wechseldatenträger.
        matches!(GetDriveTypeW(PCWSTR(drive.as_ptr())), 2 | 3).then_some(path)
    }
}

fn target(app: &IWebBrowserApp) -> Option<String> {
    unsafe {
        if app.Busy().ok()?.as_bool() {
            return None;
        }
        let view: IShellFolderViewDual = app.Document().ok()?.cast().ok()?;
        let folder: Folder2 = view.Folder().ok()?.cast().ok()?;
        let current = folder.Self_().ok()?;
        // Explorer-Start ist der Rückfall, wenn Windows Win+E selbst verarbeitet hat.
        if String::from_utf16(&current.Path().ok()?).ok()?.eq_ignore_ascii_case("::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}") {
            return (crate::Settings::load().win_e && view.SelectedItems().ok()?.Count().ok()? == 0).then(|| tray::encode(None));
        }
        let path = physical_path(&current)?;
        if !Path::new(&path).is_dir() {
            return None;
        }
        let items = view.SelectedItems().ok()?;
        match items.Count().ok()? {
            0 => Some(tray::encode(Some(&Cmd::Open(path)))),
            1 => {
                let entry = physical_path(&items.Item(&VARIANT::from(0i32)).ok()?)?;
                let p = Path::new(&entry);
                (p.parent()? == Path::new(&path) && p.exists()).then(|| tray::encode(Some(&Cmd::Reveal(entry))))
            }
            _ => None,
        }
    }
}

fn redirect(ticket: Fresh) -> Option<()> {
    let h = HWND(ticket.hwnd as *mut _);
    let pid = explorer_process(h)?;
    if !fresh(ticket, h, pid) || unsafe { GetForegroundWindow() } != h {
        return None;
    }
    let windows: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()? };
    let browser = single_tab(&windows, h)?;
    let cmd = target(&browser)?;
    std::thread::sleep(Duration::from_millis(90));
    if target(&single_tab(&windows, h)?)? != cmd || !crate::system::folders_active()
        || !fresh(ticket, h, pid) || unsafe { GetForegroundWindow() } != h {
        return None;
    }
    if tray::send(&cmd) && tray::main_visible()
        && target(&single_tab(&windows, h)?)? == cmd && fresh(ticket, h, pid) {
        // Nur das ursprüngliche COM-Objekt schließen, niemals WM_CLOSE an ein wiederverwendetes HWND.
        unsafe { browser.Quit().ok()? };
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_first_show_of_new_window_is_admitted() {
        let mut entries = Vec::new();
        assert!(admit(&mut entries, EVENT_OBJECT_SHOW, 42, 0).is_none());
        assert!(admit(&mut entries, EVENT_OBJECT_CREATE, 42, 5).is_none());
        assert!(admit(&mut entries, EVENT_OBJECT_SHOW, 43, 6).is_none());
        let ticket = admit(&mut entries, EVENT_OBJECT_SHOW, 42, 7).unwrap();
        assert!(admit(&mut entries, EVENT_OBJECT_SHOW, 42, 8).is_none());
        assert!(admit(&mut entries, EVENT_OBJECT_DESTROY, 42, 9).is_none());
        assert!(!entries.contains(&ticket));
        assert!(admit(&mut entries, EVENT_OBJECT_SHOW, 42, 10).is_none());
        assert!(admit(&mut entries, EVENT_OBJECT_CREATE, 42, 11).is_none());
        assert!(admit(&mut entries, EVENT_OBJECT_SHOW, 42, 12 + MAX_AGE_MS).is_none());
    }
}
