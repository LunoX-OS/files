//! Bedienteile als Relief wie in Lunox Deck: Tasten, helle Kappen und Mulden aus Licht und Schatten.
//!
//! Die Formeln stammen aus Decks `shader/form.wgsl` (Stil nach „bti4-neu", Copyright (c) 2026 Beyond The
//! Innovation, MIT, Text in `res/lizenzen`). Hier rechnet sie der Prozessor einmal je Form und Farbe in ein
//! kleines Bild; gezeichnet wird das Bild gedehnt (Ecken fest, Mitte gestreckt). Beim Scrollen kostet das nichts.

use crate::theme;
use egui::{pos2, vec2, Color32, ColorImage, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Art {
    /// Erhabene Taste aus dem Stoff der Fläche.
    Taste,
    /// Dieselbe Taste eingedrückt, auch für „gewählt" in Listen.
    Gedrueckt,
    /// Taste in der Akzentfarbe, für den Hauptknopf.
    Glut,
    /// Vertiefung für Felder und Umschalter.
    Mulde,
    /// Vertiefung in der Akzentfarbe (eingeschalteter Schalter).
    MuldeAn,
    /// Helle Kappe, die in einer Mulde liegt.
    Kappe,
}

/// Regler wie in `gemeinsam.json`: 0 aus, 50 normal, 100 doppelt; `licht` 0 links, 50 oben, 100 rechts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Werte {
    pub tiefe: f32,
    pub glanz: f32,
    pub licht: f32,
    pub ecken: f32,
}

impl Werte {
    pub const NORMAL: Werte = Werte { tiefe: 50.0, glanz: 50.0, licht: 25.0, ecken: 50.0 };
}

#[derive(PartialEq, Eq, Hash)]
struct Form {
    art: Art,
    b: u32,
    h: u32,
    radius: u32,
    ppp: u32,
}

thread_local! {
    static WERTE: Cell<Werte> = const { Cell::new(Werte::NORMAL) };
    static BILDER: RefCell<HashMap<Form, TextureHandle>> = RefCell::new(HashMap::new());
}

/// Neue Regler oder Farben: fertige Bilder verwerfen.
pub fn setzen(w: Werte) {
    WERTE.set(w);
    BILDER.with(|b| b.borrow_mut().clear());
}

/// Nur im Look „Lunox"; Tiefe 0 heißt flache Knöpfe.
pub fn an() -> bool {
    theme::look() == theme::LUNOX && WERTE.get().tiefe >= 1.0
}

/// Eckenradius eines Bedienteils dieser Höhe (wie `rundung` in Deck).
pub fn radius(h: f32) -> f32 {
    let e = WERTE.get().ecken / 50.0;
    h * if e < 1.0 { 0.10 + 0.32 * e } else { 0.42 + 0.08 * (e - 1.0) }
}

/// So weit reicht der Schatten über die Form hinaus.
fn rand(art: Art) -> f32 {
    match art {
        Art::Taste | Art::Glut => 16.0,
        Art::Kappe => 10.0,
        _ => 2.0,
    }
}
/// Ab hier wird nur noch die Mitte gedehnt.
const ENDE: f32 = 26.0;

pub fn malen(p: &Painter, r: Rect, art: Art, radius: f32, deckung: f32) {
    if deckung <= 0.003 || !r.is_positive() || !p.clip_rect().expand(rand(art)).intersects(r) {
        return;
    }
    let ctx = p.ctx();
    let ppp = ctx.pixels_per_point();
    let px = |v: f32| (v * ppp).round();
    // Auf ganze Bildpunkte legen, sonst werden die feinen Kanten weich
    let (x0, y0, x1, y1) = (px(r.left()), px(r.top()), px(r.right()).max(px(r.left()) + 2.0), px(r.bottom()).max(px(r.top()) + 2.0));
    let ende = px(ENDE);
    let kurz = |v: f32| if v > 2.0 * ende + 2.0 { 2.0 * ende + 2.0 } else { v };
    let (b, h) = (kurz(x1 - x0), kurz(y1 - y0));
    let form = Form { art, b: b as u32, h: h as u32, radius: (radius * 8.0) as u32, ppp: (ppp * 1000.0) as u32 };
    let tex = BILDER.with(|m| {
        m.borrow_mut()
            .entry(form)
            .or_insert_with(|| ctx.load_texture("relief", rechnen(art, b as usize, h as usize, radius, ppp), TextureOptions::LINEAR))
            .id()
    });
    let m = px(rand(art));
    // Drei mal drei Felder: außen echt groß, Mitte gedehnt
    let stellen = |von: f32, bis: f32, kurz: f32| {
        let halb = (kurz * 0.5).floor();
        let ganz = kurz + 2.0 * m;
        ([von - m, von + halb, bis - (kurz - halb), bis + m], [0.0, (m + halb) / ganz, (m + halb) / ganz, 1.0])
    };
    let (xs, us) = stellen(x0, x1, b);
    let (ys, vs) = stellen(y0, y1, h);
    let farbe = Color32::WHITE.gamma_multiply(deckung.min(1.0));
    let mut mesh = Mesh::with_texture(tex);
    for (y, v) in ys.iter().zip(vs) {
        for (x, u) in xs.iter().zip(us) {
            mesh.vertices.push(egui::epaint::Vertex { pos: pos2(x / ppp, y / ppp), uv: pos2(u, v), color: farbe });
        }
    }
    for y in 0..3u32 {
        for x in 0..3u32 {
            let i = y * 4 + x;
            mesh.add_triangle(i, i + 1, i + 4);
            mesh.add_triangle(i + 1, i + 5, i + 4);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// Taste mit Blende beim Drüberfahren (`t`) und Druck (`druck`, 0 bis 1).
pub fn taste(p: &Painter, r: Rect, t: f32, druck: f32, glut: bool, deckung: f32) {
    let rad = radius(r.height());
    malen(p, r, if glut { Art::Glut } else { Art::Taste }, rad, deckung);
    if druck > 0.0 {
        malen(p, r, Art::Gedrueckt, rad, deckung * druck * if glut { 0.45 } else { 1.0 });
    }
    if t > 0.0 {
        let c = if theme::is_dark() { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(11) };
        p.rect_filled(r, CornerRadius::same(rad as u8), theme::fade(c, t * deckung));
    }
}

/// Mulde für Felder und Umschalter.
pub fn mulde(p: &Painter, r: Rect) {
    malen(p, r, Art::Mulde, radius(r.height()), 1.0);
}

/// Farbe der hellen Kappe und lesbare Schrift darauf.
pub fn kappe_farbe() -> Color32 {
    let grund = if theme::is_dark() { Color32::from_rgb(0xe4, 0xe2, 0xe3) } else { Color32::WHITE };
    grund.lerp_to_gamma(theme::accent(), 0.04)
}
pub fn auf_kappe() -> Color32 {
    theme::readable(theme::accent(), kappe_farbe().lerp_to_gamma(Color32::BLACK, 0.07))
}
/// Schrift auf der Glut.
pub fn auf_glut() -> Color32 {
    let (oben, unten) = glut();
    let schlechter = |f: Color32| theme::contrast(f, oben).min(theme::contrast(f, unten));
    let dunkel = Color32::from_rgb(0x24, 0x10, 0x03);
    if schlechter(dunkel) >= schlechter(Color32::WHITE) { dunkel } else { Color32::WHITE }
}
fn glut() -> (Color32, Color32) {
    let a = theme::accent();
    (a.lerp_to_gamma(Color32::WHITE, 0.26), a)
}

// ---------- Formeln aus form.wgsl ----------

type F3 = [f32; 3];
type F4 = [f32; 4];
const BRAUN: F3 = [0.22, 0.11, 0.06];

fn rgb(c: Color32) -> F3 {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix3(a: F3, b: F3, t: f32) -> F3 {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}
fn mix4(a: F4, b: F4, t: f32) -> F4 {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}
fn mal(a: F4, t: f32) -> F4 {
    a.map(|x| x * t)
}
fn plus(a: F4, b: F4) -> F4 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn ueber(unten: F4, oben: F4) -> F4 {
    std::array::from_fn(|i| oben[i] + unten[i] * (1.0 - oben[3]))
}
fn decke(c: F3, a: f32) -> F4 {
    [c[0] * a, c[1] * a, c[2] * a, a]
}
fn sd(p: (f32, f32), h: (f32, f32), r: f32) -> f32 {
    let q = (p.0.abs() - h.0 + r, p.1.abs() - h.1 + r);
    let m = (q.0.max(0.0), q.1.max(0.0));
    let l = if m.0 == 0.0 || m.1 == 0.0 {
        m.0 + m.1
    } else if r < h.0.min(h.1) - 0.6 {
        (m.0.powf(2.45) + m.1.powf(2.45)).powf(1.0 / 2.45)
    } else {
        m.0.hypot(m.1)
    };
    q.0.max(q.1).min(0.0) + l - r
}
fn richtung(p: (f32, f32), h: (f32, f32), r: f32) -> (f32, f32) {
    let e = 0.6;
    let g = (sd((p.0 + e, p.1), h, r) - sd((p.0 - e, p.1), h, r), sd((p.0, p.1 + e), h, r) - sd((p.0, p.1 - e), h, r));
    let l = g.0.hypot(g.1).max(0.0001);
    (g.0 / l, g.1 / l)
}
fn schatten(d: f32, w: f32) -> f32 {
    let x = (0.5 - d / (2.0 * w)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Bild einer Form, `b` und `h` in Bildpunkten, `radius` in Punkten.
fn rechnen(art: Art, b: usize, h: usize, radius: f32, ppp: f32) -> ColorImage {
    let m = (rand(art) * ppp).round() as usize;
    let (bb, hh) = (b + 2 * m, h + 2 * m);
    let w = WERTE.get();
    let halb = (b as f32 * 0.5 / ppp, h as f32 * 0.5 / ppp);
    let r = radius.min(halb.0).min(halb.1);
    let winkel = ((w.licht - 50.0) * 1.2).to_radians();
    let maler = Maler {
        h: halb,
        r,
        ppp,
        hell: if theme::is_dark() { 0.0 } else { 1.0 },
        licht: (winkel.sin(), -winkel.cos()),
        tiefe: 0.25 + 0.015 * w.tiefe,
        glanz: w.glanz / 50.0,
        stoff: rgb(theme::pal().raised),
        glut: glut(),
        kappe: rgb(kappe_farbe()),
    };
    let mut img = ColorImage::filled([bb, hh], Color32::TRANSPARENT);
    for y in 0..hh {
        for x in 0..bb {
            let q = ((x as f32 + 0.5 - bb as f32 * 0.5) / ppp, (y as f32 + 0.5 - hh as f32 * 0.5) / ppp);
            let c = match art {
                Art::Taste => maler.taste(q, 0.0, 0.0),
                Art::Gedrueckt => maler.taste(q, 1.0, 0.0),
                Art::Glut => maler.taste(q, 0.0, 1.0),
                Art::Mulde => maler.mulde(q, false),
                Art::MuldeAn => maler.mulde(q, true),
                Art::Kappe => maler.kappe(q),
            };
            // Am Bildrand sanft auslaufen, damit der Schatten nie abgeschnitten aussieht
            let nah = [x, y, bb - 1 - x, hh - 1 - y].into_iter().min().unwrap_or(0) as f32;
            // Über den ganzen Schattenrand, sonst bleibt auf Glas ein Kasten um die Taste stehen
            let k = ((nah + 0.5) / (m as f32).max(2.0 * ppp)).min(1.0);
            let c = mal(c, k * k * (3.0 - 2.0 * k));
            let a = c[3].clamp(0.0, 1.0);
            let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            img.pixels[y * bb + x] = Color32::from_rgba_premultiplied(u(c[0]), u(c[1]), u(c[2]), u(a));
        }
    }
    img
}

struct Maler {
    h: (f32, f32),
    r: f32,
    ppp: f32,
    hell: f32,
    licht: (f32, f32),
    tiefe: f32,
    glanz: f32,
    stoff: F3,
    glut: (Color32, Color32),
    kappe: F3,
}

impl Maler {
    fn deck(&self, d: f32) -> f32 {
        (0.5 - d * self.ppp).clamp(0.0, 1.0)
    }
    fn zum(&self, q: (f32, f32)) -> f32 {
        let n = richtung(q, self.h, self.r);
        n.0 * self.licht.0 + n.1 * self.licht.1
    }
    fn versetzt(&self, q: (f32, f32), w: f32) -> f32 {
        sd((q.0 + self.licht.0 * w, q.1 + self.licht.1 * w), self.h, self.r)
    }
    fn abgewandt(&self, q: (f32, f32)) -> f32 {
        (q.0 / self.h.0 * -self.licht.0 * 0.48 + q.1 / self.h.1 * -self.licht.1 * 0.8776).clamp(-1.0, 1.0)
    }

    fn taste(&self, q: (f32, f32), druck: f32, glut: f32) -> F4 {
        let (hell, hoch) = (self.hell, 1.0 - druck);
        let d = sd(q, self.h, self.r);
        let gr = self.h.0.min(self.h.1).min(22.0);
        let (weg, weit) = (gr * 0.23 * self.tiefe, gr * 0.58);
        let (ab, zu) = (schatten(self.versetzt(q, weg), weit), schatten(self.versetzt(q, -weg), weit));
        let aussen = 1.0 - self.deck(d + 0.5);
        let mut c = mal(mix4([0.055, 0.055, 0.055, 0.0], [0.62; 4], hell), zu * hoch * aussen);
        let kd = ab * hoch * mix(0.52, 0.17, hell) * (0.55 + 0.45 * self.tiefe).clamp(0.6, 1.25) * aussen;
        c = ueber(c, decke(BRAUN.map(|x| x * hell), kd));
        let schein = (-d.max(0.0) / 12.0).exp() * 0.10 * glut * (0.4 + 0.6 * hoch) * aussen;
        let g1 = rgb(self.glut.1);
        c = plus(c, [g1[0] * schein, g1[1] * schein, g1[2] * schein, 0.0]);
        if d < 1.0 {
            let bauch = -self.abgewandt(q) * mix(1.0, -0.8, druck);
            let mut g = self.stoff.map(|x| x + (1.0 - x) * 0.032 + bauch * mix(0.042, 0.026, hell) * self.tiefe.min(1.3));
            g = mix3(g, mix3(rgb(self.glut.0), g1, (0.5 - 0.46 * bauch).clamp(0.0, 1.0)), glut);
            g = g.map(|x| x * (1.0 - (1.0 - ab) * druck * mix(0.62, 0.20, hell)));
            g = g.map(|x| x + (1.0 - x) * (1.0 - zu) * druck * mix(0.060, 0.50, hell));
            c = ueber(c, decke(g, self.deck(d)));
            let li = self.deck((d + 0.55).abs() - 0.55);
            let zum = self.zum(q);
            let dunkel = 1.0 - li * (-zum).max(0.0) * hoch * mix(0.34, 0.13, hell);
            let l = (zum.max(0.0) * hoch + (-zum).max(0.0) * druck) * self.glanz * mix(0.17 + 0.20 * glut, 0.45, hell) * li;
            c = [c[0] * dunkel + l, c[1] * dunkel + l * 0.98, c[2] * dunkel + l * 0.96, c[3]];
        }
        c
    }

    fn kappe(&self, q: (f32, f32)) -> F4 {
        let hell = self.hell;
        let d = sd(q, self.h, self.r);
        let nah = schatten(self.versetzt(q, 1.6), 2.6) * mix(0.42, 0.20, hell);
        let fern = schatten(self.versetzt(q, 3.0 * self.tiefe) + 1.0, 6.0) * mix(0.46, 0.17, hell);
        let k = (1.0 - (1.0 - nah) * (1.0 - fern)) * (1.0 - self.deck(d + 0.5));
        let mut c = decke(BRAUN.map(|x| x * hell), k);
        if d < 1.0 {
            let ho = (q.1 / (2.0 * self.h.1) + 0.5).clamp(0.0, 1.0);
            c = ueber(c, decke(self.kappe.map(|x| x * mix(1.0, 0.945, ho)), self.deck(d)));
            let zum = self.zum(q);
            let k = self.deck((d + 0.55).abs() - 0.55) * (zum.max(0.0) * 0.10 * self.glanz - (-zum).max(0.0) * 0.11);
            c = [c[0] + k, c[1] + k, c[2] + k, c[3]];
        }
        c
    }

    fn mulde(&self, q: (f32, f32), an: bool) -> F4 {
        let hell = self.hell;
        let d = sd(q, self.h, self.r);
        let t = 1.6 * self.tiefe;
        let weit = 2.0 + t * 2.3;
        let ab = 1.0 - schatten(self.versetzt(q, t * 1.05), weit);
        let zu = (1.0 - schatten(self.versetzt(q, -t * 1.05), weit)) * (1.0 - ab);
        let hohl = mix(0.74, 0.46, self.abgewandt(q) * 0.5 + 0.5);
        let mut c = if an {
            decke(rgb(self.glut.1), 0.95)
        } else {
            decke(mix3([0.059, 0.059, 0.071], [0.604, 0.549, 0.518], hell), mix(0.85, 0.34, hell) * hohl)
        };
        c = ueber(c, decke(BRAUN.map(|x| x * hell), ab * mix(0.68, 0.20, hell)));
        c = ueber(c, mal(mix4([0.045, 0.045, 0.045, 0.0], [0.42; 4], hell), zu));
        c = mal(c, self.deck(d));
        let li = self.deck((d - 0.5).abs() - 0.5) * (-self.zum(q)).max(0.0);
        let g = 0.15 * self.glanz;
        plus(c, mal(mix4([g, g, g, 0.04], [(0.70 * self.glanz).min(0.95); 4], hell), li))
    }
}

// ---------- Fertige Bedienteile ----------

/// Ein/Aus-Schalter mit Beschriftung. Im flachen Look das gewöhnliche Kästchen.
pub fn schalter(ui: &mut egui::Ui, wert: &mut bool, text: &str) -> egui::Response {
    if !an() {
        return ui.checkbox(wert, text);
    }
    let pl = theme::pal();
    let font = egui::FontId::proportional(13.5);
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let (r, mut resp) = ui.allocate_exact_size(vec2(44.0 + g.size().x, 26.0), egui::Sense::click());
    if resp.clicked() {
        *wert = !*wert;
        resp.mark_changed();
    }
    let ein = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ein, *wert, text));
    let k = ui.ctx().animate_bool_with_time(resp.id, *wert, crate::theme::dauer(ui.ctx(), 0.14));
    let p = ui.painter();
    let m = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(34.0, 19.0));
    malen(p, m, Art::Mulde, 9.5, 1.0);
    malen(p, m, Art::MuldeAn, 9.5, k);
    let c: Pos2 = pos2(m.left() + 9.5 + 15.0 * k, m.center().y);
    malen(p, Rect::from_center_size(c, vec2(15.0, 15.0)), Art::Kappe, 7.5, 1.0);
    if resp.has_focus() {
        p.rect_stroke(m.expand(2.0), CornerRadius::same(11), egui::Stroke::new(1.0, theme::accent()), egui::StrokeKind::Outside);
    }
    p.galley(pos2(r.left() + 44.0, r.center().y - g.size().y / 2.0), g, if resp.hovered() { pl.strong } else { pl.text });
    resp
}

/// Auswahl aus wenigen Möglichkeiten: Mulde mit heller Kappe. Gibt die neu gewählte Stelle zurück.
pub fn umschalter(ui: &mut egui::Ui, salz: &str, namen: &[&str], jetzt: Option<usize>) -> Option<usize> {
    let mut neu = None;
    if !an() {
        ui.horizontal(|ui| {
            for (i, n) in namen.iter().enumerate() {
                if ui.selectable_label(jetzt == Some(i), *n).clicked() {
                    neu = Some(i);
                }
            }
        });
        return neu;
    }
    let pl = theme::pal();
    let font = egui::FontId::proportional(13.0);
    let texte: Vec<_> = namen.iter().map(|n| ui.painter().layout_no_wrap((*n).to_owned(), font.clone(), Color32::PLACEHOLDER)).collect();
    let breit: Vec<f32> = texte.iter().map(|g| g.size().x + 20.0).collect();
    let (r, _) = ui.allocate_exact_size(vec2(breit.iter().sum::<f32>() + 6.0, 30.0), egui::Sense::hover());
    mulde(ui.painter(), r);
    let mut x = r.left() + 3.0;
    for (i, g) in texte.into_iter().enumerate() {
        let f = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(breit[i], r.height() - 6.0));
        x += breit[i];
        let resp = ui.interact(f, ui.scope_id().with((salz, i)), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, jetzt == Some(i), namen[i]));
        let p = ui.painter();
        if jetzt == Some(i) {
            malen(p, f, Art::Kappe, radius(f.height()), 1.0);
        }
        let farbe = if jetzt == Some(i) { auf_kappe() } else if resp.hovered() { pl.strong } else { pl.weak };
        p.galley(f.center() - g.size() / 2.0, g, farbe);
        if resp.clicked() && jetzt != Some(i) {
            neu = Some(i);
        }
    }
    neu
}

/// Regler 0 bis 100: Rinne mit Füllung und heller Kappe, Name links, Wert rechts. Doppelklick: `vorgabe`.
pub fn regler(ui: &mut egui::Ui, name: &str, wert: &mut f32, vorgabe: f32) -> egui::Response {
    let pl = theme::pal();
    let (r, mut resp) = ui.allocate_exact_size(vec2(290.0, 26.0), egui::Sense::click_and_drag());
    let bahn = Rect::from_min_max(pos2(r.left() + 62.0, r.center().y - 4.0), pos2(r.right() - 34.0, r.center().y + 4.0));
    let alt = *wert;
    if resp.double_clicked() {
        *wert = vorgabe;
    } else if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() || resp.clicked()) {
        *wert = ((q.x - bahn.left()) / bahn.width() * 100.0).clamp(0.0, 100.0).round();
    }
    if resp.has_focus() {
        let schritt = ui.input(|i| i.num_presses(egui::Key::ArrowRight) as f32 - i.num_presses(egui::Key::ArrowLeft) as f32);
        *wert = (*wert + 5.0 * schritt).clamp(0.0, 100.0);
    }
    if *wert != alt {
        resp.mark_changed();
    }
    let ein = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::slider(ein, *wert as f64, name));
    let p = ui.painter();
    let x = bahn.left() + bahn.width() * *wert / 100.0;
    p.text(pos2(r.left(), r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), pl.text);
    p.text(pos2(r.right(), r.center().y), egui::Align2::RIGHT_CENTER, format!("{wert:.0}"), egui::FontId::proportional(12.5), pl.weak);
    malen(p, bahn, Art::Mulde, 4.0, 1.0);
    p.rect_filled(bahn.with_max_x(x).shrink(1.0), CornerRadius::same(3), theme::accent());
    malen(p, Rect::from_center_size(pos2(x, bahn.center().y), vec2(16.0, 16.0)), Art::Kappe, 8.0, 1.0);
    if resp.has_focus() {
        p.circle_stroke(pos2(x, bahn.center().y), 10.0, egui::Stroke::new(1.0, theme::accent()));
    }
    resp
}

/// Knopf mit Text, `haupt` in der Akzentfarbe.
pub fn knopf(ui: &mut egui::Ui, text: &str, haupt: bool) -> egui::Response {
    if !an() {
        return ui.button(text);
    }
    let font = if haupt { theme::semibold(13.5) } else { egui::FontId::proportional(13.5) };
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let (r, resp) = ui.allocate_exact_size(vec2((g.size().x + 26.0).max(64.0), 30.0), egui::Sense::click());
    let ein = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ein, text));
    let t = theme::hover_t(ui.ctx(), resp.id.with("h"), resp.hovered());
    let d = ui.ctx().animate_bool_with_time(resp.id.with("d"), resp.is_pointer_button_down_on(), crate::theme::dauer(ui.ctx(), 0.06));
    let p = ui.painter();
    taste(p, r, t, d, haupt, 1.0);
    if resp.has_focus() {
        p.rect_stroke(r.expand(1.5), CornerRadius::same(radius(r.height()) as u8 + 1), egui::Stroke::new(1.0, theme::accent()), egui::StrokeKind::Outside);
    }
    p.galley(r.center() - g.size() / 2.0, g, if haupt { auf_glut() } else { theme::pal().strong });
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schatten_laeuft_ohne_kante_aus() {
        setzen(Werte { tiefe: 100.0, ..Werte::NORMAL });
        for art in [Art::Taste, Art::Glut, Art::Kappe] {
            let img = rechnen(art, 60, 32, 16.0, 1.0);
            let (w, h) = (img.size[0], img.size[1]);
            let rand = (0..w).flat_map(|x| [img.pixels[x], img.pixels[(h - 1) * w + x]]);
            assert!(rand.map(|p| p.a()).max().unwrap() <= 1, "{art:?}");
        }
        setzen(Werte::NORMAL);
    }

    #[test]
    fn licht_oben_schatten_unten() {
        let img = rechnen(Art::Taste, 60, 32, 12.0, 1.0);
        let at = |x: usize, y: usize| img.pixels[y * img.size[0] + x];
        let (mx, m) = (img.size[0] / 2, 16);
        // oben heller als unten, unter der Taste Schatten, in der Ecke des Bildes nichts
        assert!(at(mx, m + 2).r() > at(mx, m + 29).r());
        assert!(at(mx, m + 34).a() > at(mx, m - 3).a());
        assert_eq!(at(0, 0).a(), 0);
        let mulde = rechnen(Art::Mulde, 60, 32, 12.0, 1.0);
        let q = |y: usize| mulde.pixels[(y + 2) * mulde.size[0] + 32];
        assert!(q(1).a() > q(30).a(), "die Mulde ist zum Licht hin dunkler");
    }
}
