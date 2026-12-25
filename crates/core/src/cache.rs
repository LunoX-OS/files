//! Kleiner Zwischenspeicher der zuletzt besuchten Ordner, damit Zurück/Vor sofort etwas zeigt.
//! Die Daten können veraltet sein: [`crate::Folder::open_cached`] zeigt sie sofort und liest im
//! Hintergrund neu.

use crate::model::Listing;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Stand eines Ordners zu einem Zeitpunkt.
#[derive(Debug)]
pub struct Snapshot {
    pub path: PathBuf,
    pub listing: Listing,
    pub taken: Instant,
}

/// LRU-Zwischenspeicher mit Obergrenze für Ordner und Einträge.
pub struct FolderCache {
    items: VecDeque<(String, Arc<Snapshot>)>,
    max_folders: usize,
    max_entries: usize,
}

impl Default for FolderCache {
    fn default() -> Self {
        Self::new(12, 400_000)
    }
}

/// Schlüssel: Groß/klein egal, `/` = `\`, ohne abschließenden Schrägstrich.
pub fn cache_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let t = s.trim_end_matches('\\');
    if t.len() == 2 && t.ends_with(':') {
        format!("{t}\\")
    } else {
        t.to_string()
    }
}

impl FolderCache {
    pub fn new(max_folders: usize, max_entries: usize) -> Self {
        FolderCache { items: VecDeque::new(), max_folders: max_folders.max(1), max_entries }
    }

    /// Holt einen Stand und markiert ihn als zuletzt benutzt.
    pub fn get(&mut self, path: &Path) -> Option<Arc<Snapshot>> {
        let k = cache_key(path);
        let pos = self.items.iter().position(|(key, _)| *key == k)?;
        let item = self.items.remove(pos)?;
        let snap = item.1.clone();
        self.items.push_front(item);
        Some(snap)
    }

    /// Legt einen Stand ab (ersetzt einen älteren desselben Ordners).
    pub fn put(&mut self, snap: Snapshot) {
        let k = cache_key(&snap.path);
        self.items.retain(|(key, _)| *key != k);
        self.items.push_front((k, Arc::new(snap)));
        while self.items.len() > self.max_folders
            || (self.items.len() > 1 && self.total_entries() > self.max_entries)
        {
            self.items.pop_back();
        }
    }

    pub fn remove(&mut self, path: &Path) {
        let k = cache_key(path);
        self.items.retain(|(key, _)| *key != k);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn total_entries(&self) -> usize {
        self.items.iter().map(|(_, s)| s.listing.live_len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(p: &str, n: usize) -> Snapshot {
        let mut l = Listing::new();
        for i in 0..n {
            l.push(&format!("f{i}"), 0, 0, 0);
        }
        Snapshot { path: PathBuf::from(p), listing: l, taken: Instant::now() }
    }

    #[test]
    fn lru_eviction_and_keys() {
        let mut c = FolderCache::new(2, 1000);
        c.put(snap("C:\\A", 1));
        c.put(snap("C:\\B", 1));
        assert!(c.get(Path::new("c:/a/")).is_some(), "Schreibweise egal");
        c.put(snap("C:\\C", 1)); // B ist am längsten unbenutzt
        assert!(c.get(Path::new("C:\\B")).is_none());
        assert!(c.get(Path::new("C:\\A")).is_some());
        assert_eq!(c.len(), 2);
        assert_eq!(cache_key(Path::new("C:\\")), "c:\\");
    }

    #[test]
    fn entry_limit() {
        let mut c = FolderCache::new(10, 100);
        c.put(snap("C:\\gross1", 80));
        c.put(snap("C:\\gross2", 80));
        assert_eq!(c.len(), 1, "Eintragsgrenze greift");
        c.put(snap("C:\\riesig", 500));
        assert_eq!(c.len(), 1, "neuester bleibt immer");
    }
}
