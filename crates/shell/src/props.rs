//! Windows-eigenes Eigenschaften-Fenster (`SHObjectProperties`).

use std::path::Path;
use windows::core::{PCWSTR, Result};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::UI::Shell::{SHObjectProperties, SHOP_FILEPATH};

/// Zeigt das Eigenschaften-Fenster für Datei oder Ordner. `owner` ist das Fenster-Handle (HWND) der App.
/// Der Aufruf braucht einen Thread mit Nachrichtenschleife (UI-Thread), sonst verschwindet das Fenster sofort.
pub fn show_properties(owner: Option<isize>, path: &Path) -> Result<()> {
    let wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    let hwnd = owner.map(|h| HWND(h as *mut _));
    let ok = unsafe { SHObjectProperties(hwnd, SHOP_FILEPATH, PCWSTR(wide.as_ptr()), PCWSTR::null()) };
    if ok.as_bool() {
        Ok(())
    } else {
        Err(E_FAIL.into())
    }
}
