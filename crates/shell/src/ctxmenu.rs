//! Echtes Windows-Rechtsklickmenü (`IContextMenu`/`2`/`3`): zeigt dieselben Einträge wie der Explorer,
//! auch die von Fremdprogrammen (7-Zip, VS Code, Virenscanner …).
//!
//! Ablauf: [`show`] baut das Menü, setzt eigene schnelle Einträge davor, zeigt es mit `TrackPopupMenuEx`
//! und führt den gewählten Shell-Befehl aus – außer die App will ihn selbst erledigen (`intercept`).
//! Während das Menü offen ist, muss das Besitzer-Fenster `WM_INITMENUPOPUP`, `WM_DRAWITEM`,
//! `WM_MEASUREITEM` und `WM_MENUCHAR` an [`handle_menu_msg`] weiterreichen (Untermenüs wie
//! "Senden an" / "Öffnen mit" / "Neu" werden erst dann gefüllt und gezeichnet).
//!
//! Grenze: Fremd-Erweiterungen laufen im eigenen Prozess. Fehler (HRESULT) werden abgefangen,
//! ein echter Absturz in einer fremden DLL lässt sich in Rust nicht abfangen.

use std::cell::RefCell;
use std::path::Path;

use windows::core::{Interface, Result, PCSTR, PCWSTR, PSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    IContextMenu, IContextMenu2, IContextMenu3, CMF_CANRENAME, CMF_EXPLORE, CMF_EXTENDEDVERBS, CMF_NORMAL,
    CMIC_MASK_CONTROL_DOWN, CMIC_MASK_PTINVOKE, CMIC_MASK_SHIFT_DOWN, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX,
    GCS_VERBW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DeleteMenu, DestroyMenu, GetMenuItemCount, GetMenuStringW, InsertMenuW, MF_BYCOMMAND, PostMessageW, SetForegroundWindow,
    TrackPopupMenuEx, HMENU, MF_BYPOSITION, MF_GRAYED, MF_SEPARATOR, MF_STRING, SW_SHOWNORMAL, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR, WM_NULL,
};

use crate::pidl::{self, wide, wide_path, Pidl};

const CMIC_MASK_UNICODE: u32 = 0x0000_4000;
/// Eigene Einträge: IDs 1 ..= `OWN_LAST`.
pub const OWN_LAST: u32 = 0xFF;
const SHELL_FIRST: u32 = 0x100;
const SHELL_LAST: u32 = 0x7FFF;

/// Wofür das Menü ist.
pub enum Target<'a> {
    /// Ausgewählte Einträge (alle im selben Ordner oder beliebig verteilt).
    Items(&'a [Pidl]),
    /// Freie Fläche eines Ordners ("Neu", "Einfügen", "Eigenschaften" …).
    Background(&'a Pidl),
}

/// Eigener Eintrag oben im Menü. `None` in der Liste = Trennlinie.
#[derive(Clone, Debug)]
pub struct OwnItem {
    pub id: u32,
    pub text: String,
    pub enabled: bool,
    /// Weglassen, wenn die Shell einen gleichnamigen Eintrag liefert (z. B. "In Terminal öffnen").
    pub dedupe: bool,
}

impl OwnItem {
    pub fn new(id: u32, text: impl Into<String>) -> Self {
        Self { id, text: text.into(), enabled: true, dedupe: false }
    }

    pub fn dedupe(mut self) -> Self {
        self.dedupe = true;
        self
    }
}

/// Menütext ohne Tastenkürzel-Teil und ohne "&", klein geschrieben – zum Vergleichen.
fn norm(text: &str) -> String {
    text.split('\t').next().unwrap_or("").replace('&', "").trim().to_lowercase()
}

/// Entfernt eigene Einträge mit `dedupe`, die die Shell (ab Position `from`) schon anbietet.
fn drop_duplicates(hmenu: HMENU, from: u32, own: &[Option<OwnItem>]) {
    let count = unsafe { GetMenuItemCount(Some(hmenu)) }.max(0) as u32;
    let mut shell = Vec::new();
    for i in from..count {
        let mut buf = [0u16; 260];
        let n = unsafe { GetMenuStringW(hmenu, i, Some(&mut buf), MF_BYPOSITION) };
        if n > 0 {
            shell.push(norm(&String::from_utf16_lossy(&buf[..n as usize])));
        }
    }
    for it in own.iter().flatten().filter(|it| it.dedupe) {
        if shell.contains(&norm(&it.text)) {
            unsafe {
                let _ = DeleteMenu(hmenu, it.id, MF_BYCOMMAND);
            }
        }
    }
}

/// Ergebnis von [`show`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Nichts gewählt.
    Cancel,
    /// Eigener Eintrag mit dieser ID.
    Own(u32),
    /// Shell-Befehl, den die App selbst erledigen will (nicht ausgeführt). Enthält das Verb, z. B. "rename".
    Verb(String),
    /// Shell-Befehl wurde ausgeführt (Verb, falls bekannt, sonst leer).
    Invoked(String),
}

/// Optionen für [`show`].
pub struct Options<'a> {
    /// Fenster, dem das Menü gehört (muss die Menü-Nachrichten an [`handle_menu_msg`] geben).
    pub hwnd: HWND,
    /// Bildschirmposition in Pixeln.
    pub x: i32,
    pub y: i32,
    /// Umschalt gedrückt: erweiterte Einträge ("Als Pfad kopieren", "Mit anderem Benutzer ausführen" …).
    pub extended: bool,
    /// Ordner, der als Arbeitsverzeichnis für Befehle dient.
    pub dir: Option<&'a Path>,
    pub ctrl: bool,
    pub shift: bool,
    /// "Umbenennen" anbieten. Ohne Liste, die den Namen bearbeiten kann, meldet die Shell "Nicht implementiert".
    pub umbenennen: bool,
}

thread_local! {
    static ACTIVE: RefCell<Option<(Option<IContextMenu2>, Option<IContextMenu3>)>> = const { RefCell::new(None) };
}

struct MenuGuard(HMENU);
impl Drop for MenuGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

struct ActiveGuard;
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.with(|a| *a.borrow_mut() = None);
    }
}

/// Baut das Shell-Kontextmenü-Objekt.
pub fn build(hwnd: HWND, target: &Target) -> Result<IContextMenu> {
    match target {
        Target::Items(items) => pidl::ui_object::<IContextMenu>(Some(hwnd), items),
        Target::Background(folder) => {
            let f = pidl::bind_folder(folder)?;
            unsafe { f.CreateViewObject::<IContextMenu>(hwnd) }
        }
    }
}

/// Liest das Verb (sprachneutraler Befehlsname, z. B. "open", "rename", "delete") eines Shell-Eintrags.
fn verb_of(cm: &IContextMenu, offset: u32) -> Option<String> {
    let mut buf = [0u16; 260];
    unsafe {
        cm.GetCommandString(offset as usize, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), buf.len() as u32).ok()?;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    let s = String::from_utf16_lossy(&buf[..n]);
    (!s.is_empty()).then_some(s)
}

fn insert_own(hmenu: HMENU, own: &[Option<OwnItem>]) -> u32 {
    insert_own_at(hmenu, 0, own)
}

/// Fügt eigene Einträge ab Position `start` ein und gibt die Position danach zurück.
fn insert_own_at(hmenu: HMENU, start: u32, own: &[Option<OwnItem>]) -> u32 {
    let mut pos = start;
    for e in own {
        unsafe {
            match e {
                Some(it) => {
                    let w = wide(&it.text);
                    let mut flags = MF_BYPOSITION | MF_STRING;
                    if !it.enabled {
                        flags |= MF_GRAYED;
                    }
                    if InsertMenuW(hmenu, pos, flags, it.id.min(OWN_LAST) as usize, PCWSTR(w.as_ptr())).is_err() {
                        continue;
                    }
                }
                None => {
                    if InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null()).is_err() {
                        continue;
                    }
                }
            }
        }
        pos += 1;
    }
    pos
}

/// Zeigt das Menü und führt die Wahl aus (siehe [`Choice`]).
///
/// `intercept(verb)` entscheidet, ob die App einen Shell-Befehl selbst übernimmt (z. B. "rename",
/// "open" bei Ordnern). Schlägt das Shell-Menü fehl, erscheinen die eigenen Einträge und dahinter
/// `fallback` (Ersatz für die wichtigsten Shell-Einträge, z. B. "Öffnen mit", "Eigenschaften").
/// Muss im UI-Thread laufen (Nachrichtenschleife), **nicht** innerhalb einer anderen modalen Schleife.
pub fn show(
    target: &Target,
    own: &[Option<OwnItem>],
    fallback: &[Option<OwnItem>],
    opt: &Options,
    intercept: &dyn Fn(&str) -> bool,
) -> Result<Choice> {
    let cm = build(opt.hwnd, target).ok();
    let hmenu = unsafe { CreatePopupMenu()? };
    let _mg = MenuGuard(hmenu);
    let mut pos = insert_own(hmenu, own);
    let mut shell_ok = false;
    if let Some(cm) = &cm {
        if pos > 0 {
            unsafe {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            pos += 1;
        }
        let mut flags = CMF_NORMAL | CMF_EXPLORE;
        if opt.umbenennen {
            flags |= CMF_CANRENAME;
        }
        if opt.extended {
            flags |= CMF_EXTENDEDVERBS;
        }
        let hr = unsafe { cm.QueryContextMenu(hmenu, pos, SHELL_FIRST, SHELL_LAST, flags) };
        shell_ok = hr.is_ok();
        if shell_ok {
            drop_duplicates(hmenu, pos, own);
        }
    }
    if !shell_ok && !fallback.is_empty() {
        let end = unsafe { GetMenuItemCount(Some(hmenu)) }.max(0) as u32;
        let mut extra = vec![None];
        extra.extend_from_slice(fallback);
        insert_own_at(hmenu, end, &extra);
    }
    trim_separators(hmenu);
    if unsafe { GetMenuItemCount(Some(hmenu)) } <= 0 {
        return Ok(Choice::Cancel);
    }

    let _ag = ActiveGuard;
    if let (true, Some(cm)) = (shell_ok, &cm) {
        let c2 = cm.cast::<IContextMenu2>().ok();
        let c3 = cm.cast::<IContextMenu3>().ok();
        ACTIVE.with(|a| *a.borrow_mut() = Some((c2, c3)));
    }
    let cmd = unsafe {
        let _ = SetForegroundWindow(opt.hwnd);
        let r = TrackPopupMenuEx(hmenu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, opt.x, opt.y, opt.hwnd, None);
        let _ = PostMessageW(Some(opt.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        r.0 as u32
    };
    if cmd == 0 {
        return Ok(Choice::Cancel);
    }
    if cmd < SHELL_FIRST {
        return Ok(Choice::Own(cmd));
    }
    let Some(cm) = cm.filter(|_| shell_ok) else { return Ok(Choice::Cancel) };
    let off = cmd - SHELL_FIRST;
    let verb = verb_of(&cm, off).unwrap_or_default();
    if !verb.is_empty() && intercept(&verb) {
        return Ok(Choice::Verb(verb));
    }
    invoke_offset(&cm, off, opt)?;
    Ok(Choice::Invoked(verb))
}

/// Entfernt doppelte Trennlinien sowie Trennlinien am Anfang/Ende (manche Erweiterungen setzen zu viele).
fn trim_separators(hmenu: HMENU) {
    use windows::Win32::UI::WindowsAndMessaging::{DeleteMenu, GetMenuItemInfoW, MENUITEMINFOW, MFT_SEPARATOR, MIIM_FTYPE};
    unsafe {
        let is_sep = |i: i32| -> bool {
            let mut mi = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, ..Default::default() };
            GetMenuItemInfoW(hmenu, i as u32, true, &mut mi).is_ok() && (mi.fType.0 & MFT_SEPARATOR.0) != 0
        };
        let mut i = 0;
        let mut prev_sep = true;
        while i < GetMenuItemCount(Some(hmenu)) {
            let s = is_sep(i);
            if s && prev_sep {
                let _ = DeleteMenu(hmenu, i as u32, MF_BYPOSITION);
                continue;
            }
            prev_sep = s;
            i += 1;
        }
        let n = GetMenuItemCount(Some(hmenu));
        if n > 0 && is_sep(n - 1) {
            let _ = DeleteMenu(hmenu, (n - 1) as u32, MF_BYPOSITION);
        }
    }
}

fn invoke_offset(cm: &IContextMenu, off: u32, opt: &Options) -> Result<()> {
    let dir = opt.dir.map(wide_path);
    let mut mask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE;
    if opt.ctrl {
        mask |= CMIC_MASK_CONTROL_DOWN;
    }
    if opt.shift {
        mask |= CMIC_MASK_SHIFT_DOWN;
    }
    let info = CMINVOKECOMMANDINFOEX {
        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: mask,
        hwnd: opt.hwnd,
        lpVerb: PCSTR(off as usize as *const u8),
        lpVerbW: PCWSTR(off as usize as *const u16),
        lpDirectoryW: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: POINT { x: opt.x, y: opt.y },
        ..Default::default()
    };
    unsafe { cm.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) }
}

/// Führt ein Verb ohne sichtbares Menü aus (z. B. "eject", "properties", "undelete", "empty").
pub fn invoke_verb(hwnd: HWND, target: &Target, verb: &str) -> Result<()> {
    let cm = build(hwnd, target)?;
    let hmenu = unsafe { CreatePopupMenu()? };
    let _mg = MenuGuard(hmenu);
    unsafe {
        cm.QueryContextMenu(hmenu, 0, SHELL_FIRST, SHELL_LAST, CMF_NORMAL | CMF_EXPLORE).ok()?;
    }
    let a: Vec<u8> = verb.bytes().chain(std::iter::once(0)).collect();
    let w = wide(verb);
    let info = CMINVOKECOMMANDINFOEX {
        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: CMIC_MASK_UNICODE,
        hwnd,
        lpVerb: PCSTR(a.as_ptr()),
        lpVerbW: PCWSTR(w.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { cm.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) }
}

/// Alle Verben eines Menüs (für Tests und Fehlersuche): (Text ohne &, Verb).
pub fn list_entries(hwnd: HWND, target: &Target, extended: bool) -> Result<Vec<(String, String)>> {
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuItemID, GetMenuStringW};
    let cm = build(hwnd, target)?;
    let hmenu = unsafe { CreatePopupMenu()? };
    let _mg = MenuGuard(hmenu);
    let mut flags = CMF_NORMAL | CMF_EXPLORE | CMF_CANRENAME;
    if extended {
        flags |= CMF_EXTENDEDVERBS;
    }
    unsafe {
        cm.QueryContextMenu(hmenu, 0, SHELL_FIRST, SHELL_LAST, flags).ok()?;
    }
    let mut out = Vec::new();
    let n = unsafe { GetMenuItemCount(Some(hmenu)) };
    for i in 0..n.max(0) {
        let id = unsafe { GetMenuItemID(hmenu, i) };
        let mut buf = [0u16; 260];
        let len = unsafe { GetMenuStringW(hmenu, i as u32, Some(&mut buf), MF_BYPOSITION) };
        let text = String::from_utf16_lossy(&buf[..len.max(0) as usize]).replace('&', "");
        if text.is_empty() {
            continue;
        }
        let verb = if id != u32::MAX && id >= SHELL_FIRST { verb_of(&cm, id - SHELL_FIRST).unwrap_or_default() } else { String::new() };
        out.push((text, verb));
    }
    Ok(out)
}

/// Menü-Nachrichten an das offene Shell-Menü weitergeben. `Some(ergebnis)` = erledigt.
/// Im Fensterprozedur-Haken aufrufen, solange ein Menü offen ist (sonst ohne Wirkung).
pub fn handle_menu_msg(msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    // WM_DRAWITEM/WM_MEASUREITEM nur für Menüs (wParam = 0), nicht für Steuerelemente
    if matches!(msg, WM_DRAWITEM | WM_MEASUREITEM) && wparam.0 != 0 {
        return None;
    }
    // Schnittstellen herauskopieren: keine Ausleihe halten, während die Erweiterung arbeitet
    let (c2, c3) = ACTIVE.with(|a| a.borrow().clone())?;
    unsafe {
        if let Some(c3) = c3 {
            let mut r = LRESULT(0);
            if c3.HandleMenuMsg2(msg, wparam, lparam, Some(&mut r)).is_ok() {
                return Some(r);
            }
        }
        if msg != WM_MENUCHAR {
            if let Some(c2) = c2 {
                if c2.HandleMenuMsg(msg, wparam, lparam).is_ok() {
                    return Some(LRESULT(if msg == WM_INITMENUPOPUP { 0 } else { 1 }));
                }
            }
        }
    }
    None
}

/// Ist gerade ein Shell-Menü offen?
pub fn is_open() -> bool {
    ACTIVE.with(|a| a.borrow().is_some())
}
