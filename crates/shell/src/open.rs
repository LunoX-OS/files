//! Öffnen-Helfer: Verknüpfungen auflösen, "Öffnen mit", "Als Administrator ausführen",
//! Terminal im Ordner, Pfade als Text.

use std::path::{Path, PathBuf};

use windows::core::{Interface, Result, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHOpenWithDialog, ShellExecuteExW, ShellLink, OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO,
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::pidl::{wide, wide_path, Pidl};

/// Ziel einer Verknüpfung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// Echter Pfad (Datei oder Ordner).
    Path(PathBuf),
    /// Virtueller Ort (Parsing-Name, z. B. "::{20D04FE0-…}" für Dieser PC).
    Shell(String),
}

/// Liest das Ziel einer `.lnk`-Datei, ohne es zu suchen oder zu reparieren (schnell, keine Rückfragen).
pub fn resolve_link(lnk: &Path) -> Option<LinkTarget> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let w = wide_path(lnk);
        pf.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        let mut fd = WIN32_FIND_DATAW::default();
        if link.GetPath(&mut buf, &mut fd, 0).is_ok() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            if n > 0 {
                let s = String::from_utf16_lossy(&buf[..n]);
                return Some(LinkTarget::Path(PathBuf::from(expand_env(&s))));
            }
        }
        // kein Dateipfad: vielleicht ein virtueller Ort
        let id = link.GetIDList().ok()?;
        if id.is_null() {
            return None;
        }
        let p = Pidl::copy_raw(id);
        CoTaskMemFree(Some(id as *const _));
        if let Some(fs) = p.fs_path() {
            return Some(LinkTarget::Path(fs));
        }
        p.parsing_name().map(LinkTarget::Shell)
    }
}

/// Ersetzt `%VAR%` durch Umgebungsvariablen.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Erstellt eine Verknüpfung (für Tests und "Verknüpfung erstellen").
pub fn create_link(lnk: &Path, target: &Path) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let t = wide_path(target);
        link.SetPath(PCWSTR(t.as_ptr()))?;
        let pf: IPersistFile = link.cast()?;
        let w = wide_path(lnk);
        pf.Save(PCWSTR(w.as_ptr()), true)
    }
}

/// Windows-Dialog "Öffnen mit" (Programm wählen, auf Wunsch als Standard merken).
pub fn open_with(owner: Option<HWND>, file: &Path) -> Result<()> {
    let w = wide_path(file);
    let info = OPENASINFO {
        pcszFile: PCWSTR(w.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    unsafe { SHOpenWithDialog(owner, &info) }
}

fn shell_execute(owner: Option<HWND>, verb: &str, file: &Path, dir: Option<&Path>) -> Result<()> {
    let v = wide(verb);
    let f = wide_path(file);
    let d = dir.map(wide_path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        hwnd: owner.unwrap_or_default(),
        lpVerb: PCWSTR(v.as_ptr()),
        lpFile: PCWSTR(f.as_ptr()),
        lpDirectory: d.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

/// Startet ein Programm mit Administratorrechten (Windows fragt per UAC nach).
pub fn run_as_admin(owner: Option<HWND>, file: &Path) -> Result<()> {
    shell_execute(owner, "runas", file, file.parent())
}

/// Öffnet mit dem Standardprogramm.
pub fn open_default(owner: Option<HWND>, file: &Path) -> Result<()> {
    shell_execute(owner, "open", file, file.parent())
}

/// Lässt sich die Datei als Administrator starten?
pub fn can_run_as_admin(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "exe" | "bat" | "cmd" | "msi" | "com" | "ps1" | "lnk")
}

/// Datei aus dem Windows-Ordner mit vollem Pfad: Ohne Pfad sucht Windows zuerst neben der eigenen exe.
pub fn windows_datei(rel: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join(rel)
}

/// Programm aus PATH, aber weder aus dem Ordner der eigenen exe noch aus `offen`.
pub fn aus_pfad(name: &str, offen: &Path) -> Option<PathBuf> {
    let selbst = std::env::current_exe().ok()?;
    suche(name, &std::env::var_os("PATH")?, &[selbst.parent()?, offen])
}

fn suche(name: &str, pfade: &std::ffi::OsStr, verboten: &[&Path]) -> Option<PathBuf> {
    let gleich = |a: &Path, b: &Path| a.components().collect::<PathBuf>().to_string_lossy().to_lowercase() == b.components().collect::<PathBuf>().to_string_lossy().to_lowercase();
    std::env::split_paths(pfade).filter(|d| d.is_absolute() && !verboten.iter().any(|v| gleich(d, v))).map(|d| d.join(name)).find(|p| p.is_file())
}

/// Öffnet ein Terminal im Ordner: Windows Terminal, sonst PowerShell.
pub fn open_terminal(dir: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    // Windows Terminal trennt Befehle mit ';' – im Pfad maskieren
    let d = dir.to_string_lossy().replace(';', "\\;");
    // der Store-Verweis im eigenen Benutzerordner, nie eine wt.exe aus PATH oder dem offenen Ordner
    let wt = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join(r"Microsoft\WindowsApps\wt.exe"));
    if wt.is_some_and(|wt| std::process::Command::new(wt).arg("-d").arg(&d).spawn().is_ok()) {
        return Ok(());
    }
    std::process::Command::new(windows_datei(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .arg("-NoExit")
        .current_dir(dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
}

/// Pfade wie Windows "Als Pfad kopieren": in Anführungszeichen, eine Zeile pro Eintrag.
pub fn paths_as_text(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| format!("\"{}\"", p.display())).collect::<Vec<_>>().join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfadsuche_laesst_ordner_aus() {
        let t = std::env::temp_dir().join(format!("lunox-pfad-{}", std::process::id()));
        let (boese, gut) = (t.join("boese"), t.join("gut"));
        for o in [&boese, &gut] {
            std::fs::create_dir_all(o).unwrap();
            std::fs::write(o.join("x.exe"), b"").unwrap();
        }
        let pfade = std::env::join_paths([Path::new("."), &boese, &gut]).unwrap();
        let auch = PathBuf::from(boese.to_string_lossy().to_uppercase() + "\\");
        assert_eq!(suche("x.exe", &pfade, &[&auch]), Some(gut.join("x.exe")));
        assert_eq!(suche("x.exe", &pfade, &[&boese, &gut]), None);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn env_expansion() {
        std::env::set_var("FLINK_TEST_VAR", "X");
        assert_eq!(expand_env("%FLINK_TEST_VAR%\\a"), "X\\a");
        assert_eq!(expand_env("100%"), "100%");
        assert_eq!(expand_env("%NIX_DA_123%"), "%NIX_DA_123%");
    }

    #[test]
    fn path_text() {
        let t = paths_as_text(&[PathBuf::from("C:\\a b\\c.txt"), PathBuf::from("D:\\x")]);
        assert_eq!(t, "\"C:\\a b\\c.txt\"\r\n\"D:\\x\"");
    }
}
