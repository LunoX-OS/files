//! Hinweis „Neue Version da“: fragt GitHub höchstens einmal am Tag nach der neuesten Marke. Lädt und startet nichts.
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Der Knopf öffnet immer diese Adresse, nie eine aus der Antwort.
pub const SEITE: &str = "https://github.com/LunoX-OS/files/releases/latest";

/// Nur mit dem Setup installiert: Dann liegt neben der exe `Entfernen\<Kennung>`.
pub fn mit_setup() -> bool {
    std::env::current_exe().ok().is_some_and(|e| e.parent().is_some_and(|d| d.join("Entfernen").join(crate::look::KENNUNG).is_dir()))
}

/// Einmal in 24 Stunden. Eine zurückgestellte Uhr sperrt nicht.
pub fn faellig(zuletzt: u64, jetzt: u64) -> bool {
    jetzt < zuletzt || jetzt - zuletzt >= 86_400
}

/// „v2026.1229.205.38“ wird dieselbe Zahl wie die Dateiversion. Alles andere zählt nicht.
pub fn marke(s: &str) -> Option<u64> {
    let teile: Vec<&str> = s.strip_prefix('v')?.split('.').collect();
    if teile.len() != 4 {
        return None;
    }
    teile.iter().try_fold(0, |n, t| Some(n << 16 | u64::from(t.bytes().all(|b| b.is_ascii_digit()).then(|| t.parse::<u16>().ok())??)))
}

struct Griff(*mut core::ffi::c_void);
impl Drop for Griff {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}
fn offen(h: *mut core::ffi::c_void) -> Option<Griff> {
    (!h.is_null()).then(|| Griff(h))
}

/// Das Feld `tag_name` der neuesten Veröffentlichung. Jeder Fehler bleibt still.
pub fn fragen() -> Option<String> {
    unsafe {
        // GitHub verlangt einen User-Agent: nur der Programmname
        let s = offen(WinHttpOpen(w!("Lunox-Files"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 10_000, 10_000).ok()?;
        let c = offen(WinHttpConnect(s.0, w!("api.github.com"), 443, 0))?;
        let r = offen(WinHttpOpenRequest(c.0, w!("GET"), w!("/repos/LunoX-OS/files/releases/latest"), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let (mut stand, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&mut stand as *mut u32).cast()), &mut len, std::ptr::null_mut()).ok()?;
        if stand != 200 {
            return None;
        }
        let (mut alles, mut stueck) = (Vec::new(), [0u8; 8192]);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, stueck.as_mut_ptr().cast(), stueck.len() as u32, &mut n).ok()?;
            if n == 0 {
                break;
            }
            alles.extend_from_slice(&stueck[..n as usize]);
            if alles.len() > 1 << 20 {
                return None;
            }
        }
        serde_json::from_slice::<serde_json::Value>(&alles).ok()?.get("tag_name")?.as_str().map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marke_und_takt() {
        assert_eq!(marke("v2026.1229.205.38"), Some(2026 << 48 | 1229 << 32 | 205 << 16 | 38));
        for falsch in ["2026.1229.205.38", "v1.2.3", "v1.2.3.4.5", "v1.2.3.+4", "v1.2.3.70000", "v1.2..4", "vx"] {
            assert_eq!(marke(falsch), None, "{falsch}");
        }
        assert!(faellig(0, 90_000) && !faellig(90_000, 90_001) && faellig(90_000, 5));
    }
}
