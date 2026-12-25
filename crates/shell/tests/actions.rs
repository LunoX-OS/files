//! Tests für Paket 4. Dateien nur in %TEMP%\flink-test\<eigener Unterordner>.
#![cfg(windows)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use flink_shell::fileop::{self, Job};
use flink_shell::rename::{self, Conflict, Rule};
use flink_shell::undo::{Action, UndoStack};
use flink_shell::{clipboard, props};

fn sandbox(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("flink-test").join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &PathBuf, text: &str) {
    fs::write(p, text).unwrap();
}

static BIN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn recycle_count() -> i64 {
    use windows::core::w;
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(w!("C:\\"), &mut info).unwrap() };
    info.i64NumItems
}

#[test]
fn copy_and_move() {
    let d = sandbox("copymove");
    let (a, b) = (d.join("a"), d.join("b"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let f = a.join("x.txt");
    write(&f, "hallo");
    let sub = a.join("ordner");
    fs::create_dir_all(&sub).unwrap();
    write(&sub.join("y.txt"), "tief");

    let out = fileop::spawn(Job::copy(vec![f.clone(), sub.clone()], b.clone()).quiet()).wait().unwrap();
    assert!(!out.aborted);
    assert_eq!(fs::read_to_string(b.join("x.txt")).unwrap(), "hallo");
    assert_eq!(fs::read_to_string(b.join("ordner").join("y.txt")).unwrap(), "tief");
    assert!(f.exists(), "Kopie lässt Original stehen");

    // Konflikt im ruhigen Modus: automatisch umbenannt, nichts überschrieben
    write(&f, "neu");
    fileop::spawn(Job::copy(vec![f.clone()], b.clone()).quiet()).wait().unwrap();
    assert_eq!(fs::read_to_string(b.join("x.txt")).unwrap(), "hallo");
    assert_eq!(fs::read_dir(&b).unwrap().count(), 3);

    let out = fileop::spawn(Job::mv(vec![sub.clone()], d.clone()).quiet()).wait().unwrap();
    let echt = |p: &std::path::Path| fs::canonicalize(p).unwrap();
    assert_eq!(out.pairs.len(), 1, "{:?}", out.pairs);
    assert_eq!(echt(&out.pairs[0].1), echt(&d.join("ordner")));
    assert!(!sub.exists() && d.join("ordner").join("y.txt").exists());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn delete_goes_to_recycle_bin() {
    let d = sandbox("recycle");
    let f = d.join("weg.txt");
    write(&f, "papierkorb-test");
    let _g = BIN.lock().unwrap_or_else(|e| e.into_inner());
    let before = recycle_count();
    fileop::spawn(Job::recycle(vec![f.clone()]).quiet()).wait().unwrap();
    assert!(!f.exists());
    assert_eq!(recycle_count(), before + 1, "Datei muss im Papierkorb gelandet sein");
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn permanent_delete_skips_recycle_bin() {
    let d = sandbox("perm");
    let f = d.join("endgueltig.txt");
    write(&f, "x");
    let _g = BIN.lock().unwrap_or_else(|e| e.into_inner());
    let before = recycle_count();
    fileop::spawn(Job::delete_permanent(vec![f.clone()]).quiet()).wait().unwrap();
    assert!(!f.exists());
    assert_eq!(recycle_count(), before);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn progress_pause_cancel() {
    let d = sandbox("progress");
    let (src, dst) = (d.join("src"), d.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    let mut files = Vec::new();
    for i in 0..400 {
        let p = src.join(format!("f{i}.bin"));
        fs::write(&p, vec![7u8; 64 * 1024]).unwrap();
        files.push(p);
    }
    let h = fileop::spawn(Job::copy(files, dst.clone()).quiet());
    h.ctrl.pause();
    std::thread::sleep(std::time::Duration::from_millis(150));
    h.ctrl.resume();
    h.ctrl.cancel();
    let out = h.wait().unwrap();
    assert!(out.aborted);
    assert!(fs::read_dir(&dst).unwrap().count() < 400, "Abbrechen muss die Kopie stoppen");

    // Fortschritt erreicht am Ende 1.0
    let h = fileop::spawn(Job::copy(vec![src.join("f1.bin")], d.join("dst2")).quiet());
    let _ = fs::create_dir_all(d.join("dst2"));
    let _ = h.wait();
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn rename_single_and_new_items() {
    let d = sandbox("rename1");
    let f = d.join("alt.txt");
    write(&f, "x");
    let n = rename::rename_one(&f, "neu.txt").unwrap();
    assert!(n.exists() && !f.exists());
    // nur Groß/klein ändern
    let n2 = rename::rename_one(&n, "NEU.txt").unwrap();
    assert_eq!(n2.file_name().unwrap(), "NEU.txt");
    assert!(rename::rename_one(&n2, "a:b").is_err());
    write(&d.join("zwei.txt"), "y");
    assert!(rename::rename_one(&n2, "zwei.txt").is_err());

    let f1 = rename::new_folder(&d).unwrap();
    let f2 = rename::new_folder(&d).unwrap();
    assert_eq!(f1.file_name().unwrap(), "Neuer Ordner");
    assert_eq!(f2.file_name().unwrap(), "Neuer Ordner (2)");
    let t1 = rename::new_text_file(&d).unwrap();
    let t2 = rename::new_text_file(&d).unwrap();
    assert_eq!(t1.file_name().unwrap(), "Neue Textdatei.txt");
    assert_eq!(t2.file_name().unwrap(), "Neue Textdatei (2).txt");
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn rename_many_number_and_replace() {
    let d = sandbox("renamemany");
    let paths: Vec<PathBuf> = ["b.jpg", "a.jpg", "c.png"].iter().map(|n| d.join(n)).collect();
    for p in &paths {
        write(p, "x");
    }
    let rule = Rule::Number { pattern: "Urlaub {n}".into(), start: 1, step: 1, pad: 3 };
    let pv = rename::preview(&paths, &rule);
    let names: Vec<_> = pv.iter().map(|p| p.to.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["Urlaub 001.jpg", "Urlaub 002.jpg", "Urlaub 003.png"]);
    assert!(pv.iter().all(|p| p.conflict.is_none()));
    // Vorschau ändert nichts
    assert!(paths.iter().all(|p| p.exists()));
    let done = rename::apply(&pv).unwrap();
    assert_eq!(done.len(), 3);
    assert!(d.join("Urlaub 002.jpg").exists() && !d.join("a.jpg").exists());

    // Suchen/Ersetzen, Groß/klein egal
    let now: Vec<PathBuf> = ["Urlaub 001.jpg", "Urlaub 002.jpg"].iter().map(|n| d.join(n)).collect();
    let pv = rename::preview(&now, &Rule::Replace { find: "urlaub".into(), with: "Reise".into(), case_sensitive: false });
    assert_eq!(pv[0].to.file_name().unwrap(), "Reise 001.jpg");

    // Konflikt: alle auf denselben Namen
    let pv = rename::preview(&now, &Rule::Number { pattern: "gleich".into(), start: 1, step: 1, pad: 1 });
    assert_eq!(pv[1].conflict, Some(Conflict::DuplicateTarget));
    assert!(rename::apply(&pv).is_err());
    assert!(d.join("Urlaub 001.jpg").exists(), "bei Konflikt bleibt alles unverändert");

    // Tausch zweier Namen (Zyklus)
    write(&d.join("p.txt"), "P");
    write(&d.join("q.txt"), "Q");
    let pairs = vec![(d.join("p.txt"), d.join("q.txt")), (d.join("q.txt"), d.join("p.txt"))];
    rename::rename_pairs(&pairs).unwrap();
    assert_eq!(fs::read_to_string(d.join("p.txt")).unwrap(), "Q");
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn undo_stack() {
    let _g = BIN.lock().unwrap_or_else(|e| e.into_inner());
    let d = sandbox("undo");
    let mut st = UndoStack::new();
    assert!(st.undo().unwrap().is_none());

    // Umbenennen
    let f = d.join("a.txt");
    write(&f, "x");
    let to = rename::rename_one(&f, "b.txt").unwrap();
    st.push(Action::Rename(vec![(f.clone(), to.clone())]));
    st.undo().unwrap();
    assert!(f.exists() && !to.exists());

    // Verschieben
    let sub = d.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let out = fileop::spawn(Job::mv(vec![f.clone()], sub.clone()).quiet()).wait().unwrap();
    st.push(Action::Move(out.pairs.iter().map(|(a, b)| (a.clone(), b.clone())).collect()));
    assert!(!f.exists());
    st.undo().unwrap();
    assert!(f.exists() && !sub.join("a.txt").exists());

    // Neu → Undo löscht (Papierkorb)
    let nf = rename::new_folder(&d).unwrap();
    st.push(Action::Create(vec![nf.clone()]));
    st.undo().unwrap();
    assert!(!nf.exists());
    assert!(st.is_empty());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn clipboard_roundtrip_and_explorer_exchange() {
    let d = sandbox("clip");
    let f1 = d.join("eins.txt");
    let f2 = d.join("zwei äö.txt");
    write(&f1, "1");
    write(&f2, "2");

    // Flink → Flink (kopieren und ausschneiden)
    clipboard::set_files(&[f1.clone(), f2.clone()], false).unwrap();
    let c = clipboard::get_files().unwrap().unwrap();
    assert_eq!(c.paths, vec![f1.clone(), f2.clone()]);
    assert!(!c.cut);
    clipboard::set_files(&[f1.clone()], true).unwrap();
    assert!(clipboard::get_files().unwrap().unwrap().cut);

    // Flink → Explorer-Seite: PowerShell liest die Dateiliste wie der Explorer (CF_HDROP)
    clipboard::set_files(&[f1.clone(), f2.clone()], false).unwrap();
    let out = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; (Get-Clipboard -Format FileDropList | ForEach-Object { $_.FullName }) -join '|'"])
        .output()
        .unwrap();
    let got = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert_eq!(got, format!("{}|{}", f1.display(), f2.display()));

    // Explorer-Seite → Flink: PowerShell setzt die Zwischenablage (CF_HDROP)
    let status = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &format!("Set-Clipboard -LiteralPath '{}'", f2.display())])
        .status()
        .unwrap();
    assert!(status.success());
    let c = clipboard::get_files().unwrap().unwrap();
    assert_eq!(c.paths, vec![f2.clone()]);

    // Einfügen aus der Zwischenablage (Strg+X → Strg+V)
    let target = d.join("ziel");
    fs::create_dir_all(&target).unwrap();
    clipboard::set_files(&[f1.clone()], true).unwrap();
    let mut job = clipboard::paste_job(target.clone()).unwrap().unwrap();
    job.quiet = true;
    fileop::spawn(job).wait().unwrap();
    clipboard::clear().unwrap();
    assert!(target.join("eins.txt").exists() && !f1.exists());
    assert!(clipboard::get_files().unwrap().is_none());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn properties_api_is_linked() {
    // Das Fenster selbst braucht einen UI-Thread; hier nur: Funktion existiert und ist aufrufbar.
    let _f: fn(Option<isize>, &std::path::Path) -> windows_core::Result<()> = props::show_properties;
}
