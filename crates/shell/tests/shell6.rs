//! Tests für Paket 6 (Shell-Einbindung). Dateien nur in %TEMP%\flink-test.

use std::path::PathBuf;

use flink_shell::cloud;
use flink_shell::ctxmenu::{self, Target};
use flink_shell::dnd;
use flink_shell::namespace;
use flink_shell::open::{self, LinkTarget};
use flink_shell::pidl::{self, Pidl};
use windows::Win32::Foundation::HWND;

fn test_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("flink-test").join("paket6").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn pidl_round_trip() {
    namespace::init_thread();
    let d = test_dir("pidl");
    let f = d.join("Ä datei.txt");
    std::fs::write(&f, "x").unwrap();
    let p = Pidl::from_path(&f).unwrap();
    assert_eq!(p.fs_path().unwrap(), f);
    assert!(p.parsing_name().unwrap().eq_ignore_ascii_case(&f.to_string_lossy()));
    let (parent, child) = p.split_last().unwrap();
    assert_eq!(parent.fs_path().unwrap(), d);
    assert_eq!(parent.join(&child), p);
    let pc = Pidl::this_pc().unwrap();
    assert!(pc.parsing_name().unwrap().eq_ignore_ascii_case(pidl::THIS_PC));
    assert_eq!(Pidl::parse(pidl::THIS_PC).unwrap(), pc);
    let bin = Pidl::recycle_bin().unwrap();
    assert!(bin.parsing_name().unwrap().eq_ignore_ascii_case(pidl::RECYCLE_BIN));
}

#[test]
fn context_menu_has_entries() {
    namespace::init_thread();
    let d = test_dir("menu");
    let f = d.join("a.txt");
    std::fs::write(&f, "x").unwrap();
    let items = [Pidl::from_path(&f).unwrap()];
    let list = ctxmenu::list_entries(HWND::default(), &Target::Items(&items), false).unwrap();
    assert!(list.len() > 3, "zu wenig Einträge: {list:?}");
    let verbs: Vec<&str> = list.iter().map(|(_, v)| v.as_str()).collect();
    for v in ["open", "delete", "properties"] {
        assert!(verbs.contains(&v), "Verb {v} fehlt: {list:?}");
    }
    assert!(verbs.contains(&"rename"), "Umbenennen fehlt (CMF_CANRENAME): {list:?}");
    // mehrere Einträge
    let g = d.join("b.txt");
    std::fs::write(&g, "y").unwrap();
    let two = [Pidl::from_path(&f).unwrap(), Pidl::from_path(&g).unwrap()];
    let l2 = ctxmenu::list_entries(HWND::default(), &Target::Items(&two), false).unwrap();
    assert!(l2.iter().any(|(_, v)| v == "delete"));
    // freie Fläche
    let bg = Pidl::from_path(&d).unwrap();
    let l3 = ctxmenu::list_entries(HWND::default(), &Target::Background(&bg), false).unwrap();
    assert!(!l3.is_empty(), "Hintergrundmenü leer");
    // Ordner
    let l4 = ctxmenu::list_entries(HWND::default(), &Target::Items(std::slice::from_ref(&bg)), false).unwrap();
    assert!(l4.iter().any(|(_, v)| v == "open" || v == "opennewwindow"), "{l4:?}");
}

#[test]
fn link_round_trip() {
    namespace::init_thread();
    let d = test_dir("link");
    let target = d.join("ziel");
    std::fs::create_dir_all(&target).unwrap();
    let lnk = d.join("verknüpfung.lnk");
    open::create_link(&lnk, &target).unwrap();
    assert_eq!(open::resolve_link(&lnk), Some(LinkTarget::Path(target)));
    assert_eq!(open::resolve_link(&d.join("gibt-es-nicht.lnk")), None);
}

#[test]
fn this_pc_lists_drives() {
    namespace::init_thread();
    let pc = Pidl::this_pc().unwrap();
    let items = namespace::list(&pc, false).unwrap();
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let c = items
        .iter()
        .find(|i| i.fs_path.as_ref().is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(&format!("{sys}\\"))))
        .unwrap_or_else(|| panic!("Systemlaufwerk fehlt: {:?}", items.iter().map(|i| &i.name).collect::<Vec<_>>()));
    assert!(c.is_folder);
    assert!(c.space.is_some_and(|(f, t)| t > 0 && f <= t));
    // Papierkorb lässt sich lesen (Inhalt egal)
    let bin = Pidl::recycle_bin().unwrap();
    assert!(namespace::list(&bin, false).is_ok());
}

#[test]
fn drop_target_for_folder() {
    namespace::init_thread();
    let d = test_dir("drop");
    assert!(dnd::shell_drop_target(HWND::default(), &d.to_string_lossy()).is_ok());
    assert!(dnd::shell_drop_target(HWND::default(), pidl::RECYCLE_BIN).is_ok());
}

#[test]
fn cloud_root_detection() {
    let d = test_dir("cloud");
    assert!(!cloud::in_sync_root(&d));
    if let Ok(od) = std::env::var("OneDrive") {
        let p = PathBuf::from(od);
        if p.is_dir() {
            assert!(cloud::in_sync_root(&p));
        }
    }
}
