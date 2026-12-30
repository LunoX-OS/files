//! Flink-Suche (Paket 7, Stufe A): Sofortsuche über einen eigenen Index aller festen Laufwerke.
//!
//! - [`Engine`]: Hintergrund-Index je Laufwerk (laden, parallel durchlaufen, live aktuell halten,
//!   speichern in `%LOCALAPPDATA%\flink\index`). Ohne Adminrechte.
//! - [`Engine::search`]: Wörter, `*`/`?`, `ext:pdf`, `size:>100mb`, `date:heute`, `typ:ordner`.
//!
//! Stufe B (NTFS-Änderungsjournal, braucht Adminrechte) ist bewusst nicht enthalten.

pub mod engine;
pub mod index;
pub mod live;
pub mod query;
pub mod store;
pub mod sys;
pub mod time;
pub mod walk;

pub use engine::{Engine, EngineOptions, Hit, Order, Phase, SearchOptions, SearchResult, VolumeStatus};
pub use index::Index;
pub use query::{Query, RunOptions};
pub use walk::{build, BuildOptions, Progress};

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
                "suche-{name}-{}-{nanos}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("Testordner anlegen");
            TestDir(dir)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
