//! Neue Fassungen: finden, pruefen, an den eigenen Platz legen und dorthin wechseln.
//! Die neue Fassung meldet sich, sobald ihr Fenster steht. Bis dahin bleibt die alte da, und bleibt die Meldung aus,
//! kommt sie an ihren Platz zurueck. Uebernommen aus Lunox Deck (`daten/fassung.rs`).

use crate::look::KENNUNG;
use flink_core::name::EXE;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, OpenProcess, ResetEvent, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, PROCESS_SYNCHRONIZE};

#[derive(Clone, Debug, PartialEq)]
pub struct Fassung {
    pub pfad: PathBuf,
    /// Jahr, Monat+Tag, Stunde+Minute, Sekunde in je 16 Bit (Weltzeit), wie in den Angaben der exe
    pub bau: u64,
}

/// Von wann diese Fassung ist
pub fn eigene() -> u64 {
    env!("BAU").parse().unwrap_or(0)
}
/// „22.12.2026, 23:04“
pub fn wann(bau: u64) -> String {
    let t = |n: u32| (bau >> n) as u32 & 0xffff;
    crate::sys::utc_to_local(t(48) as u16, (t(32) / 100) as u16, (t(32) % 100) as u16, (t(16) / 100) as u16, (t(16) % 100) as u16).unwrap_or_else(|| "unbekannt".into())
}

/// Von wann eine exe ist. Nur, wenn sie wirklich dieses Programm ist. Gelesen wird die Datei selbst: Windows gaebe fuer
/// den eigenen Pfad die Angaben des laufenden Programms zurueck, auch wenn dort laengst eine neue Datei liegt.
fn bau_von(p: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let zahl = |b: &[u8], i: usize, n: usize| b.get(i..i + n).map(|x| x.iter().rev().fold(0u64, |z, b| z << 8 | *b as u64));
    let mut f = std::fs::File::open(p).ok()?;
    let mut k = Vec::new();
    f.by_ref().take(4096).read_to_end(&mut k).ok()?;
    let pe = zahl(&k, 0x3c, 4)? as usize;
    if k.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let (anzahl, kopf) = (zahl(&k, pe + 6, 2)? as usize, zahl(&k, pe + 20, 2)? as usize);
    let s = (0..anzahl).map(|i| pe + 24 + kopf + 40 * i).find(|s| k.get(*s..s + 6) == Some(b".rsrc\0"))?;
    let mut r = vec![0u8; zahl(&k, s + 16, 4)?.min(8 << 20) as usize];
    f.seek(SeekFrom::Start(zahl(&k, s + 20, 4)?)).ok()?;
    f.read_exact(&mut r).ok()?;
    let breit = |t: &str| t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let finde = |was: &[u8]| r.windows(was.len()).position(|w| w == was);
    let (n, kennung) = (finde(&breit("InternalName"))? + 26, breit(KENNUNG));
    // Der Wert folgt auf den Namen, hoechstens um zwei Byte versetzt
    if ![0, 2].iter().any(|v| r.get(n + v..n + v + kennung.len()) == Some(&kennung[..])) {
        return None;
    }
    let v = finde(&0xFEEF04BDu32.to_le_bytes())?;
    Some(zahl(&r, v + 8, 4)? << 32 | zahl(&r, v + 12, 4)?)
}
fn selbst() -> Option<PathBuf> {
    std::env::current_exe().ok()
}
fn neben(p: &Path, zusatz: &str) -> PathBuf {
    p.with_file_name(format!("{} ({zusatz}).exe", p.file_stem().unwrap_or_default().to_string_lossy()))
}

/// Liegt am eigenen Platz oder daneben im Ordner `Neu` eine neuere Fassung?
pub fn suchen() -> Option<Fassung> {
    let ich = selbst()?;
    let wo = vec![ich.parent()?.join("Neu").join(EXE), ich];
    wo.into_iter().filter_map(|p| Some(Fassung { bau: bau_von(&p)?, pfad: p })).filter(|f| f.bau > eigene()).max_by_key(|f| f.bau)
}

struct Griff(HANDLE);
impl Drop for Griff {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn bereit_name(kennung: &str) -> HSTRING {
    HSTRING::from(format!("Local\\{kennung}-bereit"))
}
/// Die neue Fassung: mein Fenster steht
pub fn bereit(kennung: &str) {
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, &bereit_name(kennung)) {
            let _ = SetEvent(h);
            drop(Griff(h));
        }
    }
}
/// Ist das Programm mit dieser Nummer zu Ende?
pub fn zu_ende(pid: u32) -> bool {
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(h) => WaitForSingleObject(Griff(h).0, 0) == WAIT_OBJECT_0,
            Err(_) => true,
        }
    }
}

/// Zwei Dateien Byte fuer Byte
fn gleich(a: &Path, b: &Path) -> bool {
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}
/// Legt `neu` an den Platz von `platz`; die alte Datei heisst danach „(alt)“. Gibt zurueck, wie sie heisst.
fn tauschen(neu: &Path, bau: u64, platz: &Path) -> Result<PathBuf, String> {
    let kopie = neben(platz, "neu");
    let weg = |t: &str| {
        let _ = std::fs::remove_file(&kopie);
        Err(t.to_string())
    };
    if std::fs::copy(neu, &kopie).is_err() {
        return weg("Die neue Version lässt sich nicht kopieren.");
    }
    if !gleich(neu, &kopie) || bau_von(&kopie) != Some(bau) {
        return weg("Die Kopie der neuen Version ist nicht in Ordnung.");
    }
    // Eine noch laufende Fassung laesst sich nicht loeschen, dann eben daneben
    let alt = (0..9).map(|n| neben(platz, &if n == 0 { "alt".into() } else { format!("alt {}", n + 1) })).find(|p| !p.exists() || std::fs::remove_file(p).is_ok());
    let Some(alt) = alt else { return weg("Neben dem Programm liegen zu viele alte Versionen.") };
    if std::fs::rename(platz, &alt).is_err() {
        return weg("Das Programm lässt sich an diesem Ort nicht ersetzen.");
    }
    if std::fs::rename(&kopie, platz).is_err() {
        let _ = std::fs::rename(&alt, platz);
        return weg("Das Programm lässt sich an diesem Ort nicht ersetzen.");
    }
    Ok(alt)
}

/// Startet die neue Fassung und kehrt erst zurueck, wenn sie sich gemeldet hat. Vorher muss alles gesichert sein.
pub fn wechseln(f: &Fassung, kennung: &str, mit: &[String]) -> Result<(), String> {
    let platz = selbst().ok_or("Der eigene Ort ist nicht zu finden.")?;
    let fremd = f.pfad != platz;
    let alt = if fremd { Some(tauschen(&f.pfad, f.bau, &platz)?) } else { None };
    let e = starten(&platz, kennung, mit);
    if let (Err(_), Some(alt)) = (&e, &alt) {
        let _ = std::fs::remove_file(&platz);
        if std::fs::rename(alt, &platz).is_err() {
            let _ = std::fs::copy(alt, &platz);
        }
    }
    e
}
fn starten(exe: &Path, kennung: &str, mit: &[String]) -> Result<(), String> {
    unsafe {
        let h = Griff(CreateEventW(None, true, false, &bereit_name(kennung)).map_err(|e| e.to_string())?);
        let _ = ResetEvent(h.0);
        let mut k = std::process::Command::new(exe).args(mit).args(["--nach", &std::process::id().to_string()]).spawn().map_err(|_| "Die neue Version lässt sich nicht starten.".to_string())?;
        let seit = Instant::now();
        while seit.elapsed() < Duration::from_secs(40) {
            if WaitForSingleObject(h.0, 200) == WAIT_OBJECT_0 {
                return Ok(());
            }
            if let Ok(Some(_)) = k.try_wait() {
                return Err("Die neue Version ist gleich wieder zugegangen.".into());
            }
        }
        // Nur der selbst gestartete Versuch
        let _ = k.kill();
        let _ = k.wait();
        Err("Die neue Version hat kein Fenster gezeigt.".into())
    }
}

/// Raeumt weg, was von frueheren Wechseln neben dem Programm liegt. Was noch laeuft, bleibt.
pub fn aufraeumen() {
    let Some(p) = selbst() else { return };
    for z in ["alt", "alt 2", "alt 3", "alt 4", "alt 5", "alt 6", "alt 7", "alt 8", "alt 9", "neu", "laeuft noch"] {
        let _ = std::fs::remove_file(neben(&p, z));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn zeit_aus_der_nummer() {
        let bau = (2026u64 << 48) | (1222 << 32) | (2204 << 16) | 31;
        assert!(wann(bau).ends_with(":04") && wann(bau).contains(".12.2026"), "{}", wann(bau));
        assert_eq!(wann(0), "unbekannt");
        assert!(eigene() > 2026u64 << 48);
    }
    #[test]
    fn fremde_programme_zaehlen_nicht() {
        assert_eq!(bau_von(Path::new("C:\\Windows\\System32\\notepad.exe")), None);
        assert_eq!(bau_von(Path::new("C:\\gibt\\es\\nicht.exe")), None);
        // Die Testdatei selbst traegt dieselben Angaben wie das Programm
        let ich = selbst().unwrap();
        if let Some(b) = bau_von(&ich) {
            assert_eq!(b, eigene());
        }
    }
    #[test]
    fn tausch_geht_nur_mit_heiler_kopie() {
        let o = std::env::temp_dir().join(format!("lunox-tausch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        let (platz, neu) = (o.join("P.exe"), o.join("N.exe"));
        std::fs::write(&platz, b"alt").unwrap();
        std::fs::write(&neu, b"kein Programm").unwrap();
        assert!(tauschen(&neu, 7, &platz).is_err());
        assert_eq!(std::fs::read(&platz).unwrap(), b"alt");
        assert!(!neben(&platz, "neu").exists() && !neben(&platz, "alt").exists());
        let _ = std::fs::remove_dir_all(&o);
    }
}
