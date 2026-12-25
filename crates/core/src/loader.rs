//! Laden im Hintergrund: ein Faden pro Ordner, Ergebnisse stückweise über einen Kanal.
//! Abbrechen setzt nur ein Flag; der Faden wird nie abgewartet (ein hängendes Netzlaufwerk
//! darf die Oberfläche nicht blockieren), späte Stücke landen einfach im Leeren.

use crate::model::Listing;
use crate::read::{read_dir_chunked, ReadOutcome};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Wird nach jedem neuen Ergebnis aufgerufen (z. B. `ctx.request_repaint()` in egui).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Einstellungen fürs Laden.
#[derive(Clone, Debug)]
pub struct LoadOptions {
    /// Größe des ersten Stücks (klein = erste Zeilen sofort sichtbar).
    pub first_chunk: usize,
    /// Größe der folgenden Stücke.
    pub chunk: usize,
    /// Kommt so lange gar nichts Neues, gilt das Laden als hängend (Netzlaufwerk).
    pub stall_timeout: Duration,
}

impl Default for LoadOptions {
    fn default() -> Self {
        LoadOptions { first_chunk: 256, chunk: 2000, stall_timeout: Duration::from_secs(10) }
    }
}

/// Nachricht vom Lade-Faden.
#[derive(Debug)]
pub enum LoadEvent {
    Chunk(Listing),
    Done { total: usize },
    Failed(io::Error),
}

/// Griff auf einen laufenden Ladevorgang. Fallenlassen = abbrechen.
pub struct LoadHandle {
    rx: Receiver<LoadEvent>,
    cancel: Arc<AtomicBool>,
    started: Instant,
}

impl LoadHandle {
    /// Nächste Nachricht, ohne zu warten. `None` = gerade nichts da.
    /// Ist der Faden weg, ohne `Done`/`Failed` zu schicken, kommt `Failed`.
    pub fn try_recv(&self) -> Option<LoadEvent> {
        match self.rx.try_recv() {
            Ok(ev) => Some(ev),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(LoadEvent::Failed(io::Error::other("Laden unerwartet beendet")))
            }
        }
    }

    /// Wartet höchstens `timeout` auf die nächste Nachricht (für Werkzeuge und Tests).
    pub fn recv_timeout(&self, timeout: Duration) -> Option<LoadEvent> {
        self.rx.recv_timeout(timeout).ok()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn started(&self) -> Instant {
        self.started
    }
}

impl Drop for LoadHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Startet das Laden von `path` im Hintergrund.
pub fn spawn_load(path: PathBuf, opts: &LoadOptions, waker: Option<Waker>) -> LoadHandle {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let (first, chunk) = (opts.first_chunk, opts.chunk);
    let wake = move || {
        if let Some(w) = &waker {
            w();
        }
    };
    let spawned = std::thread::Builder::new().name("flink-laden".into()).spawn(move || {
        let res = read_dir_chunked(&path, first, chunk, &flag, |c| {
            let ok = tx.send(LoadEvent::Chunk(c)).is_ok();
            wake();
            ok && !flag.load(Ordering::Relaxed)
        });
        let last = match res {
            Ok(ReadOutcome::Completed(total)) => LoadEvent::Done { total },
            Ok(ReadOutcome::Cancelled) => return,
            Err(e) => LoadEvent::Failed(e),
        };
        if !flag.load(Ordering::Relaxed) {
            let _ = tx.send(last);
            wake();
        }
    });
    if let Err(e) = spawned {
        // Kein Faden: Fehler über einen eigenen Kanal melden.
        let (tx2, rx2) = channel();
        let _ = tx2.send(LoadEvent::Failed(e));
        return LoadHandle { rx: rx2, cancel, started: Instant::now() };
    }
    LoadHandle { rx, cancel, started: Instant::now() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn loads_in_chunks_and_wakes() {
        let t = TestDir::new("loader");
        for i in 0..300 {
            t.touch(&format!("d{i}.txt"), 0);
        }
        let woke = Arc::new(AtomicUsize::new(0));
        let w2 = woke.clone();
        let opts = LoadOptions { first_chunk: 16, chunk: 100, ..Default::default() };
        let h = spawn_load(t.path().to_path_buf(), &opts, Some(Arc::new(move || {
            w2.fetch_add(1, Ordering::Relaxed);
        })));
        let mut got = 0;
        let mut chunks = 0;
        loop {
            match h.recv_timeout(Duration::from_secs(5)).expect("Zeitüberschreitung") {
                LoadEvent::Chunk(c) => {
                    got += c.len();
                    chunks += 1;
                }
                LoadEvent::Done { total } => {
                    assert_eq!(total, 300);
                    break;
                }
                LoadEvent::Failed(e) => panic!("{e}"),
            }
        }
        assert_eq!(got, 300);
        assert!(chunks >= 3);
        assert!(woke.load(Ordering::Relaxed) >= chunks);
    }

    #[test]
    fn missing_folder_fails() {
        let t = TestDir::new("loader-missing");
        let h = spawn_load(t.path().join("nix"), &LoadOptions::default(), None);
        match h.recv_timeout(Duration::from_secs(5)) {
            Some(LoadEvent::Failed(_)) => {}
            other => panic!("erwartet Fehler, bekam {other:?}"),
        }
    }
}
