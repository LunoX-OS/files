//! Name und Kennungen des Programms an genau einer Stelle.
//!
//! Eigene Kennungen, damit das neue Programm neben dem bisherigen Flink laufen kann: eigene
//! Einstellungen, eigener Autostart, eigene Instanz.

/// Anzeigename als Literal, für `concat!`.
#[macro_export]
macro_rules! app_name {
    () => {
        "Lunox Files"
    };
}
/// Anzeigename (Titel, Startmenü, Einträge in Windows).
pub const APP: &str = app_name!();
/// Dateiname des installierten Programms.
pub const EXE: &str = concat!(app_name!(), ".exe");
/// Ordner unter `%APPDATA%` und `%LOCALAPPDATA%`.
pub const DATA: &str = "lunox-files";
/// Kennung ohne Leerzeichen (Fensterklasse, Sperren).
pub const ID: &str = "LunoxFiles";
/// Vorgänger, dessen Einstellungen beim ersten Start übernommen werden.
pub const OLD_DATA: &str = "flink";
