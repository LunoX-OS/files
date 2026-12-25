//! Kleine Windows-Helfer: Laufwerke, Hintergrund-Priorität, Speicherort.

use std::path::PathBuf;

/// Alle festen lokalen NTFS/ReFS-Laufwerke (`C:\`, `D:\` …). Netz-, USB- und CD-Laufwerke nicht,
/// ebenso keine virtuellen Cloud-Laufwerke: Google Drive meldet sich als "fest", aber mit FAT32,
/// und jeder Durchlauf würde dort Dateien aus der Cloud abfragen.
#[cfg(windows)]
pub fn fixed_drives() -> Vec<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|b| mask & (1 << b) != 0)
        .map(|b| format!("{}:\\", (b'A' + b) as char))
        .filter(|root| {
            let w: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            if unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) } != DRIVE_FIXED {
                return false;
            }
            let mut fs = [0u16; 32];
            let ok = unsafe { GetVolumeInformationW(PCWSTR(w.as_ptr()), None, None, None, None, Some(&mut fs)) }.is_ok();
            let n = fs.iter().position(|&c| c == 0).unwrap_or(0);
            let fs = String::from_utf16_lossy(&fs[..n]);
            ok && (fs.eq_ignore_ascii_case("NTFS") || fs.eq_ignore_ascii_case("ReFS"))
        })
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
pub fn fixed_drives() -> Vec<PathBuf> {
    vec![PathBuf::from("/")]
}

/// `%LOCALAPPDATA%\flink\index` (für Tests umlenkbar mit der Umgebungsvariable `FLINK_INDEX_DIR`).
pub fn default_index_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FLINK_INDEX_DIR") {
        return PathBuf::from(d);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(flink_core::name::DATA)
        .join("index")
}

/// Aktuellen Faden in den Hintergrundmodus setzen (niedrige CPU- und Platten-Priorität),
/// damit das Indizieren den Rechner nicht ausbremst.
#[cfg(windows)]
pub fn background_thread() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(not(windows))]
pub fn background_thread() {}
