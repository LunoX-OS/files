//! Einstellungen in `%APPDATA%\flink\settings.json`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ViewMode {
    #[default]
    Details,
    TilesLarge,
    TilesMedium,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_window_preserves_original_session() {
        let original: Settings = serde_json::from_str(r#"{"panes":[[{"path":"D:\\Fotos","sort_key":0,"descending":false}]],"win_e":true,"split":true,"light":true}"#).unwrap();
        assert!(!original.file_dialogs);
        assert!(!original.einfuehrung && Settings::default().einfuehrung);
        let mut next = original.clone();
        next.for_window(Some(PathBuf::from(r"C:\Musik")));
        assert_eq!(next.panes[0][0].path, r"C:\Musik");
        assert_eq!(original.panes[0][0].path, r"D:\Fotos");
        assert!(original.split && !next.split && next.light && next.win_e);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TabState {
    pub path: String,
    /// 0 Name, 1 Typ, 2 Größe, 3 Datum
    pub sort_key: u8,
    pub descending: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub window_size: [f32; 2],
    pub window_pos: Option<[f32; 2]>,
    pub maximized: bool,
    /// Pro Hälfte: Tabs und aktiver Tab.
    pub panes: Vec<Vec<TabState>>,
    pub active_tabs: Vec<usize>,
    pub split: bool,
    pub view: ViewMode,
    /// Spaltenbreiten: Name, Datum, Typ, Größe.
    pub col_widths: [f32; 4],
    pub pins: Vec<String>,
    pub sidebar_width: f32,
    pub light: bool,
    pub show_hidden: bool,
    pub preview: bool,
    pub preview_width: f32,
    /// Paket 8: nach dem Schließen im Infobereich weiterlaufen.
    pub tray: bool,
    /// Win+E öffnet Flink (Tastatur-Haken, solange Flink läuft).
    #[serde(default)]
    pub win_e: bool,
    /// Für kompatible Dateidialoge ein eigenes Flink-Fenster anbieten.
    pub file_dialogs: bool,
    /// Akzentfarbe (Index in `theme::ACCENTS`, 0 = Orange).
    pub accent: u8,
    /// Engere Zeilen in der Liste (mehr Dateien auf einen Blick).
    #[serde(default)]
    pub compact: bool,
    /// Reihenfolge der Laufwerke in der Seitenleiste (Wurzeln wie `C:\`); Unbekannte kommen dahinter.
    #[serde(default)]
    pub drive_order: Vec<String>,
    /// Aussehen (Index in `theme::LOOKS`, 0 = Klassisch).
    #[serde(default)]
    pub look: u8,
    /// Knöpfe im Look „Lunox" (0 bis 100): Tiefe, Glanz, Lichtrichtung, Ecken. Gilt, solange kein gemeinsamer Look gilt.
    pub relief: f32,
    pub relief_glanz: f32,
    pub relief_licht: f32,
    pub relief_ecken: f32,
    /// Größe der ganzen Oberfläche (1,0 = 100 %).
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// Einführung noch zeigen: nur beim ersten Start. Fehlt das Feld in einer vorhandenen Datei, gilt aus.
    #[serde(default)]
    pub einfuehrung: bool,
    /// Git-Projekte, in denen `git status` laufen darf.
    #[serde(default)]
    pub git_ja: Vec<String>,
    /// Stil „Polarlicht“ im Look „Lunox“, solange kein gemeinsamer Look gilt.
    #[serde(default = "ja")]
    pub polar: bool,
    /// Fertiger Look in „Polarlicht“ (`theme::FERTIG`), solange kein gemeinsamer Look gilt.
    pub fertig: String,
    /// Was darin fällt: "auto", "winter", "fruehling", "sommer", "herbst" oder "aus".
    #[serde(default)]
    pub jahreszeit: String,
    /// Fällt es wirklich? Von Haus aus steht es: Dann zeichnet Files in Ruhe nichts neu.
    #[serde(default)]
    pub bewegt: bool,
    /// Einmal erledigt: Auch wer dem gemeinsamen Look folgt, hat „Polarlicht“ bekommen.
    #[serde(default)]
    pub polar_gesetzt: bool,
    /// Hinweis „Neue Version da“: an, wann zuletzt gefragt (Unix-Sekunden), letzte Marke.
    pub neu_fragen: bool,
    pub neu_gefragt: u64,
    pub neu_marke: String,
    /// Die Datei war da, aber nicht lesbar: dann nie darüberschreiben.
    #[serde(skip)]
    pub nicht_speichern: bool,
}

fn ja() -> bool {
    true
}

fn default_ui_scale() -> f32 {
    0.9
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            window_size: [1200.0, 760.0],
            window_pos: None,
            maximized: false,
            panes: Vec::new(),
            active_tabs: Vec::new(),
            split: false,
            view: ViewMode::Details,
            col_widths: [360.0, 150.0, 130.0, 90.0],
            pins: Vec::new(),
            sidebar_width: 230.0,
            light: false,
            show_hidden: false,
            preview: false,
            preview_width: 340.0,
            tray: true,
            win_e: false,
            file_dialogs: false,
            accent: crate::theme::SIGNALROT,
            compact: false,
            drive_order: Vec::new(),
            look: crate::theme::LUNOX,
            relief: 50.0,
            relief_glanz: 50.0,
            relief_licht: 25.0,
            relief_ecken: 50.0,
            ui_scale: default_ui_scale(),
            einfuehrung: true,
            git_ja: Vec::new(),
            polar: true,
            fertig: String::new(),
            jahreszeit: "auto".into(),
            bewegt: false,
            polar_gesetzt: false,
            neu_fragen: true,
            neu_gefragt: 0,
            neu_marke: String::new(),
            nicht_speichern: false,
        }
    }
}

/// Nach einem Lesefehler noch einmal hinsehen. War die Datei nur kurz gesperrt (Virenschutz), gilt sie.
/// Nur wirklich Kaputtes wird beiseitegelegt, damit die Standardwerte es nicht ersetzen. Ist sie nicht zu
/// lesen oder nicht wegzulegen, wird in diesem Lauf nicht gespeichert.
fn retten(p: &std::path::Path) -> Settings {
    let gesperrt = || Settings { nicht_speichern: true, ..Default::default() };
    let Ok(bytes) = std::fs::read(p) else { return gesperrt() };
    let text = String::from_utf8_lossy(&bytes);
    if let Ok(s) = serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        return s;
    }
    match std::fs::rename(p, p.with_extension("kaputt.json")) {
        Ok(()) => Settings::default(),
        Err(_) => gesperrt(),
    }
}

#[test]
fn kaputte_einstellungen_bleiben_erhalten() {
    let o = std::env::temp_dir().join(format!("flink-kaputt-{}", std::process::id()));
    std::fs::create_dir_all(&o).unwrap();
    let p = o.join("settings.json");
    std::fs::write(&p, "{kaputt").unwrap();
    assert!(!retten(&p).nicht_speichern);
    assert_eq!(std::fs::read_to_string(o.join("settings.kaputt.json")).unwrap(), "{kaputt");
    // beim zweiten Lesen wieder in Ordnung: bleibt liegen und gilt
    std::fs::write(&p, serde_json::to_string(&Settings { sidebar_width: 301.0, ..Default::default() }).unwrap()).unwrap();
    assert_eq!(retten(&p).sidebar_width, 301.0);
    assert!(p.is_file());
    std::fs::remove_file(&p).unwrap();
    // nicht lesbar (hier: ein Ordner an der Stelle)
    std::fs::create_dir(&p).unwrap();
    assert!(retten(&p).nicht_speichern);
    let _ = std::fs::remove_dir_all(&o);
}

fn file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(flink_core::name::DATA).join("settings.json"))
}

/// Erster Start: Einstellungen des bisherigen Flink einmalig übernehmen. Dort wird nur gelesen.
/// Win+E, Dateiauswahl und Autostart bleiben beim alten Programm, bis man umstellt.
pub fn take_over_old() {
    let Some(new) = file().and_then(|f| f.parent().map(PathBuf::from)) else { return };
    let old = new.with_file_name(flink_core::name::OLD_DATA);
    take_over(&old, &new);
}

fn take_over(old: &std::path::Path, new: &std::path::Path) {
    if new.join("settings.json").exists() || !old.join("settings.json").is_file() || std::fs::create_dir_all(new).is_err() {
        return;
    }
    for name in ["schnellzugriff.json", "ordnerfarben.json", "dateiauswahl-ansicht.json"] {
        if !new.join(name).exists() {
            let _ = std::fs::copy(old.join(name), new.join(name));
        }
    }
    let Ok(text) = std::fs::read_to_string(old.join("settings.json")) else { return };
    let Ok(mut s) = serde_json::from_str::<Settings>(text.trim_start_matches('\u{feff}')) else { return };
    s.win_e = false;
    s.file_dialogs = false;
    s.look = crate::theme::LUNOX;
    s.accent = crate::theme::SIGNALROT;
    if let Ok(t) = serde_json::to_string_pretty(&s) {
        let _ = std::fs::write(new.join("settings.json"), t);
    }
}

#[test]
fn old_settings_are_copied_once_and_left_alone() {
    let base = std::env::temp_dir().join("flink-test").join("uebernahme");
    let _ = std::fs::remove_dir_all(&base);
    let (old, new) = (base.join("alt"), base.join("neu"));
    std::fs::create_dir_all(&old).unwrap();
    let before = serde_json::to_string(&Settings { win_e: true, sidebar_width: 251.0, look: 3, ..Default::default() }).unwrap();
    std::fs::write(old.join("settings.json"), &before).unwrap();
    std::fs::write(old.join("schnellzugriff.json"), "[]").unwrap();
    take_over(&old, &new);
    let read = |p: &std::path::Path| serde_json::from_str::<Settings>(&std::fs::read_to_string(p.join("settings.json")).unwrap()).unwrap();
    let s = read(&new);
    assert!(!s.win_e && s.sidebar_width == 251.0 && s.look == crate::theme::LUNOX);
    assert!(new.join("schnellzugriff.json").exists());
    assert_eq!(std::fs::read_to_string(old.join("settings.json")).unwrap(), before);
    std::fs::write(new.join("settings.json"), serde_json::to_string(&Settings { sidebar_width: 300.0, ..Default::default() }).unwrap()).unwrap();
    take_over(&old, &new);
    assert_eq!(read(&new).sidebar_width, 300.0, "nie ein zweites Mal");
    let _ = std::fs::remove_dir_all(&base);
}

impl Settings {
    pub fn picker_view(fallback: ViewMode) -> ViewMode {
        file()
            .and_then(|path| std::fs::read(path.with_file_name("dateiauswahl-ansicht.json")).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or(fallback)
    }

    pub fn save_picker_view(mode: ViewMode) -> Result<(), String> {
        let path = file().ok_or("APPDATA fehlt")?.with_file_name("dateiauswahl-ansicht.json");
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true)
            .open(path.with_extension("lock")).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "Die Dateiauswahl-Ansicht wird gerade in einem anderen Fenster gespeichert.")?;
        let data = serde_json::to_vec(&mode).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, data).and_then(|_| std::fs::rename(tmp, path)).map_err(|e| e.to_string())
    }

    // Ein eigener, atomar ersetzter Favoritenbestand. Zusatzfenster dürfen die
    // Sitzung der Hauptinstanz nicht überschreiben, aber Favoriten verändern.
    fn pins_file() -> Result<PathBuf,String> {
        Ok(file().ok_or("APPDATA fehlt")?.with_file_name("schnellzugriff.json"))
    }

    pub fn refresh_pins(&mut self) -> Result<(),String> {
        match std::fs::read_to_string(Self::pins_file()?) {
            Ok(text) => self.pins = serde_json::from_str(&text).map_err(|e| format!("Schnellzugriff: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        Ok(())
    }

    pub fn edit_pin(&mut self, path: &std::path::Path, add: bool) -> Result<(),String> {
        let file = Self::pins_file()?;
        std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true)
            .open(file.with_extension("lock")).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "Schnellzugriff gerade belegt. Bitte nochmal versuchen.")?;
        self.refresh_pins()?;
        let mut next = self.pins.clone();
        update_pin(&mut next, path, add);
        let tmp = file.with_extension("tmp");
        let data = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, data).and_then(|_| std::fs::rename(tmp, file)).map_err(|e| e.to_string())?;
        self.pins = next;
        Ok(())
    }

    pub fn load() -> Settings {
        let mut settings = Self::read().unwrap_or_else(|_| file().map(|p| retten(&p)).unwrap_or_default());
        let _ = settings.refresh_pins();
        settings
    }

    pub fn read() -> Result<Settings, String> {
        let p = file().ok_or("APPDATA fehlt")?;
        match std::fs::read_to_string(p) {
            Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        if self.nicht_speichern {
            return Err("die vorhandene Datei war nicht lesbar und bleibt, wie sie ist. Bitte Lunox Files neu starten.".into());
        }
        let p = file().ok_or("APPDATA fehlt")?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let t = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, t).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
    }

    pub fn for_window(&mut self, folder: Option<PathBuf>) {
        self.panes.clear();
        self.active_tabs.clear();
        self.split = false;
        // Windows wählt eine freie Startposition, auch auf einem zweiten Bildschirm.
        self.window_pos = None;
        if let Some(path) = folder {
            self.panes.push(vec![TabState { path: path.to_string_lossy().into_owned(), sort_key: 0, descending: false }]);
        }
    }
}

pub fn pinned(pins: &[String], path: &std::path::Path) -> bool {
    pins.iter().any(|s| same_folder(s,path))
}

fn same_folder(s: &str, path: &std::path::Path) -> bool {
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(s) == norm(&path.to_string_lossy())
}

fn update_pin(pins: &mut Vec<String>, path: &std::path::Path, add: bool) {
    if add {
        if !pinned(pins, path) { pins.push(path.to_string_lossy().into_owned()); }
    } else {
        pins.retain(|p| !same_folder(p, path));
    }
}

#[test]
fn pin_toggle_uses_full_normalized_path() {
    let mut list = Vec::new();
    for path in [r"C:\Fotos", r"c:\FOTOS\", r"D:\Fotos"] {
        update_pin(&mut list, std::path::Path::new(path), true);
    }
    assert_eq!(list.len(), 2);
    update_pin(&mut list, std::path::Path::new("C:/Fotos"), false);
    assert_eq!(list, [r"D:\Fotos"]);
}
