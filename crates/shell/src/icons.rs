//! Echte Windows-Symbole und Vorschaubilder als RGBA-Pixel (ohne Oberfläche).
//!
//! Alles hier ist für Hintergrund-Threads gedacht: vorher einmal [`init_com`] im Thread aufrufen.
//! - [`type_icon`]: Symbol einer Dateiendung / eines Ordners (ohne dass die Datei existieren muss)
//! - [`file_icon`]: Symbol genau dieser Datei (exe, lnk, ico …)
//! - [`thumbnail`]: Miniaturansicht über den Windows-Cache (`IShellItemImageFactory`)

use std::ffi::c_void;
use std::path::Path;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHGetImageList, SHFILEINFOW,
    SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, HICON, DI_NORMAL};

/// Fertiges Bild: `rgba` ist vormultipliziert, Zeile für Zeile von oben.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Größenstufen der Systemsymbole.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IconSize {
    /// 16 Pixel
    Small,
    /// 32 Pixel
    Large,
    /// 48 Pixel
    ExtraLarge,
}

impl IconSize {
    fn list(self) -> i32 {
        match self {
            IconSize::Large => 0,
            IconSize::Small => 1,
            IconSize::ExtraLarge => 2,
        }
    }
    pub fn px(self) -> i32 {
        match self {
            IconSize::Small => 16,
            IconSize::Large => 32,
            IconSize::ExtraLarge => 48,
        }
    }
}

/// Die Shell-Symbolliste mag keine gleichzeitigen ersten Zugriffe: Symbolabfragen laufen nacheinander.
static ICON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// COM für den aktuellen Thread starten (mehrfach aufrufbar).
pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

fn dib_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // von oben nach unten
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// BGRA (vormultipliziert) -> RGBA; Alter Symbole ohne Alpha-Kanal werden deckend.
fn bgra_to_rgba(buf: &mut [u8]) {
    let any_alpha = buf.chunks_exact(4).any(|p| p[3] != 0);
    for p in buf.chunks_exact_mut(4) {
        let (b, g, r) = (p[0], p[1], p[2]);
        let a = if any_alpha { p[3] } else if r | g | b != 0 { 255 } else { 0 };
        p[0] = r;
        p[1] = g;
        p[2] = b;
        p[3] = a;
    }
}

unsafe fn hicon_to_image(icon: HICON, px: i32) -> Option<Image> {
    let hdc = CreateCompatibleDC(None);
    if hdc.is_invalid() {
        return None;
    }
    let info = dib_info(px, px);
    let mut bits: *mut c_void = std::ptr::null_mut();
    let dib = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
    let result = match dib {
        Some(bm) if !bits.is_null() => {
            let old = SelectObject(hdc, HGDIOBJ(bm.0));
            let n = (px * px * 4) as usize;
            std::ptr::write_bytes(bits as *mut u8, 0, n);
            let ok = DrawIconEx(hdc, 0, 0, icon, px, px, 0, None, DI_NORMAL).is_ok();
            let mut rgba = std::slice::from_raw_parts(bits as *const u8, n).to_vec();
            SelectObject(hdc, old);
            let _ = DeleteObject(HGDIOBJ(bm.0));
            if ok {
                bgra_to_rgba(&mut rgba);
                Some(Image { w: px as usize, h: px as usize, rgba })
            } else {
                None
            }
        }
        _ => None,
    };
    let _ = DeleteDC(hdc);
    result
}

/// Systemsymbol zu einem Namen (`".txt"`, `"x.exe"`, …); die Datei muss nicht existieren.
fn icon_for_name(name: &str, attrs: FILE_FLAGS_AND_ATTRIBUTES, use_attrs: bool, size: IconSize) -> Option<Image> {
    let _g = ICON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let w = wide(name);
        let mut fi = SHFILEINFOW::default();
        let mut flags = SHGFI_SYSICONINDEX;
        if use_attrs {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }
        let r = SHGetFileInfoW(PCWSTR(w.as_ptr()), attrs, Some(&mut fi), std::mem::size_of::<SHFILEINFOW>() as u32, flags);
        if r == 0 {
            return None;
        }
        let list: IImageList = SHGetImageList(size.list()).ok()?;
        let icon = list.GetIcon(fi.iIcon, ILD_TRANSPARENT.0).ok()?;
        let img = hicon_to_image(icon, size.px());
        let _ = DestroyIcon(icon);
        img
    }
}

/// Symbol für eine Endung (ohne Punkt, z. B. `"txt"`; leer = Datei ohne Endung) oder einen Ordner.
pub fn type_icon(ext: &str, is_dir: bool, size: IconSize) -> Option<Image> {
    if is_dir {
        icon_for_name("folder", FILE_ATTRIBUTE_DIRECTORY, true, size)
    } else if ext.is_empty() {
        icon_for_name("datei", FILE_ATTRIBUTE_NORMAL, true, size)
    } else {
        icon_for_name(&format!("datei.{ext}"), FILE_ATTRIBUTE_NORMAL, true, size)
    }
}

/// Symbol genau dieser Datei (für exe, lnk, ico und Ordner mit eigenem Symbol).
pub fn file_icon(path: &Path, size: IconSize) -> Option<Image> {
    let _g = ICON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let w = wide_path(path);
        let mut fi = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut fi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if r == 0 {
            return None;
        }
        let list: IImageList = SHGetImageList(size.list()).ok()?;
        let icon = list.GetIcon(fi.iIcon, ILD_TRANSPARENT.0).ok()?;
        let img = hicon_to_image(icon, size.px());
        let _ = DestroyIcon(icon);
        img
    }
}

unsafe fn hbitmap_to_image(bm: HBITMAP) -> Option<Image> {
    let mut b = BITMAP::default();
    if GetObjectW(HGDIOBJ(bm.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as *mut c_void)) == 0 {
        return None;
    }
    let (w, h) = (b.bmWidth, b.bmHeight);
    if w <= 0 || h <= 0 {
        return None;
    }
    let hdc = CreateCompatibleDC(None);
    let mut info = dib_info(w, h);
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(hdc, bm, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS);
    let _ = DeleteDC(hdc);
    if lines == 0 {
        return None;
    }
    bgra_to_rgba(&mut buf);
    Some(Image { w: w as usize, h: h as usize, rgba: buf })
}

/// Miniaturansicht (Bilder, Videos, auch PDF/Office, wenn Windows dafür einen Handler hat).
/// `cached_only`: nur nehmen, was der Windows-Cache schon hat. `px`: gewünschte Kantenlänge.
/// `None`, wenn es keine Miniatur gibt (dann bleibt das Symbol).
pub fn thumbnail(path: &Path, px: i32, bigger_ok: bool) -> Option<Image> {
    unsafe {
        let w = wide_path(path);
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        let mut flags = SIIGBF_THUMBNAILONLY;
        if bigger_ok {
            flags |= SIIGBF_BIGGERSIZEOK;
        }
        let bm = factory.GetImage(SIZE { cx: px, cy: px }, flags).ok()?;
        let img = hbitmap_to_image(bm);
        let _ = DeleteObject(HGDIOBJ(bm.0));
        img
    }
}

#[allow(dead_code)]
fn _assert_interface() {
    let _ = IImageList::IID;
}
