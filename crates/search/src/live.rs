//! Ganzes Laufwerk überwachen: ein `ReadDirectoryChangesW` auf die Wurzel mit Unterordnern.
//! Der Faden liefert nur geänderte Pfade (relativ zur Wurzel); nachsehen und einarbeiten macht
//! der Index-Faden. Großer Puffer (lokal 1 MB), Überlauf ⇒ [`LiveEvent::Overflow`].

use std::path::PathBuf;
use std::sync::mpsc::Sender;

#[derive(Debug)]
pub enum LiveEvent {
    /// Geänderte Pfade relativ zur Wurzel (neu, gelöscht, geändert, umbenannt alt + neu).
    Paths(Vec<String>),
    /// Zu viele Änderungen: Einzelheiten verloren, neu durchlaufen nötig.
    Overflow,
    /// Überwachung beendet (Fehler); der Index bleibt nutzbar, nur nicht mehr live.
    Stopped(String),
}

/// Laufende Überwachung. Fallenlassen beendet sie.
pub struct LiveWatch {
    #[cfg(windows)]
    stop: std::sync::Arc<sys::Owned>,
}

impl Drop for LiveWatch {
    fn drop(&mut self) {
        #[cfg(windows)]
        sys::signal(&self.stop);
    }
}

pub fn watch_tree(root: PathBuf, tx: Sender<LiveEvent>) -> std::io::Result<LiveWatch> {
    #[cfg(windows)]
    {
        Ok(LiveWatch { stop: sys::start(root, tx)? })
    }
    #[cfg(not(windows))]
    {
        let _ = (root, tx.send(LiveEvent::Stopped("nur unter Windows".into())));
        Ok(LiveWatch {})
    }
}

#[cfg(windows)]
mod sys {
    use super::LiveEvent;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE};
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    pub struct Owned(pub HANDLE);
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

    const BUF_LOCAL: usize = 1 << 20;
    const BUF_NET: usize = 64 * 1024;

    pub fn start(root: PathBuf, tx: Sender<LiveEvent>) -> std::io::Result<Arc<Owned>> {
        let ev = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map_err(|e| std::io::Error::other(e.message()))?;
        let stop = Arc::new(Owned(ev));
        let stop2 = stop.clone();
        std::thread::Builder::new().name("flink-index-wache".into()).spawn(move || {
            if let Err(msg) = run(&root, &stop2, &tx) {
                let _ = tx.send(LiveEvent::Stopped(msg));
            }
        })?;
        Ok(stop)
    }

    fn run(root: &std::path::Path, stop: &Owned, tx: &Sender<LiveEvent>) -> Result<(), String> {
        let wide: Vec<u16> = root.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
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
        .map_err(|e| format!("Laufwerk nicht überwachbar: {}", e.message()))?;
        let h = Owned(h);
        let io_ev = Owned(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(|e| e.message())?);
        let net = root.to_string_lossy().starts_with("\\\\");
        let bytes = if net { BUF_NET } else { BUF_LOCAL };
        let mut buf = vec![0u64; bytes / 8].into_boxed_slice();
        let mut ov = Box::new(OVERLAPPED { hEvent: io_ev.0, ..Default::default() });
        let mut result = Ok(());
        let mut in_flight = issue(&h, &io_ev, &mut buf, &mut ov)?;
        loop {
            let w = unsafe { WaitForMultipleObjects(&[io_ev.0, stop.0], false, INFINITE) };
            if w != WAIT_OBJECT_0 {
                break; // Stopp
            }
            in_flight = false;
            let mut got = 0u32;
            let ev = match unsafe { GetOverlappedResult(h.0, &*ov, &mut got, false) } {
                Ok(()) if got == 0 => LiveEvent::Overflow,
                Ok(()) => LiveEvent::Paths(parse(&buf, got as usize)),
                Err(e) if e.code() == HRESULT::from_win32(ERROR_NOTIFY_ENUM_DIR.0) => LiveEvent::Overflow,
                Err(e) => {
                    result = Err(format!("Überwachung beendet: {}", e.message()));
                    break;
                }
            };
            // `parse` hat schon kopiert: sofort neu anfragen, damit nichts verloren geht, dann senden.
            match issue(&h, &io_ev, &mut buf, &mut ov) {
                Ok(f) => in_flight = f,
                Err(e) => {
                    let _ = tx.send(ev);
                    result = Err(e);
                    break;
                }
            }
            if tx.send(ev).is_err() {
                break;
            }
        }
        if in_flight {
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

    fn issue(h: &Owned, io_ev: &Owned, buf: &mut [u64], ov: &mut OVERLAPPED) -> Result<bool, String> {
        unsafe {
            let _ = ResetEvent(io_ev.0);
            match ReadDirectoryChangesW(
                h.0,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 8) as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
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

    /// `FILE_NOTIFY_INFORMATION`-Kette → relative Pfade.
    fn parse(buf: &[u64], len: usize) -> Vec<String> {
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, len.min(buf.len() * 8)) };
        let rd = |o: usize| -> Option<u32> { bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) };
        let mut out = Vec::new();
        let mut off = 0usize;
        while let (Some(next), Some(name_len)) = (rd(off), rd(off + 8)) {
            let start = off + 12;
            let end = start + name_len as usize;
            if end > bytes.len() {
                break;
            }
            let w: Vec<u16> = bytes[start..end].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let name = String::from_utf16_lossy(&w);
            if !name.is_empty() {
                out.push(name);
            }
            if next == 0 {
                break;
            }
            off += next as usize;
        }
        out
    }
}
