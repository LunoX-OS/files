//! Ordner lesen. Unter Windows mit `FindFirstFileExW` (`FindExInfoBasic`,
//! `FIND_FIRST_EX_LARGE_FETCH`): ein Aufruf liefert Name, Größe, Datum und Attribute, ohne die
//! Dateien zu öffnen. Cloud-Platzhalter (OneDrive) werden dadurch nie heruntergeladen.

use crate::model::Listing;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Metadaten eines Eintrags: (echter Name, Attribute, Größe, Änderungszeit als FILETIME).
pub type StatInfo = (String, u32, u64, u64);

/// Schreibt einen gefundenen Eintrag in ein Listing.
type PushFn<'a> = dyn FnMut(&mut Listing) + 'a;

/// Ergebnis von [`read_dir_chunked`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOutcome {
    /// Fertig, so viele Einträge.
    Completed(usize),
    /// Abgebrochen (Flag gesetzt oder Empfänger will nicht mehr).
    Cancelled,
}

/// Höchstens so lange sammeln, bevor ein (kleineres) Stück trotzdem rausgeht.
/// Wichtig bei langsamen Netzlaufwerken: die ersten Zeilen sollen nicht warten.
const FLUSH_AFTER: Duration = Duration::from_millis(40);

/// Liest `dir` und gibt die Einträge in Stücken an `sink` weiter.
/// Das erste Stück hat höchstens `first_chunk` Einträge (schnelle erste Zeilen), danach je
/// `chunk`. Gibt `sink` `false` zurück oder wird `cancel` gesetzt, endet das Lesen.
pub fn read_dir_chunked(
    dir: &Path,
    first_chunk: usize,
    chunk: usize,
    cancel: &AtomicBool,
    mut sink: impl FnMut(Listing) -> bool,
) -> io::Result<ReadOutcome> {
    let first_chunk = first_chunk.max(1);
    let chunk = chunk.max(1);
    let mut cur = Listing::with_capacity(first_chunk.min(4096));
    let mut limit = first_chunk;
    let mut total = 0usize;
    let mut last_flush = Instant::now();
    let mut since_check = 0u32;
    let mut cancelled = false;

    sys::enumerate(dir, &mut |push: &mut PushFn| {
        push(&mut cur);
        since_check += 1;
        let mut flush = cur.len() >= limit;
        if since_check >= 64 {
            since_check = 0;
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                return false;
            }
            flush |= last_flush.elapsed() >= FLUSH_AFTER;
        }
        if flush {
            total += cur.len();
            let full = std::mem::replace(&mut cur, Listing::with_capacity(chunk.min(4096)));
            if !sink(full) {
                cancelled = true;
                return false;
            }
            limit = chunk;
            last_flush = Instant::now();
        }
        true
    })?;

    if cancelled || cancel.load(Ordering::Relaxed) {
        return Ok(ReadOutcome::Cancelled);
    }
    if !cur.is_empty() {
        total += cur.len();
        if !sink(cur) {
            return Ok(ReadOutcome::Cancelled);
        }
    }
    Ok(ReadOutcome::Completed(total))
}

/// Liest `dir` komplett in ein Listing (ohne Stücke, ohne Abbruch).
pub fn read_dir(dir: &Path) -> io::Result<Listing> {
    let mut out = Listing::new();
    let never = AtomicBool::new(false);
    read_dir_chunked(dir, usize::MAX, usize::MAX, &never, |c| {
        out.append(&c);
        true
    })?;
    Ok(out)
}

/// Metadaten eines einzelnen Eintrags (ohne die Datei zu öffnen).
/// `Ok(None)`, wenn es ihn nicht (mehr) gibt. Der Name im Ergebnis ist die echte Schreibweise.
pub fn stat_one(dir: &Path, name: &str) -> io::Result<Option<StatInfo>> {
    sys::stat_one(dir, name)
}

#[cfg(windows)]
mod sys {
    use crate::model::Listing;
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, ERROR_PATH_NOT_FOUND, HANDLE,
    };
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
    };

    struct FindHandle(HANDLE);
    impl Drop for FindHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }

    /// Pfad als nullterminierter UTF-16-Text, bei Bedarf mit `\\?\`-Präfix für lange Pfade.
    /// `suffix` wird mit `\` angehängt (z. B. `*` oder ein Dateiname).
    pub(crate) fn wide_path(dir: &Path, suffix: Option<&str>) -> Vec<u16> {
        let mut w: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .map(|c| if c == '/' as u16 { '\\' as u16 } else { c })
            .collect();
        while w.len() > 1 && w.last() == Some(&('\\' as u16)) && !is_root_like(&w) {
            w.pop();
        }
        let extra = suffix.map(|s| s.len() + 1).unwrap_or(0);
        let verbatim = w.starts_with(&wstr("\\\\?\\"));
        if !verbatim && w.len() + extra > 240 && is_absolute(&w) {
            let mut p = if w.starts_with(&wstr("\\\\")) {
                let mut p = wstr("\\\\?\\UNC\\");
                p.extend_from_slice(&w[2..]);
                p
            } else {
                let mut p = wstr("\\\\?\\");
                p.extend_from_slice(&w);
                p
            };
            std::mem::swap(&mut w, &mut p);
        }
        if let Some(s) = suffix {
            if w.last() != Some(&('\\' as u16)) {
                w.push('\\' as u16);
            }
            w.extend(s.encode_utf16());
        }
        w.push(0);
        w
    }

    fn wstr(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn is_root_like(w: &[u16]) -> bool {
        // "C:\" bleibt mit Schrägstrich stehen.
        w.len() == 3 && w[1] == ':' as u16
    }

    fn is_absolute(w: &[u16]) -> bool {
        (w.len() >= 3 && w[1] == ':' as u16 && w[2] == '\\' as u16) || w.starts_with(&wstr("\\\\"))
    }

    fn win32_code(e: &windows::core::Error) -> u32 {
        let h = e.code().0 as u32;
        if h & 0xFFFF_0000 == 0x8007_0000 {
            h & 0xFFFF
        } else {
            h
        }
    }

    fn to_io(e: windows::core::Error) -> io::Error {
        io::Error::from_raw_os_error(win32_code(&e) as i32)
    }

    fn is(e: &windows::core::Error, code: windows::Win32::Foundation::WIN32_ERROR) -> bool {
        e.code() == HRESULT::from_win32(code.0)
    }

    fn name_of(data: &WIN32_FIND_DATAW) -> &[u16] {
        let n = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
        &data.cFileName[..n]
    }

    fn is_dot(n: &[u16]) -> bool {
        n == [b'.' as u16] || n == [b'.' as u16, b'.' as u16]
    }

    fn fields(d: &WIN32_FIND_DATAW) -> (u32, u64, u64) {
        let size = ((d.nFileSizeHigh as u64) << 32) | d.nFileSizeLow as u64;
        let ft = d.ftLastWriteTime;
        let modified = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
        (d.dwFileAttributes, size, modified)
    }

    fn find_first(pattern: &[u16], data: &mut WIN32_FIND_DATAW) -> windows::core::Result<FindHandle> {
        unsafe {
            FindFirstFileExW(
                PCWSTR(pattern.as_ptr()),
                FindExInfoBasic,
                data as *mut WIN32_FIND_DATAW as *mut c_void,
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        }
        .map(FindHandle)
    }

    /// Ruft `each` für jeden Eintrag auf; `each` bekommt eine Funktion, die den Eintrag in ein
    /// Listing schreibt, und gibt `false` zurück, um abzubrechen.
    pub(super) fn enumerate(
        dir: &Path,
        each: &mut dyn FnMut(&mut super::PushFn) -> bool,
    ) -> io::Result<()> {
        let pattern = wide_path(dir, Some("*"));
        let mut data = WIN32_FIND_DATAW::default();
        let h = match find_first(&pattern, &mut data) {
            Ok(h) => h,
            // Leeres Laufwerk ohne "." und "..": kein Fehler, nur leer.
            Err(e) if is(&e, ERROR_FILE_NOT_FOUND) => return Ok(()),
            Err(e) => return Err(to_io(e)),
        };
        loop {
            let name = name_of(&data);
            if !is_dot(name) {
                let (a, s, m) = fields(&data);
                let mut push = |l: &mut Listing| {
                    l.push_utf16(name, a, s, m);
                };
                if !each(&mut push) {
                    return Ok(());
                }
            }
            if let Err(e) = unsafe { FindNextFileW(h.0, &mut data) } {
                if is(&e, ERROR_NO_MORE_FILES) {
                    return Ok(());
                }
                return Err(to_io(e));
            }
        }
    }

    pub(super) fn stat_one(dir: &Path, name: &str) -> io::Result<Option<super::StatInfo>> {
        if name.is_empty() || name.contains(['*', '?']) {
            return Ok(None);
        }
        let pattern = wide_path(dir, Some(name));
        let mut data = WIN32_FIND_DATAW::default();
        match find_first(&pattern, &mut data) {
            Ok(_h) => {
                let (a, s, m) = fields(&data);
                Ok(Some((String::from_utf16_lossy(name_of(&data)), a, s, m)))
            }
            Err(e) if is(&e, ERROR_FILE_NOT_FOUND) || is(&e, ERROR_PATH_NOT_FOUND) => Ok(None),
            Err(e) => Err(to_io(e)),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn s(w: &[u16]) -> String {
            String::from_utf16_lossy(&w[..w.len() - 1])
        }

        #[test]
        fn wide_paths() {
            assert_eq!(s(&wide_path(Path::new("C:\\"), Some("*"))), "C:\\*");
            assert_eq!(s(&wide_path(Path::new("C:/Daten/"), Some("*"))), "C:\\Daten\\*");
            assert_eq!(s(&wide_path(Path::new("C:\\Daten"), None)), "C:\\Daten");
            let long = format!("C:\\{}", "x".repeat(250));
            assert!(s(&wide_path(Path::new(&long), Some("*"))).starts_with("\\\\?\\C:\\xxx"));
            let unc = format!("\\\\server\\share\\{}", "y".repeat(250));
            assert!(s(&wide_path(Path::new(&unc), None)).starts_with("\\\\?\\UNC\\server\\share\\"));
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use crate::model::{attr, unix_to_filetime, Listing};
    use std::io;
    use std::path::Path;

    fn meta_fields(m: &std::fs::Metadata) -> (u32, u64, u64) {
        let a = if m.is_dir() { attr::DIRECTORY } else { 0 };
        let secs = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        (a, if m.is_dir() { 0 } else { m.len() }, unix_to_filetime(secs))
    }

    pub(super) fn enumerate(
        dir: &Path,
        each: &mut dyn FnMut(&mut super::PushFn) -> bool,
    ) -> io::Result<()> {
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let (a, s, m) = e.metadata().map(|m| meta_fields(&m)).unwrap_or((0, 0, 0));
            let mut push = |l: &mut Listing| {
                l.push(&name, a, s, m);
            };
            if !each(&mut push) {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn stat_one(dir: &Path, name: &str) -> io::Result<Option<super::StatInfo>> {
        match std::fs::symlink_metadata(dir.join(name)) {
            Ok(m) => {
                let (a, s, t) = meta_fields(&m);
                Ok(Some((name.to_string(), a, s, t)))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(windows)]
pub(crate) use sys::wide_path;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    #[test]
    fn reads_names_sizes_and_dirs() {
        let t = TestDir::new("read");
        t.touch("a.txt", 5);
        t.touch("Grüße.md", 0);
        std::fs::create_dir(t.path().join("unterordner")).unwrap();
        let l = read_dir(t.path()).unwrap();
        assert_eq!(l.live_len(), 3);
        let find = |n: &str| l.live_indices().find(|&i| l.name(i) == n).unwrap();
        assert_eq!(l.entry(find("a.txt")).size, 5);
        assert!(l.entry(find("unterordner")).is_dir());
        assert!(l.entry(find("Grüße.md")).modified > 0);
    }

    #[test]
    fn chunks_add_up() {
        let t = TestDir::new("chunks");
        for i in 0..250 {
            t.touch(&format!("f{i}"), 0);
        }
        let never = AtomicBool::new(false);
        let mut sizes = Vec::new();
        let out = read_dir_chunked(t.path(), 10, 100, &never, |c| {
            sizes.push(c.len());
            true
        })
        .unwrap();
        assert_eq!(out, ReadOutcome::Completed(250));
        assert_eq!(sizes.iter().sum::<usize>(), 250);
        assert!(sizes[0] <= 10, "erstes Stück klein: {sizes:?}");
        assert!(sizes.iter().all(|&s| s <= 100));
    }

    #[test]
    fn sink_can_cancel() {
        let t = TestDir::new("cancel");
        for i in 0..50 {
            t.touch(&format!("f{i}"), 0);
        }
        let never = AtomicBool::new(false);
        let mut calls = 0;
        let out = read_dir_chunked(t.path(), 5, 5, &never, |_| {
            calls += 1;
            false
        })
        .unwrap();
        assert_eq!(out, ReadOutcome::Cancelled);
        assert_eq!(calls, 1);
    }

    #[test]
    fn missing_dir_is_error_and_stat_none() {
        let t = TestDir::new("missing");
        assert!(read_dir(&t.path().join("gibtsnicht")).is_err());
        assert!(stat_one(t.path(), "gibtsnicht.txt").unwrap().is_none());
        t.touch("Echt.TXT", 3);
        let (name, _, size, _) = stat_one(t.path(), "echt.txt").unwrap().unwrap();
        assert_eq!(name, "Echt.TXT", "echte Schreibweise");
        assert_eq!(size, 3);
    }

    #[test]
    fn empty_dir_is_empty() {
        let t = TestDir::new("empty");
        assert!(read_dir(t.path()).unwrap().is_empty());
    }
}
