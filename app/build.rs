//! Paket 8: Programmsymbol und Versionsangaben in die exe (Startmenü, Taskleiste, Infobereich).

/// Wann der Stand entstanden ist: Zeit des letzten Commits, damit zwei Baue desselben Standes gleich alt sind
fn bau() -> [u64; 4] {
    println!("cargo:rerun-if-env-changed=LUNOX_BAU");
    for p in ["../.git/HEAD", "../.git/logs/HEAD"] {
        if std::path::Path::new(p).exists() {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    let git = || String::from_utf8(std::process::Command::new("git").args(["log", "-1", "--format=%ct"]).output().ok()?.stdout).ok()?.trim().parse::<u64>().ok();
    let s = std::env::var("LUNOX_BAU").ok().and_then(|t| t.parse().ok()).or_else(git).unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    // Tag aus der Tageszahl (Kalender nach Hinnant)
    let z = s / 86400 + 719468;
    let (era, d) = (z / 146097, z % 146097);
    let j = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let t = d - (365 * j + j / 4 - j / 100);
    let m = (5 * t + 2) / 153;
    let (tag, mon) = (t - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    let r = s % 86400;
    [j + era * 400 + (mon <= 2) as u64, mon * 100 + tag, r / 3600 * 100 + r / 60 % 60, r % 60]
}

fn main() {
    let [a, b, c, e] = bau();
    println!("cargo:rustc-env=BAU={}", a << 48 | b << 32 | c << 16 | e);
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=res/lunox-files.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let ico = format!("{dir}\\res\\lunox-files.ico").replace('\\', "\\\\");
    let v = std::env::var("CARGO_PKG_VERSION").unwrap();
    let rc = format!(
        r#"1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{e}
PRODUCTVERSION {a},{b},{c},{e}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040704B0"
    BEGIN
      VALUE "FileDescription", "Lunox Files"
      VALUE "ProductName", "Lunox Files"
      VALUE "InternalName", "Lunox-Files"
      VALUE "FileVersion", "{a}.{b}.{c}.{e}"
      VALUE "ProductVersion", "{v}"
      VALUE "OriginalFilename", "Lunox Files.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0407, 1200
  END
END
"#
    );
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("flink.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap();
}
