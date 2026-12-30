//! Ziehen & Ablegen mit anderen Programmen (OLE).
//!
//! - Ziehen aus Flink: [`drag`] holt das Shell-Datenobjekt der Auswahl und startet `SHDoDragDrop`
//!   (Standard-Quelle mit Ziehbild). Ziel kann Explorer, Desktop, Mailprogramm … sein.
//! - Ablegen in Flink: [`DropTarget`] wird am Fenster angemeldet ([`register`]). Es fragt die App,
//!   welcher Ordner unter dem Mauszeiger liegt, und reicht alles an das Ablage-Objekt der Shell für
//!   genau diesen Ordner weiter. Damit gilt dasselbe wie im Explorer: Umschalt = Verschieben,
//!   Strg = Kopieren, Alt = Verknüpfung, gleiches Laufwerk = Verschieben, sonst Kopieren; auch
//!   "virtuelle" Dateien (Mail-Anhänge, Bilder aus dem Browser) und Konfliktdialoge funktionieren.
//!
//! Alle Rückrufe laufen im UI-Thread. Ein Panik-Fehler wird abgefangen (`E_UNEXPECTED`), damit er
//! nie über die COM-Grenze läuft.

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::core::{implement, Error, Ref, Result};
use windows::Win32::Foundation::{E_UNEXPECTED, HWND, POINT, POINTL};
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::{
    IDropSource, IDropTarget, IDropTarget_Impl, RegisterDragDrop, RevokeDragDrop, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{IDropTargetHelper, IShellItemArray, SHCreateShellItemArrayFromDataObject, SHDoDragDrop, CLSID_DragDropHelper, SIGDN_FILESYSPATH};

use crate::pidl::{self, Pidl};

/// Zieht die Einträge aus Flink heraus (blockiert, bis losgelassen wird). Liefert den Effekt des Ziels.
pub fn drag(hwnd: HWND, items: &[Pidl]) -> Result<DROPEFFECT> {
    let data: IDataObject = pidl::ui_object(Some(hwnd), items)?;
    unsafe { SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) }
}

/// Ablage-Objekt der Shell für einen Ordner (oder eine Datei wie .zip/.exe), angegeben als Parsing-Name.
pub fn shell_drop_target(hwnd: HWND, target: &str) -> Result<IDropTarget> {
    let p = Pidl::parse(target)?;
    if p.is_desktop() {
        let f = pidl::bind_folder(&p)?;
        return unsafe { f.CreateViewObject(hwnd) };
    }
    pidl::ui_object(Some(hwnd), std::slice::from_ref(&p))
}

/// Antwort der App auf "was liegt unter diesem Punkt?" (Bildschirmkoordinaten in Pixeln).
pub type HitTest = Box<dyn Fn(i32, i32) -> Option<String>>;
/// Meldet der App, welches Ziel gerade hervorgehoben werden soll (`None` = keins).
pub type HoverNotify = Box<dyn Fn(Option<String>)>;
/// Meldet vor dem Ablegen, was wohin verschoben werden soll (Ziel als Parsing-Name). Die Shell arbeitet
/// danach im Hintergrund weiter und fragt vielleicht noch nach; ob es geklappt hat, prüft die App selbst.
pub type MoveNotify = Box<dyn Fn(Vec<PathBuf>, String)>;

/// Dateipfade in einem Datenobjekt (virtuelle Einträge fehlen).
pub fn paths_of(data: &IDataObject) -> Result<Vec<PathBuf>> {
    unsafe {
        let items: IShellItemArray = SHCreateShellItemArrayFromDataObject(data)?;
        let mut out = Vec::new();
        for i in 0..items.GetCount()? {
            if let Ok(name) = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH) {
                out.extend(name.to_string().ok().map(PathBuf::from));
                windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
            }
        }
        Ok(out)
    }
}

struct State {
    data: Option<IDataObject>,
    cur: Option<(String, IDropTarget)>,
    /// Was gezogen wird, und ob mit der rechten Taste (dann fragt Windows beim Loslassen per Menü).
    quellen: Vec<PathBuf>,
    rechts: bool,
}

/// Liegt alles schon im Zielordner? Dann ist ein Loslassen dort ein Versehen.
fn schon_dort(quellen: &[PathBuf], ziel: &str) -> bool {
    let glatt = |s: &str| s.trim_end_matches('\\').to_lowercase();
    !quellen.is_empty() && quellen.iter().all(|q| q.parent().is_some_and(|p| glatt(&p.to_string_lossy()) == glatt(ziel)))
}

#[implement(IDropTarget)]
pub struct DropTarget {
    hwnd: HWND,
    hit: HitTest,
    hover: HoverNotify,
    moving: MoveNotify,
    helper: Option<IDropTargetHelper>,
    st: RefCell<State>,
}

fn guard<F: FnOnce() -> Result<()>>(f: F) -> Result<()> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(Error::from(E_UNEXPECTED)),
    }
}

impl DropTarget {
    pub fn new(hwnd: HWND, hit: HitTest, hover: HoverNotify, moving: MoveNotify) -> Self {
        let helper = unsafe { CoCreateInstance::<_, IDropTargetHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok() };
        Self { hwnd, hit, hover, moving, helper, st: RefCell::new(State { data: None, cur: None, quellen: Vec::new(), rechts: false }) }
    }

    /// Ziel unter dem Punkt bestimmen; bei Wechsel altes verlassen und neues betreten.
    /// Gibt das aktuelle Shell-Ziel zurück und ob es gerade neu betreten wurde.
    fn retarget(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, allowed: DROPEFFECT) -> (Option<IDropTarget>, DROPEFFECT) {
        // Im selben Ordner losgelassen: nichts tun, auch nichts anzeigen. Strg (Kopie), Alt (Verknüpfung)
        // und die rechte Taste (Menü) bleiben wie in Windows. 0x8 = MK_CONTROL, 0x20 = MK_ALT.
        let want = (self.hit)(pt.x, pt.y).filter(|w| {
            let st = self.st.borrow();
            st.rechts || keys.0 & (0x8 | 0x20) != 0 || !schon_dort(&st.quellen, w)
        });
        let (data, cur) = {
            let st = self.st.borrow();
            (st.data.clone(), st.cur.clone())
        };
        let same = match (&cur, &want) {
            (Some((a, _)), Some(b)) => a.eq_ignore_ascii_case(b),
            (None, None) => true,
            _ => false,
        };
        if same {
            if let Some((_, t)) = cur {
                let mut eff = allowed;
                if unsafe { t.DragOver(keys, *pt, &mut eff) }.is_err() {
                    eff = DROPEFFECT_NONE;
                }
                return (Some(t), eff);
            }
            return (None, DROPEFFECT_NONE);
        }
        // Wechsel
        if let Some((_, old)) = cur {
            let _ = unsafe { old.DragLeave() };
        }
        self.st.borrow_mut().cur = None;
        (self.hover)(want.clone());
        let (Some(name), Some(data)) = (want, data) else { return (None, DROPEFFECT_NONE) };
        let Ok(t) = shell_drop_target(self.hwnd, &name) else { return (None, DROPEFFECT_NONE) };
        let mut eff = allowed;
        if unsafe { t.DragEnter(&data, keys, *pt, &mut eff) }.is_err() {
            eff = DROPEFFECT_NONE;
        }
        self.st.borrow_mut().cur = Some((name, t.clone()));
        (Some(t), eff)
    }

    fn leave_all(&self) {
        let cur = {
            let mut st = self.st.borrow_mut();
            st.data = None;
            st.cur.take()
        };
        if let Some((_, t)) = cur {
            let _ = unsafe { t.DragLeave() };
        }
        (self.hover)(None);
    }
}

#[allow(non_snake_case)]
// Die Zeiger-Parameter gibt die COM-Schnittstelle vor (windows-rs), OLE garantiert gültige Zeiger.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, pdataobj: Ref<IDataObject>, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        guard(|| {
            let data = pdataobj.ok()?.clone();
            let allowed = unsafe { pdweffect.as_ref().copied().unwrap_or(DROPEFFECT_NONE) };
            {
                let mut st = self.st.borrow_mut();
                st.data = Some(data.clone());
                st.cur = None;
                st.quellen = paths_of(&data).unwrap_or_default();
                st.rechts = grfkeystate.0 & 0x2 != 0; // MK_RBUTTON
            }
            let (_, eff) = self.retarget(grfkeystate, pt, allowed);
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = eff;
                }
                if let Some(h) = &self.helper {
                    let p = POINT { x: pt.x, y: pt.y };
                    let _ = h.DragEnter(self.hwnd, &data, &p, eff);
                }
            }
            Ok(())
        })
    }

    fn DragOver(&self, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        guard(|| {
            let allowed = unsafe { pdweffect.as_ref().copied().unwrap_or(DROPEFFECT_NONE) };
            let (_, eff) = self.retarget(grfkeystate, pt, allowed);
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = eff;
                }
                if let Some(h) = &self.helper {
                    let p = POINT { x: pt.x, y: pt.y };
                    let _ = h.DragOver(&p, eff);
                }
            }
            Ok(())
        })
    }

    fn DragLeave(&self) -> Result<()> {
        guard(|| {
            self.leave_all();
            if let Some(h) = &self.helper {
                let _ = unsafe { h.DragLeave() };
            }
            Ok(())
        })
    }

    fn Drop(&self, pdataobj: Ref<IDataObject>, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        guard(|| {
            let data = match pdataobj.ok() {
                Ok(d) => d.clone(),
                Err(e) => {
                    self.leave_all();
                    return Err(e);
                }
            };
            let allowed = unsafe { pdweffect.as_ref().copied().unwrap_or(DROPEFFECT_NONE) };
            self.st.borrow_mut().data = Some(data.clone());
            let (t, mut eff) = self.retarget(grfkeystate, pt, allowed);
            let target = self.st.borrow().cur.as_ref().map(|(n, _)| n.clone());
            // Ziel herausnehmen, damit leave_all es nicht noch einmal verlässt
            self.st.borrow_mut().cur = None;
            if let Some(t) = t {
                if eff != DROPEFFECT_NONE {
                    if let (true, Some(target), Ok(paths)) = (eff.contains(DROPEFFECT_MOVE), target, paths_of(&data)) {
                        (self.moving)(paths, target);
                    }
                    // Der in DragOver gewählte Effekt (Standard: Verschieben/Kopieren je nach Laufwerk) gilt
                    // auch beim Ablegen; alle Effekte freizugeben ließ die Shell bei mehreren Dateien
                    // Verknüpfungen anlegen.
                    ABLEGEN.fetch_add(1, Ordering::Relaxed);
                    let ging = unsafe { t.Drop(&data, grfkeystate, *pt, &mut eff) };
                    ABLEGEN.fetch_sub(1, Ordering::Relaxed);
                    if ging.is_err() {
                        eff = DROPEFFECT_NONE;
                    }
                } else {
                    let _ = unsafe { t.DragLeave() };
                }
            }
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = eff;
                }
                if let Some(h) = &self.helper {
                    let p = POINT { x: pt.x, y: pt.y };
                    let _ = h.Drop(&data, &p, eff);
                }
            }
            self.leave_all();
            Ok(())
        })
    }
}

static ABLEGEN: AtomicUsize = AtomicUsize::new(0);

/// Kopiert oder verschiebt Windows gerade etwas, das hier abgelegt wurde? `Drop` kehrt erst danach zurück,
/// verarbeitet dabei aber weiter Fensternachrichten, auch "Schließen" und "Beenden".
pub fn legt_ab() -> bool {
    ABLEGEN.load(Ordering::Relaxed) > 0
}

/// Meldet das Ablage-Ziel am Fenster an. Vorher muss im UI-Thread `OleInitialize` gelaufen sein,
/// und das Fenster darf kein anderes Ziel haben (winit: `with_drag_and_drop(false)`).
pub fn register(hwnd: HWND, hit: HitTest, hover: HoverNotify, moving: MoveNotify) -> Result<()> {
    let t: IDropTarget = DropTarget::new(hwnd, hit, hover, moving).into();
    unsafe {
        let _ = RevokeDragDrop(hwnd);
        RegisterDragDrop(hwnd, &t)
    }
}

/// Abmelden (beim Schließen).
pub fn unregister(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    /// Beim Ablegen mit Verschieben meldet das Ziel Quelle und Zielordner, und die Shell verschiebt wirklich.
    #[test]
    fn im_selben_ordner_passiert_nichts() {
        let q = vec![PathBuf::from(r"C:\Daten\a.pdf")];
        assert!(schon_dort(&q, r"c:\daten"));
        assert!(schon_dort(&[PathBuf::from(r"C:\a.txt")], r"C:\"));
        assert!(!schon_dort(&q, r"C:\Daten\Unterordner"));
        assert!(!schon_dort(&q, r"C:\"));
        assert!(!schon_dort(&[], r"C:\Daten"));
    }

    #[test]
    fn drop_reports_move() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let base = std::env::temp_dir().join(format!("lunox-dnd-{}", std::process::id()));
        let (from, dest) = (base.join("bunt"), base.join("ziel"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        let got = Rc::new(RefCell::new(Vec::new()));
        let (g, d) = (got.clone(), dest.to_string_lossy().into_owned());
        let t: IDropTarget = DropTarget::new(
            HWND::default(),
            Box::new(move |_, _| Some(d.clone())),
            Box::new(|_| {}),
            Box::new(move |p, t| g.borrow_mut().push((p, t))),
        )
        .into();
        let data: IDataObject = pidl::ui_object(None, &[Pidl::from_path(&from).unwrap()]).unwrap();
        let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        let (pt, keys) = (POINTL { x: 1, y: 1 }, MODIFIERKEYS_FLAGS(1));
        unsafe {
            let mut e = allowed;
            t.DragEnter(&data, keys, pt, &mut e).unwrap();
            e = allowed;
            t.DragOver(keys, pt, &mut e).unwrap();
            assert_eq!(e, DROPEFFECT_MOVE);
            e = allowed;
            t.Drop(&data, MODIFIERKEYS_FLAGS(0), pt, &mut e).unwrap();
        }
        let start = std::time::Instant::now();
        while !dest.join("bunt").is_dir() && start.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let moved = dest.join("bunt").is_dir() && !from.exists();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(*got.borrow(), vec![(vec![from], dest.to_string_lossy().into_owned())]);
        assert!(moved);
    }
}
