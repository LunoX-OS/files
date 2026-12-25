//! Shell-Adressen (PIDL) als eigene Bytes: echte Pfade und virtuelle Orte (Dieser PC, Netzwerk, Papierkorb).
//!
//! Eine PIDL ist eine Kette von Einträgen `{cb: u16, daten…}`, abgeschlossen mit `cb = 0`.
//! [`Pidl`] hält immer eine absolute PIDL (vom Desktop aus) als `Vec<u8>` und ist daher `Send`.

use std::path::{Path, PathBuf};

use windows::core::{Error, Interface, Result, GUID, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HWND};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IShellFolder, ILGetSize, SHGetDesktopFolder, SHGetKnownFolderIDList, SHGetNameFromIDList, SHParseDisplayName,
    FOLDERID_ComputerFolder, FOLDERID_NetworkFolder, FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, SIGDN,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
};

/// Parsing-Namen der virtuellen Orte (so liefert sie auch die Shell).
pub const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
pub const NETWORK: &str = "::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}";
pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Absolute PIDL als eigene Bytes (inklusive der zwei Null-Bytes am Ende).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Pidl(Vec<u8>);

impl std::fmt::Debug for Pidl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pidl({} Bytes, {} Teile)", self.0.len(), item_offsets(&self.0).len())
    }
}

/// Anfangspositionen aller Einträge; leer bei Desktop oder kaputten Daten.
fn item_offsets(b: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 <= b.len() {
        let cb = u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        if cb == 0 {
            return out;
        }
        if cb < 2 || i + cb > b.len() {
            return Vec::new();
        }
        out.push(i);
        i += cb;
    }
    Vec::new()
}

/// Prüft, ob die Bytes eine vollständige PIDL sind (Kette endet mit `cb = 0`).
fn is_valid(b: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 2 <= b.len() {
        let cb = u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        if cb == 0 {
            return i + 2 == b.len();
        }
        if cb < 2 || i + cb > b.len() {
            return false;
        }
        i += cb;
    }
    false
}

impl Pidl {
    /// Desktop (leere PIDL).
    pub fn desktop() -> Pidl {
        Pidl(vec![0, 0])
    }

    /// Aus gespeicherten Bytes; `None`, wenn sie keine vollständige PIDL sind.
    pub fn from_bytes(b: Vec<u8>) -> Option<Pidl> {
        is_valid(&b).then_some(Pidl(b))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn as_ptr(&self) -> *const ITEMIDLIST {
        self.0.as_ptr() as *const ITEMIDLIST
    }

    /// Kopiert eine fremde PIDL, ohne sie freizugeben.
    ///
    /// # Safety
    /// `p` muss auf eine gültige PIDL zeigen.
    pub unsafe fn copy_raw(p: *const ITEMIDLIST) -> Pidl {
        let n = ILGetSize(Some(p)) as usize;
        if n < 2 {
            return Pidl::desktop();
        }
        Pidl(std::slice::from_raw_parts(p as *const u8, n).to_vec())
    }

    /// Übernimmt eine von der Shell angelegte PIDL (kopiert und gibt das Original frei).
    unsafe fn take(p: *mut ITEMIDLIST) -> Result<Pidl> {
        if p.is_null() {
            return Err(E_FAIL.into());
        }
        let v = Self::copy_raw(p);
        CoTaskMemFree(Some(p as *const _));
        Ok(v)
    }

    /// Aus einem Parsing-Namen: Pfad, UNC-Pfad, `::{CLSID}` oder `shell:…`.
    pub fn parse(name: &str) -> Result<Pidl> {
        if name.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let w = wide(name);
        let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
        unsafe {
            SHParseDisplayName(PCWSTR(w.as_ptr()), None::<&IBindCtx>, &mut p, 0, None)?;
            Self::take(p)
        }
    }

    pub fn from_path(p: &Path) -> Result<Pidl> {
        let w = wide_path(p);
        let mut out: *mut ITEMIDLIST = std::ptr::null_mut();
        unsafe {
            SHParseDisplayName(PCWSTR(w.as_ptr()), None::<&IBindCtx>, &mut out, 0, None)?;
            Self::take(out)
        }
    }

    /// Bekannter Ordner (z. B. `FOLDERID_ComputerFolder`).
    pub fn known(id: &GUID) -> Result<Pidl> {
        unsafe {
            let p = SHGetKnownFolderIDList(id, KF_FLAG_DEFAULT.0 as u32, None)?;
            Self::take(p)
        }
    }

    pub fn this_pc() -> Result<Pidl> {
        Self::known(&FOLDERID_ComputerFolder)
    }
    pub fn network() -> Result<Pidl> {
        Self::known(&FOLDERID_NetworkFolder)
    }
    pub fn recycle_bin() -> Result<Pidl> {
        Self::known(&FOLDERID_RecycleBinFolder)
    }

    fn name(&self, kind: SIGDN) -> Option<String> {
        unsafe {
            let s = SHGetNameFromIDList(self.as_ptr(), kind).ok()?;
            let r = s.to_string().ok();
            CoTaskMemFree(Some(s.0 as *const _));
            r
        }
    }

    /// Eindeutiger Name zum Wiederfinden (`C:\…`, `::{…}`, `\\SERVER`).
    pub fn parsing_name(&self) -> Option<String> {
        self.name(SIGDN_DESKTOPABSOLUTEPARSING)
    }

    /// Anzeigename wie im Explorer ("Dieser PC", "Papierkorb", "Daten (D:)").
    pub fn display_name(&self) -> Option<String> {
        self.name(SIGDN_NORMALDISPLAY)
    }

    /// Echter Dateisystempfad, falls es einen gibt.
    pub fn fs_path(&self) -> Option<PathBuf> {
        self.name(SIGDN_FILESYSPATH).map(PathBuf::from)
    }

    pub fn is_desktop(&self) -> bool {
        item_offsets(&self.0).is_empty()
    }

    /// Anzahl der Teile (0 = Desktop).
    pub fn depth(&self) -> usize {
        item_offsets(&self.0).len()
    }

    /// Elternordner (absolut) und letzter Teil (relativ, mit Abschluss). `None` beim Desktop.
    pub fn split_last(&self) -> Option<(Pidl, Vec<u8>)> {
        let offs = item_offsets(&self.0);
        let last = *offs.last()?;
        let mut parent = self.0[..last].to_vec();
        parent.extend_from_slice(&[0, 0]);
        let end = self.0.len() - 2;
        let mut child = self.0[last..end].to_vec();
        child.extend_from_slice(&[0, 0]);
        Some((Pidl(parent), child))
    }

    /// Hängt einen relativen Teil (mit Abschluss) an.
    pub fn join(&self, child_rel: &[u8]) -> Pidl {
        let mut v = self.0[..self.0.len() - 2].to_vec();
        v.extend_from_slice(child_rel);
        if !v.ends_with(&[0, 0]) || v.len() < 2 {
            v.extend_from_slice(&[0, 0]);
        }
        Pidl(v)
    }

    /// Liegt `self` direkt in `parent`?
    pub fn is_child_of(&self, parent: &Pidl) -> bool {
        self.split_last().is_some_and(|(p, _)| p.0 == parent.0)
    }
}

/// Ordner-Objekt für eine absolute PIDL.
pub fn bind_folder(p: &Pidl) -> Result<IShellFolder> {
    unsafe {
        let desktop = SHGetDesktopFolder()?;
        if p.is_desktop() {
            return Ok(desktop);
        }
        desktop.BindToObject(p.as_ptr(), None::<&IBindCtx>)
    }
}

/// Gemeinsamer Elternordner für mehrere Einträge und deren relative Teile.
/// Haben sie verschiedene Eltern (z. B. Suchtreffer), dient der Desktop als Eltern mit den absoluten PIDLs.
pub fn parent_and_children(items: &[Pidl]) -> Result<(IShellFolder, Vec<Vec<u8>>)> {
    let first = items.first().ok_or_else(|| Error::from(E_INVALIDARG))?;
    let Some((parent, _)) = first.split_last() else {
        // Desktop selbst: über seinen eigenen Elternordner gibt es nichts – Desktop-Ordner mit leerem Teil
        return Err(E_INVALIDARG.into());
    };
    if items.iter().all(|i| i.is_child_of(&parent)) {
        let folder = bind_folder(&parent)?;
        let kids = items.iter().filter_map(|i| i.split_last().map(|(_, c)| c)).collect();
        Ok((folder, kids))
    } else {
        let desktop = unsafe { SHGetDesktopFolder()? };
        Ok((desktop, items.iter().map(|i| i.0.clone()).collect()))
    }
}

/// UI-Objekt (IContextMenu, IDataObject, IDropTarget …) für mehrere Einträge.
pub fn ui_object<T: Interface>(hwnd: Option<HWND>, items: &[Pidl]) -> Result<T> {
    let (folder, kids) = parent_and_children(items)?;
    let ptrs: Vec<*const ITEMIDLIST> = kids.iter().map(|k| k.as_ptr() as *const ITEMIDLIST).collect();
    unsafe { folder.GetUIObjectOf(hwnd.unwrap_or_default(), &ptrs, None) }
}

/// Ist das ein virtueller Ort, den der Dateisystem-Kern nicht lesen kann?
/// (`::{CLSID}`, `shell:…`, Netzwerkrechner `\\SERVER` ohne Freigabe.)
pub fn is_virtual_name(s: &str) -> bool {
    let t = s.trim();
    if t.starts_with("::") || t.to_ascii_lowercase().starts_with("shell:") {
        return true;
    }
    if let Some(rest) = t.strip_prefix("\\\\") {
        let rest = rest.trim_end_matches('\\');
        return !rest.is_empty() && !rest.contains('\\') && !rest.starts_with('?') && !rest.starts_with('.');
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_walk() {
        // zwei Teile: [4,0,'a','b'] [3,0,'c'] + Abschluss
        let b = vec![4, 0, b'a', b'b', 3, 0, b'c', 0, 0];
        let p = Pidl::from_bytes(b.clone()).unwrap();
        assert_eq!(p.depth(), 2);
        let (parent, child) = p.split_last().unwrap();
        assert_eq!(parent.as_bytes(), &[4, 0, b'a', b'b', 0, 0]);
        assert_eq!(child, vec![3, 0, b'c', 0, 0]);
        assert_eq!(parent.join(&child), p);
        assert!(p.is_child_of(&parent));
        assert!(Pidl::from_bytes(vec![4, 0, 1]).is_none());
        assert!(Pidl::from_bytes(vec![5, 0, 1, 2, 3, 0]).is_none());
        assert!(Pidl::desktop().is_desktop());
    }

    #[test]
    fn virtual_names() {
        assert!(is_virtual_name(THIS_PC));
        assert!(is_virtual_name("shell:RecycleBinFolder"));
        assert!(is_virtual_name("\\\\NAS"));
        assert!(is_virtual_name("\\\\NAS\\"));
        assert!(!is_virtual_name("\\\\NAS\\Freigabe"));
        assert!(!is_virtual_name("C:\\Windows"));
        assert!(!is_virtual_name("\\\\?\\C:\\x"));
    }
}
