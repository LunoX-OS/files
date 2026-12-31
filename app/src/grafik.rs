//! Fällt die Grafikkarte weg, während ein Bild entsteht (Treiber-Update oder -Absturz), bricht egui-wgpu
//! mit einer Panik ab. Sie wird um den Fensterlauf aufgefangen: neu starten oder sagen, warum.

use eframe::wgpu;
use std::any::Any;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

static WEG: OnceLock<String> = OnceLock::new();
static BILDER: AtomicU32 = AtomicU32::new(0);

/// Ohne eigenen Fehlerempfänger bräche wgpu selbst ab, auch während schon abgewickelt wird.
pub fn beobachten(cc: &eframe::CreationContext<'_>) {
    let Some(rs) = &cc.wgpu_render_state else { return };
    let ctx = cc.egui_ctx.clone();
    rs.device.set_device_lost_callback(move |art, warum| {
        if art != wgpu::DeviceLostReason::Destroyed {
            let _ = WEG.set(warum);
            ctx.request_repaint();
        }
    });
    let ctx = cc.egui_ctx.clone();
    rs.device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        let _ = WEG.set(e.to_string());
        ctx.request_repaint();
    }));
}

/// Zu Beginn jedes Bildes: eine gemeldete tote Karte geht denselben Weg wie der Abbruch beim Zeichnen.
pub fn bild() {
    BILDER.fetch_add(1, Ordering::Relaxed);
    if let Some(warum) = WEG.get() {
        panic!("Grafik: {warum}");
    }
}

#[derive(Debug, PartialEq)]
enum Dann {
    Neustart,
    Meldung,
    /// Kein Grafikfehler oder ein Fenster, das man nicht neu starten kann: abstürzen wie bisher
    Weiter,
}

/// Gleich nach dem Start half ein Neustart nicht und liefe im Kreis.
fn entscheiden(grafik: bool, neu_startbar: bool, lief: Duration, bilder: u32) -> Dann {
    if !grafik || !neu_startbar {
        Dann::Weiter
    } else if lief < Duration::from_secs(20) || bilder < 60 {
        Dann::Meldung
    } else {
        Dann::Neustart
    }
}

fn von_der_grafik(text: &str) -> bool {
    text.contains("wgpu") || text.contains("Failed to create staging buffer")
}

/// `haupt`: die Hauptinstanz. `fenster`: ein eigenständiges Zusatzfenster (`--fenster`).
pub fn abgestuerzt(panik: Box<dyn Any + Send>, haupt: bool, fenster: bool, lief: Duration) -> ! {
    // "Beenden" war schon verlangt
    if crate::tray::QUIT.load(Ordering::Relaxed) {
        std::process::exit(0);
    }
    let text = panik.downcast_ref::<String>().map(String::as_str).or_else(|| panik.downcast_ref::<&str>().copied()).unwrap_or("");
    let grafik = WEG.get().is_some() || von_der_grafik(text);
    match entscheiden(grafik, haupt || fenster, lief, BILDER.load(Ordering::Relaxed)) {
        Dann::Weiter => std::panic::resume_unwind(panik),
        Dann::Neustart => {
            // Die Hauptinstanz ohne alte Startwörter: die neue wartet, bis diese hier weg ist
            let mit: Vec<_> = if haupt { Vec::new() } else { std::env::args_os().skip(1).collect() };
            if std::env::current_exe().and_then(|e| std::process::Command::new(e).args(mit).spawn()).is_ok() {
                if haupt {
                    crate::tray::remove_icon();
                }
                std::process::exit(0);
            }
            melden()
        }
        Dann::Meldung => melden(),
    }
}

fn melden() -> ! {
    crate::titlebar::meldung("Der Grafiktreiber antwortet nicht mehr. Starte den PC neu oder aktualisiere den Treiber.\n\nEinzelheiten stehen in absturz.log.");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neustart_nur_bei_grafik_und_nicht_im_kreis() {
        let lange = Duration::from_secs(300);
        assert_eq!(entscheiden(true, true, lange, 500), Dann::Neustart);
        assert_eq!(entscheiden(true, true, Duration::from_secs(5), 500), Dann::Meldung);
        assert_eq!(entscheiden(true, true, lange, 3), Dann::Meldung);
        assert_eq!(entscheiden(false, true, lange, 500), Dann::Weiter);
        assert_eq!(entscheiden(true, false, lange, 500), Dann::Weiter);
        assert!(von_der_grafik("wgpu error: Parent device is lost"));
        assert!(!von_der_grafik("index out of bounds"));
    }
}
