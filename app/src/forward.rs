//! Paket 8: Ist Flink "Standard für Ordner", landet jeder Ordner-Doppelklick bei Flink – auch
//! Systemsteuerung & Co., die Flink nicht anzeigen kann. Solche Ziele gibt Flink an den
//! Windows-Explorer weiter, bevor ein Fenster entsteht.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Kann Flink dieses Ziel selbst anzeigen? (Ordner, Datei, Dieser PC, Netzwerk, Papierkorb, Netzwerkpfade)
pub fn can_show(raw: &str) -> bool {
    let t = raw.trim().trim_matches('"');
    if t.is_empty() {
        return true;
    }
    let low = t.to_lowercase();
    if matches!(low.as_str(), "dieser pc" | "this pc" | "arbeitsplatz" | "netzwerk" | "network" | "papierkorb" | "recycle bin") {
        return true;
    }
    if [flink_shell::pidl::THIS_PC, flink_shell::pidl::NETWORK, flink_shell::pidl::RECYCLE_BIN]
        .iter()
        .any(|k| k.eq_ignore_ascii_case(t))
    {
        return true;
    }
    if low.starts_with("shell:") {
        // shell:-Namen, die auf einen echten Ordner zeigen (z. B. shell:Downloads), zeigt Flink selbst
        return crate::places::resolve_typed(t).is_some_and(|p| !crate::places::is_virtual(&p) && p.exists());
    }
    if low.starts_with("::") {
        return false;
    }
    if t.starts_with(r"\\") {
        return true;
    }
    Path::new(t).exists()
}

fn marker() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(flink_core::name::DATA).join("weiterleitung.txt"))
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// Ziel an den Windows-Explorer geben. `false`, wenn es gerade erst weitergegeben wurde (Schleife:
/// der Explorer hat es an Flink zurückgereicht) – dann soll Flink es selbst versuchen.
pub fn to_explorer(raw: &str) -> bool {
    let t = raw.trim().trim_matches('"');
    if let Some(m) = marker() {
        if let Ok(s) = std::fs::read_to_string(&m) {
            if let Some((a, ms)) = s.split_once('\t') {
                if a == t && ms.trim().parse::<u128>().is_ok_and(|v| now_ms().saturating_sub(v) < 6000) {
                    return false;
                }
            }
        }
        if let Some(d) = m.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&m, format!("{t}\t{}", now_ms()));
    }
    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    Command::new(root.join("explorer.exe")).arg(t).creation_flags(CREATE_NO_WINDOW).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decides_what_flink_shows() {
        assert!(can_show(&std::env::temp_dir().to_string_lossy()));
        assert!(can_show(""));
        assert!(can_show("Dieser PC"));
        assert!(can_show("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
        assert!(can_show("::{645ff040-5081-101b-9f08-00aa002f954e}"));
        assert!(can_show(r"\\SERVER\freigabe"));
        // Systemsteuerung, Alle Aufgaben, Drucker, Geräte: Windows-Explorer
        assert!(!can_show("::{26EE0668-A00A-44D7-9371-BEB064C98683}"));
        assert!(!can_show("::{ED7BA470-8E54-465E-825C-99712043E01C}"));
        assert!(!can_show("shell:::{21EC2020-3AEA-1069-A2DD-08002B30309D}"));
    }
}
