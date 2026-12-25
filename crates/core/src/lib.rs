//! Flink-Kern: Ordner lesen, sortieren, filtern, überwachen. Keine Oberfläche.
//!
//! Einstieg für die Oberfläche ist [`Folder`]: öffnet einen Ordner im Hintergrund, liefert die
//! Einträge stückweise, hält Sortierung und Filter aktuell und übernimmt Live-Änderungen.
//! Siehe die Tests für ein Nutzungsbeispiel.

pub mod name;
pub mod cache;
pub mod filter;
pub mod folder;
pub mod loader;
pub mod model;
pub mod read;
pub mod sort;
pub mod watch;

pub use cache::{FolderCache, Snapshot};
pub use filter::Filter;
pub use folder::{Folder, FolderOptions, Status};
pub use loader::{spawn_load, LoadEvent, LoadHandle, LoadOptions, Waker};
pub use model::{attr, Entry, Listing};
pub use read::{read_dir, read_dir_chunked, stat_one, ReadOutcome};
pub use sort::{natural_cmp, SortKey, SortSpec};
pub use watch::{watch, Update, WatchEvent, Watcher};

/// Versionsnummer des Kerns.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
pub(crate) mod testdir {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Eigener Testordner unter `%TEMP%\flink-test\…`, wird beim Verlassen gelöscht.
    pub struct TestDir(PathBuf);

    impl TestDir {
        pub fn new(name: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join("flink-test").join(format!(
                "{name}-{}-{nanos}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("Testordner anlegen");
            TestDir(dir)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
        pub fn touch(&self, name: &str, len: u64) {
            let f = std::fs::File::create(self.0.join(name)).expect("Datei anlegen");
            f.set_len(len).expect("Größe setzen");
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::version().is_empty());
    }
}
