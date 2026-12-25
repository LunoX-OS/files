//! Flink-Shell: alles mit COM und der Windows-Shell (Kopieren, Papierkorb, Kontextmenü, Symbole).
//!
//! Paket 4 (Dateiaktionen):
//! - [`fileop`]    Kopieren/Verschieben/Löschen über `IFileOperation` (Papierkorb, Hintergrund,
//!                 Fortschritt, Pause, Abbrechen)
//! - [`clipboard`] Zwischenablage, austauschbar mit dem Explorer (`CF_HDROP` + Preferred DropEffect)
//! - [`rename`]    Umbenennen (einzeln und mehrere mit Vorschau), Neuer Ordner, Neue Textdatei
//! - [`undo`]      Rückgängig-Liste (Strg+Z)
//! - [`icons`]    Echte Symbole und Miniaturen (Paket 5)
//! - [`props`]     Windows-Eigenschaften-Fenster

pub mod rename;
pub mod undo;

#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod fileop;
#[cfg(windows)]
pub mod props;
#[cfg(windows)]
pub mod icons;

// Paket 6 (Shell-Einbindung):
// - [`pidl`]      Shell-Adressen (Pfade und virtuelle Orte) als eigene Bytes
// - [`ctxmenu`]   echtes Rechtsklickmenü mit Fremd-Einträgen
// - [`dnd`]       Ziehen & Ablegen mit anderen Programmen
// - [`namespace`] Dieser PC, Netzwerk, Papierkorb auflisten
// - [`cloud`]     OneDrive-Status aus den Attributen
// - [`open`]      Verknüpfungen, "Öffnen mit", als Administrator, Terminal
#[cfg(windows)]
pub mod cloud;
#[cfg(windows)]
pub mod ctxmenu;
#[cfg(windows)]
pub mod dnd;
#[cfg(windows)]
pub mod namespace;
#[cfg(windows)]
pub mod open;
#[cfg(windows)]
pub mod pidl;
// Paket 8: Registry unter HKEY_CURRENT_USER (Standard für Ordner, Autostart, Installation)
#[cfg(windows)]
pub mod reg;

/// Version des Shell-Crates.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
