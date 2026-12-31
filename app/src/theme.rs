//! Flinks Aussehen an einer Stelle: Akzentfarbe, Flächen, gezeichnete Symbole.
//!
//! Alles wird mit wenigen Formen gemalt (keine Bilder, keine Unschärfe), damit es bei jeder
//! Skalierung scharf bleibt und nichts kostet. Animationen laufen nur kurz (Hover, Wechsel).

use crate::looks;
use std::sync::RwLock;
use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

/// Akzentfarben zur Auswahl (Name, Farbe). Index 0 ist der Standard.
pub const ACCENTS: [(&str, Color32); 5] = [
    ("Orange", Color32::from_rgb(255, 128, 44)),
    ("Blau", Color32::from_rgb(62, 148, 255)),
    ("Grün", Color32::from_rgb(38, 196, 128)),
    ("Violett", Color32::from_rgb(150, 112, 255)),
    ("Signalrot", Color32::from_rgb(255, 58, 66)),
];

static ACCENT_IDX: AtomicU8 = AtomicU8::new(0);
static DARK: AtomicBool = AtomicBool::new(true);
static LOOK: AtomicU8 = AtomicU8::new(0);
/// Im Look „Lunox“: der Stil „Polarlicht“.
static POLARLICHT: AtomicBool = AtomicBool::new(false);
/// Akzent aus dem gemeinsamen Farbton (0 = keiner, dann gilt `ACCENT_IDX`): Warn-Bit, dann RGB.
static HUE_ACCENT: AtomicU32 = AtomicU32::new(0);

/// Aussehen zur Auswahl (nur Dunkel-Modus ändert die Farben): Klassisch, Ruhig, Karten, Glut.
pub const LOOKS: [&str; 5] = ["Klassisch", "Ruhig", "Karten", "Glut", "Lunox"];
/// Der Look aller Lunox-Programme, hell und dunkel. Standard bei neuer Einrichtung.
pub const LUNOX: u8 = 4;
/// Akzent dazu.
pub const SIGNALROT: u8 = 4;
/// Standard bleibt Klassisch; „Glut" läuft mit Bewegung (Hintergrund, Funken).

/// Fertige Looks, wie sie in `aussehen.look` stehen (gemeinsam mit den anderen Programmen); "" ist keiner.
pub const FERTIG: [&str; 11] = ["", "polarlicht", "lunox", "morgen", "nacht", "himmel", "kupfer", "schwarz", "nordlicht", "cover", "porzellan"];
/// Farbton, bei dem ein Look seine eigene Hauptfarbe zeigt.
pub const GRUNDTON: [f32; 11] = [0.0, 0.0, 0.0, 336.0, 216.0, 0.0, 30.0, 0.0, 146.0, 0.0, 222.0];
/// Ab hier die sechs Looks mit eigenen Farben aus `looks.rs`.
const NEUE_AB: usize = 5;

/// Stelle in `FERTIG`, 0 für unbekannt.
pub fn fertig_nr(kennung: &str) -> usize {
    FERTIG.iter().position(|f| *f == kennung).unwrap_or(0)
}

static NR: AtomicU8 = AtomicU8::new(0);
static STEMPEL: AtomicU32 = AtomicU32::new(0);
static NEU: RwLock<Option<Neu>> = RwLock::new(None);

/// Die Farben eines der sechs Looks für die Flächen von Files.
#[derive(Clone, Copy)]
pub struct Neu {
    /// Stelle in `looks::NEUE`
    pub nr: usize,
    pub pal: Pal,
    pub akzent: Color32,
    /// gewählte Zeile
    pub wahl: Color32,
    /// Zweitfarbe für Messwerte
    pub zweit: Color32,
    pub grund: looks::Grund,
    /// Ton der Glastafeln
    pub glas: Color32,
}

fn farbe(f: looks::Farbe) -> Color32 {
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Color32::from_rgb(b(f[0]), b(f[1]), b(f[2]))
}

/// `i`: Stelle in `looks::NEUE`. Himmel: klar über der Mitte von Deutschland, wie in der Notch.
fn neu_farben(i: usize, hell: bool, unix: f64, stunde: f32, dreh: f32) -> Neu {
    let (hoehe, richtung) = looks::sonne(unix, 51.2, 10.4);
    let welt = looks::Welt { stunde, hoehe, richtung, mond: looks::mondphase(unix), wetter: 1 };
    let f = looks::farben(i, hell, &welt, &looks::Cover::default(), dreh);
    let (s, t) = (&f.stoffe, &f.schrift);
    let (decke, t1) = (farbe(s.glas_decke), farbe(t.t1));
    // Das Cover rechnet seinen Boden auch im Hellen dunkel
    let boden = if hell && looks::NEUE[i] == "cover" { decke } else { farbe(f.grund.boden) };
    let field = decke.lerp_to_gamma(t1, 0.07);
    let raised = decke.lerp_to_gamma(t1, 0.05);
    let lesbar = |c: looks::Farbe| readable(farbe(c), field);
    let t1a = |a: u8| Color32::from_rgba_unmultiplied(t1.r(), t1.g(), t1.b(), a);
    let pal = Pal {
        base: boden,
        side: decke.lerp_to_gamma(boden, 0.5),
        surface: decke,
        field,
        raised,
        hover: t1a(18),
        line: t1a(30),
        text: lesbar(t.t1),
        strong: lesbar(t.t1),
        weak: lesbar(t.t2),
        faint: lesbar(t.t3),
    };
    let w = s.wahl;
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Neu {
        nr: i,
        pal,
        akzent: farbe(s.rot_b),
        wahl: Color32::from_rgba_premultiplied(b(w[0]), b(w[1]), b(w[2]), b(w[3])),
        zweit: readable(farbe(s.zweit), decke),
        grund: f.grund,
        glas: decke,
    }
}

/// Look wählen. `unix` und `stunde` zählen nur für „Echter Himmel“, `farbton` dreht nur die Hauptfarbe.
pub fn set_fertig(nr: usize, hell: bool, farbton: f32, unix: u64, stunde: f32) {
    *NEU.write().unwrap() = neu_wunsch(nr, hell, farbton, unix, stunde);
    NR.store(nr as u8, Ordering::Relaxed);
    STEMPEL.store((unix / 600) as u32, Ordering::Relaxed);
}

/// Die Farben, die `set_fertig` mit denselben Angaben setzen würde.
pub fn neu_wunsch(nr: usize, hell: bool, farbton: f32, unix: u64, stunde: f32) -> Option<Neu> {
    (nr >= NEUE_AB).then(|| {
        let dreh = (farbton - GRUNDTON[nr] + 540.0).rem_euclid(360.0) - 180.0;
        neu_farben(nr - NEUE_AB, hell, unix as f64, stunde, dreh)
    })
}

/// `fertig_stand`, wie er nach `set_fertig` wäre.
pub fn stand_fuer(nr: usize, unix: u64) -> (u8, u32) {
    (nr as u8, if nr == NEUE_AB { (unix / 600) as u32 } else { 0 })
}

/// Look und Zehn-Minuten-Schritt: ändert sich eins, ist der Grund neu zu rechnen. Der Schritt ist nur beim Himmel nicht 0.
pub fn fertig_stand() -> (u8, u32) {
    let nr = NR.load(Ordering::Relaxed);
    (nr, if nr as usize == NEUE_AB { STEMPEL.load(Ordering::Relaxed) } else { 0 })
}

/// Einer der sechs Looks, wenn er gerade gilt.
pub fn neu() -> Option<Neu> {
    if !polar() {
        return None;
    }
    *NEU.read().unwrap()
}

/// Petrol und Mint im Ton von Lunox, Morgenrot oder Nachtblau; sonst unverändert.
pub fn ton(c: Color32) -> Color32 {
    ton_fuer(NR.load(Ordering::Relaxed) as usize, c)
}

/// Dasselbe für einen Look, der noch nicht gilt.
pub fn ton_fuer(nr: usize, c: Color32) -> Color32 {
    if !(2..NEUE_AB).contains(&nr) {
        return c;
    }
    let w = std::array::from_fn(|i| (i + 2 == nr) as u8 as f32);
    let [r, g, b, a] = c.to_srgba_unmultiplied().map(|x| x as f32 / 255.0);
    let o = looks::toenen([r, g, b, a], w).map(|x| (x * 255.0 + 0.5) as u8);
    Color32::from_rgba_unmultiplied(o[0], o[1], o[2], o[3])
}

pub fn set_polar(an: bool) {
    POLARLICHT.store(an, Ordering::Relaxed);
}

pub fn polar() -> bool {
    look() == LUNOX && POLARLICHT.load(Ordering::Relaxed)
}

/// Zweitfarbe von „Polarlicht“ für Messwerte: Mint.
pub fn messfarbe() -> Color32 {
    if let Some(n) = neu() {
        return n.zweit;
    }
    if is_dark() { ton(Color32::from_rgb(126, 233, 201)) } else { Color32::from_rgb(0, 121, 91) }
}

pub fn set_look(i: u8) {
    LOOK.store(i.min(LOOKS.len() as u8 - 1), Ordering::Relaxed);
}

pub fn look() -> u8 {
    LOOK.load(Ordering::Relaxed)
}

/// Look „Glut" im Stil des Kommandozentralen-Geräts: Karten, Glühen im Hintergrund, Funken, LED-Markierung.
pub fn geraet() -> bool {
    look() == 3 && is_dark()
}

/// Kachel wie in der Kommandozentrale: leichter Verlauf #232327 → #1a1a1d, feiner heller Rand (weiß 8 %).
pub fn tile(p: &egui::Painter, rect: Rect, radius: u8) {
    let rr = (radius as f32).min(rect.height() * 0.5).min(rect.width() * 0.5);
    let top = Color32::from_rgb(0x23, 0x23, 0x27);
    let bot = Color32::from_rgb(0x1a, 0x1a, 0x1d);
    let mut pts: Vec<Pos2> = Vec::new();
    let corners = [
        (pos2(rect.right() - rr, rect.top() + rr), -90.0f32),
        (pos2(rect.right() - rr, rect.bottom() - rr), 0.0),
        (pos2(rect.left() + rr, rect.bottom() - rr), 90.0),
        (pos2(rect.left() + rr, rect.top() + rr), 180.0),
    ];
    for (c, start) in corners {
        for i in 0..=8 {
            let a = (start + i as f32 * 90.0 / 8.0).to_radians();
            pts.push(pos2(c.x + a.cos() * rr, c.y + a.sin() * rr));
        }
    }
    let mut mesh = egui::Mesh::default();
    let h = rect.height().max(1.0);
    let col = |y: f32| top.lerp_to_gamma(bot, ((y - rect.top()) / h).clamp(0.0, 1.0));
    mesh.colored_vertex(rect.center(), col(rect.center().y));
    for q in &pts {
        mesh.colored_vertex(*q, col(q.y));
    }
    let n = pts.len() as u32;
    for i in 1..=n {
        mesh.add_triangle(0, i, if i == n { 1 } else { i + 1 });
    }
    p.add(Shape::mesh(mesh));
    p.rect_stroke(rect, CornerRadius::same(radius), Stroke::new(1.0, Color32::from_white_alpha(20)), StrokeKind::Inside);
}

/// Zahlen und Größen im Look „Glut" in Orange (Akzent), sonst die übergebene Farbe.
pub fn num_color(default: Color32) -> Color32 {
    // etwas aufgehellt: so bleibt auch Violett auf der Auswahlzeile über 4,5:1
    if geraet() { accent().lerp_to_gamma(Color32::WHITE, 0.2) } else { default }
}

/// Hintergrund im Look „Glut": nachtschwarz mit ganz schwachen Glutflecken und wenigen Glühpunkten.
/// Steht still (keine Animation, kein Dauer-Neuzeichnen).
pub fn backdrop(ctx: &egui::Context) {
    let screen = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::background());
    p.rect_filled(screen, 0, Color32::from_rgb(10, 10, 11));
    let blobs: [([u8; 3], f32, f32, f32); 3] = [([255, 106, 44], 0.04, 1.02, 0.55), ([255, 160, 50], 0.98, -0.02, 0.48), ([190, 50, 30], 0.62, 1.08, 0.42)];
    let diag = screen.width().max(screen.height());
    for (c, fx, fy, size) in blobs {
        let (cx, cy, rad) = (screen.left() + screen.width() * fx, screen.top() + screen.height() * fy, diag * size);
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(pos2(cx, cy), Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 20));
        let n = 28;
        for i in 0..=n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(pos2(cx + a.cos() * rad, cy + a.sin() * rad), Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 0));
        }
        for i in 1..=n {
            mesh.add_triangle(0, i, i + 1);
        }
        p.add(Shape::mesh(mesh));
    }
    for i in 0..14u32 {
        let s1 = (i as f32 * 12.9898).sin() * 43758.547;
        let r1 = s1 - s1.floor();
        let s2 = ((i as f32 + 3.0) * 78.233).sin() * 12345.678;
        let r2 = s2 - s2.floor();
        let pos = pos2(screen.left() + screen.width() * r1, screen.bottom() - screen.height() * (0.08 + 0.7 * r2));
        let a = 0.25 + 0.5 * r2;
        p.circle_filled(pos, 1.0 + r1 * 1.2, Color32::from_rgba_unmultiplied(255, 176, 90, (a * 34.0) as u8));
    }
}

/// Eckenradius für Auswahl und Hover je nach Aussehen.
pub fn radius() -> u8 {
    match look() { 1 => 11, 2 => 6, 3 => 11, LUNOX => 10, _ => 8 }
}

/// Auswahl-Fläche zeichnen (Seitenleiste und Liste): je Aussehen anders.
pub fn paint_selection(p: &egui::Painter, rect: Rect, bar_h: f32) {
    let r = CornerRadius::same(radius());
    let dark = is_dark();
    match look() {
        1 => {
            p.rect_filled(rect, r, accent_a(if dark { 26 } else { 34 }));
        }
        2 => {
            p.rect_filled(rect, r, accent_a(if dark { 64 } else { 50 }));
            p.rect_stroke(rect, r, Stroke::new(1.0, accent_a(130)), StrokeKind::Inside);
        }
        3 => {
            // Gerät: kein volles Orange, nur ein schmaler leuchtender Balken links und ein Hauch Aufhellung
            p.rect_filled(rect, r, Color32::from_white_alpha(9));
            let h = if bar_h > 0.0 { bar_h.min(rect.height() - 12.0) } else { rect.height() - 12.0 };
            let bar = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(3.0, h.max(8.0)));
            p.rect_filled(bar.expand2(vec2(4.0, 2.0)), CornerRadius::same(5), accent_a(34));
            p.rect_filled(bar, CornerRadius::same(2), accent());
        }
        // Gewählte Dateizeile in Petrol statt Rot
        LUNOX if bar_h == 0.0 && neu().is_some() => {
            p.rect_filled(rect, r, neu().map_or(Color32::TRANSPARENT, |n| n.wahl));
        }
        LUNOX if bar_h == 0.0 && polar() && dark => {
            p.rect_filled(rect, r, ton(Color32::from_rgba_unmultiplied(38, 129, 151, 128)));
        }
        // Nur Seitenleiste (mit Strich): Dateizeilen bleiben flach und ruhig
        LUNOX if bar_h > 0.0 && crate::relief::an() => {
            // Eingedrückt mit leuchtendem Strich davor, wie in Lunox Deck
            crate::relief::malen(p, rect, crate::relief::Art::Gedrueckt, 9.0, 1.0);
            let bar = Rect::from_center_size(pos2(rect.left() - 4.0, rect.top() + 7.0 + bar_h / 2.0), vec2(3.0, bar_h));
            p.rect_filled(bar.expand2(vec2(2.0, 1.0)), CornerRadius::same(4), accent_a(50));
            p.rect_filled(bar, CornerRadius::same(2), accent());
        }
        _ => {
            p.rect_filled(rect, r, accent_a(if dark { 34 } else { 40 }));
            p.rect_filled(Rect::from_min_size(pos2(rect.left() - 6.0, rect.top() + 7.0), vec2(3.0, bar_h)), CornerRadius::same(2), accent());
        }
    }
}

/// Farbton in Grad einer Akzentfarbe, 0 ist Signalrot.
pub fn hue_of(i: usize) -> f32 {
    if i == SIGNALROT as usize {
        return 0.0;
    }
    let c = egui::ecolor::Hsva::from(ACCENTS[i].1);
    (c.h * 360.0).round()
}

/// Leuchtende Farbe zum Farbton, auf dunklem Grund immer gut lesbar.
fn from_hue(deg: f32) -> Color32 {
    if let Some(i) = (0..ACCENTS.len()).find(|i| (hue_of(*i) - deg).abs() < 1.0) {
        return ACCENTS[i].1;
    }
    let [r, g, b] = egui::ecolor::rgb_from_hsv((deg / 360.0, 0.72, 1.0)).map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
    readable(Color32::from_rgb(r, g, b), Color32::from_rgb(24, 21, 24))
}

fn lum(c: Color32) -> f32 {
    let l = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
}

pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c` so weit abdunkeln oder aufhellen, bis es auf `ground` lesbar ist (4,5:1).
pub fn readable(c: Color32, ground: Color32) -> Color32 {
    let to = if lum(ground) > 0.3 { Color32::BLACK } else { Color32::WHITE };
    (0..=20).map(|i| c.lerp_to_gamma(to, i as f32 * 0.05)).find(|f| contrast(*f, ground) >= 4.5).unwrap_or(to)
}

pub fn set_accent(i: u8) {
    ACCENT_IDX.store(i.min(ACCENTS.len() as u8 - 1), Ordering::Relaxed);
}

pub fn accent_index() -> u8 {
    ACCENT_IDX.load(Ordering::Relaxed)
}

pub fn accent() -> Color32 {
    if let Some(n) = neu() {
        return n.akzent;
    }
    let h = HUE_ACCENT.load(Ordering::Relaxed);
    if h != 0 {
        return Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
    }
    ACCENTS[accent_index() as usize].1
}

/// Akzent mit Deckkraft (0–255).
pub fn accent_a(a: u8) -> Color32 {
    let c = accent();
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Akzent als Text auf hellem Grund etwas dunkler, damit er lesbar bleibt.
pub fn accent_text() -> Color32 {
    // auf Petrol ist das satte Rot zu schwach: so weit aufhellen, bis es lesbar ist
    if neu().is_some() || (polar() && is_dark()) { readable(accent(), pal().field) } else if is_dark() { accent() } else { accent().lerp_to_gamma(Color32::BLACK, 0.18) }
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// Warnfarbe. Neben einem roten Akzent fiele Rot nicht auf, dann warnt Gelb (wie in Lunox Deck).
pub fn danger() -> Color32 {
    if let Some(n) = neu() {
        return neu_warnt(&n, is_dark());
    }
    let h = HUE_ACCENT.load(Ordering::Relaxed);
    let reddish = if h != 0 { h >> 25 & 1 == 1 } else { accent_index() == SIGNALROT };
    warnfarbe(reddish, is_dark())
}

fn neu_warnt(n: &Neu, dunkel: bool) -> Color32 {
    let rot = !(28.0 / 360.0..=325.0 / 360.0).contains(&egui::ecolor::Hsva::from(n.akzent).h);
    readable(warnfarbe(rot, dunkel), n.pal.field)
}

fn warnfarbe(reddish: bool, dunkel: bool) -> Color32 {
    match (reddish, dunkel) {
        (true, true) => Color32::from_rgb(255, 207, 74),
        (true, false) => Color32::from_rgb(138, 92, 0),
        _ => Color32::from_rgb(240, 84, 84),
    }
}

/// Flächen von hinten nach vorne.
#[derive(Clone, Copy)]
pub struct Pal {
    /// obere Leiste (Tabs), hinterste Ebene
    pub base: Color32,
    /// Seitenleiste
    pub side: Color32,
    /// Inhalt (Liste, Werkzeugleiste, gewählter Tab)
    pub surface: Color32,
    /// Eingabefelder, Karten
    pub field: Color32,
    /// erhöhte Fläche (Menüs, Hover)
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub strong: Color32,
    pub weak: Color32,
    pub faint: Color32,
}

/// Blasseste Schrift im Look „Lunox", daran misst sich das Glas.
pub fn lunox_faint(hell: bool) -> Color32 {
    if hell { Color32::from_rgb(90, 80, 75) } else { Color32::from_rgb(160, 160, 170) }
}

pub fn pal() -> Pal {
    if let Some(n) = neu() {
        n.pal
    } else if polar() && is_dark() {
        Pal {
            base: ton(Color32::from_rgb(3, 27, 33)), side: ton(Color32::from_rgb(14, 50, 60)), surface: ton(Color32::from_rgb(22, 63, 74)),
            field: ton(Color32::from_rgb(34, 77, 88)), raised: ton(Color32::from_rgb(24, 66, 77)), hover: Color32::from_white_alpha(16),
            line: Color32::from_white_alpha(28), text: Color32::from_rgb(232, 242, 244), strong: Color32::WHITE,
            weak: Color32::from_rgb(205, 224, 229), faint: Color32::from_rgb(188, 212, 219),
        }
    } else if look() == LUNOX && is_dark() {
        Pal {
            base: Color32::from_rgb(10, 8, 10), side: Color32::from_rgb(16, 13, 16), surface: Color32::from_rgb(24, 21, 24),
            field: Color32::from_rgb(38, 34, 38), raised: Color32::from_rgb(35, 31, 35), hover: Color32::from_white_alpha(12),
            line: Color32::from_white_alpha(18), text: Color32::from_rgb(230, 228, 232), strong: Color32::from_rgb(246, 246, 247),
            weak: Color32::from_rgb(194, 194, 203), faint: lunox_faint(false),
        }
    } else if look() == LUNOX {
        Pal {
            base: Color32::from_rgb(224, 216, 213), side: Color32::from_rgb(236, 230, 227), surface: Color32::from_rgb(248, 245, 243),
            field: Color32::from_rgb(236, 230, 227), raised: Color32::from_rgb(253, 251, 250), hover: Color32::from_rgba_unmultiplied(42, 26, 18, 16),
            line: Color32::from_rgba_unmultiplied(42, 26, 18, 32), text: Color32::from_rgb(38, 30, 27), strong: Color32::from_rgb(26, 20, 18),
            weak: Color32::from_rgb(67, 58, 54), faint: lunox_faint(true),
        }
    } else if is_dark() && look() == 1 {
        Pal {
            base: Color32::from_rgb(16, 16, 18), side: Color32::from_rgb(22, 23, 26), surface: Color32::from_rgb(29, 30, 34),
            field: Color32::from_rgb(42, 44, 50), raised: Color32::from_rgb(40, 42, 48), hover: Color32::from_white_alpha(9),
            line: Color32::from_white_alpha(12), text: Color32::from_rgb(222, 224, 230), strong: Color32::from_rgb(250, 250, 252),
            weak: Color32::from_rgb(160, 164, 176), faint: Color32::from_rgb(138, 143, 156),
        }
    } else if is_dark() && look() == 2 {
        Pal {
            base: Color32::from_rgb(6, 7, 9), side: Color32::from_rgb(6, 7, 9), surface: Color32::from_rgb(19, 20, 26),
            field: Color32::from_rgb(31, 33, 41), raised: Color32::from_rgb(30, 32, 40), hover: Color32::from_white_alpha(12),
            line: Color32::from_white_alpha(22), text: Color32::from_rgb(230, 232, 240), strong: Color32::WHITE,
            weak: Color32::from_rgb(165, 172, 188), faint: Color32::from_rgb(136, 144, 162),
        }
    } else if is_dark() && look() == 3 {
        Pal {
            base: Color32::from_rgb(15, 15, 17), side: Color32::from_rgb(15, 15, 17), surface: Color32::from_rgb(29, 29, 33),
            field: Color32::from_rgb(45, 45, 50), raised: Color32::from_rgb(35, 35, 39), hover: Color32::from_white_alpha(14),
            line: Color32::from_white_alpha(22), text: Color32::from_rgb(236, 236, 240), strong: Color32::WHITE,
            weak: Color32::from_rgb(185, 185, 194), faint: Color32::from_rgb(160, 160, 170),
        }
    } else if is_dark() {
        Pal {
            base: Color32::from_rgb(12, 13, 16),
            side: Color32::from_rgb(18, 20, 26),
            surface: Color32::from_rgb(22, 23, 28),
            field: Color32::from_rgb(33, 36, 44),
            raised: Color32::from_rgb(34, 36, 43),
            hover: Color32::from_white_alpha(10),
            line: Color32::from_white_alpha(16),
            text: Color32::from_rgb(226, 229, 236),
            strong: Color32::from_rgb(248, 249, 252),
            weak: Color32::from_rgb(161, 168, 183),
            faint: Color32::from_rgb(130, 138, 155),
        }
    } else {
        Pal {
            base: Color32::from_rgb(222, 225, 232),
            side: Color32::from_rgb(236, 238, 243),
            surface: Color32::from_rgb(251, 251, 252),
            field: Color32::from_rgb(241, 242, 246),
            raised: Color32::from_rgb(255, 255, 255),
            hover: Color32::from_black_alpha(10),
            line: Color32::from_black_alpha(22),
            text: Color32::from_rgb(30, 34, 44),
            strong: Color32::from_rgb(10, 12, 18),
            weak: Color32::from_rgb(96, 104, 120),
            faint: Color32::from_rgb(106, 115, 134),
        }
    }
}

/// egui-Grundeinstellungen passend zur Palette.
/// `hue`: Farbton aus dem gemeinsamen Look, sonst gilt die eigene Akzentfarbe.
pub fn apply(ctx: &egui::Context, light: bool, accent_idx: u8, hue: Option<f32>) {
    let packed = hue.map_or(0, |deg| {
        let c = from_hue(deg);
        let warn = !(28.0..=325.0).contains(&deg);
        1 << 24 | (warn as u32) << 25 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32
    });
    HUE_ACCENT.store(packed, Ordering::Relaxed);
    DARK.store(!light, Ordering::Relaxed);
    set_accent(accent_idx);
    let p = pal();
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    let r = CornerRadius::same(if look() == 3 || look() == LUNOX { 10 } else if look() == 1 { 9 } else { 7 });
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.selection.bg_fill = accent_a(if light { 70 } else { 90 });
    v.selection.stroke = Stroke::new(1.0, accent());
    v.hyperlink_color = accent_text();
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.weak);
    v.panel_fill = if geraet() || look() == LUNOX { Color32::TRANSPARENT } else { p.surface };
    v.window_fill = p.raised;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.extreme_bg_color = p.field;
    v.faint_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.weak_bg_fill = p.surface;
    v.widgets.inactive.weak_bg_fill = p.field;
    v.widgets.inactive.bg_fill = p.field;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = if neu().is_some() { p.field.lerp_to_gamma(p.text, 0.06) } else if polar() && !light { ton(Color32::from_rgb(44, 90, 102)) } else if light { Color32::from_rgb(230, 232, 238) } else { Color32::from_rgb(40, 43, 51) };
    v.widgets.hovered.bg_fill = v.widgets.hovered.weak_bg_fill;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.active.weak_bg_fill = accent_a(60);
    v.widgets.active.bg_fill = accent_a(60);
    v.widgets.open.weak_bg_fill = v.widgets.hovered.weak_bg_fill;
    v.window_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if light { 40 } else { 110 }) };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if light { 36 } else { 100 }) };
    // Ordnergröße & Co. sollen beim Drüberfahren gleich erscheinen
    ctx.all_styles_mut(|s| s.interaction.tooltip_delay = 0.18);
    ctx.set_theme(if light { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
    ctx.set_visuals_of(if light { egui::Theme::Light } else { egui::Theme::Dark }, v);
}

/// Kurze Hover-Blende (0..1) für eine Stelle.
pub fn hover_t(ctx: &egui::Context, id: egui::Id, on: bool) -> f32 {
    ctx.animate_bool_with_time(id, on, dauer(ctx, 0.12))
}

/// Dauer einer Blende; 0, wenn die gemeinsame `bewegung` aus ist (dann ist auch `animation_time` 0).
pub fn dauer(ctx: &egui::Context, sekunden: f32) -> f32 {
    if ctx.global_style().animation_time == 0.0 { 0.0 } else { sekunden }
}

/// Farbe mit Faktor abblenden.
pub fn fade(c: Color32, t: f32) -> Color32 {
    c.gamma_multiply(t.clamp(0.0, 1.0))
}

/// Gezeichnete Symbole (Linienstil, 1,6 px), einheitlich statt Unicode-Zeichen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum Glyph {
    Back,
    Forward,
    Up,
    Reload,
    Search,
    List,
    GridLarge,
    GridSmall,
    Gear,
    Layout,
    Desktop,
    Download,
    Document,
    Picture,
    Music,
    Video,
    Computer,
    Network,
    Trash,
    Drive,
    Folder,
    Home,
    Plus,
    Close,
    Clock,
    Bolt,
    Branch,
    Pin,
    Check,
    ChevronDown,
    ChevronUp,
    Sun,
    Moon,
    Sort,
}

/// Farbe für Orte in der Seitenleiste (wie kleine App-Symbole).
pub fn place_color(g: Glyph) -> Color32 {
    match g {
        Glyph::Desktop => Color32::from_rgb(80, 150, 255),
        Glyph::Download => Color32::from_rgb(40, 196, 140),
        Glyph::Document => Color32::from_rgb(255, 176, 60),
        Glyph::Picture => Color32::from_rgb(240, 96, 150),
        Glyph::Music => Color32::from_rgb(255, 90, 90),
        Glyph::Video => Color32::from_rgb(160, 110, 255),
        Glyph::Computer => Color32::from_rgb(110, 180, 230),
        Glyph::Network => Color32::from_rgb(70, 200, 210),
        Glyph::Trash => Color32::from_rgb(150, 158, 172),
        Glyph::Home => Color32::from_rgb(255, 140, 60),
        _ => accent(),
    }
}

pub fn place_glyph(label: &str) -> Glyph {
    match label {
        "Desktop" => Glyph::Desktop,
        "Downloads" => Glyph::Download,
        "Dokumente" => Glyph::Document,
        "Bilder" => Glyph::Picture,
        "Musik" => Glyph::Music,
        "Videos" => Glyph::Video,
        "Dieser PC" => Glyph::Computer,
        "Netzwerk" => Glyph::Network,
        "Papierkorb" => Glyph::Trash,
        _ => Glyph::Folder,
    }
}

/// Kleines, farbig hinterlegtes Ort-Symbol (abgerundetes Quadrat).
pub fn badge(p: &Painter, center: Pos2, size: f32, g: Glyph, strong: bool) {
    badge_in(p, center, size, g, None, strong);
}

/// Wie [`badge`], mit eigener Farbe statt der des Symbols.
pub fn badge_in(p: &Painter, center: Pos2, size: f32, g: Glyph, tint: Option<Color32>, strong: bool) {
    let c = tint.unwrap_or_else(|| place_color(g));
    let r = Rect::from_center_size(center, vec2(size, size));
    let a = if strong { 255 } else if is_dark() { 46 } else { 38 };
    p.rect_filled(r, CornerRadius::same((size * 0.28) as u8), Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a));
    let fg = if strong { Color32::WHITE } else if is_dark() { c.lerp_to_gamma(Color32::WHITE, 0.15) } else { c.lerp_to_gamma(Color32::BLACK, 0.2) };
    glyph(p, center, size * 0.62, g, fg);
}

pub fn glyph(p: &Painter, c: Pos2, s: f32, g: Glyph, col: Color32) {
    let w = (s / 10.0).clamp(1.3, 2.0);
    let st = Stroke::new(w, col);
    let h = s / 2.0;
    let pt = |x: f32, y: f32| pos2(c.x + x * h, c.y + y * h);
    let line = |pts: &[Pos2]| {
        p.add(Shape::line(pts.to_vec(), st));
    };
    match g {
        Glyph::Back => line(&[pt(0.35, -0.65), pt(-0.35, 0.0), pt(0.35, 0.65)]),
        Glyph::Forward => line(&[pt(-0.35, -0.65), pt(0.35, 0.0), pt(-0.35, 0.65)]),
        Glyph::Up => {
            line(&[pt(-0.6, -0.05), pt(0.0, -0.65), pt(0.6, -0.05)]);
            line(&[pt(0.0, -0.6), pt(0.0, 0.7)]);
        }
        Glyph::ChevronDown => line(&[pt(-0.55, -0.25), pt(0.0, 0.3), pt(0.55, -0.25)]),
        Glyph::ChevronUp => line(&[pt(-0.55, 0.3), pt(0.0, -0.25), pt(0.55, 0.3)]),
        Glyph::Reload => {
            let n = 18;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = -0.9 + (i as f32 / n as f32) * 5.0;
                    pt(0.62 * a.cos(), 0.62 * a.sin())
                })
                .collect();
            line(&pts);
            let end = *pts.last().unwrap();
            let a = -0.9 + 5.0f32;
            let tang = vec2(-a.sin(), a.cos());
            let norm = vec2(a.cos(), a.sin());
            p.add(Shape::convex_polygon(
                vec![end + tang * h * 0.42, end + norm * h * 0.3, end - norm * h * 0.3],
                col,
                Stroke::NONE,
            ));
        }
        Glyph::Search => {
            p.circle_stroke(pt(-0.15, -0.15), h * 0.48, st);
            line(&[pt(0.22, 0.22), pt(0.7, 0.7)]);
        }
        Glyph::List => {
            for y in [-0.5, 0.0, 0.5] {
                p.circle_filled(pt(-0.62, y), w * 0.75, col);
                line(&[pt(-0.3, y), pt(0.7, y)]);
            }
        }
        Glyph::GridLarge => {
            for (x, y) in [(-0.35, -0.35), (0.35, -0.35), (-0.35, 0.35), (0.35, 0.35)] {
                p.rect_stroke(Rect::from_center_size(pt(x, y), vec2(h * 0.55, h * 0.55)), 1.5, st, StrokeKind::Middle);
            }
        }
        Glyph::GridSmall => {
            for x in [-0.5, 0.0, 0.5] {
                for y in [-0.5, 0.0, 0.5] {
                    p.rect_filled(Rect::from_center_size(pt(x, y), vec2(h * 0.3, h * 0.3)), 1.0, col);
                }
            }
        }
        Glyph::Gear => {
            p.circle_stroke(c, h * 0.3, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * h * 0.52, c + d * h * 0.8], Stroke::new(w * 1.5, col));
            }
            p.circle_stroke(c, h * 0.56, st);
        }
        Glyph::Layout => {
            let r = Rect::from_center_size(c, vec2(s * 0.85, s * 0.7));
            p.rect_stroke(r, 2.0, st, StrokeKind::Middle);
            line(&[pos2(r.left() + r.width() * 0.36, r.top()), pos2(r.left() + r.width() * 0.36, r.bottom())]);
        }
        Glyph::Desktop | Glyph::Computer => {
            let r = Rect::from_min_max(pt(-0.75, -0.62), pt(0.75, 0.32));
            p.rect_stroke(r, 1.5, st, StrokeKind::Middle);
            line(&[pt(0.0, 0.32), pt(0.0, 0.62)]);
            line(&[pt(-0.38, 0.66), pt(0.38, 0.66)]);
        }
        Glyph::Download => {
            line(&[pt(0.0, -0.72), pt(0.0, 0.25)]);
            line(&[pt(-0.4, -0.12), pt(0.0, 0.28), pt(0.4, -0.12)]);
            line(&[pt(-0.7, 0.35), pt(-0.7, 0.68), pt(0.7, 0.68), pt(0.7, 0.35)]);
        }
        Glyph::Document => {
            line(&[pt(-0.55, -0.75), pt(0.2, -0.75), pt(0.55, -0.4), pt(0.55, 0.75), pt(-0.55, 0.75), pt(-0.55, -0.75)]);
            line(&[pt(-0.25, 0.0), pt(0.25, 0.0)]);
            line(&[pt(-0.25, 0.35), pt(0.25, 0.35)]);
        }
        Glyph::Picture => {
            let r = Rect::from_min_max(pt(-0.75, -0.6), pt(0.75, 0.6));
            p.rect_stroke(r, 2.0, st, StrokeKind::Middle);
            line(&[pt(-0.75, 0.45), pt(-0.2, -0.05), pt(0.2, 0.3), pt(0.42, 0.12), pt(0.75, 0.4)]);
            p.circle_filled(pt(0.32, -0.25), h * 0.13, col);
        }
        Glyph::Music => {
            line(&[pt(-0.15, 0.5), pt(-0.15, -0.65), pt(0.6, -0.8), pt(0.6, 0.35)]);
            p.circle_filled(pt(-0.38, 0.52), h * 0.24, col);
            p.circle_filled(pt(0.37, 0.37), h * 0.24, col);
        }
        Glyph::Video => {
            let r = Rect::from_min_max(pt(-0.75, -0.6), pt(0.75, 0.6));
            p.rect_stroke(r, 2.0, st, StrokeKind::Middle);
            p.add(Shape::convex_polygon(vec![pt(-0.2, -0.3), pt(0.35, 0.0), pt(-0.2, 0.3)], col, Stroke::NONE));
        }
        Glyph::Network => {
            p.circle_stroke(c, h * 0.72, st);
            line(&[pt(-0.72, 0.0), pt(0.72, 0.0)]);
            let n = 12;
            for sx in [-1.0f32, 1.0] {
                let pts: Vec<Pos2> = (0..=n)
                    .map(|i| {
                        let a = -std::f32::consts::FRAC_PI_2 + i as f32 / n as f32 * std::f32::consts::PI;
                        pt(sx * 0.32 * a.cos(), 0.72 * a.sin())
                    })
                    .collect();
                line(&pts);
            }
        }
        Glyph::Trash => {
            line(&[pt(-0.72, -0.48), pt(0.72, -0.48)]);
            line(&[pt(-0.25, -0.48), pt(-0.18, -0.72), pt(0.18, -0.72), pt(0.25, -0.48)]);
            line(&[pt(-0.52, -0.48), pt(-0.42, 0.72), pt(0.42, 0.72), pt(0.52, -0.48)]);
            line(&[pt(-0.15, -0.2), pt(-0.12, 0.45)]);
            line(&[pt(0.15, -0.2), pt(0.12, 0.45)]);
        }
        Glyph::Drive => {
            let r = Rect::from_min_max(pt(-0.8, -0.42), pt(0.8, 0.42));
            p.rect_stroke(r, 3.0, st, StrokeKind::Middle);
            p.circle_filled(pt(0.48, 0.0), w * 0.9, col);
            line(&[pt(-0.5, 0.0), pt(0.1, 0.0)]);
        }
        Glyph::Folder => {
            line(&[pt(-0.78, 0.62), pt(-0.78, -0.62), pt(-0.22, -0.62), pt(-0.05, -0.4), pt(0.78, -0.4), pt(0.78, 0.62), pt(-0.78, 0.62)]);
        }
        Glyph::Home => {
            line(&[pt(-0.8, -0.05), pt(0.0, -0.75), pt(0.8, -0.05)]);
            line(&[pt(-0.55, -0.25), pt(-0.55, 0.7), pt(0.55, 0.7), pt(0.55, -0.25)]);
        }
        Glyph::Plus => {
            line(&[pt(-0.6, 0.0), pt(0.6, 0.0)]);
            line(&[pt(0.0, -0.6), pt(0.0, 0.6)]);
        }
        Glyph::Close => {
            line(&[pt(-0.45, -0.45), pt(0.45, 0.45)]);
            line(&[pt(-0.45, 0.45), pt(0.45, -0.45)]);
        }
        Glyph::Clock => {
            p.circle_stroke(c, h * 0.72, st);
            line(&[pt(0.0, -0.42), pt(0.0, 0.0), pt(0.3, 0.2)]);
        }
        Glyph::Bolt => {
            p.add(Shape::convex_polygon(vec![pt(0.3, -0.9), pt(-0.45, 0.14), pt(0.16, 0.0)], col, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![pt(-0.3, 0.9), pt(0.45, -0.14), pt(-0.16, 0.0)], col, Stroke::NONE));
        }
        Glyph::Branch => {
            // Git-Zweig: Stamm mit abzweigendem Ast
            line(&[pt(-0.35, -0.55), pt(-0.35, 0.55)]);
            line(&[pt(0.4, -0.3), pt(0.4, -0.05), pt(-0.35, 0.35)]);
            p.circle_filled(pt(-0.35, -0.62), h * 0.17, col);
            p.circle_filled(pt(-0.35, 0.65), h * 0.17, col);
            p.circle_filled(pt(0.4, -0.45), h * 0.17, col);
        }
        Glyph::Pin => {
            p.circle_stroke(pt(0.0, -0.3), h * 0.32, st);
            line(&[pt(0.0, 0.02), pt(0.0, 0.8)]);
        }
        Glyph::Sun => {
            p.circle_filled(c, h * 0.3, col);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * h * 0.55, c + d * h * 0.78], Stroke::new(w * 1.1, col));
            }
        }
        Glyph::Moon => {
            let r = 0.72;
            let n = 22;
            let mut pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = 0.95 + i as f32 / n as f32 * (std::f32::consts::TAU - 1.9);
                    pt(r * a.cos(), r * a.sin())
                })
                .collect();
            let (s0, s1) = (pts[n], pts[0]);
            let ctrl = pt(-0.15, 0.0);
            for i in 1..n {
                let t = i as f32 / n as f32;
                let q = s0.to_vec2() * (1.0 - t) * (1.0 - t) + ctrl.to_vec2() * 2.0 * t * (1.0 - t) + s1.to_vec2() * t * t;
                pts.push(q.to_pos2());
            }
            pts.push(s1);
            line(&pts);
        }
        Glyph::Sort => {
            line(&[pt(-0.7, -0.5), pt(0.7, -0.5)]);
            line(&[pt(-0.7, 0.0), pt(0.25, 0.0)]);
            line(&[pt(-0.7, 0.5), pt(-0.2, 0.5)]);
        }
        Glyph::Check => line(&[pt(-0.6, 0.0), pt(-0.15, 0.45), pt(0.65, -0.45)]),
    }
}

/// Kleiner Hinweis-Chip (z. B. „157 ms“): gefüllte Pille mit Text.
pub fn chip(ui: &mut egui::Ui, text: &str, g: Option<Glyph>, col: Color32) -> egui::Response {
    let font = egui::FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, col);
    let icon_w = if g.is_some() { 14.0 } else { 0.0 };
    let size = vec2(galley.size().x + 16.0 + icon_w, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if is_dark() { 26 } else { 30 }));
    let mut x = rect.left() + 8.0;
    if let Some(g) = g {
        glyph(p, pos2(x + 5.0, rect.center().y), 10.0, g, col);
        x += icon_w;
    }
    p.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, col);
    resp
}

/// Ein runder Symbolknopf ohne Rahmen; Hover blendet weich ein.
pub fn icon_button(ui: &mut egui::Ui, id_salt: impl std::hash::Hash + std::fmt::Debug, g: Glyph, size: egui::Vec2, enabled: bool, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let id = ui.scope_id().with(("ib", id_salt));
    let t = hover_t(ui.ctx(), id, enabled && resp.hovered());
    let pl = pal();
    // Große Symbolknöpfe sind im Relief Tasten, kleine bleiben flach
    if crate::relief::an() && size.y >= 29.0 {
        let down = ui.ctx().animate_bool_with_time(id.with("d"), on || (enabled && resp.is_pointer_button_down_on()), dauer(ui.ctx(), 0.06));
        let face = rect.shrink2(vec2(1.0, (size.y - 28.0) / 2.0));
        crate::relief::taste(ui.painter(), face, t, down, false, if enabled { 1.0 } else { 0.45 });
        let col = if !enabled { fade(pl.faint, 0.6) } else if on { accent_text() } else { pl.weak.lerp_to_gamma(pl.strong, t) };
        glyph(ui.painter(), rect.center(), 14.0, g, col);
        return resp;
    }
    let p = ui.painter();
    if on {
        p.rect_filled(rect, CornerRadius::same(7), accent_a(if is_dark() { 46 } else { 40 }));
    } else if t > 0.0 {
        let hov = if is_dark() { Color32::from_white_alpha(16) } else { Color32::from_black_alpha(14) };
        p.rect_filled(rect, CornerRadius::same(7), fade(hov, t));
    }
    let col = if !enabled {
        pl.faint
    } else if on {
        accent_text()
    } else {
        pl.weak.lerp_to_gamma(pl.strong, t)
    };
    let gs = (size.y * 0.5).min(16.0);
    glyph(p, rect.center(), gs, g, col);
    if resp.is_pointer_button_down_on() && enabled {
        p.rect_filled(rect, CornerRadius::same(7), if is_dark() { Color32::from_white_alpha(8) } else { Color32::from_black_alpha(8) });
    }
    resp
}

/// Feld (Pfad, Suche, Umschalter): im Relief eine Mulde, sonst eine flache Fläche.
pub fn field_bg(p: &Painter, rect: Rect) {
    if crate::relief::an() {
        crate::relief::mulde(p, rect);
    } else {
        p.rect_filled(rect, CornerRadius::same(9), pal().field);
    }
}
/// Eckenradius dazu, für Rahmen beim Bearbeiten.
pub fn field_radius(rect: Rect) -> CornerRadius {
    CornerRadius::same(if crate::relief::an() { crate::relief::radius(rect.height()) as u8 } else { 9 })
}

/// Lämpchen „alles gut".
pub const GRUEN: Color32 = Color32::from_rgb(0x3f, 0xcf, 0x7a);
/// Halbfette Schrift (Segoe UI Semibold), sonst normale.
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

/// Zeilen-Hintergrund für alle Listen (Ordner, Dieser PC, Suche): gleiche Auswahl überall.
pub fn row_bg(p: &Painter, rect: Rect, selected: bool, hovered: bool, focused: bool) {
    let inner = rect.shrink2(egui::vec2(2.0, 1.0));
    if selected {
        p.rect_filled(inner, CornerRadius::same(7), accent_a(44));
        p.rect_filled(Rect::from_min_size(egui::pos2(inner.left(), inner.top() + 6.0), egui::vec2(3.0, inner.height() - 12.0)), CornerRadius::same(2), accent());
    } else if hovered {
        p.rect_filled(inner, CornerRadius::same(7), if is_dark() { Color32::from_white_alpha(10) } else { Color32::from_black_alpha(9) });
    }
    if focused && !selected {
        p.rect_stroke(inner, CornerRadius::same(7), Stroke::new(1.0, accent_a(150)), egui::StrokeKind::Inside);
    }
}

/// Drop-Ziel beim Ziehen: Akzentfläche mit Rand.
pub fn drop_bg(p: &Painter, rect: Rect) {
    let inner = rect.shrink2(egui::vec2(2.0, 1.0));
    p.rect_filled(inner, CornerRadius::same(7), accent_a(40));
    p.rect_stroke(inner, CornerRadius::same(7), Stroke::new(1.5, accent()), egui::StrokeKind::Inside);
}

#[cfg(test)]
mod look_tests {
    use super::*;

    /// Schrift auf Flächen und Feldern, jeder neue Look, hell und dunkel, zu vier Tageszeiten.
    #[test]
    fn schrift_bleibt_in_jedem_look_lesbar() {
        for i in 0..looks::NEUE.len() {
            for hell in [false, true] {
                // 30.12.2026 und 21.06.2027 UTC, je 0, 4, 7, 12, 16 und 20 Uhr
                for (tag, stunde) in [1_798_588_800.0, 1_813_536_000.0].into_iter().flat_map(|t| [0.0f32, 4.0, 7.0, 12.0, 16.0, 20.0].map(|s| (t, s))) {
                    let n = neu_farben(i, hell, tag + stunde as f64 * 3600.0, stunde, 0.0);
                    let p = n.pal;
                    assert_eq!(contrast(p.base, Color32::BLACK) > contrast(p.base, Color32::WHITE), hell, "{} Grundfarbe", looks::NEUE[i]);
                    assert!(contrast(n.akzent, Color32::WHITE).max(contrast(n.akzent, Color32::from_rgb(0x24, 0x10, 0x03))) >= 3.0, "{} Schrift auf Akzent", looks::NEUE[i]);
                    let warnt = neu_warnt(&n, !hell);
                    assert!(contrast(warnt, p.field) >= 4.4 && warnt != n.akzent, "{} Warnfarbe", looks::NEUE[i]);
                    for grund in [p.base, p.side, p.surface, p.field, p.raised] {
                        for c in [p.text, p.weak, p.faint, readable(n.akzent, p.field)] {
                            assert!(contrast(c, grund) >= 4.4, "{} hell {hell} {stunde} Uhr: {:.2}", looks::NEUE[i], contrast(c, grund));
                        }
                    }
                }
            }
        }
        // Jeder Look außer „Cover“ hat sein eigenes Standbild
        for i in 0..looks::NEUE.len() {
            let n = neu_farben(i, false, 1_798_632_000.0, 12.0, 0.0);
            assert_eq!(crate::look_grund::bild(i, &n.grund).is_some(), looks::NEUE[i] != "cover");
        }
        assert_eq!((fertig_nr("kupfer"), fertig_nr("gibtsnicht"), GRUNDTON[fertig_nr("porzellan")]), (6, 0, 222.0));
    }
}
