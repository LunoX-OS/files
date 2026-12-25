//! Live-Aktualisierung mit `ReadDirectoryChangesW` (eigene Umsetzung statt Crate `notify`:
//! `notify` 8.2 nutzt nur 16 KB Puffer und erkennt einen Überlauf nicht, Änderungen gingen dann
//! still verloren). Hier: 64 KB Puffer, Überlauf ⇒ [`WatchEvent::Rescan`].
//!
//! Änderungen werden gebündelt (Standard 100 ms). Für jeden betroffenen Namen holt der
//! Überwachungs-Faden die frischen Metadaten selbst (ohne die Datei zu öffnen), die Oberfläche
//! bekommt fertige [`Update`]s.

use crate::loader::Waker;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Eine fertige Änderung für das Listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// Neu oder geändert (Name in echter Schreibweise).
    Upsert { name: String, attrs: u32, size: u64, modified: u64 },
    /// Gibt es nicht mehr.
    Remove(String),
}

/// Nachricht vom Überwachungs-Faden.
#[derive(Debug)]
pub enum WatchEvent {
    Changes(Vec<Update>),
    /// Zu viele Änderungen auf einmal oder Puffer übergelaufen: Ordner neu lesen.
    Rescan,
    /// Überwachung beendet (Ordner gelöscht, Netz weg, nicht unterstützt). Laden geht weiter,
    /// nur ohne Live-Aktualisierung.
    Stopped(String),
}

/// Ab so vielen betroffenen Namen in einem Bündel lieber neu lesen.
pub const RESCAN_ABOVE: usize = 500;

/// Laufende Überwachung. Fallenlassen beendet sie, ohne zu warten.
pub struct Watcher {
    #[cfg(windows)]
    stop: std::sync::Arc<sys::Owned>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        #[cfg(windows)]
        sys::signal(&self.stop);
    }
}

/// Überwacht `dir` (nicht rekursiv). Ergebnisse gehen an `tx`; `waker` wird danach aufgerufen.
/// Kehrt sofort zurück; Fehler beim Öffnen kommen als [`WatchEvent::Stopped`].
pub fn watch(
    dir: PathBuf,
    debounce: Duration,
    tx: Sender<WatchEvent>,
    waker: Option<Waker>,
) -> std::io::Result<Watcher> {
    #[cfg(windows)]
    {
        let stop = sys::start(dir, debounce, tx, waker)?;
        Ok(Watcher { stop })
    }
    #[cfg(not(windows))]
    {
        let _ = (dir, debounce, waker);
        let _ = tx.send(WatchEvent::Stopped("Live-Aktualisierung nur unter Windows".into()));
        Ok(Watcher {})
    }
}

#[cfg(windows)]
mod sys {
    use super::{Update, WatchEvent, RESCAN_ABOVE};
    use crate::loader::Waker;
    use crate::read::{stat_one, wide_path};
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_ATTRIBUTES,
        FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects};
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    /// Windows-Handle, das beim Fallenlassen geschlossen wird.
    pub struct Owned(pub HANDLE);
    // Kernel-Handles dürfen zwischen Fäden geteilt werden.
    unsafe impl Send for Owned {}
    unsafe impl Sync for Owned {}
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    pub fn signal(stop: &Owned) {
        unsafe {
            let _ = SetEvent(stop.0);
        }
    }

    const BUF_BYTES: usize = 64 * 1024; // Obergrenze für Netzlaufwerke

    pub fn start(
        dir: PathBuf,
        debounce: Duration,
        tx: Sender<WatchEvent>,
        waker: Option<Waker>,
    ) -> std::io::Result<Arc<Owned>> {
        let ev = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map_err(|e| std::io::Error::other(e.message()))?;
        let stop = Arc::new(Owned(ev));
        let stop2 = stop.clone();
        std::thread::Builder::new().name("flink-wache".into()).spawn(move || {
            let send = |e: WatchEvent| {
                let ok = tx.send(e).is_ok();
                if let Some(w) = &waker {
                    w();
                }
                ok
            };
            if let Err(msg) = run(&dir, debounce, &stop2, &send) {
                send(WatchEvent::Stopped(msg));
            }
        })?;
        Ok(stop)
    }

    fn filter() -> FILE_NOTIFY_CHANGE {
        FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_CREATION
    }

    /// Hauptschleife. `Err` = Überwachung endet mit Meldung; `Ok` = normal beendet.
    fn run(
        dir: &Path,
        debounce: Duration,
        stop: &Owned,
        send: &dyn Fn(WatchEvent) -> bool,
    ) -> Result<(), String> {
        let wide = wide_path(dir, None);
        let h = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|e| format!("Ordner nicht überwachbar: {}", e.message()))?;
        let h = Owned(h);
        let io_ev = Owned(
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(|e| e.message())?,
        );
        // u64 sorgt für die nötige DWORD-Ausrichtung des Puffers.
        let mut buf = vec![0u64; BUF_BYTES / 8].into_boxed_slice();
        let mut ov = Box::new(OVERLAPPED { hEvent: io_ev.0, ..Default::default() });

        let mut pending: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut deadline: Option<Instant> = None;
        let mut overflow = false;
        let mut result: Result<(), String> = Ok(());

        let mut in_flight = issue(&h, &io_ev, &mut buf, &mut ov)?;

        loop {
            let timeout = match deadline {
                Some(d) => d.saturating_duration_since(Instant::now()).as_millis() as u32,
                None => u32::MAX, // INFINITE
            };
            let w = unsafe { WaitForMultipleObjects(&[io_ev.0, stop.0], false, timeout) };
            if w == WAIT_OBJECT_0 {
                in_flight = false;
                let mut bytes = 0u32;
                match unsafe { GetOverlappedResult(h.0, &*ov, &mut bytes, false) } {
                    Ok(()) if bytes == 0 => overflow = true,
                    Ok(()) => parse(&buf, bytes as usize, &mut pending, &mut seen),
                    Err(e) if e.code() == HRESULT::from_win32(ERROR_NOTIFY_ENUM_DIR.0) => overflow = true,
                    Err(e) => {
                        result = Err(format!("Überwachung beendet: {}", e.message()));
                        break;
                    }
                }
                if overflow || pending.len() > RESCAN_ABOVE {
                    // Sofort melden, Einzelheiten sind wertlos.
                    pending.clear();
                    seen.clear();
                    overflow = false;
                    deadline = None;
                    if !send(WatchEvent::Rescan) {
                        break;
                    }
                } else if !pending.is_empty() && deadline.is_none() {
                    deadline = Some(Instant::now() + debounce);
                }
                match issue(&h, &io_ev, &mut buf, &mut ov) {
                    Ok(f) => in_flight = f,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            } else if w == WAIT_TIMEOUT {
                deadline = None;
                let names = std::mem::take(&mut pending);
                seen.clear();
                let updates: Vec<Update> = names
                    .into_iter()
                    .map(|n| match stat_one(dir, &n) {
                        Ok(Some((name, attrs, size, modified))) => {
                            Update::Upsert { name, attrs, size, modified }
                        }
                        _ => Update::Remove(n),
                    })
                    .collect();
                if !updates.is_empty() && !send(WatchEvent::Changes(updates)) {
                    break;
                }
            } else {
                // Stopp-Signal (oder Wartefehler): sauber aufhören.
                break;
            }
        }

        if in_flight {
            // Puffer und OVERLAPPED müssen leben, bis Windows die Anfrage wirklich beendet hat.
            unsafe {
                let _ = CancelIoEx(h.0, Some(&*ov));
                let mut b = 0u32;
                let _ = GetOverlappedResult(h.0, &*ov, &mut b, true);
            }
        }
        drop(buf);
        drop(ov);
        result
    }

    /// Nächste Leseanfrage stellen. `Ok(true)` = läuft.
    fn issue(h: &Owned, io_ev: &Owned, buf: &mut [u64], ov: &mut OVERLAPPED) -> Result<bool, String> {
        unsafe {
            let _ = ResetEvent(io_ev.0);
            match ReadDirectoryChangesW(
                h.0,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 8) as u32,
                false,
                filter(),
                None,
                Some(ov as *mut OVERLAPPED),
                None,
            ) {
                Ok(()) => Ok(true),
                Err(e) if e.code() == HRESULT::from_win32(ERROR_IO_PENDING.0) => Ok(true),
                Err(e) => Err(format!("Überwachung nicht möglich: {}", e.message())),
            }
        }
    }

    /// `FILE_NOTIFY_INFORMATION`-Kette auslesen; betroffene Namen (ohne Doppelte) sammeln.
    fn parse(buf: &[u64], len: usize, pending: &mut Vec<String>, seen: &mut HashSet<String>) {
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, len.min(buf.len() * 8)) };
        let rd = |o: usize| -> Option<u32> {
            bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let mut off = 0usize;
        loop {
            let (Some(next), Some(action), Some(name_len)) = (rd(off), rd(off + 4), rd(off + 8)) else {
                return;
            };
            let start = off + 12;
            let end = start + name_len as usize;
            if end > bytes.len() {
                return;
            }
            let w: Vec<u16> = bytes[start..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let name = String::from_utf16_lossy(&w);
            // Jede Art (neu, gelöscht, geändert, umbenannt alt/neu) wird gleich behandelt:
            // der Name wird nach dem Bündeln frisch nachgesehen. So stimmt die Reihenfolge immer.
            let _ = action;
            if !name.is_empty() && !name.contains('\\') && seen.insert(name.to_lowercase()) {
                pending.push(name);
            }
            if next == 0 {
                return;
            }
            off += next as usize;
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::testdir::TestDir;
    use std::sync::mpsc::{channel, Receiver};

    fn collect_until(rx: &Receiver<WatchEvent>, mut done: impl FnMut(&[Update]) -> bool) -> Vec<Update> {
        let mut all = Vec::new();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < until {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(WatchEvent::Changes(u)) => {
                    all.extend(u);
                    if done(&all) {
                        break;
                    }
                }
                Ok(WatchEvent::Rescan) => panic!("unerwarteter Rescan"),
                Ok(WatchEvent::Stopped(m)) => panic!("gestoppt: {m}"),
                Err(_) => {}
            }
        }
        all
    }

    #[test]
    fn sees_create_modify_rename_delete() {
        let t = TestDir::new("watch");
        let (tx, rx) = channel();
        let w = watch(t.path().to_path_buf(), Duration::from_millis(30), tx, None).unwrap();
        std::thread::sleep(Duration::from_millis(100));

        t.touch("neu.txt", 7);
        let u = collect_until(&rx, |u| u.iter().any(|x| matches!(x, Update::Upsert { name, .. } if name == "neu.txt")));
        assert!(u.iter().any(|x| matches!(x, Update::Upsert { name, size: 7, .. } if name == "neu.txt")), "{u:?}");

        std::fs::rename(t.path().join("neu.txt"), t.path().join("umbenannt.txt")).unwrap();
        let u = collect_until(&rx, |u| {
            u.iter().any(|x| matches!(x, Update::Remove(n) if n == "neu.txt"))
                && u.iter().any(|x| matches!(x, Update::Upsert { name, .. } if name == "umbenannt.txt"))
        });
        assert!(u.iter().any(|x| matches!(x, Update::Remove(n) if n == "neu.txt")), "{u:?}");

        std::fs::remove_file(t.path().join("umbenannt.txt")).unwrap();
        let u = collect_until(&rx, |u| u.iter().any(|x| matches!(x, Update::Remove(n) if n == "umbenannt.txt")));
        assert!(u.iter().any(|x| matches!(x, Update::Remove(n) if n == "umbenannt.txt")), "{u:?}");
        drop(w);
    }

    #[test]
    fn many_changes_trigger_rescan() {
        let t = TestDir::new("watch-many");
        let (tx, rx) = channel();
        let _w = watch(t.path().to_path_buf(), Duration::from_millis(300), tx, None).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        for i in 0..(RESCAN_ABOVE + 200) {
            t.touch(&format!("massen-{i}.tmp"), 0);
        }
        let until = std::time::Instant::now() + Duration::from_secs(5);
        let mut rescan = false;
        while std::time::Instant::now() < until && !rescan {
            if let Ok(WatchEvent::Rescan) = rx.recv_timeout(Duration::from_millis(200)) {
                rescan = true;
            }
        }
        assert!(rescan, "bei vielen Änderungen muss neu gelesen werden");
    }

    #[test]
    fn missing_dir_reports_stopped() {
        let t = TestDir::new("watch-missing");
        let (tx, rx) = channel();
        let _w = watch(t.path().join("nix"), Duration::from_millis(30), tx, None).unwrap();
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(WatchEvent::Stopped(_)) => {}
            other => panic!("erwartet Stopped, bekam {other:?}"),
        }
    }
}
