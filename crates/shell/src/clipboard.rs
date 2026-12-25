//! Zwischenablage, austauschbar mit dem Explorer: `CF_HDROP` + "Preferred DropEffect".

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows::core::{w, Error, Result};
use windows::Win32::Foundation::{E_FAIL, GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT};

use crate::fileop::{Job, Kind};

const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

/// Inhalt der Zwischenablage: Dateien + ob ausgeschnitten (Verschieben) oder kopiert.
#[derive(Debug, PartialEq, Eq)]
pub struct ClipFiles {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

struct ClipGuard(Option<HWND>);
impl Drop for ClipGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
            if let Some(h) = self.0 {
                let _ = DestroyWindow(h);
            }
        }
    }
}

/// Unsichtbares Fenster als Besitzer der Zwischenablage (ohne Besitzer verwirft Windows die Daten unzuverlässig).
fn owner_window() -> Option<HWND> {
    unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("flink-clipboard"),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .ok()
    }
}

fn open(owner: Option<HWND>) -> Result<ClipGuard> {
    // Die Zwischenablage kann kurz von einem anderen Programm belegt sein: einige Versuche.
    let mut last = Error::from(E_FAIL);
    for _ in 0..10 {
        match unsafe { OpenClipboard(owner) } {
            Ok(()) => return Ok(ClipGuard(owner)),
            Err(e) => {
                last = e;
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }
    }
    Err(last)
}

unsafe fn global_with(bytes: &[u8]) -> Result<HGLOBAL> {
    let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len())?;
    let p = GlobalLock(h) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(Some(h));
        return Err(Error::from(E_FAIL));
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    let _ = GlobalUnlock(h);
    Ok(h)
}

/// Legt Dateien in die Zwischenablage (`cut` = ausschneiden, sonst kopieren).
pub fn set_files(paths: &[PathBuf], cut: bool) -> Result<()> {
    if paths.is_empty() {
        return Err(Error::from(E_FAIL));
    }
    // DROPFILES: pFiles(u32)=20, pt(8 Byte), fNC(u32), fWide(u32)=1, danach UTF-16-Liste, doppelt 0-terminiert.
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(&20u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    for p in paths {
        for u in p.as_os_str().encode_wide() {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf.extend_from_slice(&[0, 0]);
    }
    buf.extend_from_slice(&[0, 0]);

    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
    unsafe {
        let _guard = open(owner_window())?;
        EmptyClipboard()?;
        let hdrop = global_with(&buf)?;
        if let Err(e) = SetClipboardData(CF_HDROP, Some(HANDLE(hdrop.0))) {
            let _ = GlobalFree(Some(hdrop));
            return Err(e);
        }
        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        let heffect = global_with(&effect.to_le_bytes())?;
        if let Err(e) = SetClipboardData(fmt, Some(HANDLE(heffect.0))) {
            let _ = GlobalFree(Some(heffect));
            return Err(e);
        }
    }
    Ok(())
}

/// Liest Dateien aus der Zwischenablage (vom Explorer oder von Flink). `None`, wenn keine Dateien drin sind.
pub fn get_files() -> Result<Option<ClipFiles>> {
    unsafe {
        let _guard = open(None)?;
        if IsClipboardFormatAvailable(CF_HDROP).is_err() {
            return Ok(None);
        }
        let h = GetClipboardData(CF_HDROP)?;
        let hg = HGLOBAL(h.0);
        let size = GlobalSize(hg);
        let p = GlobalLock(hg) as *const u8;
        if p.is_null() || size < 20 {
            return Ok(None);
        }
        let data = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(hg);

        let off = u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize;
        let wide_flag = u32::from_le_bytes(data[16..20].try_into().unwrap()) != 0;
        let mut paths = Vec::new();
        if wide_flag {
            let units: Vec<u16> = data[off.min(data.len())..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            for part in units.split(|&u| u == 0) {
                if part.is_empty() {
                    break;
                }
                paths.push(PathBuf::from(OsString::from_wide(part)));
            }
        } else {
            for part in data[off.min(data.len())..].split(|&b| b == 0) {
                if part.is_empty() {
                    break;
                }
                paths.push(PathBuf::from(String::from_utf8_lossy(part).into_owned()));
            }
        }
        if paths.is_empty() {
            return Ok(None);
        }

        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        let mut cut = false;
        if IsClipboardFormatAvailable(fmt).is_ok() {
            // Der Effekt wird manchmal erst beim zweiten Zugriff geliefert (Zwischenablage-Verlauf
            // greift gleichzeitig zu): kurz wiederholen.
            for _ in 0..10 {
                if let Ok(he) = GetClipboardData(fmt) {
                    let hg = HGLOBAL(he.0);
                    let q = GlobalLock(hg) as *const u8;
                    let ok = !q.is_null() && GlobalSize(hg) >= 4;
                    if ok {
                        let v = u32::from_le_bytes(std::slice::from_raw_parts(q, 4).try_into().unwrap());
                        cut = v & DROPEFFECT_MOVE != 0 && v & DROPEFFECT_COPY == 0;
                    }
                    let _ = GlobalUnlock(hg);
                    if ok {
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        Ok(Some(ClipFiles { paths, cut }))
    }
}

/// Einfügen (Strg+V): baut aus der Zwischenablage einen Auftrag für `dest`.
/// Bei Ausschneiden → Verschieben, sonst Kopieren. `None`: keine Dateien in der Zwischenablage.
/// Nach erfolgreichem Verschieben [`clear`] aufrufen.
pub fn paste_job(dest: PathBuf) -> Result<Option<Job>> {
    Ok(get_files()?.map(|c| {
        let kind = if c.cut { Kind::Move } else { Kind::Copy };
        Job { kind, sources: c.paths, dest: Some(dest), quiet: false, owner: None, merge: false }
    }))
}

/// Zähler, der sich bei jeder Änderung der Zwischenablage erhöht (auch durch andere Programme).
pub fn sequence() -> u32 {
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// Leert die Zwischenablage (nach Ausschneiden + Einfügen).
pub fn clear() -> Result<()> {
    unsafe {
        let _guard = open(owner_window())?;
        EmptyClipboard()
    }
}
