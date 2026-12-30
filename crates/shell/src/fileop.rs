//! Kopieren, Verschieben, Löschen über `IFileOperation` (Windows-eigen): Papierkorb, Konfliktdialog,
//! im Hintergrund mit Fortschritt, Pause und Abbrechen.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use windows::core::{implement, Error, Ref, Result, HRESULT, PCWSTR};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CoInitializeEx, CoUninitialize, IBindCtx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
    IShellItem, SHCreateItemFromParsingName, FILEOPERATION_FLAGS, FOFX_RECYCLEONDELETE,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_RENAMEONCOLLISION,
    FOF_SILENT, FOF_WANTNUKEWARNING, SIGDN_FILESYSPATH,
};

/// Art der Operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Copy,
    Move,
    /// In den Papierkorb.
    Recycle,
    /// Endgültig löschen (nur auf ausdrücklichen Wunsch).
    DeletePermanent,
}

/// Ein Auftrag. `dest` ist der Zielordner (bei Copy/Move nötig).
#[derive(Clone, Debug)]
pub struct Job {
    pub kind: Kind,
    pub sources: Vec<PathBuf>,
    pub dest: Option<PathBuf>,
    /// `true`: keine Rückfrage- und Fehlerdialoge, Konflikte werden automatisch umbenannt (für Tests/Skripte).
    /// `false` (Standard in der App): Windows-Konfliktdialog erscheint.
    pub quiet: bool,
    /// Fenster-Handle (HWND) als Besitzer für Windows-Dialoge.
    pub owner: Option<isize>,
    /// Nur für Tests, zusammen mit `quiet`: Ordner zusammenführen und ersetzen statt umzubenennen.
    #[doc(hidden)]
    pub merge: bool,
}

impl Job {
    pub fn copy(sources: Vec<PathBuf>, dest: PathBuf) -> Self {
        Self { kind: Kind::Copy, sources, dest: Some(dest), quiet: false, owner: None, merge: false }
    }
    pub fn mv(sources: Vec<PathBuf>, dest: PathBuf) -> Self {
        Self { kind: Kind::Move, sources, dest: Some(dest), quiet: false, owner: None, merge: false }
    }
    pub fn recycle(sources: Vec<PathBuf>) -> Self {
        Self { kind: Kind::Recycle, sources, dest: None, quiet: false, owner: None, merge: false }
    }
    pub fn delete_permanent(sources: Vec<PathBuf>) -> Self {
        Self { kind: Kind::DeletePermanent, sources, dest: None, quiet: false, owner: None, merge: false }
    }
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
    pub fn owner(mut self, hwnd: isize) -> Self {
        self.owner = Some(hwnd);
        self
    }
}

/// Ergebnis eines Auftrags.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Vom Benutzer abgebrochen (ganz oder teilweise).
    pub aborted: bool,
    /// Quelle → von Windows gemeldetes Ziel, für Rückgängig bei Copy/Move. Nur was sich gefahrlos
    /// zurücknehmen lässt: Zusammengeführte Ordner und überschriebene Kopien fehlen.
    pub pairs: Vec<(PathBuf, PathBuf)>,
    /// Mindestens ein Eintrag ist nicht im Papierkorb gelandet, sondern ganz weg.
    pub endgueltig: bool,
}

/// Steuerung und Fortschritt eines laufenden Auftrags (zwischen App und Hintergrund-Thread geteilt).
#[derive(Default)]
pub struct Control {
    cancel: AtomicBool,
    paused: Mutex<bool>,
    cv: Condvar,
    done: AtomicU32,
    total: AtomicU32,
}

impl Control {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cv.notify_all();
    }
    pub fn pause(&self) {
        *self.paused.lock().unwrap() = true;
    }
    pub fn resume(&self) {
        *self.paused.lock().unwrap() = false;
        self.cv.notify_all();
    }
    pub fn is_paused(&self) -> bool {
        *self.paused.lock().unwrap()
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    /// (erledigt, gesamt) in Windows-Arbeitseinheiten; Anteil = erledigt / gesamt.
    pub fn progress(&self) -> (u32, u32) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }
    /// 0.0 … 1.0
    pub fn fraction(&self) -> f32 {
        let (d, t) = self.progress();
        if t == 0 { 0.0 } else { (d as f32 / t as f32).min(1.0) }
    }

    /// Hält an, solange pausiert; bricht mit E_ABORT ab, wenn abgebrochen.
    fn gate(&self) -> Result<()> {
        let mut p = self.paused.lock().unwrap();
        while *p && !self.is_cancelled() {
            p = self.cv.wait(p).unwrap();
        }
        if self.is_cancelled() {
            Err(Error::from(E_ABORT))
        } else {
            Ok(())
        }
    }
}

#[implement(IFileOperationProgressSink)]
struct Sink {
    ctrl: Arc<Control>,
    done: Done,
    endgueltig: Arc<AtomicBool>,
}

/// (Quelle, neuer Eintrag), wie Windows sie nach jedem Kopieren oder Verschieben meldet.
type Done = Arc<Mutex<Vec<(PathBuf, PathBuf)>>>;

impl Sink {
    fn merke(&self, hr: HRESULT, item: Ref<IShellItem>, new: Ref<IShellItem>) {
        if let (true, Ok(i), Ok(n)) = (hr.is_ok(), item.ok(), new.ok()) {
            if let (Some(a), Some(b)) = (item_path(i), item_path(n)) {
                self.done.lock().unwrap().push((a, b));
            }
        }
    }
}

fn item_path(i: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = i.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Aus den gemeldeten Einträgen die, die man gefahrlos zurücknehmen kann. Gezählt werden nur die Aufträge
/// selbst, nicht deren Inhalt. Stand am gemeldeten Ziel vorher schon etwas (`vorher`), wurde ein Ordner
/// zusammengeführt oder eine Datei ersetzt: Zurücknehmen träfe dann Altes. Verglichen wird am Ziel nur der
/// Name, denn Windows schreibt den Ordner davor manchmal anders (kurze Namen).
fn ruecknehmbar(kind: Kind, sources: &[PathBuf], vorher: &[PathBuf], done: Vec<(PathBuf, PathBuf)>) -> Vec<(PathBuf, PathBuf)> {
    done.into_iter()
        .filter(|(from, to)| {
            let ersetzt = vorher.iter().any(|v| v.file_name().zip(to.file_name()).is_some_and(|(a, b)| same(Path::new(a), Path::new(b))));
            sources.iter().any(|s| same(s, from)) && (!ersetzt || (kind == Kind::Move && !to.is_dir())) && (kind != Kind::Move || !from.exists())
        })
        .collect()
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _hr: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _f: u32, _i: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        self.ctrl.gate()
    }
    fn PostRenameItem(&self, _f: u32, _i: Ref<IShellItem>, _n: &PCWSTR, _hr: HRESULT, _new: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        self.ctrl.gate()
    }
    fn PostMoveItem(&self, _f: u32, item: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.merke(hr, item, new);
        Ok(())
    }
    fn PreCopyItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        self.ctrl.gate()
    }
    fn PostCopyItem(&self, _f: u32, item: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.merke(hr, item, new);
        Ok(())
    }
    fn PreDeleteItem(&self, _f: u32, _i: Ref<IShellItem>) -> Result<()> {
        self.ctrl.gate()
    }
    fn PostDeleteItem(&self, _f: u32, item: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        // Im Papierkorb gibt es einen neuen Eintrag. Ohne ihn zählt nur, was wirklich fort ist
        // (nach "Nein" meldet Windows unter Umständen auch Erfolg).
        if hr.is_ok() && new.ok().is_err() && item.ok().ok().and_then(item_path).is_some_and(|p| p.symlink_metadata().is_err()) {
            self.endgueltig.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
    fn PreNewItem(&self, _f: u32, _d: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        self.ctrl.gate()
    }
    fn PostNewItem(&self, _f: u32, _d: Ref<IShellItem>, _n: &PCWSTR, _t: &PCWSTR, _a: u32, _hr: HRESULT, _new: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, total: u32, sofar: u32) -> Result<()> {
        self.ctrl.total.store(total, Ordering::Relaxed);
        self.ctrl.done.store(sofar, Ordering::Relaxed);
        self.ctrl.gate()
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect()
}

fn shell_item(p: &Path) -> Result<IShellItem> {
    let w = wide(p);
    unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None::<&IBindCtx>) }
}

/// Führt den Auftrag auf dem aktuellen Thread aus (blockiert). COM wird hier initialisiert.
pub fn run_blocking(job: &Job, ctrl: &Arc<Control>) -> Result<Outcome> {
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = run_inner(job, ctrl);
    if init.is_ok() {
        unsafe { CoUninitialize() };
    }
    result
}

/// Endet ein Teil des Pfads auf Punkt oder Leerzeichen? Windows schneidet das ab und träfe die Nachbardatei.
pub fn heikel(p: &std::path::Path) -> bool {
    p.to_string_lossy().split(['\\', '/']).any(|t| t.ends_with([' ', '.']) && t != "." && t != "..")
}

fn run_inner(job: &Job, ctrl: &Arc<Control>) -> Result<Outcome> {
    if job.sources.is_empty() {
        return Ok(Outcome::default());
    }
    if job.sources.iter().chain(job.dest.iter()).any(|p| heikel(p)) {
        return Err(windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, "Ein Name endet auf Punkt oder Leerzeichen. Bitte erst umbenennen."));
    }
    let mut flags = FOF_NOCONFIRMMKDIR | FOF_SILENT; // eigener Fortschritt in der App
    match job.kind {
        Kind::Recycle => flags |= FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING,
        Kind::DeletePermanent => flags |= FOF_NOCONFIRMATION,
        Kind::Copy | Kind::Move => flags |= FOF_ALLOWUNDO,
    }
    if job.quiet {
        flags |= FOF_NOCONFIRMATION | FOF_NOERRORUI;
        if matches!(job.kind, Kind::Copy | Kind::Move) && !job.merge {
            flags |= FOF_RENAMEONCOLLISION;
        }
    }
    let flags: FILEOPERATION_FLAGS = flags;

    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(flags)?;
        if let Some(h) = job.owner {
            op.SetOwnerWindow(HWND(h as *mut _))?;
        }
        let done = Done::default();
        // Was am Ziel schon unter diesen Namen liegt, muss vor dem Auftrag feststehen
        let vorher: Vec<PathBuf> = job
            .dest
            .iter()
            .flat_map(|d| job.sources.iter().filter_map(move |s| s.file_name().map(|n| d.join(n))))
            .filter(|p| p.symlink_metadata().is_ok())
            .collect();
        let endgueltig = Arc::new(AtomicBool::new(false));
        let sink: IFileOperationProgressSink = Sink { ctrl: ctrl.clone(), done: done.clone(), endgueltig: endgueltig.clone() }.into();
        let cookie = op.Advise(&sink)?;

        let dest_item = match job.kind {
            Kind::Copy | Kind::Move => {
                let d = job.dest.as_ref().ok_or_else(|| Error::from(E_FAIL))?;
                Some(shell_item(d)?)
            }
            _ => None,
        };

        let mut quellen = Vec::new();
        for src in &job.sources {
            let item = shell_item(src)?;
            quellen.push(item_path(&item).unwrap_or_else(|| src.clone()));
            match job.kind {
                Kind::Copy => op.CopyItem(&item, dest_item.as_ref().unwrap(), PCWSTR::null(), None::<&IFileOperationProgressSink>)?,
                Kind::Move => op.MoveItem(&item, dest_item.as_ref().unwrap(), PCWSTR::null(), None::<&IFileOperationProgressSink>)?,
                Kind::Recycle | Kind::DeletePermanent => op.DeleteItem(&item, None::<&IFileOperationProgressSink>)?,
            }
        }

        let res = op.PerformOperations();
        let aborted = ctrl.is_cancelled() || op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false);
        let _ = op.Unadvise(cookie);
        let pairs = ruecknehmbar(job.kind, &quellen, &vorher, std::mem::take(&mut *done.lock().unwrap()));
        let endgueltig = endgueltig.load(Ordering::Relaxed);
        match res {
            Ok(()) => Ok(Outcome { aborted, pairs, endgueltig }),
            Err(_) if aborted => Ok(Outcome { aborted: true, pairs, endgueltig }),
            Err(e) => Err(e),
        }
    }
}

/// Laufender Hintergrund-Auftrag.
pub struct Handle {
    pub ctrl: Arc<Control>,
    join: Option<JoinHandle<Result<Outcome>>>,
}

impl Handle {
    pub fn is_finished(&self) -> bool {
        self.join.as_ref().map_or(true, |j| j.is_finished())
    }
    /// Wartet auf das Ende und liefert das Ergebnis.
    pub fn wait(mut self) -> Result<Outcome> {
        match self.join.take().unwrap().join() {
            Ok(r) => r,
            Err(_) => Err(Error::from(E_FAIL)),
        }
    }
}

/// Startet den Auftrag in einem eigenen Thread; die Oberfläche bleibt bedienbar und fragt
/// `handle.ctrl.fraction()` für die Fortschrittsleiste ab.
pub fn spawn(job: Job) -> Handle {
    let ctrl = Arc::new(Control::default());
    let c = ctrl.clone();
    let join = std::thread::Builder::new()
        .name("flink-fileop".into())
        .spawn(move || run_blocking(&job, &c))
        .expect("Thread starten");
    Handle { ctrl, join: Some(join) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eigener Testordner unter %TEMP%, mit Quelle und Ziel.
    fn ordner(name: &str) -> (PathBuf, PathBuf) {
        let o = std::env::temp_dir().join(format!("flink-fileop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(o.join("von")).unwrap();
        std::fs::create_dir_all(o.join("nach")).unwrap();
        (o.join("von"), o.join("nach"))
    }

    #[test]
    fn ohne_papierkorb_wird_es_gemeldet() {
        let (von, _) = ordner("endgueltig");
        std::fs::write(von.join("a.txt"), "x").unwrap();
        let out = run_blocking(&Job::delete_permanent(vec![von.join("a.txt")]).quiet(), &Arc::default()).unwrap();
        assert!(out.endgueltig);
        let _ = std::fs::remove_dir_all(von.parent().unwrap());
    }

    #[test]
    fn beide_behalten_meldet_das_echte_ziel() {
        let (von, nach) = ordner("beide");
        std::fs::write(von.join("a.txt"), "neu").unwrap();
        std::fs::write(nach.join("a.txt"), "alt").unwrap();
        let out = run_blocking(&Job::copy(vec![von.join("a.txt")], nach.clone()).quiet(), &Arc::default()).unwrap();
        assert_eq!(out.pairs.len(), 1, "{:?}", out.pairs);
        assert!(!same(&out.pairs[0].1, &nach.join("a.txt")));
        assert_eq!(std::fs::read_to_string(&out.pairs[0].1).unwrap(), "neu");
        let _ = std::fs::remove_dir_all(von.parent().unwrap());
    }

    #[test]
    fn echtes_zusammenfuehren_meldet_nichts() {
        let (von, nach) = ordner("echt");
        std::fs::create_dir_all(von.join("Fotos")).unwrap();
        std::fs::create_dir_all(nach.join("Fotos")).unwrap();
        std::fs::write(von.join("Fotos").join("neu.jpg"), "n").unwrap();
        std::fs::write(nach.join("Fotos").join("alt.jpg"), "a").unwrap();
        let mut job = Job::copy(vec![von.join("Fotos")], nach.clone()).quiet();
        job.merge = true;
        let out = run_blocking(&job, &Arc::default()).unwrap();
        assert!(nach.join("Fotos").join("neu.jpg").exists() && nach.join("Fotos").join("alt.jpg").exists());
        assert!(out.pairs.is_empty(), "{:?}", out.pairs);
        let _ = std::fs::remove_dir_all(von.parent().unwrap());
    }

    #[test]
    fn zusammengefuehrt_oder_ersetzt_wird_nie_zurueckgenommen() {
        let (von, nach) = ordner("merge");
        let (ordner_q, datei_q) = (von.join("Fotos"), von.join("x.txt"));
        std::fs::create_dir_all(nach.join("Fotos")).unwrap();
        std::fs::write(nach.join("x.txt"), "").unwrap();
        let q = vec![ordner_q.clone(), datei_q.clone()];
        let vorher = vec![nach.join("Fotos"), nach.join("x.txt")];
        let done = vec![
            (ordner_q.clone(), nach.join("Fotos")),
            (datei_q.clone(), nach.join("x.txt")),
            (ordner_q.join("innen.jpg"), nach.join("Fotos").join("innen.jpg")),
        ];
        assert!(ruecknehmbar(Kind::Copy, &q, &vorher, done.clone()).is_empty());
        // Verschieben: die ersetzte Datei darf zurueck, der zusammengefuehrte Ordner nicht
        assert_eq!(ruecknehmbar(Kind::Move, &q, &vorher, done), vec![(datei_q, nach.join("x.txt"))]);
        let _ = std::fs::remove_dir_all(von.parent().unwrap());
    }
}

#[cfg(test)]
mod heikel_tests {
    use std::path::Path;
    #[test]
    fn punkt_und_leerzeichen_am_ende() {
        for p in [r"C:\a\b.", r"C:\a \b", r"C:\a\b "] {
            assert!(super::heikel(Path::new(p)), "{p}");
        }
        for p in [r"C:\a\.git", r"C:\a b\c.txt", r"C:\"] {
            assert!(!super::heikel(Path::new(p)), "{p}");
        }
    }
}
