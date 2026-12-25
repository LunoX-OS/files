//! Virtuelle Orte der Shell auflisten (Dieser PC, Netzwerk, Papierkorb, Netzwerkrechner …).
//!
//! Läuft auf einem Hintergrund-Thread (das Netzwerk braucht oft Sekunden): vorher [`init_thread`].

use std::path::PathBuf;

use windows::core::{Result, GUID, PWSTR};
use windows::Win32::Foundation::{FILETIME, HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{PKEY_Capacity, PKEY_DateModified, PKEY_FreeSpace, PKEY_ItemTypeText, PKEY_Size};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IEnumIDList, IShellItem2, SHCreateItemFromIDList, SHCONTF_FOLDERS, SHCONTF_INCLUDEHIDDEN, SHCONTF_NONFOLDERS,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVE,
};

use crate::pidl::{self, Pidl};

/// "System.Recycle.DeletedFrom" / "System.Recycle.DateDeleted"
const PKEY_RECYCLE_DELETED_FROM: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871), pid: 2 };
const PKEY_RECYCLE_DATE_DELETED: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871), pid: 3 };

/// COM für den aktuellen Thread einschalten (einmal pro Hintergrund-Thread).
pub fn init_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// Ein Eintrag eines virtuellen Orts.
#[derive(Clone, Debug)]
pub struct VItem {
    pub pidl: Pidl,
    /// Anzeigename ("Daten (D:)", "Urlaub.jpg").
    pub name: String,
    /// Parsing-Name zum Navigieren ("D:\", "\\NAS", "::{…}").
    pub parsing: String,
    /// Echter Pfad, falls vorhanden.
    pub fs_path: Option<PathBuf>,
    /// Lässt sich öffnen wie ein Ordner (Laufwerk, Ordner, Netzwerkrechner) – Zip-Dateien zählen nicht.
    pub is_folder: bool,
    pub type_text: String,
    pub size: Option<u64>,
    /// FILETIME, 0 = unbekannt.
    pub modified: u64,
    /// Laufwerke: (frei, gesamt).
    pub space: Option<(u64, u64)>,
    /// Papierkorb: ursprünglicher Ordner.
    pub deleted_from: Option<String>,
    /// Papierkorb: Löschdatum (FILETIME).
    pub date_deleted: u64,
}

fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn describe(abs: Pidl) -> Option<VItem> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromIDList(abs.as_ptr()).ok()?;
        // Name wie im Ordner angezeigt (Papierkorb: nur der Dateiname, nicht der ganze ursprüngliche Pfad)
        let name = match item.GetDisplayName(SIGDN_PARENTRELATIVE).ok().and_then(take_pwstr) {
            Some(n) if !n.is_empty() => n,
            _ => take_pwstr(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)?,
        };
        let parsing = item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok().and_then(take_pwstr).unwrap_or_default();
        let fs_path = item.GetDisplayName(SIGDN_FILESYSPATH).ok().and_then(take_pwstr).map(PathBuf::from);
        let attrs = item.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM | SFGAO_FILESYSTEM).unwrap_or_default();
        let is_folder = attrs.0 & SFGAO_FOLDER.0 != 0 && attrs.0 & SFGAO_STREAM.0 == 0;
        let type_text = item.GetString(&PKEY_ItemTypeText).ok().and_then(take_pwstr).unwrap_or_default();
        let size = if is_folder { None } else { item.GetUInt64(&PKEY_Size).ok() };
        let modified = item.GetFileTime(&PKEY_DateModified).map(ft).unwrap_or(0);
        let space = match (item.GetUInt64(&PKEY_FreeSpace), item.GetUInt64(&PKEY_Capacity)) {
            (Ok(f), Ok(t)) if t > 0 => Some((f, t)),
            _ => None,
        };
        let deleted_from = item.GetString(&PKEY_RECYCLE_DELETED_FROM).ok().and_then(take_pwstr).filter(|s| !s.is_empty());
        let date_deleted = item.GetFileTime(&PKEY_RECYCLE_DATE_DELETED).map(ft).unwrap_or(0);
        Some(VItem { pidl: abs, name, parsing, fs_path, is_folder, type_text, size, modified, space, deleted_from, date_deleted })
    }
}

/// Listet den Inhalt eines (meist virtuellen) Ordners. Kann dauern – nicht im UI-Thread aufrufen.
pub fn list(folder: &Pidl, show_hidden: bool) -> Result<Vec<VItem>> {
    let sf = pidl::bind_folder(folder)?;
    let mut flags = SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0;
    if show_hidden {
        flags |= SHCONTF_INCLUDEHIDDEN.0;
    }
    let mut en: Option<IEnumIDList> = None;
    unsafe { sf.EnumObjects(HWND::default(), flags as u32, &mut en) }.ok()?;
    let mut out = Vec::new();
    // S_FALSE ohne Aufzählung = leer
    let Some(en) = en else { return Ok(out) };
    loop {
        let mut one: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
        let mut got = 0u32;
        let hr = unsafe { en.Next(&mut one, Some(&mut got)) };
        if hr.is_err() || got == 0 || one[0].is_null() {
            break;
        }
        let child = unsafe {
            let c = Pidl::copy_raw(one[0]);
            CoTaskMemFree(Some(one[0] as *const _));
            c
        };
        if let Some(v) = describe(folder.join(child.as_bytes())) {
            out.push(v);
        }
        if out.len() > 100_000 {
            break;
        }
    }
    Ok(out)
}

/// Beschreibt einen einzelnen Ort (Name usw.).
pub fn describe_one(p: &Pidl) -> Option<VItem> {
    describe(p.clone())
}
