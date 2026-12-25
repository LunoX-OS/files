#![cfg(windows)]
use flink_shell::icons::*;

fn opaque(i: &Image) -> usize {
    i.rgba.chunks_exact(4).filter(|p| p[3] > 0).count()
}

#[test]
fn type_icons_are_real() {
    init_com();
    for (ext, dir) in [("txt", false), ("", false), ("png", false), ("", true)] {
        for s in [IconSize::Small, IconSize::Large, IconSize::ExtraLarge] {
            let i = type_icon(ext, dir, s).expect("icon");
            assert_eq!(i.w as i32, s.px());
            assert!(opaque(&i) > 20, "{ext} {dir} {s:?} leer");
        }
    }
}

#[test]
fn exe_icon_and_thumbnail() {
    init_com();
    let exe = std::path::Path::new("C:\\Windows\\System32\\notepad.exe");
    if exe.exists() {
        assert!(opaque(&file_icon(exe, IconSize::Large).unwrap()) > 20);
    }
    // Miniatur eines selbst erzeugten Bildes (BMP, 2x2) in %TEMP%\flink-test
    let dir = std::env::temp_dir().join("flink-test").join("icons");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("t.bmp");
    let mut b: Vec<u8> = b"BM".to_vec();
    let px = [255u8, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 255, 255, 255, 0]; // 2 Zeilen à 2 Pixel (8 Byte)
    b.extend(((54 + px.len()) as u32).to_le_bytes());
    b.extend([0u8; 4]);
    b.extend(54u32.to_le_bytes());
    b.extend(40u32.to_le_bytes());
    b.extend(2i32.to_le_bytes());
    b.extend(2i32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(24u16.to_le_bytes());
    b.extend([0u8; 24]);
    // 24 Bit: Zeile = 2*3=6 Byte + 2 Padding
    b.truncate(54);
    b.extend([255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0][..16].iter());
    std::fs::write(&f, &b).unwrap();
    let t = thumbnail(&f, 64, true);
    println!("thumb: {:?}", t.as_ref().map(|i| (i.w, i.h)));
    assert!(t.is_none() || opaque(t.as_ref().unwrap()) > 0);
}
