//! Paket 8: Installieren, Autostart, "Flink als Standard für Ordner" und Win+E.
//!
//! Alles nur für den eigenen Benutzer (HKEY_CURRENT_USER), nie systemweit. Vor dem Einschalten eines
//! Schalters werden die betroffenen Schlüssel gesichert (`reg export`); Ausschalten löscht Flinks
//! Einträge und spielt die Sicherung zurück, also genau der alte Zustand. Notfall ohne Flink:
//! `tools\standard-zuruecksetzen.cmd`.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use flink_shell::reg;
use serde::{Deserialize, Serialize};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = flink_core::name::APP;
const UNINSTALL_KEY: &str = concat!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\", flink_core::app_name!());
/// Ordner, den Win+E öffnet.
const WIN_E_CLSID: &str = "{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Ordner öffnen sich in Flink (Desktop, Startmenü, andere Programme).
    Folders,
    /// Win+E öffnet Flink.
    WinE,
}

impl Switch {
    fn dir_name(self) -> &'static str {
        match self {
            Switch::Folders => "ordner",
            Switch::WinE => "win-e",
        }
    }
}

/// Wo die Schalter schreiben und sichern. `user()` = echt; Tests nehmen einen eigenen Schlüssel.
#[derive(Clone, Debug)]
pub struct Target {
    /// Unter HKCU, normalerweise `Software\Classes`.
    pub base: String,
    /// Ordner für die Sicherungen.
    pub backup: PathBuf,
}

impl Target {
    pub fn user() -> Option<Target> {
        let base = std::env::var("FLINK_REG_BASE").unwrap_or_else(|_| r"Software\Classes".to_string());
        let backup = PathBuf::from(std::env::var_os("APPDATA")?).join(flink_core::name::DATA).join("standard-sicherung");
        Some(Target { base, backup })
    }

    /// Testschlüssel statt der echten Klassen?
    pub fn is_test(&self) -> bool {
        !self.base.eq_ignore_ascii_case(r"Software\Classes")
    }
}

/// Ein Schlüssel, den ein Schalter überschreibt, plus die Schlüssel darüber, die er dafür evtl. anlegt.
struct Spot {
    name: &'static str,
    key: String,
    ancestors: Vec<String>,
    /// mit "%1" (Ordnerpfad) oder ohne (Win+E)
    with_arg: bool,
}

fn spot(name: &'static str, base: &str, parts: &[&str], with_arg: bool) -> Spot {
    let key = format!("{base}\\{}", parts.join("\\"));
    // tiefster zuerst, ohne `base` selbst
    let ancestors = (1..parts.len()).rev().map(|n| format!("{base}\\{}", parts[..n].join("\\"))).collect();
    Spot { name, key, ancestors, with_arg }
}

fn spots(base: &str, sw: Switch) -> Vec<Spot> {
    match sw {
        Switch::Folders => vec![
            spot("ordner-open", base, &["Folder", "shell", "open"], true),
            spot("ordner-explore", base, &["Folder", "shell", "explore"], true),
        ],
        Switch::WinE => vec![
            spot("win-e", base, &["CLSID", WIN_E_CLSID, "shell", "opennewwindow"], false),
            // Win+E selbst nimmt das Standard-Verb "open" (gemessen 13.12.: Start-Fenster über shell:::{GUID})
            spot("win-e-open", base, &["CLSID", WIN_E_CLSID, "shell", "open"], false),
        ],
    }
}

/// Was vor dem Einschalten da war.
#[derive(Serialize, Deserialize, Debug)]
struct Backup {
    spots: Vec<SpotBackup>,
}

#[derive(Serialize, Deserialize, Debug)]
struct SpotBackup {
    name: String,
    key: String,
    existed: bool,
    /// Alle Schlüssel darüber (tiefster zuerst) und welche davon schon da waren.
    ancestors: Vec<String>,
    ancestors_existed: Vec<String>,
}

fn reg_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join("reg.exe")
}

fn run_reg(args: &[&str]) -> Result<(), String> {
    let out = Command::new(reg_exe())
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("reg.exe nicht startbar: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("reg {} fehlgeschlagen: {}", args[0], String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn command_value(exe: &Path, with_arg: bool) -> String {
    if with_arg {
        format!("\"{}\" \"%1\"", exe.display())
    } else {
        format!("\"{}\"", exe.display())
    }
}

/// Ein Eintrag gehoert uns, wenn er auf diese exe zeigt, oder auf ein Files, das es nicht mehr gibt (verschoben, geloescht).
/// Ein zweites, vorhandenes Files an anderem Ort bleibt unberuehrt.
fn unser(pfad: &Path, eigene: &Path) -> bool {
    pfad.file_name().is_some_and(|name| name.eq_ignore_ascii_case(flink_core::name::EXE))
        && (pfad.as_os_str().eq_ignore_ascii_case(eigene) || !pfad.exists())
}

/// Die exe, die ein Eintrag startet.
fn ziel(spot_key: &str) -> Option<PathBuf> {
    let s = reg::get_sz(&format!("{spot_key}\\command"), "")?;
    Some(PathBuf::from(s.trim().trim_start_matches('"').split('"').next().unwrap_or("")))
}

fn points_to_flink(spot_key: &str, eigene: &Path) -> bool {
    ziel(spot_key).is_some_and(|exe| unser(&exe, eigene))
}

/// Ist der Schalter an (alle Einträge zeigen auf diese exe)?
pub fn is_on(t: &Target, sw: Switch, exe: &Path) -> bool {
    spots(&t.base, sw).iter().all(|s| {
        reg::get_sz(&format!("{}\\command", s.key), "").is_some_and(|v| v.eq_ignore_ascii_case(&command_value(exe, s.with_arg)))
    })
}

fn backup_file(t: &Target, sw: Switch) -> PathBuf {
    t.backup.join(sw.dir_name()).join("zustand.json")
}

fn notify_assoc_changed() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Schalter an oder aus. An: erst sichern (nur beim ersten Mal), dann schreiben. Aus: Flinks
/// Einträge löschen, Sicherung zurückspielen, selbst angelegte leere Schlüssel entfernen.
pub fn set(t: &Target, sw: Switch, on: bool, exe: &Path) -> Result<(), String> {
    let dir = t.backup.join(sw.dir_name());
    let file = backup_file(t, sw);
    let previous = if file.exists() {
        let lesen = || -> Result<Backup, String> {
        let json = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let b: Backup = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let expected = spots(&t.base, sw);
        // Alte Win+E-Sicherungen enthalten nur opennewwindow. Diese noch zurückspielen.
        if (b.spots.len() != expected.len() && !(sw == Switch::WinE && !on && b.spots.len() == 1))
            || !b.spots.iter().zip(&expected).all(|(s, e)| e.name == s.name && e.key == s.key && e.ancestors == s.ancestors
                && (!s.existed || dir.join(format!("{}.reg", s.name)).is_file())) {
            return Err("Die Sicherung der Windows-Zuordnung ist unvollständig.".into());
        }
        Ok(b)
        };
        match lesen() {
            Ok(b) => Some(b),
            Err(e) if on => return Err(e),
            // Ausschalten und Deinstallieren müssen immer gehen: Sicherung aufheben, nur eigene Einträge entfernen
            Err(_) => {
                std::fs::rename(&file, file.with_extension("kaputt.json")).map_err(|e| e.to_string())?;
                None
            }
        }
    } else { None };
    if on {
        if previous.is_none() {
            std::fs::create_dir_all(&dir).map_err(|e| format!("Sicherungsordner: {e}"))?;
            let mut b = Backup { spots: Vec::new() };
            for s in spots(&t.base, sw) {
                let existed = reg::exists(&s.key);
                if existed {
                    let f = dir.join(format!("{}.reg", s.name));
                    run_reg(&["export", &format!("HKCU\\{}", s.key), &f.to_string_lossy(), "/y"])?;
                }
                let ancestors_existed = s.ancestors.iter().filter(|a| reg::exists(a)).cloned().collect();
                b.spots.push(SpotBackup { name: s.name.into(), key: s.key.clone(), existed, ancestors: s.ancestors, ancestors_existed });
            }
            let json = serde_json::to_string_pretty(&b).map_err(|e| e.to_string())?;
            std::fs::write(&file, json).map_err(|e| format!("Sicherung nicht schreibbar: {e}"))?;
        }
        for s in spots(&t.base, sw) {
            let cmd = format!("{}\\command", s.key);
            // ganzen Schlüssel ersetzen, damit keine alten Werte (z. B. DelegateExecute) mitwirken
            reg::delete_tree(&s.key);
            reg::set_sz(&cmd, "", &command_value(exe, s.with_arg))?;
            reg::set_sz(&cmd, "DelegateExecute", "")?;
        }
    } else if let Some(b) = previous {
        // Gehört ein Eintrag einem zweiten Files, braucht dieses die Sicherung noch
        let mut zweites = false;
        for s in &b.spots {
            // Ein anderer Dateimanager kann inzwischen zum Standard geworden sein.
            if reg::exists(&s.key) && !points_to_flink(&s.key, exe) {
                zweites |= ziel(&s.key).is_some_and(|z| z.file_name().is_some_and(|n| n.eq_ignore_ascii_case(flink_core::name::EXE)));
                continue;
            }
            reg::delete_tree(&s.key);
            if reg::exists(&s.key) { return Err("Windows-Zuordnung lässt sich nicht entfernen.".into()); }
            if s.existed {
                let f = dir.join(format!("{}.reg", s.name));
                run_reg(&["import", &f.to_string_lossy()])?;
            }
            for a in &s.ancestors {
                if !s.ancestors_existed.contains(a) {
                    reg::delete_if_empty(a);
                }
            }
        }
        if !zweites {
            for s in &b.spots {
                if s.existed { let _ = std::fs::remove_file(dir.join(format!("{}.reg", s.name))); }
            }
            let _ = std::fs::remove_file(&file);
            let _ = std::fs::remove_dir(&dir);
            // Sicherungsordner nur entfernen, wenn er jetzt leer ist
            let _ = std::fs::remove_dir(&t.backup);
        }
    } else {
        // keine Sicherung (verloren): nur eigene Einträge entfernen
        for s in spots(&t.base, sw) {
            if points_to_flink(&s.key, exe) {
                reg::delete_tree(&s.key);
            }
        }
    }
    if !t.is_test() {
        notify_assoc_changed();
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Installation

/// Alle Lunox-Programme liegen zusammen in einem Ordner: `C:\Lunox OS`, mit dem Setup `%LOCALAPPDATA%\Programs\Lunox OS`.
/// Der Ordner gehört also nicht diesem Programm allein.
pub fn install_dir() -> Option<PathBuf> {
    let alt = PathBuf::from(format!("{}\\Lunox OS", std::env::var("SystemDrive").ok()?));
    let Some(neu) = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join(r"Programs\Lunox OS")) else { return Some(alt) };
    Some(welcher_ordner(std::env::current_exe().ok().as_deref(), alt, neu))
}

/// Der Ordner, aus dem diese exe läuft. Sonst der, in dem Files liegt, im Zweifel der bisherige.
fn welcher_ordner(ich: Option<&Path>, alt: PathBuf, neu: PathBuf) -> PathBuf {
    let von = ich.and_then(Path::parent);
    let da = |o: &Path| o.join(flink_core::name::EXE).exists();
    if von.is_some_and(|d| same_path(d, &neu)) || (!von.is_some_and(|d| same_path(d, &alt)) && !da(&alt) && da(&neu)) {
        neu
    } else {
        alt
    }
}

pub fn installed_exe() -> Option<PathBuf> {
    install_dir().map(|d| d.join(flink_core::name::EXE))
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Läuft diese exe aus dem Installationsordner? Nur dann dürfen Autostart und Schalter auf sie zeigen.
pub fn running_installed() -> bool {
    match (std::env::current_exe(), installed_exe()) {
        (Ok(c), Some(i)) => same_path(&c, &i),
        _ => false,
    }
}

/// Die exe, auf die Schalter zeigen sollen (installiert, oder bei Testschlüssel diese hier).
pub fn switch_exe(t: &Target) -> Option<PathBuf> {
    if running_installed() || t.is_test() {
        std::env::current_exe().ok()
    } else {
        None
    }
}

pub fn folders_active() -> bool {
    Target::user().is_some_and(|t| switch_exe(&t).is_some_and(|exe| is_on(&t, Switch::Folders, &exe)))
}

fn start_menu_link() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(concat!(flink_core::app_name!(), ".lnk")),
    )
}

pub fn autostart_on() -> bool {
    reg::get_sz(RUN_KEY, RUN_VALUE).is_some()
}

/// Gemeinsamer Schalter für die Einrichtung und das unabhängig erreichbare Notfallskript.
/// Der laufende Prozess darf beim Beenden die neuen Einstellungen nicht überschreiben.
pub fn integrate(on: bool, only_hotkey: bool) -> Result<(), String> {
    let target = Target::user().ok_or("APPDATA fehlt")?;
    // Zurückgenommen wird nur, was auf die laufende exe zeigt: Daneben kann ein zweites Files installiert sein
    let exe = if target.is_test() || !on {
        std::env::current_exe().map_err(|e| e.to_string())?
    } else {
        installed_exe().ok_or("LOCALAPPDATA fehlt")?
    };
    if on && !target.is_test() && !running_installed() { return Err(concat!(flink_core::app_name!(), " ist nicht installiert.").into()); }
    // Zurücksetzen mit offenen Zusatzfenstern ließe das Entfernen halb fertig: dann lieber gar nichts ändern
    if !on && !only_hotkey && crate::tray::secondary_running() {
        return Err(concat!("Bitte zuerst alle zusätzlichen ", flink_core::app_name!(), "-Fenster schließen.").into());
    }
    if !crate::tray::quit_running(crate::tray::ENDE_FRIST_MS) { return Err(concat!(flink_core::app_name!(), " ist noch beschäftigt.").into()); }
    if !on && !only_hotkey {
        // Auch bei einer defekten Einstellungsdatei die anderen Schalter zurücknehmen.
        let config = crate::Settings::read().and_then(|mut s| {
            s.win_e = false;
            s.file_dialogs = false;
            s.save()
        });
        let folders = set(&target, Switch::Folders, false, &exe);
        let legacy = set(&target, Switch::WinE, false, &exe);
        if !target.is_test() && reg::get_sz(RUN_KEY, RUN_VALUE).is_some_and(|v| v.eq_ignore_ascii_case(&format!("\"{}\" --tray", exe.display()))) {
            set_autostart(false, &exe)?;
        }
        if [Switch::Folders, Switch::WinE].into_iter().any(|s| spots(&target.base, s).iter().any(|sp| points_to_flink(&sp.key, &exe))) {
            return Err("Mindestens eine Zuordnung ist noch aktiv.".into());
        }
        return config.and(folders).and(legacy);
    }
    let mut settings = crate::Settings::read()?;
    settings.win_e = on;
    if !only_hotkey { settings.file_dialogs = on; }
    if on { settings.tray = true; }
    settings.save()?;
    // Frühere Versionen haben Win+E über zwei Shell-Verben eingerichtet.
    set(&target, Switch::WinE, false, &exe)?;
    if !only_hotkey {
        if let Err(e) = set(&target, Switch::Folders, on, &exe) {
            if on { let _ = set(&target, Switch::Folders, false, &exe); }
            return Err(e);
        }
        if is_on(&target, Switch::Folders, &exe) != on { return Err("Ordnerzuordnung nicht übernommen.".into()); }
        if !target.is_test() {
            set_autostart(true, &exe)?;
        }
    }
    if (on || only_hotkey) && !target.is_test() {
        starte_im_hintergrund(&exe).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Startet Files im Hintergrund und wartet, bis seine Sperre steht: vorher träfe ein sofort folgendes
/// Zurücksetzen ins Leere. Die Einstellungen stehen schon, deshalb ist Zeitablauf kein Fehler.
fn starte_im_hintergrund(exe: &Path) -> std::io::Result<()> {
    let mut kind = Command::new(exe).arg("--tray").spawn()?;
    let t = std::time::Instant::now();
    while !crate::tray::laeuft() && matches!(kind.try_wait(), Ok(None)) && t.elapsed().as_millis() < crate::tray::ENDE_FRIST_MS as u128 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(())
}

pub fn set_autostart(on: bool, exe: &Path) -> Result<(), String> {
    if on {
        reg::set_sz(RUN_KEY, RUN_VALUE, &format!("\"{}\" --tray", exe.display()))
    } else {
        reg::delete_value(RUN_KEY, RUN_VALUE);
        Ok(())
    }
}

/// `flink.exe --install`: kopiert sich nach `%LOCALAPPDATA%\Programs\Flink`, legt den Startmenü-Eintrag
/// und den Eintrag unter "Apps" an, schaltet beim ersten Mal den Autostart an und startet Flink im
/// Hintergrund. Eine laufende alte Version wird gebeten, sich zu beenden; keine Sicherungskopien.
pub fn install() -> Result<(), String> {
    if crate::tray::secondary_running() {
        return Err(concat!("Bitte zuerst alle zusätzlichen ", flink_core::app_name!(), "-Fenster schließen.").into());
    }
    let src = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = install_dir().ok_or("Systemlaufwerk nicht gefunden")?;
    let dest = dir.join(flink_core::name::EXE);
    if same_path(&src, &dest) {
        return Err("läuft schon aus dem Installationsordner".into());
    }
    let first = !reg::exists(UNINSTALL_KEY);
    let was_running = !crate::tray::quit_running(0);
    if was_running && !crate::tray::quit_running(crate::tray::ENDE_FRIST_MS) {
        return Err(concat!("die laufende ", flink_core::app_name!(), "-Version beendet sich nicht").into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("Ordner {}: {e}", dir.display()))?;
    // erst daneben kopieren, dann ersetzen (wartet, bis die alte exe frei ist)
    let tmp = dir.join(concat!(flink_core::app_name!(), ".neu.tmp"));
    std::fs::copy(&src, &tmp).map_err(|e| format!("Kopieren: {e}"))?;
    let t0 = std::time::Instant::now();
    loop {
        match std::fs::rename(&tmp, &dest) {
            Ok(()) => break,
            Err(e) if t0.elapsed().as_secs() < 8 => {
                let _ = e;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("alte Version gesperrt: {e}"));
            }
        }
    }
    if let Some(lnk) = start_menu_link() {
        flink_shell::open::create_link(&lnk, &dest).map_err(|e| format!("Startmenü: {}", e.message()))?;
    }
    let size_kb = std::fs::metadata(&dest).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
    let exe = dest.display().to_string();
    reg::set_sz(UNINSTALL_KEY, "DisplayName", flink_core::name::APP)?;
    reg::set_sz(UNINSTALL_KEY, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    reg::set_sz(UNINSTALL_KEY, "DisplayIcon", &format!("{exe},0"))?;
    reg::set_sz(UNINSTALL_KEY, "InstallLocation", &dir.display().to_string())?;
    reg::set_sz(UNINSTALL_KEY, "UninstallString", &format!("\"{exe}\" --uninstall"))?;
    reg::set_sz(UNINSTALL_KEY, "QuietUninstallString", &format!("\"{exe}\" --uninstall"))?;
    reg::set_dword(UNINSTALL_KEY, "NoModify", 1)?;
    reg::set_dword(UNINSTALL_KEY, "NoRepair", 1)?;
    reg::set_dword(UNINSTALL_KEY, "EstimatedSize", size_kb)?;
    // Autostart schaltet man selbst ein, solange das bisherige Flink noch danebenläuft
    if autostart_on() {
        set_autostart(true, &dest)?;
    }
    if first || was_running || autostart_on() {
        let _ = starte_im_hintergrund(&dest);
    }
    Ok(())
}

/// `flink.exe --uninstall`: erst die Schalter zurück (alter Zustand), dann Autostart, Startmenü,
/// "Apps"-Eintrag und die eigene exe entfernen (nie den gemeinsamen Ordner). Einstellungen in `%APPDATA%\flink` bleiben.
pub fn uninstall() -> Result<(), String> {
    if crate::tray::secondary_running() {
        return Err(concat!("Bitte zuerst alle zusätzlichen ", flink_core::app_name!(), "-Fenster schließen.").into());
    }
    // Zuerst beenden: Kopiert es noch, wird gar nichts geändert
    if !crate::tray::quit_running(crate::tray::ENDE_FRIST_MS) {
        return Err(concat!(flink_core::app_name!(), " ist noch beschäftigt.").into());
    }
    if let Some(t) = Target::user() {
        for sw in [Switch::Folders, Switch::WinE] {
            set(&t, sw, false, &installed_exe().unwrap_or_else(|| PathBuf::from(flink_core::name::EXE)))?;
        }
    }
    reg::delete_value(RUN_KEY, RUN_VALUE);
    if let Some(l) = start_menu_link() {
        let _ = std::fs::remove_file(l);
    }
    reg::delete_tree(UNINSTALL_KEY);
    if let Some(exe) = installed_exe() {
        // die laufende exe kann sich nicht selbst löschen: kurz warten, dann nur die eigene Datei entfernen
        // raw_arg: cmd.exe versteht Rusts \"-Maskierung nicht
        let cmd = format!("/c ping -n 3 127.0.0.1 >nul & del /q \"{}\"", exe.display());
        // auch „ping“ darin sucht cmd zuerst im Arbeitsordner, darum System32
        use flink_shell::open::windows_datei;
        let _ = Command::new(windows_datei(r"System32\cmd.exe")).raw_arg(cmd).current_dir(windows_datei("System32")).creation_flags(CREATE_NO_WINDOW).spawn();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn nur_die_eigene_oder_eine_verschwundene() {
        let hier = std::env::temp_dir().join(format!("lunox-unser-{}", std::process::id())).join(flink_core::name::EXE);
        std::fs::create_dir_all(hier.parent().unwrap()).unwrap();
        std::fs::write(&hier, b"x").unwrap();
        let fremd = Path::new(r"C:\Gibt\Es\Nicht\Lunox Files.exe");
        assert!(unser(&hier, &hier));
        assert!(unser(fremd, &hier));
        assert!(!unser(&hier, fremd), "ein zweites, vorhandenes Files bleibt");
        assert!(!unser(Path::new(r"C:\Windows\explorer.exe"), &hier));
        let _ = std::fs::remove_dir_all(hier.parent().unwrap());
    }
    #[test]
    fn installationsordner() {
        use std::path::{Path, PathBuf};
        let t = std::env::temp_dir().join(format!("lunox-ordner-{}", std::process::id()));
        let (alt, neu): (PathBuf, PathBuf) = (t.join("alt"), t.join("neu"));
        let wahl = |ich: Option<&Path>| super::welcher_ordner(ich, alt.clone(), neu.clone());
        assert_eq!(wahl(None), alt);
        assert_eq!(wahl(Some(&neu.join("x.exe"))), neu);
        std::fs::create_dir_all(&neu).unwrap();
        std::fs::write(neu.join(flink_core::name::EXE), b"").unwrap();
        assert_eq!(wahl(None), neu);
        assert_eq!(wahl(Some(&alt.join("x.exe"))), alt);
        let _ = std::fs::remove_dir_all(&t);
    }

    use super::*;

    fn target(name: &str) -> Target {
        let base = format!(r"Software\Flink-Test\{name}\Classes");
        reg::delete_tree(&format!(r"Software\Flink-Test\{name}"));
        let backup = std::env::temp_dir().join("flink-test").join(format!("reg-{name}"));
        let _ = std::fs::remove_dir_all(&backup);
        Target { base, backup }
    }

    fn cleanup(name: &str) {
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("flink-test").join(format!("reg-{name}")));
        reg::delete_tree(&format!(r"Software\Flink-Test\{name}"));
        reg::delete_if_empty(r"Software\Flink-Test");
    }

    #[test]
    fn spot_ancestors() {
        let s = spot("x", "B", &["Folder", "shell", "open"], true);
        assert_eq!(s.key, r"B\Folder\shell\open");
        assert_eq!(s.ancestors, vec![r"B\Folder\shell".to_string(), r"B\Folder".to_string()]);
    }

    #[test]
    fn switch_without_previous_keys_restores_nothing_left() {
        let t = target("leer");
        let exe = Path::new(r"C:\Test\Lunox Files.exe");
        set(&t, Switch::Folders, true, exe).unwrap();
        assert!(is_on(&t, Switch::Folders, exe));
        assert_eq!(reg::get_sz(&format!(r"{}\Folder\shell\open\command", t.base), "").unwrap(), r#""C:\Test\Lunox Files.exe" "%1""#);
        assert_eq!(reg::get_sz(&format!(r"{}\Folder\shell\open\command", t.base), "DelegateExecute").unwrap(), "");
        // zweimal an: Sicherung bleibt die ursprüngliche
        set(&t, Switch::Folders, true, exe).unwrap();
        set(&t, Switch::Folders, false, exe).unwrap();
        assert!(!is_on(&t, Switch::Folders, exe));
        assert!(!reg::exists(&format!(r"{}\Folder", t.base)), "selbst angelegte Schlüssel müssen weg sein");
        assert!(!t.backup.join("ordner").exists());
        cleanup("leer");
    }

    #[test]
    fn switch_with_previous_keys_restores_exactly() {
        let t = target("alt");
        let exe = Path::new(r"C:\Test\Lunox Files.exe");
        let open = format!(r"{}\Folder\shell\open", t.base);
        reg::set_sz(&format!(r"{open}\command"), "", r#"C:\Anderes\explorer2.exe "%1""#).unwrap();
        reg::set_sz(&format!(r"{open}\command"), "DelegateExecute", "{11dbb47c-a525-400b-9e80-a54615a090c0}").unwrap();
        reg::set_sz(&open, "MultiSelectModel", "Document").unwrap();
        reg::set_sz(&format!(r"{}\Folder\shell", t.base), "", "open").unwrap();
        reg::set_dword(&format!(r"{}\Folder\shell\find", t.base), "Zahl", 7).unwrap();

        set(&t, Switch::Folders, true, exe).unwrap();
        assert!(is_on(&t, Switch::Folders, exe));
        assert!(reg::get_sz(&open, "MultiSelectModel").is_none(), "alter Schlüssel wird ganz ersetzt");

        set(&t, Switch::Folders, false, exe).unwrap();
        assert_eq!(reg::get_sz(&format!(r"{open}\command"), "").unwrap(), r#"C:\Anderes\explorer2.exe "%1""#);
        assert_eq!(reg::get_sz(&format!(r"{open}\command"), "DelegateExecute").unwrap(), "{11dbb47c-a525-400b-9e80-a54615a090c0}");
        assert_eq!(reg::get_sz(&open, "MultiSelectModel").unwrap(), "Document");
        assert_eq!(reg::get_sz(&format!(r"{}\Folder\shell", t.base), "").unwrap(), "open");
        assert!(reg::exists(&format!(r"{}\Folder\shell\find", t.base)));
        assert!(!reg::exists(&format!(r"{}\Folder\shell\explore", t.base)), "explore gab es vorher nicht");
        cleanup("alt");
    }

    #[test]
    fn ein_zweites_files_behaelt_die_sicherung() {
        let t = target("zwei");
        let ordner = std::env::temp_dir().join("flink-test").join("zwei-exe");
        std::fs::create_dir_all(&ordner).unwrap();
        let zweite = ordner.join(flink_core::name::EXE);
        std::fs::write(&zweite, b"x").unwrap();
        let exe = Path::new(r"C:\Test\Lunox Files.exe");
        set(&t, Switch::Folders, true, exe).unwrap();
        let k = format!(r"{}\Folder\shell\open\command", t.base);
        reg::set_sz(&k, "", &command_value(&zweite, true)).unwrap();
        set(&t, Switch::Folders, false, exe).unwrap();
        assert!(reg::exists(&k) && backup_file(&t, Switch::Folders).is_file());
        set(&t, Switch::Folders, false, &zweite).unwrap();
        assert!(!reg::exists(&k) && !backup_file(&t, Switch::Folders).exists());
        let _ = std::fs::remove_dir_all(&ordner);
        cleanup("zwei");
    }

    #[test]
    fn win_e_switch_roundtrip() {
        let t = target("wine");
        let exe = Path::new(r"C:\Test\Lunox Files.exe");
        set(&t, Switch::WinE, true, exe).unwrap();
        let k = format!(r"{}\CLSID\{WIN_E_CLSID}\shell\opennewwindow\command", t.base);
        assert_eq!(reg::get_sz(&k, "").unwrap(), r#""C:\Test\Lunox Files.exe""#);
        assert!(!is_on(&t, Switch::Folders, exe));
        set(&t, Switch::WinE, false, exe).unwrap();
        assert!(!reg::exists(&format!(r"{}\CLSID", t.base)));
        cleanup("wine");
    }

    #[test]
    fn broken_backup_does_not_replace_or_remove_another_program() {
        let t = target("kaputt");
        let exe = Path::new(r"C:\Test\Lunox Files.exe");
        let open = format!(r"{}\Folder\shell\open\command", t.base);
        reg::set_sz(&open, "", r#""C:\Test\anderes.exe" "%1""#).unwrap();
        assert!(!points_to_flink(&format!(r"{}\Folder\shell\open", t.base), exe));
        let backup = backup_file(&t, Switch::Folders);
        std::fs::create_dir_all(backup.parent().unwrap()).unwrap();
        std::fs::write(&backup, r#"{"spots":[]}"#).unwrap();
        let own = format!(r"{}\Folder\shell\explore\command", t.base);
        reg::set_sz(&own, "", r#""C:\Test\Lunox Files.exe" "%1""#).unwrap();
        assert!(set(&t, Switch::Folders, true, exe).is_err());
        // Ausschalten geht trotzdem, trifft nur Eigenes und hebt die Sicherung auf
        set(&t, Switch::Folders, false, exe).unwrap();
        assert_eq!(reg::get_sz(&open, "").unwrap(), r#""C:\Test\anderes.exe" "%1""#);
        assert!(!reg::exists(&own));
        assert!(!backup.exists() && backup.with_extension("kaputt.json").is_file());
        cleanup("kaputt");
    }

    #[test]
    fn off_without_backup_only_removes_own_entries() {
        let t = target("ohne");
        let open = format!(r"{}\Folder\shell\open\command", t.base);
        reg::set_sz(&open, "", r#""D:\x\Lunox Files.exe" "%1""#).unwrap();
        let other = format!(r"{}\Folder\shell\explore\command", t.base);
        reg::set_sz(&other, "", r#""D:\x\anderes.exe" "%1""#).unwrap();
        set(&t, Switch::Folders, false, Path::new(flink_core::name::EXE)).unwrap();
        assert!(!reg::exists(&open));
        assert!(reg::exists(&other));
        cleanup("ohne");
    }
}
