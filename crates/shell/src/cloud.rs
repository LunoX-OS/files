//! OneDrive-/Cloud-Status (Wolke, Haken) nur aus den Dateiattributen – löst nie einen Download aus.

use std::path::Path;

const OFFLINE: u32 = 0x0000_1000;
const RECALL_ON_OPEN: u32 = 0x0004_0000;
const PINNED: u32 = 0x0008_0000;
const UNPINNED: u32 = 0x0010_0000;
const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Status wie im Explorer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudState {
    /// Kein Cloud-Ordner.
    None,
    /// Nur online verfügbar (Wolke).
    OnlineOnly,
    /// Auf diesem Gerät verfügbar (Haken, hohl).
    Local,
    /// Immer auf diesem Gerät behalten (Haken, gefüllt).
    Pinned,
}

/// Status aus `FILE_ATTRIBUTE_*`. `in_sync_root`: liegt der Ordner in einem Cloud-Ordner?
/// (Nötig für "lokal verfügbar"; Wolke und "immer behalten" erkennt man schon an den Attributen.)
pub fn state(attrs: u32, in_sync_root: bool) -> CloudState {
    if attrs & PINNED != 0 {
        CloudState::Pinned
    } else if attrs & (RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | UNPINNED | OFFLINE) != 0 {
        CloudState::OnlineOnly
    } else if in_sync_root {
        CloudState::Local
    } else {
        CloudState::None
    }
}

/// Liegt der Ordner in einem Cloud-Synchronisationsordner (OneDrive, Dropbox, iCloud …)?
/// Fragt nur die Anmeldung des Ordners ab, öffnet keine Dateien.
pub fn in_sync_root(dir: &Path) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::CloudFilters::{CfGetSyncRootInfoByPath, CF_SYNC_ROOT_INFO_BASIC};
    let w = crate::pidl::wide_path(dir);
    let mut buf = [0u8; 64];
    let ok = unsafe {
        CfGetSyncRootInfoByPath(PCWSTR(w.as_ptr()), CF_SYNC_ROOT_INFO_BASIC, buf.as_mut_ptr() as *mut _, buf.len() as u32, None)
    }
    .is_ok();
    ok || in_onedrive_env(dir)
}

/// Rückfalllösung: OneDrive-Ordner aus den Umgebungsvariablen.
fn in_onedrive_env(dir: &Path) -> bool {
    let d = dir.to_string_lossy().to_lowercase();
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().any(|v| {
        std::env::var(v).ok().filter(|s| !s.is_empty()).is_some_and(|root| {
            let r = root.trim_end_matches('\\').to_lowercase();
            d == r || d.starts_with(&format!("{r}\\"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping() {
        assert_eq!(state(0x20, false), CloudState::None);
        assert_eq!(state(0x20, true), CloudState::Local);
        assert_eq!(state(0x20 | RECALL_ON_DATA_ACCESS, true), CloudState::OnlineOnly);
        assert_eq!(state(0x10 | RECALL_ON_OPEN, true), CloudState::OnlineOnly);
        assert_eq!(state(0x20 | UNPINNED, true), CloudState::OnlineOnly);
        assert_eq!(state(0x20 | PINNED, true), CloudState::Pinned);
        // Attribute verraten Cloud auch ohne bekannten Wurzelordner
        assert_eq!(state(0x20 | RECALL_ON_DATA_ACCESS, false), CloudState::OnlineOnly);
    }
}
