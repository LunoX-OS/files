//! Hintergrund und Glastafeln wie in Lunox OS, aber ohne dessen Grafikteil: Das Motiv liegt als stilles Bild
//! in der exe, ein Faden färbt es einmal je Look um (scharf und weich). Die Tafeln sind Netze, die das weiche
//! Bild am Rand versetzt zeigen, das ergibt die Lichtbrechung. Im Stillstand kostet das nichts.
//!
//! Die Formeln stammen aus `fs_grund` (grund.wgsl) und `glas` (form.wgsl) von Lunox OS.

use crate::theme::{self, fade, pal};
use egui::{pos2, vec2, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2};
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver};

macro_rules! bilder {
    ($($n:literal)*) => { &[$(($n, include_bytes!(concat!("../res/hg/", $n, ".jpg")))),*] };
}
/// Gleiche Kennungen wie `HINTERGRUENDE` in Lunox OS, die ruhigen rechnet `tools/ruhig.py`. Gespeichert ist die Wurzel der Farbe, sonst
/// blieben von den dunklen Verläufen nur Stufen übrig.
static BILDER: &[(&str, &[u8])] = bilder!["anthrazit" "verlauf" "seide" "schichten" "horizont" "sterne" "mond" "berge" "duenen" "stadt" "regen" "quallen" "galaxie" "wellen" "linien" "rauchrot" "rauch" "rot" "glut" "metall" "loch" "schuppen" "nordlicht" "bisher"];

/// Platz unter den Tafeln für die Statuszeile.
pub const FUSS: f32 = 32.0;
/// Abstand der Tafeln zueinander und zum Fensterrand.
pub const SPALT: f32 = 8.0;
/// Breite des gewölbten Randes und Stärke der Brechung in Punkten.
const RAND: f32 = 26.0;
const BRECHUNG: f32 = 62.0;

/// Regler wie in `gemeinsam.json`: 0 aus, 50 normal, 100 doppelt.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Werte {
    pub bild: &'static str,
    pub staerke: f32,
    pub toenung: f32,
    pub unschaerfe: f32,
    pub brechung: f32,
    pub schatten: f32,
    pub ecken: f32,
}
impl Werte {
    pub const NORMAL: Werte = Werte { bild: "rauchrot", staerke: 100.0, toenung: 50.0, unschaerfe: 50.0, brechung: 50.0, schatten: 50.0, ecken: 50.0 };
}
/// Bekannter Hintergrund, sonst der übliche (eigene Bilder gibt es nur in Lunox Deck).
pub fn kennung(id: &str) -> &'static str {
    BILDER.iter().find(|b| b.0 == id).map_or(Werte::NORMAL.bild, |b| b.0)
}

/// Wovon die fertigen Bilder abhängen: Motiv, Stärke, Unschärfe, Farbton, hell.
type Marke = (&'static str, u32, u32, u32, bool, (u8, u32));
type Paar = [ColorImage; 2];

#[derive(Default)]
struct Stand {
    werte: Option<Werte>,
    /// Was in „Polarlicht“ fällt und ob es sich bewegt.
    zeit: Option<(crate::jahreszeit::Art, bool)>,
    grad: f32,
    fertig: Option<(Marke, [TextureHandle; 2], f64)>,
    kommt: Option<(Marke, Receiver<Option<Paar>>)>,
    wechsel: Option<Wechsel>,
    /// Foto des Fensters vor dem Wechsel und seit wann es ausblendet
    blende: Option<(TextureHandle, f64)>,
}

/// Ein Look, der gewählt ist, aber noch nicht gilt.
struct Wechsel {
    marke: Marke,
    bild: Receiver<Option<Paar>>,
    paar: Option<Paar>,
    foto: Option<(Receiver<std::sync::Arc<ColorImage>>, std::time::Instant)>,
}

fn marke(w: &Werte, grad: f32, hell: bool, stand: (u8, u32)) -> Marke {
    (w.bild, w.staerke.round() as u32, w.unschaerfe.round() as u32, grad.round() as u32, hell, stand)
}

/// Darf jetzt umgestellt werden? Bei einem anderen Look erst, wenn sein Bild fertig ist, damit Farben und
/// Hintergrund zusammen wechseln. Bis dahin immer wieder fragen (`wartet`); der zuletzt gefragte Look gilt.
pub fn bereit(ctx: &egui::Context, w: &Werte, grad: f32, hell: bool, stand: (u8, u32), neu: Option<theme::Neu>) -> bool {
    let marke = marke(w, grad, hell, stand);
    STAND.with_borrow_mut(|s| {
        if s.fertig.as_ref().is_none_or(|f| (f.0 .0, f.0 .4, f.0 .5 .0) == (marke.0, marke.4, marke.5 .0)) {
            s.wechsel = None;
            return true;
        }
        if s.wechsel.as_ref().is_none_or(|v| v.marke != marke) {
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(rechnen(marke, neu));
                ctx.request_repaint();
            });
            s.wechsel = Some(Wechsel { marke, bild: rx, paar: None, foto: None });
        }
        let Some(v) = &mut s.wechsel else { return true };
        if v.paar.is_none() {
            match v.bild.try_recv() {
                Ok(Some(p)) => v.paar = Some(p),
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                // ohne Bild gleich umstellen, sonst bliebe der Wechsel hängen
                _ => {
                    s.wechsel = None;
                    return true;
                }
            }
        }
        let Some((foto, seit)) = &v.foto else {
            let (tx, rx) = channel();
            let neu_zeichnen = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |bild| {
                let _ = tx.send(bild);
                neu_zeichnen.request_repaint();
            })));
            v.foto = Some((rx, std::time::Instant::now()));
            ctx.request_repaint();
            return false;
        };
        let jetzt = ctx.input(|i| i.time);
        match foto.try_recv() {
            Ok(bild) => s.blende = Some((ctx.load_texture("look_blende", bild, TextureOptions::LINEAR), jetzt)),
            // Ein verstecktes Fenster liefert kein Foto
            Err(_) if seit.elapsed().as_millis() < 300 => {
                ctx.request_repaint();
                return false;
            }
            Err(_) => {}
        }
        if let Some(Wechsel { marke, paar: Some(p), .. }) = s.wechsel.take() {
            s.fertig = Some((marke, p.map(|i| ctx.load_texture("grund", i, TextureOptions::LINEAR)), jetzt - 10.0));
            // Eine ältere Rechnung, die noch läuft, darf es nicht überschreiben
            s.kommt = None;
        }
        true
    })
}

/// Läuft gerade ein Wechsel, der auf sein Bild wartet?
pub fn wartet() -> bool {
    an() && STAND.with_borrow(|s| s.wechsel.is_some())
}

/// Das Foto von vor dem Wechsel liegt über allem und blendet aus.
fn blenden(ctx: &egui::Context) {
    let ruhe = theme::dauer(ctx, 0.25) as f64;
    let jetzt = ctx.input(|i| i.time);
    STAND.with_borrow_mut(|s| {
        let Some((foto, seit)) = &s.blende else { return };
        let t = if ruhe > 0.0 { ((jetzt - seit) / ruhe) as f32 } else { 1.0 };
        if t >= 1.0 {
            s.blende = None;
            return;
        }
        let ganz = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let oben = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("look_blende"));
        ctx.layer_painter(oben).image(foto.id(), ctx.content_rect(), ganz, Color32::WHITE.gamma_multiply(1.0 - t.max(0.0)));
        ctx.request_repaint();
    });
}
thread_local!(static STAND: RefCell<Stand> = RefCell::default());

/// Neuer Look; `grad` ist der Farbton (0 Signalrot).
pub fn setzen(w: Werte, grad: f32) {
    STAND.with_borrow_mut(|s| (s.werte, s.grad) = (Some(w), grad));
}
/// Kennung des Grundes im Look „Polarlicht“: gerechnet, kein Bild.
pub const POLAR: &str = "polar";
/// Jahreszeit über dem Grund; `bewegt` false: sie steht.
pub fn jahreszeit(z: Option<(crate::jahreszeit::Art, bool)>) {
    STAND.with_borrow_mut(|s| s.zeit = z);
}
fn faellt() -> Option<(crate::jahreszeit::Art, bool)> {
    STAND.with_borrow(|s| s.zeit)
}
/// Die Uhr des Fallenden: steht, wenn nichts fliessen soll.
fn uhr(ctx: &egui::Context, bewegt: bool) -> f32 {
    if bewegt { (ctx.input(|i| i.time) % 36_000.0) as f32 + 40.0 } else { 40.0 }
}

/// Tafeln statt flacher Flächen: nur im Look „Lunox".
pub fn an() -> bool {
    theme::look() == theme::LUNOX
}
fn werte() -> Werte {
    STAND.with_borrow(|s| s.werte.unwrap_or(Werte::NORMAL))
}

/// Einmal pro Bild, vor allem anderen: Bilder nachziehen und den Hintergrund malen.
/// Ohne `sichtbar` nur die Grundfarbe, für versteckte Fenster rechnet kein Faden.
pub fn malen(ctx: &egui::Context, sichtbar: bool) {
    let r = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::background());
    p.rect_filled(r, 0, pal().base);
    if !sichtbar {
        return;
    }
    blenden(ctx);
    let hell = !theme::is_dark();
    let jetzt = ctx.input(|i| i.time);
    STAND.with_borrow_mut(|s| {
        let w = s.werte.unwrap_or(Werte::NORMAL);
        let marke = marke(&w, s.grad, hell, theme::fertig_stand());
        if let Some((m, r)) = &s.kommt {
            match r.try_recv() {
                Ok(paar) => {
                    if let Some(p) = paar {
                        let seit = s.fertig.as_ref().filter(|f| f.0 .5 .0 == m.5 .0).map_or(jetzt, |f| f.2);
                        s.fertig = Some((*m, p.map(|i| ctx.load_texture("grund", i, TextureOptions::LINEAR)), seit));
                    }
                    s.kommt = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => s.kommt = None,
            }
        }
        if s.kommt.is_none() && s.fertig.as_ref().is_none_or(|f| f.0 != marke) {
            let (tx, rx) = channel();
            s.kommt = Some((marke, rx));
            let ctx = ctx.clone();
            let neu = theme::neu();
            std::thread::spawn(move || {
                let _ = tx.send(rechnen(marke, neu));
                ctx.request_repaint();
            });
        }
    });
    let Some((bild, t)) = textur(0, jetzt, theme::dauer(ctx, 0.25) as f64) else { return };
    if t < 1.0 {
        ctx.request_repaint();
    }
    let uv = Rect::from_min_max(ort(r.min, r), ort(r.max, r));
    p.image(bild, r, uv, Color32::WHITE.gamma_multiply(t));
    // Ein Hauch Schatten hält Name, Tabs und Statuszeile lesbar
    let ton = match theme::neu() {
        Some(n) => n.pal.base,
        None if hell => Color32::from_rgb(0xf4, 0xef, 0xec),
        None => Color32::from_rgb(8, 7, 9),
    };
    verlauf(&p, r.with_max_y(r.top() + crate::titlebar::BAR_H), fade(ton, 0.55), Color32::TRANSPARENT);
    verlauf(&p, r.with_min_y(r.bottom() - FUSS), Color32::TRANSPARENT, fade(ton, 0.65));
    if let Some((art, bewegt)) = faellt() {
        crate::jahreszeit::fallen(&p, r, art, uhr(ctx, bewegt), 1.0);
        // Nur im vorderen Fenster: Im Hintergrund soll es nichts kosten
        if bewegt && ctx.input(|i| i.focused) {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
}
fn verlauf(p: &Painter, r: Rect, oben: Color32, unten: Color32) {
    let mut m = Mesh::default();
    for (q, c) in [(r.left_top(), oben), (r.right_top(), oben), (r.right_bottom(), unten), (r.left_bottom(), unten)] {
        m.colored_vertex(q, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}
/// Bild 0 scharf, 1 weich, dazu wie weit es eingeblendet ist.
fn textur(i: usize, jetzt: f64, ruhe: f64) -> Option<(egui::TextureId, f32)> {
    // Das Bild eines anderen Looks läge unter der neuen Tönung und blitzt: bis das neue gerechnet ist, nur die Grundfarbe
    let look = theme::fertig_stand().0;
    STAND.with_borrow(|s| s.fertig.as_ref().filter(|f| f.0 .5 .0 == look).map(|f| (f.1[i].id(), if ruhe > 0.0 { ((jetzt - f.2) / ruhe).clamp(0.0, 1.0) as f32 } else { 1.0 })))
}
/// Fensterstelle im Bild (16:9, füllt das Fenster, überstehendes fällt weg).
fn ort(q: Pos2, fenster: Rect) -> Pos2 {
    let k = (fenster.width() / 16.0).max(fenster.height() / 9.0);
    pos2(0.5, 0.5) + (q - fenster.center()) / vec2(16.0 * k, 9.0 * k)
}

/// Punkte rund um `r`, um `i` nach innen versetzt, mit der Richtung nach außen. Immer gleich viele.
fn ring(r: Rect, radius: f32, i: f32) -> Vec<(Pos2, Vec2)> {
    const N: usize = 10;
    let q = r.shrink(i);
    let e = (radius - i).max(0.0);
    let mut v = Vec::with_capacity(4 * (N + 1));
    for (k, m) in [q.right_top() + vec2(-e, e), q.right_bottom() + vec2(-e, -e), q.left_bottom() + vec2(e, -e), q.left_top() + vec2(e, e)].into_iter().enumerate() {
        for j in 0..=N {
            let n = Vec2::angled((k as f32 - 1.0 + j as f32 / N as f32) * std::f32::consts::FRAC_PI_2);
            v.push((m + n * e, n));
        }
    }
    v
}

/// Tönung der Scheibe in der Mitte. Ein Rest bleibt immer, sonst ist die Schrift nicht zu lesen.
fn toenung(k: f32, hell: bool) -> (Color32, f32) {
    let (c, a) = if hell { (Color32::from_rgb(0xf8, 0xf5, 0xf3), 0.60f32) } else { (Color32::from_rgb(0x19, 0x18, 0x1b), 0.74) };
    let k = k / 50.0;
    (c, if k <= 1.0 { MINDEST + (a - MINDEST) * k } else { a + (0.97 - a) * (k - 1.0) })
}
/// Etwas mehr als in Lunox OS (0,34): hier stehen lange Listen auf der Scheibe.
const MINDEST: f32 = 0.50;
/// So viel dunkler ist die Scheibe in der Mitte als am Rand.
fn mitte(hell: bool) -> f32 {
    if hell { 1.0 } else { 0.62 }
}

/// Abstand vom Tafelrand, ab dem Schrift steht; erst weiter außen wird das Glas klar.
const SCHRIFT_AB: f32 = 12.0;
/// Im Abstand `i` vom Rand: Helligkeit des Bildes und Anteil der Tönung.
fn schicht(i: f32, hell: bool) -> (f32, f32) {
    let x = (1.0 - i.max(0.0) / SCHRIFT_AB).clamp(0.0, 1.0);
    let klar = x * x * (3.0 - 2.0 * x);
    (mitte(hell) + (1.0 - mitte(hell)) * klar, 1.0 - 0.64 * klar)
}

/// Glastafel. `aktiv`: Rand leuchtet in der Akzentfarbe (gewählte Hälfte).
pub fn tafel(p: &Painter, r: Rect, aktiv: bool) {
    if !r.is_positive() {
        return;
    }
    let ctx = p.ctx();
    let (w, hell) = (werte(), !theme::is_dark());
    // Der Schatten reicht über die eigene Spalte hinaus
    let p = &p.with_clip_rect(ctx.content_rect());
    let polar = w.bild == POLAR;
    let radius = (16.0 * w.ecken / 50.0).min(r.width() / 2.0).min(r.height() / 2.0);
    let dunkel = (0.62 * w.schatten / 50.0).min(1.0) * if hell { 0.26 } else { 0.7 };
    let ton = if hell { Color32::from_rgb(51, 26, 15) } else { Color32::BLACK };
    p.add(egui::epaint::Shadow { offset: [0, 8], blur: 22, spread: 0, color: fade(ton, dunkel) }.as_shape(r.shrink(3.0), radius as u8));
    p.rect_filled(r, radius, pal().surface);
    if let Some((bild, t)) = textur(1, ctx.input(|i| i.time), theme::dauer(ctx, 0.25) as f64) {
        let fenster = ctx.content_rect();
        let fein = 0.5 / ctx.pixels_per_point();
        let (farbe, a) = match theme::neu() {
            Some(n) => (n.glas, glas_deckung(hell)),
            None if polar && !hell => (theme::ton(Color32::from_rgb(0x2a, 0x66, 0x74)), 0.52),
            None => toenung(w.toenung, hell),
        };
        let breit = RAND.min(r.width() / 2.0).min(r.height() / 2.0);
        // Von außen nach innen; der erste Ring läuft aus und glättet die Kante
        let stufen = [-fein, fein, 1.5, 3.5, 6.0, 9.0, SCHRIFT_AB, 16.0, 20.0, breit];
        let mut glas = Mesh::with_texture(bild);
        let mut ton_netz = Mesh::default();
        let mut n = 0;
        for (nr, i) in stufen.into_iter().enumerate() {
            let i = i.min(breit);
            let rand = (1.0 - i.max(0.0) / breit).clamp(0.0, 1.0);
            let bogen = 1.0 - (1.0 - rand * rand).max(0.0).sqrt();
            let deckung = if nr == 0 { 0.0 } else { t };
            let (licht, anteil) = schicht(i, hell);
            let grau = Color32::from_gray((licht * 255.0) as u8).gamma_multiply(deckung);
            let punkte = ring(r, radius, i);
            n = punkte.len() as u32;
            for (q, aussen) in punkte {
                let uv = ort(q - aussen * bogen * BRECHUNG * w.brechung / 50.0, fenster);
                glas.vertices.push(egui::epaint::Vertex { pos: q, uv, color: grau });
                ton_netz.colored_vertex(q, fade(farbe, a * anteil * deckung));
            }
        }
        for m in [&mut glas, &mut ton_netz] {
            for k in 0..stufen.len() as u32 - 1 {
                for j in 0..n {
                    let (a, b) = (k * n + j, k * n + (j + 1) % n);
                    m.add_triangle(a, b, a + n);
                    m.add_triangle(b, b + n, a + n);
                }
            }
            let innen = (stufen.len() as u32 - 1) * n;
            for j in 1..n - 1 {
                m.add_triangle(innen, innen + j, innen + j + 1);
            }
        }
        p.add(Shape::mesh(glas));
        p.add(Shape::mesh(ton_netz));
    }
    // Hinter Kacheln scheint das Fallende nur schwach, vor der Schrift liegt nichts
    if let Some((art, bewegt)) = faellt() {
        crate::jahreszeit::fallen(&p.with_clip_rect(r.shrink(radius / 2.0)), ctx.content_rect(), art, uhr(ctx, bewegt), 0.22);
    }
    // Kante: Licht von oben links, Gegenlicht unten rechts
    let rahmen: Vec<Pos2> = ring(r, radius, 0.6).into_iter().map(|q| q.0).collect();
    let akzent = theme::accent();
    let linie = move |_: Rect, q: Pos2| {
        if aktiv {
            return akzent;
        }
        let (h, d) = (r.size() / 2.0, q - r.center());
        let g = ((d.x * 0.5 + d.y * 0.866) / (h.x * 0.5 + h.y * 0.866) * 0.5 + 0.5).clamp(0.0, 1.0);
        // „Polarlicht“: Mint in den beiden Ecken, sonst Weiß
        if polar && !hell && theme::neu().is_none() {
            let t = ((d.x / h.x + d.y / h.y) * 0.25 + 0.5).clamp(0.0, 1.0);
            let mint = ((0.09 - t).max(0.0) / 0.09).max((0.26 - (t - 0.75).abs() * 2.0).max(0.0) * 2.0).min(1.0);
            let weiss = Color32::WHITE.gamma_multiply(if t < 0.3 { 0.34 - 0.8 * t } else if t > 0.88 { 0.6 } else { 0.08 });
            return weiss.lerp_to_gamma(theme::ton(Color32::from_rgb(126, 233, 201)), mint);
        }
        let k = if g < 0.22 { 0.50 - 0.35 * g / 0.22 } else if g < 0.6 { 0.15 - 0.075 * (g - 0.22) / 0.38 } else { 0.075 + 0.225 * (g - 0.6) / 0.4 };
        Color32::WHITE.gamma_multiply(if hell { (k * 1.7).min(1.0) } else { k })
    };
    if hell {
        p.rect_stroke(r, radius, Stroke::new(1.0, fade(Color32::from_rgb(26, 13, 8), 0.16)), egui::StrokeKind::Outside);
    }
    p.add(egui::epaint::PathShape::closed_line(rahmen, egui::epaint::PathStroke::new_uv(1.2, linie)));
    if matches!(faellt(), Some((crate::jahreszeit::Art::Winter, _))) {
        crate::jahreszeit::schnee(p, r, radius);
    }
}

// ---------- Umfärben ----------

fn rechnen((id, staerke, unschaerfe, grad, hell, (nr, _)): Marke, neu: Option<theme::Neu>) -> Option<Paar> {
    let neu = neu.filter(|_| id == POLAR);
    let roh = if id == POLAR {
        neu.and_then(|n| crate::look_grund::bild(n.nr, &n.grund)).unwrap_or_else(|| polarlicht(hell, nr as usize))
    } else {
        image::load_from_memory_with_format(BILDER.iter().find(|b| b.0 == id)?.1, image::ImageFormat::Jpeg).ok()?.into_rgb8()
    };
    let (b, h) = (roh.width() as usize, roh.height() as usize);
    let anzeige: [f32; 256] = std::array::from_fn(|i| (i as f32 / 255.0).powi(2));
    let linear = anzeige.map(|v| v.powf(2.2));
    // Der Deckel aus `fertig` in bilder.wgsl: gespeichert ist Stärke 100
    let k = (staerke as f32 / 100.0).powf(1.5);
    let mut px: Vec<[f32; 3]> = Vec::with_capacity(b * h);
    for (y, zeile) in roh.as_raw().chunks_exact(b * 3).enumerate() {
        let tief = y as f32 / h as f32;
        for p in zeile.chunks_exact(3) {
            let mut c = [0, 1, 2].map(|i| anzeige[p[i] as usize]);
            if id == POLAR {
                // schon fertig gerechnet: Das Rot des Farbtons kommt darin nicht vor
                px.push(p_roh(p));
                continue;
            }
            if staerke != 100 {
                let l = (0.2126 * linear[p[0] as usize] + 0.7152 * linear[p[1] as usize] + 0.0722 * linear[p[2] as usize]) / 0.0784;
                let l = l.min(0.98) / (1.0 - l.min(0.98));
                let f = (k * (1.0 + l) / (1.0 + k * l)).powf(1.0 / 2.2);
                c = c.map(|x| x * f);
            }
            c = farbkreis(c, grad as f32);
            px.push(if hell { blatt(c, tief) } else { c });
        }
    }
    // Weich: in halber Größe, so stark wie der Regler „Milchglas" in Lunox OS
    let (hb, hh) = (b / 2, h / 2);
    let mut weich: Vec<[f32; 3]> = (0..hb * hh)
        .map(|i| {
            let o = i / hb * 2 * b + i % hb * 2;
            let q = [px[o], px[o + 1], px[o + b], px[o + b + 1]];
            std::array::from_fn(|c| q.iter().map(|p| p[c]).sum::<f32>() / 4.0)
        })
        .collect();
    let stufe = (2.6 * unschaerfe as f32 / 50.0).min(4.6);
    let radius = (2f32.powf(stufe) * 0.9).round().max(1.0) as usize;
    for _ in 0..2 {
        weich = verwischen(&weich, hb, hh, radius);
        weich = verwischen(&weich, hh, hb, radius);
    }
    if let Some(n) = neu {
        // Scharf liegen nur Name, Tabs und Statuszeile darauf, weich die Listen unter der Scheibe
        je_punkt(&mut px, |c| *c = gedimmt(*c, n.pal.faint, n.pal.base, 1.0, 0.0));
        let (licht, anteil) = schicht(SCHRIFT_AB, hell);
        je_punkt(&mut weich, |c| *c = gedimmt(*c, n.pal.faint, n.glas, licht, glas_deckung(hell) * anteil));
    } else {
        let blass = theme::lunox_faint(hell);
        weich.iter_mut().for_each(|c| *c = lesbar(*c, blass, hell));
    }
    Some([als_bild(&px, b, h), als_bild(&weich, hb, hh)])
}
fn p_roh(p: &[u8]) -> [f32; 3] {
    [0, 1, 2].map(|i| p[i] as f32 / 255.0)
}
/// Grund von „Polarlicht“ (`fs_polar` in grund.wgsl von Lunox Deck): Petrol, Licht oben rechts und unten links.
fn polarlicht(hell: bool, nr: usize) -> image::RgbImage {
    let farbe = |x: u32| [(x >> 16) as u8 as f32, (x >> 8) as u8 as f32, x as u8 as f32];
    let [grund, unten, oben] = if hell { [0xcee4eb, 0xb9d9e3, 0xf4fcfe] } else { [0x031b21, 0x00313c, 0x003f4d] }.map(|x| {
        let [r, g, b] = farbe(x).map(|v| v as u8);
        let c = theme::ton_fuer(nr, Color32::from_rgb(r, g, b));
        [c.r() as f32, c.g() as f32, c.b() as f32]
    });
    image::RgbImage::from_fn(640, 360, |x, y| {
        let (x, y) = (x as f32 * 2.5, y as f32 * 2.5);
        let fleck = |mx: f32, my: f32, hx: f32, hy: f32| (1.0 - ((x - mx) / hx).hypot((y - my) / hy)).clamp(0.0, 1.0);
        let (l, r) = (fleck(260.0, 1010.0, 1000.0, 680.0), fleck(1330.0, -120.0, 1200.0, 700.0));
        image::Rgb(std::array::from_fn(|i| {
            let a = grund[i] + (unten[i] - grund[i]) * l;
            (a + (oben[i] - a) * r).round() as u8
        }))
    })
}
/// Deckkraft der Scheibe in den sechs neuen Looks.
fn glas_deckung(hell: bool) -> f32 {
    if hell { 0.7 } else { 0.6 }
}
/// `f` auf jeden Punkt, verteilt auf alle Kerne: So wartet der Wechsel des Looks kaum.
fn je_punkt(v: &mut [[f32; 3]], f: impl Fn(&mut [f32; 3]) + Sync) {
    let teil = v.len().div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get())).max(1);
    std::thread::scope(|s| {
        for stueck in v.chunks_mut(teil) {
            let f = &f;
            s.spawn(move || stueck.iter_mut().for_each(f));
        }
    });
}
/// Zur Zielfarbe hin, bis die blasseste Schrift darauf lesbar ist: Bild mal `licht`, darüber `ziel` mit `deckung`.
fn gedimmt(mut c: [f32; 3], blass: Color32, ziel: Color32, licht: f32, deckung: f32) -> [f32; 3] {
    let hin = [ziel.r(), ziel.g(), ziel.b()].map(|x| x as f32 / 255.0);
    for _ in 0..60 {
        let [r, g, b] = c.map(|x| (x * licht * 255.0).round() as u8);
        if theme::contrast(blass, Color32::from_rgb(r, g, b).lerp_to_gamma(ziel, deckung)) >= 4.5 {
            break;
        }
        c = std::array::from_fn(|i| c[i] + (hin[i] - c[i]) * 0.08);
    }
    c
}
/// Farbe, die bei klarstem Glas hinter der Schrift ankommt.
fn dahinter(c: [f32; 3], hell: bool) -> Color32 {
    let ((licht, anteil), (farbe, a)) = (schicht(SCHRIFT_AB, hell), toenung(0.0, hell));
    let [r, g, b] = c.map(|x| (x * licht * 255.0).round() as u8);
    Color32::from_rgb(r, g, b).lerp_to_gamma(farbe, a * anteil)
}
/// Zu helle (im Hellen zu dunkle) Stellen so weit zurücknehmen, dass die blasseste Schrift darauf lesbar bleibt.
/// Trifft vor allem Grün, Gelb und Türkis, die bei gleicher Stärke viel heller wirken als Rot.
fn lesbar(mut c: [f32; 3], blass: Color32, hell: bool) -> [f32; 3] {
    while theme::contrast(blass, dahinter(c, hell)) < 4.6 {
        c = c.map(|x| if hell { x + (1.0 - x) * 0.06 } else { x * 0.96 });
    }
    c
}
/// Mittelwert je Zeile über `2 r + 1` Punkte; das Ergebnis liegt gekippt, zweimal gerufen steht es wieder richtig.
fn verwischen(v: &[[f32; 3]], b: usize, h: usize, r: usize) -> Vec<[f32; 3]> {
    let mut aus = vec![[0.0; 3]; b * h];
    let n = (2 * r + 1) as f32;
    for y in 0..h {
        let z = &v[y * b..(y + 1) * b];
        let bei = |x: isize| z[x.clamp(0, b as isize - 1) as usize];
        for c in 0..3 {
            let mut s: f32 = (-(r as isize)..=r as isize).map(|x| bei(x)[c]).sum();
            for x in 0..b {
                aus[x * h + y][c] = s / n;
                s += bei((x + r + 1) as isize)[c] - bei(x as isize - r as isize)[c];
            }
        }
    }
    aus
}
/// Mit feinem Korn gegen Streifen in den dunklen Verläufen.
fn als_bild(v: &[[f32; 3]], b: usize, h: usize) -> ColorImage {
    let px = v.iter().enumerate().map(|(i, c)| {
        let korn = (52.982_918 * ((i % b) as f32 * 0.067_110_56 + (i / b) as f32 * 0.005_837_15).fract()).fract();
        let [r, g, b] = c.map(|x| (x * 255.0 + korn) as u8);
        Color32::from_rgb(r, g, b)
    });
    ColorImage::new([b, h], px.collect())
}
/// Alle Farben um `grad` weiterdrehen (wie `palette::farbkreis` in Lunox OS).
fn farbkreis(f: [f32; 3], grad: f32) -> [f32; 3] {
    let (hoch, nied) = (f[0].max(f[1]).max(f[2]), f[0].min(f[1]).min(f[2]));
    let d = hoch - nied;
    if d < 1e-5 || grad == 0.0 {
        return f;
    }
    let t = if hoch == f[0] { (f[1] - f[2]) / d } else if hoch == f[1] { (f[2] - f[0]) / d + 2.0 } else { (f[0] - f[1]) / d + 4.0 };
    let t = (t / 6.0 + grad / 360.0).rem_euclid(1.0);
    [0.0, 2.0 / 3.0, 1.0 / 3.0].map(|v| nied + d * (((t + v).fract() * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0))
}
/// Im Hellen färbt das Motiv ein helles Blatt, statt im Dunkeln zu leuchten (Ende von `fs_grund`).
fn blatt(c: [f32; 3], y: f32) -> [f32; 3] {
    let l = c[0].max(c[1]).max(c[2]);
    let k = (l * 0.85).clamp(0.0, 0.58);
    let (oben, unten) = ([0.965, 0.955, 0.948], [0.905, 0.890, 0.882]);
    std::array::from_fn(|i| {
        let ton = 1.0 + (c[i] / l.max(1e-4) - 1.0) * 0.62;
        let b: f32 = oben[i] + (unten[i] - oben[i]) * y;
        b + (ton * 0.98 - b) * k
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein anderer Look gilt erst mit seinem Bild; wer zurückklickt, bekommt sofort den alten.
    #[test]
    fn look_wechselt_erst_mit_dem_bild() {
        let ctx = egui::Context::default();
        let w = Werte { bild: POLAR, ..Werte::NORMAL };
        assert!(bereit(&ctx, &w, 0.0, false, (0, 0), None), "ohne Bild gleich");
        let leer = ctx.load_texture("t", ColorImage::filled([1, 1], Color32::BLACK), TextureOptions::LINEAR);
        STAND.with_borrow_mut(|s| s.fertig = Some((marke(&w, 0.0, false, (0, 0)), [leer.clone(), leer], 0.0)));
        let offen = || STAND.with_borrow(|s| s.wechsel.is_some());
        assert!(!bereit(&ctx, &w, 0.0, false, (3, 0), None) && offen());
        assert!(bereit(&ctx, &w, 0.0, false, (0, 0), None) && !offen());
        // Hell und dunkel wechseln ebenso erst mit dem Bild
        assert!(!bereit(&ctx, &w, 0.0, true, (0, 0), None));
        // Fertig gerechnet und ohne Foto (verstecktes Fenster): nach kurzer Frist doch
        let ende = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !bereit(&ctx, &w, 0.0, false, (4, 0), None) {
            assert!(std::time::Instant::now() < ende);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(STAND.with_borrow(|s| s.fertig.as_ref().map(|f| f.0 .5 .0)), Some(4));
    }

    /// Schwächste Schrift auf der ungünstigsten Stelle jedes Motivs, in jedem Farbton, bei ganz klarem Glas.
    #[test]
    fn schrift_bleibt_auf_jedem_motiv_lesbar() {
        std::thread::scope(|s| {
            for id in BILDER.iter().map(|b| &b.0).chain([&POLAR]) {
                s.spawn(move || {
                    for (hell, grad) in [false, true].into_iter().flat_map(|h| [0, 60, 120, 180, 240, 300].map(|g| (h, g))) {
                        let [_, weich] = rechnen((id, 100, 0, grad, hell, (0, 0)), None).unwrap();
                        let k = weich.pixels.iter().step_by(7).map(|p| {
                            let grund = dahinter([p.r(), p.g(), p.b()].map(|x| x as f32 / 255.0), hell);
                            theme::contrast(theme::lunox_faint(hell), grund)
                        });
                        let k = k.fold(f32::MAX, f32::min);
                        assert!(k >= 4.5, "{id}, hell {hell}, Farbton {grad}: {k:.2}");
                    }
                });
            }
        });
    }

    #[test]
    fn schrift_bleibt_auf_polarlicht_lesbar() {
        theme::set_look(theme::LUNOX);
        theme::set_polar(true);
        let [_, weich] = rechnen((POLAR, 100, 50, 0, false, (0, 0)), None).unwrap();
        let pl = pal();
        let rot = theme::readable(Color32::from_rgb(255, 58, 66), pl.field);
        let k = weich.pixels.iter().step_by(7).map(|p| {
            let [r, g, b] = [p.r(), p.g(), p.b()].map(|x| (x as f32 * mitte(false)) as u8);
            let grund = Color32::from_rgb(r, g, b).lerp_to_gamma(Color32::from_rgb(0x2a, 0x66, 0x74), 0.52);
            theme::contrast(pl.faint, grund).min(theme::contrast(rot, grund))
        });
        let k = k.fold(f32::MAX, f32::min);
        theme::set_polar(false);
        assert!(k >= 4.5, "{k:.2}");
    }

    #[test]
    fn unbekanntes_motiv_faellt_auf_das_uebliche() {
        assert_eq!((kennung("quallen"), kennung("eigen-7")), ("quallen", "rauchrot"));
    }
}
