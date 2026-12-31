//! Kleine Windows-Helfer für die Oberfläche: Öffnen, bekannte Ordner, Laufwerke, Datum, Papierkorb.
//! (Die große Shell-Anbindung kommt in Paket 4 und 6.)

use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, SHFileOperationW, SHGetKnownFolderPath, ShellExecuteW, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FO_DELETE, KF_FLAG_DEFAULT, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Öffnet eine Datei mit dem Standardprogramm (oder einen Ordner im Windows-Explorer).
pub fn open_path(path: &Path) -> bool {
    let w = wide(path.as_os_str());
    // Programme und Skripte starten in ihrem eigenen Ordner, wie beim Doppelklick im Explorer
    let ordner = path.parent().filter(|_| path.is_file()).map(|p| wide(p.as_os_str()));
    let r = unsafe {
        let ordner = ordner.as_ref().map_or(PCWSTR::null(), |o| PCWSTR(o.as_ptr()));
        ShellExecuteW(None, windows::core::w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), ordner, SW_SHOWNORMAL)
    };
    r.0 as isize > 32
}

/// Verschiebt in den Papierkorb.
pub fn recycle(paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return true;
    }
    if paths.iter().any(|p| flink_shell::fileop::heikel(p)) {
        return false;
    }
    let mut buf: Vec<u16> = Vec::new();
    for p in paths {
        buf.extend(wide(p.as_os_str()));
    }
    buf.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: crate::shellhost::hwnd().unwrap_or_default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(buf.as_ptr()),
        // WANTNUKEWARNING: ohne Papierkorb (USB, Netz) fragt Windows, statt still endgültig zu löschen
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_WANTNUKEWARNING.0) as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    r == 0 && !op.fAnyOperationsAborted.as_bool()
}

fn known(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Bekannte Benutzerordner (Name, Pfad), nur vorhandene.
pub fn places() -> Vec<(&'static str, PathBuf)> {
    let list = [
        ("Desktop", known(&FOLDERID_Desktop)),
        ("Downloads", known(&FOLDERID_Downloads)),
        ("Dokumente", known(&FOLDERID_Documents)),
        ("Bilder", known(&FOLDERID_Pictures)),
        ("Musik", known(&FOLDERID_Music)),
        ("Videos", known(&FOLDERID_Videos)),
    ];
    list.into_iter().filter_map(|(n, p)| p.filter(|p| p.is_dir()).map(|p| (n, p))).collect()
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub root: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

/// Laufwerke mit Größe. Kann bei Netzlaufwerken hängen: nur aus einem Hintergrundfaden aufrufen.
/// Bitmaske der vorhandenen Laufwerksbuchstaben (billig, für die Abfrage alle 500 ms).
pub fn drive_mask() -> u32 {
    unsafe { GetLogicalDrives() }
}

pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let w: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let kind = unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) };
        // 2 = Wechseldatenträger, 3 = Festplatte, 4 = Netz
        if !(2..=4).contains(&kind) {
            continue;
        }
        let mut label = [0u16; 64];
        let _ = unsafe { GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut label), None, None, None, None) };
        let n = label.iter().position(|&c| c == 0).unwrap_or(0);
        let label = String::from_utf16_lossy(&label[..n]);
        let (mut free, mut total) = (0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None) };
        if ok.is_err() {
            total = 0;
            free = 0;
        }
        out.push(Drive { root, label, total, free });
    }
    out
}

/// FILETIME → "TT.MM.JJJJ HH:MM" in Ortszeit.
/// Wie `fmt_filetime`, aber „Heute 14:02“ / „Gestern 09:15“ für die letzten zwei Tage.
pub fn fmt_filetime_rel(ft: u64) -> String {
    let full = fmt_filetime(ft);
    if full.len() < 16 {
        return full;
    }
    let (date, time) = full.split_at(10);
    let today = today_strings();
    if date == today.0 {
        format!("Heute{time}")
    } else if date == today.1 {
        format!("Gestern{time}")
    } else {
        full
    }
}

/// Heutiges und gestriges Datum als „TT.MM.JJJJ“ (einmal pro Sekunde neu berechnet).
fn today_strings() -> (String, String) {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<(u64, String, String)> = const { RefCell::new((0, String::new(), String::new())) };
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != now {
            // Unix-Sekunden -> FILETIME (100 ns seit 1601)
            let ft = |secs: u64| (secs + 11_644_473_600) * 10_000_000;
            c.1 = fmt_filetime(ft(now)).chars().take(10).collect();
            c.2 = fmt_filetime(ft(now.saturating_sub(86_400))).chars().take(10).collect();
            c.0 = now;
        }
        (c.1.clone(), c.2.clone())
    })
}

/// Weltzeit als Ortszeit, „22.12.2026, 23:04".
pub fn utc_to_local(year: u16, month: u16, day: u16, hour: u16, minute: u16) -> Option<String> {
    let utc = SYSTEMTIME { wYear: year, wMonth: month, wDay: day, wHour: hour, wMinute: minute, ..Default::default() };
    let mut l = SYSTEMTIME::default();
    unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut l) }.ok()?;
    Some(format!("{:02}.{:02}.{}, {:02}:{:02}", l.wDay, l.wMonth, l.wYear, l.wHour, l.wMinute))
}

pub fn fmt_filetime(ft: u64) -> String {
    if ft == 0 {
        return String::new();
    }
    let f = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&f, &mut utc).is_err() {
            return String::new();
        }
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            local = utc;
        }
    }
    format!("{:02}.{:02}.{} {:02}:{:02}", local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute)
}

/// Sekunden seit 1970.
pub fn unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Uhrzeit des Rechners als Kommazahl, 16,5 ist halb fünf.
pub fn stunde() -> f32 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    t.wHour as f32 + t.wMinute as f32 / 60.0
}

/// Monat 1 bis 12 nach der Uhr des Rechners.
pub fn monat() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wMonth as u32
}
