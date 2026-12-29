//! Nur für die Entwicklung: `FLINK_SHOT=pfad.bmp` macht nach dem Start ein Bild vom Fenster
//! und beendet Flink. So lässt sich das Design ohne Bildschirmzugriff prüfen.

use eframe::egui;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

static FRAMES: AtomicU32 = AtomicU32::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Für ein Prüfbild: neben allen Bildschirmen, ohne Fokus und ohne Eintrag in der Taskleiste.
pub fn an() -> bool {
    std::env::var_os("FLINK_SHOT").is_some()
}
pub fn verstecken(vp: egui::ViewportBuilder) -> egui::ViewportBuilder {
    if !an() {
        return vp;
    }
    vp.with_position([-20000.0, -20000.0]).with_active(false).with_taskbar(false)
}

pub fn frame(ctx: &egui::Context) {
    let Some(path) = std::env::var_os("FLINK_SHOT") else { return };
    let start = *START.get_or_init(Instant::now);
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    let wait: u64 = std::env::var("FLINK_SHOT_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(2500);
    if start.elapsed().as_millis() as u64 >= wait && n % 30 == 0 {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
            let _ = write_bmp(std::path::Path::new(&path), &image);
            std::process::exit(0);
        })));
    }
    ctx.request_repaint();
}

/// Einmal nach dem Laden: `FLINK_SHOT_SELECT=Dateiname` markieren (für die Vorschau im Bild).
pub fn pending_select() -> Option<String> {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let start = START.get()?;
    if start.elapsed().as_millis() < 700 || DONE.swap(true, Ordering::Relaxed) {
        return None;
    }
    std::env::var("FLINK_SHOT_SELECT").ok().filter(|s| !s.is_empty())
}

/// `FLINK_SHOT_PALETTE=text`: Befehlsfeld mit diesem Text öffnen (einmal, nach 700 ms).
pub fn pending_palette() -> Option<String> {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let start = START.get()?;
    if start.elapsed().as_millis() < 700 || DONE.swap(true, Ordering::Relaxed) {
        return None;
    }
    std::env::var("FLINK_SHOT_PALETTE").ok()
}

/// `FLINK_SHOT_EINGABE=2500:klick:845:91;4000:doppel:350:122;4500:maus:350:200;5000:runter`: Eingaben nach
/// so vielen Millisekunden nachspielen (Punkte im Fenster). Gilt nur zusammen mit `FLINK_SHOT`, damit
/// Prüfungen ohne die echte Maus laufen.
pub fn input(raw: &mut egui::RawInput) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static PLAN: std::sync::OnceLock<Vec<(u64, egui::Event)>> = std::sync::OnceLock::new();
    let Some(start) = START.get() else { return };
    let plan = PLAN.get_or_init(|| parse_input(&std::env::var("FLINK_SHOT_EINGABE").unwrap_or_default()));
    if plan.is_empty() {
        return;
    }
    // Die echte Maus darf nicht dazwischenfunken
    raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerGone | egui::Event::PointerButton { .. }));
    let n = NEXT.load(Ordering::Relaxed) as usize;
    if let Some((at, ev)) = plan.get(n) {
        if start.elapsed().as_millis() as u64 >= *at {
            raw.events.push(ev.clone());
            NEXT.store(n as u32 + 1, Ordering::Relaxed);
        }
    }
}

fn parse_input(text: &str) -> Vec<(u64, egui::Event)> {
    let mut out = Vec::new();
    for step in text.split(';') {
        let p: Vec<&str> = step.split(':').collect();
        let Some(at) = p.first().and_then(|t| t.trim().parse::<u64>().ok()) else { continue };
        let num = |i: usize| p.get(i).and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
        let pos = egui::pos2(num(2), num(3));
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let kind = p.get(1).copied().unwrap_or("");
        match kind {
            "maus" => out.push((at, egui::Event::PointerMoved(pos))),
            "klick" | "doppel" => {
                out.push((at, egui::Event::PointerMoved(pos)));
                for _ in 0..if kind == "doppel" { 2 } else { 1 } {
                    out.push((at, button(true)));
                    out.push((at, button(false)));
                }
            }
            "f11" => out.push((at, egui::Event::Key { key: egui::Key::F11, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() })),
            "runter" => {
                for pressed in [true, false] {
                    out.push((at, egui::Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed, repeat: false, modifiers: Default::default() }));
                }
            }
            _ => {}
        }
    }
    out
}

fn write_bmp(path: &std::path::Path, img: &egui::ColorImage) -> std::io::Result<()> {
    let (w, h) = (img.size[0] as u32, img.size[1] as u32);
    let size = 54 + w * h * 4;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    for p in &img.pixels {
        out.extend_from_slice(&[p.b(), p.g(), p.r(), 255]);
    }
    std::fs::write(path, out)
}
