//! Rückgängig-Liste der Oberfläche. Kopieren, Verschieben und Papierkorb laufen seit Paket 6 über die
//! Windows-Shell (shellui.rs, Fortschritt und Konfliktdialoge); hier steht nur noch das Rückgängigmachen.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

pub enum Undo {
    Rename { from: PathBuf, to: PathBuf },
    Move { pairs: Vec<(PathBuf, PathBuf)> },
    Copy { created: Vec<PathBuf> },
    NewFolder { path: PathBuf },
    /// Letzter Auftrag, den man nicht gefahrlos zurücknehmen kann. Steht in der Liste, damit Strg+Z dann
    /// nicht still den Schritt davor zurücknimmt.
    Unklar,
}

/// Für Windows: ab rund 260 Zeichen braucht der Pfad die Vorsilbe `\\?\`.
fn lang(p: &Path) -> Vec<u16> {
    let s = p.to_string_lossy();
    let mit = if s.len() < 240 || s.starts_with(r"\\?\") {
        None
    } else if let Some(netz) = s.strip_prefix(r"\\") {
        Some(format!(r"\\?\UNC\{netz}"))
    } else {
        Some(format!(r"\\?\{s}"))
    };
    match mit {
        Some(m) => m.encode_utf16().chain([0]).collect(),
        None => p.as_os_str().encode_wide().chain([0]).collect(),
    }
}

/// Umbenennen oder verschieben, ohne je etwas zu ersetzen: `MoveFileW` scheitert, wenn das Ziel schon da ist.
/// Nur Groß-/Kleinschreibung zu ändern geht.
pub fn rename_frei(from: &Path, to: &Path) -> Result<(), String> {
    let (a, b) = (lang(from), lang(to));
    // Ohne Schalter: nichts ersetzen und nicht auf ein anderes Laufwerk kopieren (das fröre das Fenster ein)
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(|e| {
        if to.symlink_metadata().is_ok() {
            format!("„{}“ gibt es schon", to.file_name().unwrap_or_default().to_string_lossy())
        } else {
            e.message()
        }
    })
}

/// Macht einen Eintrag rückgängig. Kopien landen im Papierkorb. `moved(von, nach)` meldet jeden bewegten
/// Eintrag, auch wenn ein späterer scheitert.
pub fn undo(u: Undo, moved: &mut dyn FnMut(&Path, &Path)) -> Result<String, String> {
    match u {
        Undo::Rename { from, to } => {
            rename_frei(&to, &from)?;
            moved(&to, &from);
            Ok("Umbenennen rückgängig".into())
        }
        Undo::Move { pairs } => {
            // Ein Hindernis hält die anderen nicht auf; was liegen bleibt, wird genannt
            let mut bleibt = Vec::new();
            for (orig, now) in pairs.iter().rev() {
                match rename_frei(now, orig) {
                    Ok(()) => moved(now, orig),
                    Err(e) => bleibt.push(e),
                }
            }
            match bleibt.first() {
                None => Ok("Verschieben rückgängig".into()),
                Some(e) => Err(format!("{} Element(e) liegen noch am neuen Ort: {e}", bleibt.len())),
            }
        }
        Undo::Copy { created } => {
            if crate::sys::recycle(&created) {
                Ok("Kopieren rückgängig".into())
            } else {
                Err("Kopien konnten nicht entfernt werden".into())
            }
        }
        Undo::Unklar => Err("Dabei wurde etwas zusammengeführt, ersetzt oder abgebrochen. Bitte von Hand prüfen.".into()),
        Undo::NewFolder { path } => std::fs::remove_dir(&path).map(|_| "Neuer Ordner entfernt".into()).map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nichts_wird_ersetzt() {
        let o = std::env::temp_dir().join(format!("flink-ops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        let (a, b) = (o.join("a.txt"), o.join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(rename_frei(&a, &b).unwrap_err().contains("gibt es schon"));
        assert!(undo(Undo::Rename { from: b.clone(), to: a.clone() }, &mut |_, _| {}).is_err());
        assert!(undo(Undo::Move { pairs: vec![(b.clone(), a.clone())] }, &mut |_, _| {}).is_err());
        assert_eq!((std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&b).unwrap()), ("a".into(), "b".into()));
        rename_frei(&a, &o.join("A.txt")).unwrap();
        // tiefe Ordner jenseits von 260 Zeichen
        let tief = o.join("x".repeat(120)).join("y".repeat(120));
        std::fs::create_dir_all(&tief).unwrap();
        std::fs::write(tief.join("alt.txt"), "t").unwrap();
        rename_frei(&tief.join("alt.txt"), &tief.join("neu.txt")).unwrap();
        assert!(tief.join("neu.txt").exists());
        assert_eq!(std::fs::read_dir(&o).unwrap().flatten().filter(|e| e.file_name() == "A.txt").count(), 1);
        let _ = std::fs::remove_dir_all(&o);
    }
}
