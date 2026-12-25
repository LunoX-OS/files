//! Kleine Helfer für die Registry unter HKEY_CURRENT_USER (Paket 8). Nur der eigene Benutzer, nie HKLM.

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE,
};

use crate::pidl::wide;

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(path: &str, write: bool) -> Option<Key> {
    let w = wide(path);
    let mut h = HKEY::default();
    let access = if write { KEY_READ | KEY_WRITE } else { KEY_READ };
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()), None, access, &mut h) };
    (r == ERROR_SUCCESS).then_some(Key(h))
}

fn create(path: &str) -> Result<Key, String> {
    let w = wide(path);
    let mut h = HKEY::default();
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut h,
            None,
        )
    };
    if r == ERROR_SUCCESS {
        Ok(Key(h))
    } else {
        Err(format!("Registry-Schlüssel {path} nicht anlegbar (Fehler {})", r.0))
    }
}

/// Gibt es den Schlüssel HKCU\`path`?
pub fn exists(path: &str) -> bool {
    open(path, false).is_some()
}

/// Liest einen Text-Wert (`name` leer = Standardwert). `None`, wenn Schlüssel oder Wert fehlen.
pub fn get_sz(path: &str, name: &str) -> Option<String> {
    let k = open(path, false)?;
    let n = wide(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut len = 0u32;
    let r = unsafe { RegQueryValueExW(k.0, PCWSTR(n.as_ptr()), None, Some(&mut ty), None, Some(&mut len)) };
    if r != ERROR_SUCCESS || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        return None;
    }
    let mut buf = vec![0u8; len as usize + 2];
    let mut len2 = len;
    let r = unsafe { RegQueryValueExW(k.0, PCWSTR(n.as_ptr()), None, None, Some(buf.as_mut_ptr()), Some(&mut len2)) };
    if r != ERROR_SUCCESS {
        return None;
    }
    let units: Vec<u16> = buf[..len2 as usize].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

/// Schreibt einen Text-Wert (legt den Schlüssel bei Bedarf an).
pub fn set_sz(path: &str, name: &str, value: &str) -> Result<(), String> {
    let k = create(path)?;
    let n = wide(name);
    let v = wide(value);
    let bytes: Vec<u8> = v.iter().flat_map(|u| u.to_le_bytes()).collect();
    let r = unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_SZ, Some(&bytes)) };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("Wert {name} in {path} nicht schreibbar (Fehler {})", r.0))
    }
}

pub fn set_dword(path: &str, name: &str, value: u32) -> Result<(), String> {
    let k = create(path)?;
    let n = wide(name);
    let r = unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_DWORD, Some(&value.to_le_bytes())) };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("Wert {name} in {path} nicht schreibbar (Fehler {})", r.0))
    }
}

/// Löscht einen Wert; fehlt er schon, ist das kein Fehler.
pub fn delete_value(path: &str, name: &str) {
    if let Some(k) = open(path, true) {
        let n = wide(name);
        unsafe {
            let _ = RegDeleteValueW(k.0, PCWSTR(n.as_ptr()));
        }
    }
}

/// Löscht einen Schlüssel samt Inhalt; fehlt er schon, ist das kein Fehler.
pub fn delete_tree(path: &str) {
    let w = wide(path);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
    }
}

/// Löscht einen Schlüssel nur, wenn er leer ist (keine Unterschlüssel). `true` = gelöscht.
pub fn delete_if_empty(path: &str) -> bool {
    if let Some(k) = open(path, false) {
        // Werte zählen: ein Schlüssel mit Werten bleibt stehen
        let mut ty = REG_VALUE_TYPE::default();
        let mut len = 0u32;
        let has_default =
            unsafe { RegQueryValueExW(k.0, PCWSTR::null(), None, Some(&mut ty), None, Some(&mut len)) } == ERROR_SUCCESS;
        let mut subkeys = 0u32;
        let mut values = 0u32;
        unsafe {
            let _ = windows::Win32::System::Registry::RegQueryInfoKeyW(
                k.0,
                None,
                None,
                None,
                Some(&mut subkeys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            );
        }
        drop(k);
        if has_default || subkeys > 0 || values > 0 {
            return false;
        }
    } else {
        return false;
    }
    let w = wide(path);
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr())) == ERROR_SUCCESS }
}
