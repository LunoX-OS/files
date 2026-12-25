//! Kompaktes Datenmodell: alle Namen eines Ordners liegen in einem gemeinsamen String-Puffer,
//! jeder Eintrag merkt sich nur Versatz und Länge. Daneben ein zweiter Puffer mit dem
//! "gefalteten" Namen (klein, Umlaute auf Grundbuchstaben), damit Sortieren und Filtern nie
//! pro Vergleich neu umwandeln müssen.

use crate::sort::fold_into;
use std::ops::Range;

/// Datei-Attribute wie Windows sie liefert (`FILE_ATTRIBUTE_*`).
pub mod attr {
    pub const READONLY: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const ARCHIVE: u32 = 0x20;
    pub const REPARSE_POINT: u32 = 0x400;
    pub const OFFLINE: u32 = 0x1000;
    pub const RECALL_ON_OPEN: u32 = 0x4_0000;
    pub const PINNED: u32 = 0x8_0000;
    pub const UNPINNED: u32 = 0x10_0000;
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
}

const DEAD: u16 = 1;

/// Ein Ordnereintrag. Name und Sortierschlüssel liegen im [`Listing`].
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    name_off: u32,
    key_off: u32,
    name_len: u16,
    key_len: u16,
    /// Länge der Endung in Bytes (ohne Punkt), 0 = keine.
    ext_len: u16,
    flags: u16,
    /// `FILE_ATTRIBUTE_*`-Bits, siehe [`attr`].
    pub attrs: u32,
    /// Größe in Bytes (bei Ordnern 0).
    pub size: u64,
    /// Letzte Änderung als FILETIME (100-ns-Schritte seit 1601, UTC).
    pub modified: u64,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.attrs & attr::DIRECTORY != 0
    }
    pub fn is_hidden(&self) -> bool {
        self.attrs & attr::HIDDEN != 0
    }
    pub fn is_system(&self) -> bool {
        self.attrs & attr::SYSTEM != 0
    }
    pub fn is_reparse_point(&self) -> bool {
        self.attrs & attr::REPARSE_POINT != 0
    }
    /// OneDrive-/Cloud-Platzhalter: Inhalt liegt nicht lokal. Niemals öffnen oder lesen,
    /// sonst startet Windows den Download.
    pub fn is_cloud_placeholder(&self) -> bool {
        self.attrs & (attr::RECALL_ON_DATA_ACCESS | attr::RECALL_ON_OPEN | attr::OFFLINE) != 0
    }
    /// Änderungszeit als Unix-Sekunden.
    pub fn modified_unix(&self) -> i64 {
        filetime_to_unix(self.modified)
    }
    pub fn is_alive(&self) -> bool {
        self.flags & DEAD == 0
    }
}

/// FILETIME (100 ns seit 1601) in Unix-Sekunden.
pub fn filetime_to_unix(ft: u64) -> i64 {
    (ft / 10_000_000) as i64 - 11_644_473_600
}

/// Unix-Sekunden in FILETIME.
pub fn unix_to_filetime(secs: i64) -> u64 {
    ((secs + 11_644_473_600).max(0) as u64) * 10_000_000
}

/// Alle Einträge eines Ordners (oder eines Stücks davon).
#[derive(Clone, Default, Debug)]
pub struct Listing {
    names: String,
    keys: String,
    entries: Vec<Entry>,
    dead: usize,
    garbage: usize,
    /// Von außen gemeldete Ordnergrößen (nur fürs Sortieren nach Größe; fast immer leer).
    dsizes: std::collections::HashMap<u32, u64>,
}

impl Listing {
    /// Größe eines Ordners, falls gemeldet (sonst 0).
    #[inline]
    pub fn dir_size(&self, i: u32) -> u64 {
        if self.dsizes.is_empty() {
            0
        } else {
            self.dsizes.get(&i).copied().unwrap_or(0)
        }
    }

    /// Ordnergröße merken; `true`, wenn sich der Wert geändert hat.
    pub fn set_dir_size(&mut self, i: u32, bytes: u64) -> bool {
        self.dsizes.insert(i, bytes) != Some(bytes)
    }

    /// Gemeldete Ordnergrößen aus einem älteren Stand desselben Ordners übernehmen (nach Namen),
    /// damit die Reihenfolge beim Neulesen stehen bleibt.
    pub(crate) fn carry_dir_sizes(&mut self, old: &Listing) {
        if old.dsizes.is_empty() {
            return;
        }
        let known: std::collections::HashMap<&str, u64> =
            old.dsizes.iter().filter(|(i, _)| old.is_alive(**i)).map(|(i, b)| (old.name(*i), *b)).collect();
        let found: Vec<(u32, u64)> = self
            .live_indices()
            .filter(|&i| self.entry(i).is_dir())
            .filter_map(|i| known.get(self.name(i)).map(|b| (i, *b)))
            .collect();
        self.dsizes.extend(found);
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(n: usize) -> Self {
        Listing {
            names: String::with_capacity(n * 16),
            keys: String::with_capacity(n * 16),
            entries: Vec::with_capacity(n),
            dead: 0,
            garbage: 0,
            dsizes: Default::default(),
        }
    }

    /// Anzahl der Plätze, gelöschte Einträge mitgezählt (gültige Indizes: `0..len()`).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Anzahl der vorhandenen Einträge.
    pub fn live_len(&self) -> usize {
        self.entries.len() - self.dead
    }

    pub fn is_empty(&self) -> bool {
        self.live_len() == 0
    }

    pub fn entry(&self, i: u32) -> &Entry {
        &self.entries[i as usize]
    }

    pub fn is_alive(&self, i: u32) -> bool {
        self.entries[i as usize].is_alive()
    }

    pub fn name(&self, i: u32) -> &str {
        let e = &self.entries[i as usize];
        &self.names[e.name_off as usize..e.name_off as usize + e.name_len as usize]
    }

    /// Gefalteter Name (klein, ohne Akzente) – Grundlage für Sortieren und Filtern.
    pub fn key(&self, i: u32) -> &str {
        let e = &self.entries[i as usize];
        &self.keys[e.key_off as usize..e.key_off as usize + e.key_len as usize]
    }

    /// Endung ohne Punkt (Originalschreibweise), leer bei Ordnern und Dateien ohne Endung.
    pub fn ext(&self, i: u32) -> &str {
        let e = &self.entries[i as usize];
        let end = e.name_off as usize + e.name_len as usize;
        &self.names[end - e.ext_len as usize..end]
    }

    /// Indizes aller vorhandenen Einträge.
    pub fn live_indices(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_alive())
            .map(|(i, _)| i as u32)
    }

    /// Neuen Eintrag anhängen, gibt den Index zurück.
    pub fn push(&mut self, name: &str, attrs: u32, size: u64, modified: u64) -> u32 {
        let name_off = self.names.len();
        self.names.push_str(name);
        self.finish_push(name_off, attrs, size, modified)
    }

    /// Wie [`push`](Self::push), aber direkt aus UTF-16 (ohne Zwischen-String).
    /// Ungültige UTF-16-Folgen werden zu U+FFFD (bekannte Grenze, siehe STAND.md).
    pub fn push_utf16(&mut self, name: &[u16], attrs: u32, size: u64, modified: u64) -> u32 {
        let name_off = self.names.len();
        for c in char::decode_utf16(name.iter().copied()) {
            self.names.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        self.finish_push(name_off, attrs, size, modified)
    }

    fn finish_push(&mut self, name_off: usize, attrs: u32, size: u64, modified: u64) -> u32 {
        let name_len = self.names.len() - name_off;
        let key_off = self.keys.len();
        fold_into(&mut self.keys, &self.names[name_off..]);
        let key_len = self.keys.len() - key_off;
        let ext_len = ext_len(&self.names[name_off..], attrs);
        let idx = self.entries.len() as u32;
        self.entries.push(Entry {
            name_off: name_off as u32,
            key_off: key_off as u32,
            name_len: name_len as u16,
            key_len: key_len as u16,
            ext_len: ext_len as u16,
            flags: 0,
            attrs,
            size,
            modified,
        });
        idx
    }

    /// Alle Einträge von `other` anhängen; gibt den neuen Indexbereich zurück.
    pub fn append(&mut self, other: &Listing) -> Range<u32> {
        let start = self.entries.len() as u32;
        let name_shift = self.names.len() as u32;
        let key_shift = self.keys.len() as u32;
        self.names.push_str(&other.names);
        self.keys.push_str(&other.keys);
        self.entries.extend(other.entries.iter().map(|e| Entry {
            name_off: e.name_off + name_shift,
            key_off: e.key_off + key_shift,
            ..*e
        }));
        self.dead += other.dead;
        self.garbage += other.garbage;
        start..self.entries.len() as u32
    }

    /// Eintrag als gelöscht markieren (Index bleibt bis zum Verdichten belegt).
    pub(crate) fn kill(&mut self, i: u32) {
        let e = &mut self.entries[i as usize];
        if e.is_alive() {
            e.flags |= DEAD;
            self.dead += 1;
            self.garbage += e.name_len as usize + e.key_len as usize;
        }
    }

    /// Eintrag aktualisieren; ein geänderter Name wird neu angehängt.
    pub(crate) fn update(&mut self, i: u32, name: &str, attrs: u32, size: u64, modified: u64) {
        if self.name(i) != name {
            let old = self.entries[i as usize];
            let name_off = self.names.len();
            self.names.push_str(name);
            let key_off = self.keys.len();
            fold_into(&mut self.keys, name);
            let e = &mut self.entries[i as usize];
            e.name_off = name_off as u32;
            e.name_len = name.len() as u16;
            e.key_off = key_off as u32;
            e.key_len = (self.keys.len() - key_off) as u16;
            self.garbage += old.name_len as usize + old.key_len as usize;
        }
        let ext = ext_len(name, attrs) as u16;
        let e = &mut self.entries[i as usize];
        e.ext_len = ext;
        e.attrs = attrs;
        e.size = size;
        e.modified = modified;
    }

    /// Lohnt sich ein Verdichten (viele gelöschte Einträge oder alte Namen)?
    pub fn needs_compaction(&self) -> bool {
        (self.dead > 1024 && self.dead * 4 > self.entries.len())
            || (self.garbage > 64 * 1024 && self.garbage * 2 > self.names.len())
    }

    /// Kopie ohne gelöschte Einträge (Indizes ändern sich!).
    pub fn compacted(&self) -> Listing {
        let mut out = Listing::with_capacity(self.live_len());
        for i in self.live_indices() {
            let e = self.entry(i);
            let n = out.push(self.name(i), e.attrs, e.size, e.modified);
            if let Some(b) = self.dsizes.get(&i) {
                out.dsizes.insert(n, *b);
            }
        }
        out
    }

    /// Ungefährer Speicherbedarf in Bytes.
    pub fn memory_bytes(&self) -> usize {
        self.names.capacity()
            + self.keys.capacity()
            + self.entries.capacity() * std::mem::size_of::<Entry>()
    }
}

fn ext_len(name: &str, attrs: u32) -> usize {
    if attrs & attr::DIRECTORY != 0 {
        return 0;
    }
    match name.rfind('.') {
        Some(p) if p + 1 < name.len() => name.len() - p - 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_and_read_back() {
        let mut l = Listing::new();
        let a = l.push("Bericht.PDF", 0, 10, 5);
        let b = l.push("Ordner.alt", attr::DIRECTORY, 0, 6);
        let c = l.push(".gitignore", 0, 1, 7);
        let d = l.push("ohne_endung", 0, 1, 7);
        assert_eq!(l.name(a), "Bericht.PDF");
        assert_eq!(l.ext(a), "PDF");
        assert_eq!(l.key(a), "bericht.pdf");
        assert_eq!(l.ext(b), "", "Ordner haben keine Endung");
        assert_eq!(l.ext(c), "gitignore");
        assert_eq!(l.ext(d), "");
        assert!(l.entry(b).is_dir());
        assert_eq!(l.live_len(), 4);
    }

    #[test]
    fn utf16_push_matches_str_push() {
        let mut l = Listing::new();
        let w: Vec<u16> = "Grüße 🎉.txt".encode_utf16().collect();
        let i = l.push_utf16(&w, 0, 0, 0);
        assert_eq!(l.name(i), "Grüße 🎉.txt");
        assert_eq!(l.key(i), "grusse 🎉.txt");
    }

    #[test]
    fn append_shifts_offsets() {
        let mut a = Listing::new();
        a.push("eins", 0, 1, 0);
        let mut b = Listing::new();
        b.push("zwei", 0, 2, 0);
        b.push("drei", 0, 3, 0);
        let r = a.append(&b);
        assert_eq!(r, 1..3);
        assert_eq!(a.name(1), "zwei");
        assert_eq!(a.name(2), "drei");
        assert_eq!(a.key(2), "drei");
        assert_eq!(a.entry(2).size, 3);
    }

    #[test]
    fn kill_update_compact() {
        let mut l = Listing::new();
        for i in 0..10 {
            l.push(&format!("f{i}.txt"), 0, i, 0);
        }
        l.kill(3);
        l.kill(3); // doppelt zählt nicht
        assert_eq!(l.live_len(), 9);
        l.update(4, "neu.md", 0, 99, 1);
        assert_eq!(l.name(4), "neu.md");
        assert_eq!(l.ext(4), "md");
        assert_eq!(l.entry(4).size, 99);
        let c = l.compacted();
        assert_eq!(c.len(), 9);
        assert!(c.live_indices().all(|i| c.name(i) != "f3.txt"));
    }

    #[test]
    fn filetime_roundtrip() {
        assert_eq!(filetime_to_unix(unix_to_filetime(1_700_000_000)), 1_700_000_000);
    }

    #[test]
    fn cloud_placeholder_flag() {
        let mut l = Listing::new();
        let i = l.push("foto.jpg", attr::RECALL_ON_DATA_ACCESS, 5_000_000, 0);
        assert!(l.entry(i).is_cloud_placeholder());
    }
}
