//! Ortszeit für `date:`-Filter. "heute" beginnt um Mitternacht Ortszeit, Dateizeiten sind UTC.

use crate::query::Clock;

/// Echte Uhr und Zeitzone des Rechners (Sommerzeit inklusive).
pub struct SystemClock;

#[cfg(windows)]
impl Clock for SystemClock {
    fn today(&self) -> (i32, u32, u32) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (t.wYear as i32, t.wMonth as u32, t.wDay as u32)
    }

    fn local_midnight(&self, y: i32, m: u32, d: u32) -> i64 {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
        let fallback = crate::query::days_from_civil(y, m, d) * 86_400;
        if !(1601..=30_827).contains(&y) {
            return fallback;
        }
        let local = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, ..Default::default() };
        let mut utc = SYSTEMTIME::default();
        let mut ft = FILETIME::default();
        unsafe {
            if TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).is_err()
                || SystemTimeToFileTime(&utc, &mut ft).is_err()
            {
                return fallback;
            }
        }
        let v = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
        flink_core::model::filetime_to_unix(v)
    }
}

#[cfg(not(windows))]
impl Clock for SystemClock {
    fn today(&self) -> (i32, u32, u32) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        crate::query::civil_from_days(secs.div_euclid(86_400))
    }

    fn local_midnight(&self, y: i32, m: u32, d: u32) -> i64 {
        crate::query::days_from_civil(y, m, d) * 86_400
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn local_midnight_is_near_utc_midnight() {
        let c = SystemClock;
        let (y, m, d) = c.today();
        let utc = crate::query::days_from_civil(y, m, d) * 86_400;
        let local = c.local_midnight(y, m, d);
        assert!((local - utc).abs() <= 14 * 3600, "Zeitzonen liegen zwischen -12 und +14 Stunden");
    }
}
