//! Die sechs Looks vom 30.12.2026: Echter Himmel, Kupfer, Tiefschwarz, Nordlicht-Violett, Farben vom Cover, Porzellan.
//! Hier stehen alle ihre Farben, hell und dunkel. Sie gehoeren zum Stil „Polarlicht“ und bestehen aus drei Teilen:
//! `Stoffe` fuer polar.wgsl und die Regler, `Schrift` fuer palette.rs, `Grund` fuer looks_grund.wgsl.
//! Alles sind einfache Zahlen: Zwei Looks gehen ineinander ueber, indem man sie mischt.

#![allow(dead_code)]
// Uebernommen aus Lunox Deck (src/looks.rs, Stand 30.12.2026), ohne Notch und Umblenden. Nicht von Hand aendern.
use bytemuck::{Pod, Zeroable};

/// Kennungen in der Reihenfolge der Auswahl. Die Stelle plus 1 ist die Nummer des Hintergrunds in gpu.rs, 0 ist der alte
pub const NEUE: [&str; 6] = ["himmel", "kupfer", "schwarz", "nordlicht", "cover", "porzellan"];
pub fn nummer(ton: &str) -> Option<usize> {
    NEUE.iter().position(|n| *n == ton)
}

// ---------- Farben rechnen (OKLCH: Helligkeit 0 bis 1, Kraft 0 bis etwa 0,3, Ton in Grad) ----------
const WEISS: Farbe = rgb(0xffffff);
fn gamma(v: f32) -> f32 {
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055 }
}
fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
/// Passt eine Farbe nicht auf den Bildschirm, wird sie blasser statt falsch
pub fn ok(l: f32, c: f32, h: f32) -> Farbe {
    let roh = |c: f32| {
        let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
        let [l, m, s] = [l + 0.396_337_78 * a + 0.215_803_76 * b, l - 0.105_561_346 * a - 0.063_854_17 * b, l - 0.089_484_18 * a - 1.291_485_5 * b].map(|x| x * x * x);
        [4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s, -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s, -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s]
    };
    let f = (0..24).map(|i| roh(c * 0.93f32.powi(i))).find(|r| r.iter().all(|v| (-0.0008..1.0008).contains(v))).unwrap_or_else(|| roh(0.0));
    let f = f.map(|v| gamma(v).clamp(0.0, 1.0));
    [f[0], f[1], f[2], 1.0]
}
pub fn nach_ok(f: Farbe) -> [f32; 3] {
    let [r, g, b] = [f[0], f[1], f[2]].map(linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, a.hypot(bb), bb.atan2(a).to_degrees().rem_euclid(360.0)]
}
fn mit(f: Farbe, a: f32) -> Farbe {
    [f[0], f[1], f[2], a]
}
/// Vormultipliziert, so nimmt es polar.wgsl
fn voll(f: Farbe) -> Farbe {
    [f[0] * f[3], f[1] * f[3], f[2] * f[3], f[3]]
}
fn klemm(x: f32, a: f32, b: f32) -> f32 {
    x.clamp(a, b)
}
fn weich(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// Farbton wie im Farbring der Einstellungen, 0 bis 360, dazu Saettigung und Helligkeit
pub fn hsv(f: Farbe) -> [f32; 3] {
    let (v, n) = (f[0].max(f[1]).max(f[2]), f[0].min(f[1]).min(f[2]));
    let d = v - n;
    if d < 1e-5 {
        return [0.0, 0.0, v];
    }
    let t = if v == f[0] { (f[1] - f[2]) / d } else if v == f[1] { (f[2] - f[0]) / d + 2.0 } else { (f[0] - f[1]) / d + 4.0 };
    [(t * 60.0).rem_euclid(360.0), d / v, v]
}
// Aus malen.rs und palette.rs von Deck, nur was die Looks brauchen
pub type Farbe = [f32; 4];
pub const fn rgb(h: u32) -> Farbe {
    rgba(h, 1.0)
}
pub const fn rgba(h: u32, a: f32) -> Farbe {
    [((h >> 16) & 255) as f32 / 255.0, ((h >> 8) & 255) as f32 / 255.0, (h & 255) as f32 / 255.0, a]
}
pub fn misch(a: Farbe, b: Farbe, t: f32) -> Farbe {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
const KONTRAST: f32 = 4.6;
pub fn leuchtdichte(f: Farbe) -> f32 {
    let l = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(f[0]) + 0.7152 * l(f[1]) + 0.0722 * l(f[2])
}
pub fn kontrast(a: Farbe, b: Farbe) -> f32 {
    let (a, b) = (leuchtdichte(a), leuchtdichte(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
pub fn lesbar_auf(f: Farbe, grund: Farbe, heller: bool) -> Farbe {
    let ziel = if heller { rgb(0xffffff) } else { rgb(0x000000) };
    (0..=40).map(|i| misch(f, ziel, i as f32 / 40.0)).find(|x| kontrast(*x, grund) >= KONTRAST).unwrap_or(ziel)
}


// ---------- Die drei Toene von „Polarlicht“ (palette.rs in Deck) ----------
/// Lunox, Morgenrot, Nachtblau: was aus Petrol wird und was aus Mint. Farbton, dann mal Saettigung und mal Helligkeit
const TON: [[f32; 3]; 6] = [[355.0, 0.90, 0.62], [4.0, 0.62, 1.03], [322.0, 0.62, 0.92], [18.0, 0.75, 1.04], [222.0, 0.88, 1.0], [208.0, 0.75, 1.05]];
/// Petrol und Mint im Ton des Looks, Rot und alles andere bleibt. Wie `ton3` in ton.wgsl.
pub fn toenen(f: Farbe, w: [f32; 3]) -> Farbe {
    toenen_mit(f, w, [[TON[0], TON[1]], [TON[2], TON[3]], [TON[4], TON[5]]])
}
/// Dasselbe mit eigenen Zahlen je Look: was aus Petrol wird, was aus Mint
fn toenen_mit<const N: usize>(f: Farbe, w: [f32; N], paare: [[[f32; 3]; 2]; N]) -> Farbe {
    let v = f[0].max(f[1]).max(f[2]);
    let d = v - f[0].min(f[1]).min(f[2]);
    if w == [0.0; N] || d < 1e-5 {
        return f;
    }
    let t = if v == f[0] { (f[1] - f[2]) / d } else if v == f[1] { (f[2] - f[0]) / d + 2.0 } else { (f[0] - f[1]) / d + 4.0 };
    let h = (t / 6.0).rem_euclid(1.0) * 360.0;
    let weich = |a: f32, b: f32, x: f32| {
        let k = ((x - a) / (b - a)).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    };
    let (an, licht) = (weich(128.0, 142.0, h) * (1.0 - weich(232.0, 246.0, h)), weich(0.42, 0.72, v));
    let bunt = |h: f32, s: f32, v: f32| {
        let k = |x: f32| (((h / 360.0 + x).fract() * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0);
        [k(0.0), k(2.0 / 3.0), k(1.0 / 3.0)].map(|k| v * (1.0 + (k - 1.0) * s))
    };
    let mut o = f;
    for (i, w) in w.iter().enumerate().filter(|(_, w)| **w > 0.0) {
        let (g, m) = (paare[i][0], paare[i][1]);
        let (a, b) = (bunt(g[0], (d / v * g[1]).min(1.0), v * g[2]), bunt(m[0], (d / v * m[1]).min(1.0), (v * m[2]).min(v.max(1.0))));
        for k in 0..3 {
            o[k] += (a[k] + (b[k] - a[k]) * licht - f[k]) * w * an;
        }
    }
    [o[0].max(0.0), o[1].max(0.0), o[2].max(0.0), f[3]]
}


// ---------- Werkstoffe fuer den Shader ----------
macro_rules! stoffe {
    ($($(#[$m:meta])* $n:ident)*) => {
        /// Alle Farben der Oberflaeche, hell und dunkel schon gemischt und vormultipliziert. In polar.wgsl heissen sie `u.st.…`
        #[repr(C)]
        #[derive(Clone, Copy, PartialEq, Debug, Pod, Zeroable)]
        pub struct Stoffe { $($(#[$m])* pub $n: [f32; 4],)* }
        pub const NAMEN: &[&str] = &[$(stringify!($n)),*];
    };
}
stoffe! {
    glas_schatten
    /// Verlauf der Scheibe: oben links, Mitte, unten rechts
    glas_a glas_b glas_c
    /// Farbe unter Scheiben, die ueber anderem liegen. w: 1, wenn hinter JEDER Scheibe das weiche Bild liegt
    glas_decke
    glanz_unten glanz_oben glas_saum innen_unten innen_oben
    /// Kante der Scheibe bei 0, 9, 30, 62, 72, 88 und 100 Prozent
    kante_0 kante_1 kante_2 kante_3 kante_4 kante_5 kante_6
    kante_wahl haarlinie
    taste_licht taste_schatten taste_a taste_b taste_naht taste_glanz druck_dunkel druck_licht
    /// Hauptfarbe: die Taste „Weitermachen“, Balken, eingeschaltete Schalter
    rot_a rot_b rot_c rot_fleck rot_tief rot_saum rot_glanz rot_druck_a rot_druck_b rot_druck_licht rot_druck_dunkel
    wahl wahl_saum
    kappe_a kappe_b kappe_schatten knauf_a knauf_b
    mulde mulde_licht mulde_schatten mulde_saum
    schalter_b schalter_schatten
    balken_a balken_b balken_c zweit
    rahmen_schatten rahmen_nah rahmen_a rahmen_b rahmen_c rahmen_d rahmen_naht rahmen_licht
    /// Drehregler: Mantel oben links, Mitte, unten rechts; Deckel oben und unten; Buerstenstriche darauf (w: Staerke)
    mantel_a mantel_b mantel_c deckel_a deckel_b deckel_glanz
    /// Farbe des Zeigers (w: 0 leuchtet er in der Hauptfarbe, 1 in dieser)
    zeiger
    /// Licht: Richtung waagerecht und senkrecht (1 ist oben links), Breite der Kante in Punkten, wie weich das Bild hinter Glas ist
    licht
    /// Farbtoene 0 bis 1: Drehung der roten Werte, Leuchtpunkte, Bildroehre
    dreh
}
/// Dieselbe Liste fuer die Shader, damit beide nie auseinanderlaufen
pub fn stoffe_wgsl() -> String {
    format!("struct Stoffe {{ {} }};\n", NAMEN.iter().map(|n| format!("{n}: vec4<f32>")).collect::<Vec<_>>().join(", "))
}
/// Punkte, an denen die Kante im Shader steht
const KANTE: [f32; 7] = [0.0, 0.09, 0.30, 0.62, 0.72, 0.88, 1.0];
/// Verlauf (Stelle, Farbe) an diesen Punkten ablesen, vormultipliziert
fn kante(v: &[(f32, Farbe)]) -> [Farbe; 7] {
    KANTE.map(|x| {
        let i = v.iter().rposition(|s| s.0 <= x).unwrap_or(0);
        let (a, b) = (v[i], v[(i + 1).min(v.len() - 1)]);
        misch(voll(a.1), voll(b.1), if b.0 > a.0 { (x - a.0) / (b.0 - a.0) } else { 0.0 })
    })
}
impl Stoffe {
    fn kante_setzen(&mut self, v: &[(f32, Farbe)]) {
        [self.kante_0, self.kante_1, self.kante_2, self.kante_3, self.kante_4, self.kante_5, self.kante_6] = kante(v);
    }
    /// Die vier bisherigen Looks: genau die Zahlen, die vorher fest in polar.wgsl standen. `ton.wgsl` faerbt sie danach wie immer
    pub fn alt(hell: f32, farbton: f32) -> Self {
        let m = |d: Farbe, h: Farbe| misch(voll(d), voll(h), hell);
        let g = |f: Farbe| voll(f);
        let w = |a: f32| [1.0, 1.0, 1.0, a];
        let mint = [0.4941, 0.9137, 0.7882];
        let (d, h) = (
            kante(&[(0.0, [0.7412, 0.9529, 0.8824, 1.0]), (0.09, w(0.34)), (0.30, w(0.10)), (0.62, w(0.05)), (0.88, [mint[0], mint[1], mint[2], 0.34]), (1.0, w(0.70))]),
            kante(&[(0.0, w(1.0)), (0.30, w(0.80)), (0.72, [0.3373, 0.5373, 0.5961, 0.24]), (1.0, w(1.0))]),
        );
        let k: [Farbe; 7] = std::array::from_fn(|i| misch(d[i], h[i], hell));
        Self {
            glas_schatten: m([0.0, 0.0078, 0.0157, 0.42], [0.1647, 0.3647, 0.4196, 0.17]),
            glas_a: m([0.6471, 0.8275, 0.8824, 0.18], w(0.82)),
            glas_b: m([0.4392, 0.7020, 0.7804, 0.10], w(0.42)),
            glas_c: m([0.4353, 0.7333, 0.8157, 0.13], w(0.60)),
            glas_decke: mit(misch([0.0196, 0.1647, 0.2, 0.0], [0.8627, 0.9255, 0.9451, 0.0], hell), 0.0),
            glanz_unten: m([0.5882, 0.8549, 0.9333, 0.12], [0.0; 4]),
            glanz_oben: m(w(0.13), w(0.80)),
            glas_saum: m([0.7882, 0.8902, 0.9216, 0.035], w(0.22)),
            innen_unten: m([0.5765, 0.8118, 0.8824, 0.36], [0.3725, 0.6706, 0.7529, 0.42]),
            innen_oben: m(w(0.36), w(1.0)),
            kante_0: k[0],
            kante_1: k[1],
            kante_2: k[2],
            kante_3: k[3],
            kante_4: k[4],
            kante_5: k[5],
            kante_6: k[6],
            kante_wahl: m([mint[0], mint[1], mint[2], 1.0], [0.0, 0.4745, 0.3569, 1.0]),
            haarlinie: g([0.1373, 0.3059, 0.3529, 0.16]).map(|x| x * hell),
            taste_licht: m([0.0; 4], w(0.30)),
            taste_schatten: m([0.0, 0.0510, 0.0706, 0.62], [0.1804, 0.3647, 0.4157, 0.30]),
            taste_a: m([0.2392, 0.3882, 0.4275, 1.0], [0.9765, 0.9922, 0.9961, 1.0]),
            taste_b: m([0.0863, 0.1961, 0.2275, 1.0], [0.8235, 0.8902, 0.9098, 1.0]),
            taste_naht: m([0.0, 0.0157, 0.0275, 0.5], [0.2196, 0.4235, 0.4784, 0.2]),
            taste_glanz: m(w(0.48), w(1.0)),
            druck_dunkel: m([0.0, 0.0039, 0.0078, 0.88], [0.1804, 0.3647, 0.4157, 0.34]),
            druck_licht: m([0.4902, 0.6824, 0.7373, 0.4], w(1.0)),
            rot_a: m([0.9608, 0.2784, 0.2941, 1.0], [0.9412, 0.2627, 0.2902, 1.0]),
            rot_b: g([0.8745, 0.1412, 0.2, 1.0]),
            rot_c: m([0.7882, 0.0824, 0.1647, 1.0], [0.7725, 0.0706, 0.1647, 1.0]),
            rot_fleck: g([1.0, 0.8078, 0.5294, 0.42]),
            rot_tief: g([0.4314, 0.0, 0.0706, 0.55]),
            rot_saum: g([0.9647, 0.7451, 0.4314, 0.55]),
            rot_glanz: g([1.0, 0.8784, 0.6471, 0.95]),
            rot_druck_a: g([0.6627, 0.0588, 0.1373, 1.0]),
            rot_druck_b: g([0.8353, 0.1216, 0.1882, 1.0]),
            rot_druck_licht: g([1.0, 0.5882, 0.4314, 0.5]),
            rot_druck_dunkel: g([0.2745, 0.0, 0.0471, 0.75]),
            wahl: m([0.1490, 0.5059, 0.5922, 0.5], [0.0, 0.4745, 0.3569, 0.17]),
            wahl_saum: m(w(0.12), [0.0; 4]),
            kappe_a: m([0.7176, 0.9490, 0.8706, 1.0], [0.1020, 0.5569, 0.4510, 1.0]),
            kappe_b: m([mint[0], mint[1], mint[2], 1.0], [0.0, 0.4745, 0.3569, 1.0]),
            kappe_schatten: m([0.0, 0.0510, 0.0706, 0.55], [0.1804, 0.3647, 0.4157, 0.28]),
            knauf_a: w(1.0),
            knauf_b: [0.8510, 0.8863, 0.8980, 1.0],
            mulde: m([0.0, 0.0118, 0.0196, 0.5], [0.2196, 0.4235, 0.4784, 0.13]),
            mulde_licht: m([0.6, 0.7765, 0.8314, 0.16], w(0.85)),
            mulde_schatten: m([0.0, 0.0039, 0.0039, 0.75], [0.1020, 0.3098, 0.3647, 0.24]),
            mulde_saum: m([0.0, 0.0039, 0.0039, 0.4], [0.0; 4]),
            schalter_b: g([0.8941, 0.1922, 0.2314, 1.0]),
            schalter_schatten: g([0.2745, 0.0, 0.0235, 0.6]),
            balken_a: g([1.0, 0.4784, 0.4314, 1.0]),
            balken_b: g([0.8902, 0.1490, 0.2118, 1.0]),
            balken_c: g([0.7882, 0.0824, 0.1647, 1.0]),
            zweit: m([mint[0], mint[1], mint[2], 1.0], [0.0, 0.4745, 0.3569, 1.0]),
            rahmen_schatten: m([0.0, 0.0431, 0.0627, 0.52], [0.1804, 0.3647, 0.4157, 0.26]),
            rahmen_nah: m([0.0, 0.0314, 0.0471, 0.46], [0.1412, 0.3059, 0.3529, 0.26]),
            rahmen_a: g([0.2941, 0.4118, 0.4431, 1.0]),
            rahmen_b: g([0.0902, 0.1647, 0.1843, 1.0]),
            rahmen_c: g([0.0392, 0.0980, 0.1137, 1.0]),
            rahmen_d: g([0.1490, 0.2588, 0.2902, 1.0]),
            rahmen_naht: [0.0, 0.0, 0.0, 0.4],
            rahmen_licht: g([1.0, 0.9255, 0.8039, 0.55]),
            mantel_a: [0.42, 0.42, 0.455, 1.0],
            mantel_b: [0.185, 0.185, 0.205, 1.0],
            mantel_c: [0.070, 0.070, 0.078, 1.0],
            deckel_a: [0.165, 0.163, 0.176, 1.0],
            deckel_b: [0.088, 0.088, 0.098, 1.0],
            deckel_glanz: [1.0, 0.95, 0.90, 1.0],
            zeiger: [0.0; 4],
            licht: [1.0, 1.0, 1.4, 4.2],
            dreh: [farbton, farbton, farbton, 0.0],
        }
    }
}

// ---------- Schrift und Zeichen fuer palette.rs ----------
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Pod, Zeroable)]
pub struct Schrift {
    pub t1: Farbe,
    pub t2: Farbe,
    pub t3: Farbe,
    /// Zweitfarbe: Ueberschriften, Zeichen
    pub glut: Farbe,
    /// Hauptfarbe als Punkt, Linie, Balken
    pub glut2: Farbe,
    pub gut: Farbe,
    /// Hauptfarbe als Schrift
    pub rot: Farbe,
    pub auf_glut: Farbe,
    pub kappe: Farbe,
    pub auf_kappe: Farbe,
    /// Hauptfarbe von tief bis leuchtend, daraus nimmt `warm`
    pub warm_a: Farbe,
    pub warm_b: Farbe,
    /// Leuchtfarbe der Bildroehre
    pub schirm: Farbe,
    /// Was aus Petrol und was aus Mint wird, wo eine Seite noch eine feste Farbe des Entwurfs nimmt (wie `TON` in palette.rs)
    pub petrol: Farbe,
    pub mint: Farbe,
    /// Unguenstigster Untergrund unter Schrift
    pub unter: Farbe,
}

// ---------- Hintergrund fuer looks_grund.wgsl ----------
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Pod, Zeroable)]
pub struct Grund {
    pub boden: Farbe,
    pub licht1: Farbe,
    pub licht2: Farbe,
    pub zen: Farbe,
    pub hor: Farbe,
    pub glut: Farbe,
    pub wolke_hell: Farbe,
    pub wolke_dunkel: Farbe,
    /// Wolken, Nacht, Nebel, Grau, je 0 bis 1
    pub wetter: [f32; 4],
    /// Mondphase im Bogenmass, dann hinter Glas: Helligkeit, Saettigung. Zuletzt hell 0 bis 1
    pub himmel: [f32; 4],
    /// Sonne und Mond, Anteile des Fensters
    pub orte: [f32; 4],
    /// Das Cover als 8 mal 8 Farben
    pub bild: [Farbe; 64],
}

/// Ein ganzer Look in einem Licht
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Pod, Zeroable)]
pub struct Farben {
    pub stoffe: Stoffe,
    pub schrift: Schrift,
    pub grund: Grund,
}
/// Zwei gleich gebaute Zahlenfelder mischen
fn mischen<T: Pod>(a: &T, b: &T, t: f32) -> T {
    let mut o = *b;
    if t < 1.0 {
        let a: &[f32] = bytemuck::cast_slice(std::slice::from_ref(a));
        for (o, a) in bytemuck::cast_slice_mut::<T, f32>(std::slice::from_mut(&mut o)).iter_mut().zip(a) {
            *o = a + (*o - a) * t;
        }
    }
    o
}
impl Farben {
    pub fn gemischt(&self, nach: &Self, t: f32) -> Self {
        mischen(self, nach, t)
    }
}
impl Grund {
    fn gemischt(&self, nach: &Self, t: f32) -> Self {
        mischen(self, nach, t)
    }
    /// Oben und unten auf der kleinen Karte in den Einstellungen
    pub fn karte(&self) -> (Farbe, Farbe) {
        let hell = self.himmel[3] > 0.5;
        if self.bild[0][3] > 0.0 {
            let zeile = |y: usize| (0..8).fold([0.0; 4], |s: Farbe, x| std::array::from_fn(|k| s[k] + self.bild[y * 8 + x][k] / 8.0));
            let f = |c: Farbe| if hell { misch(WEISS, c, 0.4) } else { misch(c, self.boden, 0.4) };
            return (f(zeile(1)), f(zeile(6)));
        }
        if self.zen[3] > 0.0 {
            // Echter Himmel hat eine Wetterlage, Nordlicht nicht
            let unten = if self.wetter[0] > 0.0 { self.hor } else { misch(self.hor, self.glut, 0.45) };
            return if hell { (misch(self.zen, WEISS, 0.4), misch(unten, WEISS, 0.4)) } else { (self.zen, unten) };
        }
        (self.licht1, self.boden)
    }
}
impl Stoffe {
    /// Scheibe auf der kleinen Karte
    pub fn karte(&self) -> Farbe {
        let f = self.glas_a;
        if f[3] > 0.0 { [f[0] / f[3], f[1] / f[3], f[2] / f[3], f[3]] } else { f }
    }
    pub fn gemischt(&self, nach: &Self, t: f32) -> Self {
        mischen(self, nach, t)
    }
}

// ---------- Aus wenigen Zahlen ein ganzer Look ----------
/// Ton und Kraft des Glases, Helligkeit, dann Ton, Kraft und Helligkeit der Zweitfarbe
struct Bau {
    h: f32,
    c: f32,
    dl: f32,
    h2: f32,
    c2: f32,
    l2: f32,
    hell: bool,
}
/// Hauptfarbe
#[derive(Clone, Copy)]
struct Haupt {
    l: f32,
    c: f32,
    h: f32,
    /// Um so viel Grad ist die Lichtkante gedreht
    dreh: f32,
}
const CREME: Farbe = rgb(0xfff9f0);

impl Bau {
    fn fertig(&self) -> Farben {
        let &Bau { h, c, dl, h2, c2, l2, hell } = self;
        let f = |l: f32, k: f32| ok(l, k * c, h);
        let fa = |l: f32, k: f32, a: f32| mit(ok(l, k * c, h), a);
        let w = |a: f32| [1.0, 1.0, 1.0, a];
        let zwei = ok(l2, if hell { c2 * 1.15 } else { c2 }, h2);
        // Rot, Rahmen, Regler und alles, was hier nicht steht, wie in „Polarlicht“
        let mut s = Stoffe::alt(if hell { 1.0 } else { 0.0 }, 0.0);
        s.glas_decke = mit(if hell { f(0.935, 0.016) } else { f(0.235 + dl, 0.048) }, 1.0);
        s.kante_wahl = zwei;
        s.zweit = zwei;
        s.kappe_a = ok(l2 + if hell { 0.09 } else { 0.05 }, c2 * if hell { 1.0 } else { 0.6 }, h2);
        s.kappe_b = zwei;
        s.licht = [1.0, 1.0, 1.4, 3.0];
        s.knauf_b = f(0.90, 0.014);
        if hell {
            s.glas_schatten = voll(fa(0.45, 0.08, 0.17));
            s.innen_unten = voll(fa(0.70, 0.11, 0.42));
            s.kante_setzen(&[(0.0, w(1.0)), (0.30, w(0.8)), (0.72, fa(0.6, 0.08, 0.24)), (1.0, w(1.0))]);
            s.haarlinie = voll(fa(0.4, 0.07, 0.16));
            s.taste_schatten = voll(fa(0.45, 0.075, 0.30));
            s.taste_a = f(0.99, 0.006);
            s.taste_b = f(0.905, 0.026);
            s.taste_naht = voll(fa(0.5, 0.08, 0.20));
            s.druck_dunkel = voll(fa(0.45, 0.075, 0.34));
            s.wahl = voll(mit(zwei, 0.17));
            s.kappe_schatten = voll(fa(0.45, 0.075, 0.28));
            s.mulde = voll(fa(0.5, 0.08, 0.13));
            s.mulde_schatten = voll(fa(0.4, 0.08, 0.24));
            s.rahmen_schatten = voll(fa(0.45, 0.075, 0.26));
            s.rahmen_nah = voll(fa(0.4, 0.07, 0.26));
        } else {
            s.glas_schatten = voll(fa(0.08, 0.03, 0.42));
            s.glas_a = voll(fa(0.84, 0.07, 0.18));
            s.glas_b = voll(fa(0.73, 0.10, 0.10));
            s.glas_c = voll(fa(0.75, 0.11, 0.13));
            s.glanz_unten = voll(fa(0.85, 0.10, 0.12));
            s.glas_saum = voll(fa(0.9, 0.04, 0.035));
            s.innen_unten = voll(fa(0.82, 0.09, 0.36));
            s.kante_setzen(&[(0.0, misch(WEISS, zwei, 0.55)), (0.09, w(0.34)), (0.30, w(0.1)), (0.62, w(0.05)), (0.88, mit(zwei, 0.34)), (1.0, w(0.7))]);
            s.taste_schatten = voll(fa(0.06, 0.02, 0.62));
            s.taste_a = f(0.475, 0.062);
            s.taste_b = f(0.30, 0.05);
            s.taste_naht = voll(fa(0.1, 0.03, 0.5));
            s.druck_dunkel = voll(fa(0.06, 0.02, 0.88));
            s.druck_licht = voll(fa(0.72, 0.05, 0.40));
            s.wahl = voll(fa(0.55, 0.10, 0.5));
            s.kappe_schatten = voll(fa(0.06, 0.02, 0.55));
            s.mulde = voll(fa(0.09, 0.03, 0.5));
            s.mulde_licht = voll(fa(0.8, 0.07, 0.16));
            s.mulde_schatten = voll(fa(0.05, 0.02, 0.75));
            s.mulde_saum = voll(fa(0.05, 0.02, 0.4));
            s.rahmen_schatten = voll(fa(0.06, 0.02, 0.52));
            s.rahmen_nah = voll(fa(0.05, 0.02, 0.46));
        }
        [s.rahmen_a, s.rahmen_b, s.rahmen_c, s.rahmen_d] = [f(0.5, 0.05), f(0.27, 0.035), f(0.2, 0.03), f(0.36, 0.05)];
        let grund = Grund {
            boden: if hell { f(0.905, 0.034) } else { f(0.215 + dl, 0.045) },
            licht1: if hell { f(0.985, 0.012) } else { f(0.35 + dl, 0.085) },
            licht2: if hell { f(0.865, 0.05) } else { f(0.30 + dl, 0.07) },
            himmel: [0.0, 1.0, 1.0, if hell { 1.0 } else { 0.0 }],
            ..Zeroable::zeroed()
        };
        let petrol = hsv(f(0.475, 0.062));
        let (von, nach) = (hsv(rgb(if hell { 0x00795b } else { 0x7ee9c9 })), hsv(zwei));
        let mut x = Farben {
            stoffe: s,
            grund,
            schrift: Schrift {
                t1: if hell { f(0.24, 0.04) } else { f(0.965, 0.008) },
                t2: if hell { f(0.31, 0.045) } else { f(0.91, 0.014) },
                t3: if hell { f(0.45, 0.05) } else { f(0.79, 0.036) },
                glut: if hell { zwei } else { misch(zwei, WEISS, 0.14) },
                glut2: rgb(if hell { 0xd9202f } else { 0xf23a41 }),
                gut: rgb(if hell { 0x14805a } else { 0x7debb4 }),
                rot: rgb(if hell { 0xb3142a } else { 0xffa5a3 }),
                auf_glut: rgb(0xfff6e9),
                kappe: zwei,
                auf_kappe: if hell { WEISS } else { ok(0.2, 0.03, h2) },
                warm_a: rgb(0xc9152a),
                warm_b: rgb(0xff7a6e),
                schirm: rgb(0xff5854),
                petrol: [petrol[0], c / 0.74, 1.0, 1.0],
                mint: [nach[0], (nach[1] / von[1]).min(2.0), nach[2] / von[2], 1.0],
                unter: [0.0; 4],
            },
        };
        x.unterlage(if hell { grund.licht2 } else { grund.licht1 });
        x
    }
}
impl Farben {
    /// Die Hauptfarbe: Knopf, Balken, Punkte, Leuchtpunkte. Die Schrift darauf ist die, die sich besser liest
    fn haupt(&mut self, m: Haupt, hell: bool) {
        let Haupt { l, c, h, dreh } = m;
        let mitte = ok(l, c, h);
        let hd = h + dreh;
        let s = &mut self.stoffe;
        [s.rot_a, s.rot_b, s.rot_c] = [ok(l + 0.08, c * 0.94, h), mitte, ok(l - 0.09, c * 0.95, h)];
        s.rot_fleck = voll(mit(ok(0.93, 0.08, hd), 0.36));
        s.rot_tief = voll(mit(ok(0.24, 0.09, h), 0.55));
        s.rot_saum = voll(mit(ok(0.82, 0.10, hd), 0.50));
        s.rot_glanz = voll(mit(ok(0.95, 0.06, hd), 0.92));
        [s.rot_druck_a, s.rot_druck_b] = [ok(l - 0.15, c * 0.9, h), ok(l - 0.03, c, h)];
        s.rot_druck_licht = voll(mit(ok(0.82, 0.12, hd), 0.5));
        s.rot_druck_dunkel = voll(mit(ok(0.18, 0.07, h), 0.75));
        s.schalter_b = ok(l + 0.03, c, h);
        s.schalter_schatten = voll(mit(ok(0.18, 0.07, h), 0.6));
        [s.balken_a, s.balken_b, s.balken_c] = [ok(l + 0.14, c * 0.82, h), mitte, ok(l - 0.09, c * 0.95, h)];
        let led = ok(if hell { l } else { l + 0.09 }, c, h);
        s.dreh[1] = hsv(led)[0] / 360.0;
        let t = &mut self.schrift;
        t.glut2 = ok(if hell { l - 0.03 } else { l + 0.05 }, c, h);
        t.rot = if hell { ok(0.45, c * 0.8, h) } else { ok(0.83, c * 0.62, h) };
        t.warm_a = ok(l - 0.09, c * 0.95, h);
        t.warm_b = ok(klemm(l + 0.14, 0.0, 0.92), c * 0.85, h);
    }
    /// Verlauf des Hauptknopfs von Hand, die Schrift darauf passt sich an
    fn knopf(&mut self, a: u32, b: u32, c: u32) {
        [self.stoffe.rot_a, self.stoffe.rot_b, self.stoffe.rot_c] = [rgb(a), rgb(b), rgb(c)];
    }
    fn leuchtet(&mut self, f: Farbe) {
        self.schrift.schirm = f;
        self.stoffe.dreh[2] = hsv(f)[0] / 360.0;
    }
    /// Schlimmster Untergrund unter Schrift: `hinter` durch die Scheibe gesehen, dunkel mit etwas Glanz, hell ohne. An Bildern nachgemessen
    fn unterlage(&mut self, hinter: Farbe) {
        let s = &self.stoffe;
        let ueber = |u: Farbe, o: Farbe| std::array::from_fn(|i| o[i] + u[i] * (1.0 - o[3]));
        let hell = self.grund.himmel[3] > 0.5;
        let f: Farbe = if hell { ueber(ueber(hinter, s.glas_b), s.innen_unten.map(|x| x * 0.12)) } else { ueber(ueber(hinter, misch(s.glas_a, s.glas_b, 0.4)), s.glanz_oben.map(|x| x * 0.3)) };
        self.schrift.unter = mit(f, 1.0);
    }
    /// Zuletzt: Was sich nicht gut genug abhebt, wird heller oder dunkler, bis es passt. Gilt fuer jede Farbe, auch aus einem Cover
    fn lesbar(mut self) -> Self {
        let hell = self.grund.himmel[3] > 0.5;
        let u = self.schrift.unter;
        for f in [&mut self.schrift.t1, &mut self.schrift.t2, &mut self.schrift.t3, &mut self.schrift.glut, &mut self.schrift.gut, &mut self.schrift.rot] {
            *f = lesbar_auf(*f, u, !hell);
        }
        // Hauptknopf: helle oder dunkle Schrift, je nachdem, was sich auf seinem ganzen Verlauf besser liest. Reicht beides nicht, rueckt der Verlauf
        let [_, c, h] = nach_ok(self.stoffe.rot_b);
        let dunkel = ok(0.17, c.min(0.03), h);
        let schlechter = |s: &Stoffe, f: Farbe| [s.rot_a, s.rot_b, s.rot_c].map(|x| kontrast(f, x)).into_iter().fold(99.0, f32::min);
        let hell_besser = schlechter(&self.stoffe, CREME) >= schlechter(&self.stoffe, dunkel) || kontrast(CREME, self.stoffe.rot_b) >= 3.6;
        let f = if hell_besser { CREME } else { dunkel };
        for _ in 0..40 {
            if schlechter(&self.stoffe, f) >= KNOPF {
                break;
            }
            for x in [&mut self.stoffe.rot_a, &mut self.stoffe.rot_b, &mut self.stoffe.rot_c] {
                if kontrast(f, *x) < KNOPF {
                    let [l, c, h] = nach_ok(*x);
                    *x = ok(l + if hell_besser { -0.012 } else { 0.012 }, c, h);
                }
            }
        }
        self.schrift.auf_glut = f;
        // Gewaehltes Feld in der Zweitfarbe
        self.schrift.auf_kappe = lesbar_auf(self.schrift.auf_kappe, self.stoffe.kappe_b, leuchtdichte(self.stoffe.kappe_b) < 0.18);
        self
    }
}
/// Schrift auf dem Hauptknopf: ueberall mindestens so deutlich. Sie ist gross und fett, das Rot von heute hat an der hellsten Stelle 3,5
const KNOPF: f32 = 3.5;

/// Was in der Welt gerade los ist. Nur „Echter Himmel“ und „Farben vom Cover“ brauchen es
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Welt {
    /// Uhrzeit als Kommazahl, 16,5 ist halb fuenf
    pub stunde: f32,
    /// Hoehe der Sonne und ihre Richtung von Sueden aus, in Grad
    pub hoehe: f32,
    pub richtung: f32,
    /// 0 Neumond, 0,5 Vollmond
    pub mond: f32,
    /// Wettercode wie bei Open-Meteo
    pub wetter: i32,
}

/// `dreh`: Grad, um die jemand die Hauptfarbe im Farbring weitergedreht hat
pub fn farben(look: usize, hell: bool, welt: &Welt, cover: &Cover, dreh: f32) -> Farben {
    match look {
        0 => himmel(welt, hell, dreh),
        1 => kupfer(hell, dreh),
        2 => schwarz(hell, dreh),
        3 => nordlicht(hell, dreh),
        4 => cover_look(cover, hell, dreh),
        _ => porzellan(hell, dreh),
    }
    .lesbar()
}
/// Das Rot von „Polarlicht“ in diesen Zahlen, falls jemand daran dreht
const ROT: Haupt = Haupt { l: 0.575, c: 0.214, h: 23.0, dreh: 40.0 };
fn rot_drehen(x: &mut Farben, hell: bool, dreh: f32) {
    if dreh.abs() > 0.5 {
        x.haupt(Haupt { h: ROT.h + dreh, ..ROT }, hell);
    }
}

fn kupfer(hell: bool, dreh: f32) -> Farben {
    let mut x = Bau { h: 52.0, c: if hell { 0.42 } else { 0.56 }, dl: -0.035, h2: 74.0, c2: 0.082, l2: if hell { 0.47 } else { 0.86 }, hell }.fertig();
    x.haupt(Haupt { l: if hell { 0.55 } else { 0.60 }, c: 0.098, h: 52.0 + dreh, dreh: 24.0 }, hell);
    let s = &mut x.stoffe;
    if hell {
        s.kante_setzen(&[(0.0, WEISS), (0.22, rgb(0xe9c4a2)), (0.55, rgba(0xa0683e, 0.5)), (0.80, rgb(0xc98f63)), (1.0, WEISS)]);
    } else {
        s.kante_setzen(&[(0.0, rgb(0xffe9cf)), (0.09, rgb(0xd49a6c)), (0.30, rgb(0x8a5534)), (0.60, rgba(0x8a5534, 0.55)), (0.86, rgb(0xc98d60)), (1.0, rgb(0xf6d3b0))]);
        s.licht[2] = 1.6;
        s.rot_glanz = voll(rgba(0xffeed6, 0.98));
        s.rot_fleck = voll(rgba(0xfff0dc, 0.60));
    }
    // Drehregler und Rahmen aus gebuerstetem Kupfer
    [s.mantel_a, s.mantel_b, s.mantel_c] = [rgb(0xe3b48d), rgb(0x8f5a38), rgb(0x3f2212)];
    [s.deckel_a, s.deckel_b, s.deckel_glanz] = [rgb(0x8c5a3a), rgb(0x573420), [1.0, 0.80, 0.60, 3.4]];
    s.zeiger = rgb(0xfff4e2);
    [s.rahmen_a, s.rahmen_b, s.rahmen_c, s.rahmen_d] = [rgb(0xd79f74), rgb(0x7c4a2c), rgb(0x4f2c19), rgb(0xa86c44)];
    s.rahmen_licht = voll(rgba(0xffe2c4, 0.75));
    if dreh.abs() < 0.5 {
        if hell {
            x.knopf(0xc98c5e, 0xa2673c, 0x7c4725);
        } else {
            x.knopf(0xebb88e, 0xb97a4c, 0x7d4a2a);
            (x.schrift.glut2, x.schrift.rot) = (rgb(0xd08f5e), rgb(0xf3c196));
            x.stoffe.dreh[1] = hsv(rgb(0xffbe62))[0] / 360.0;
        }
    }
    x.leuchtet(rgb(0xffbc58));
    let g = &mut x.grund;
    [g.boden, g.licht1, g.licht2] = if hell { [ok(0.90, 0.018, 62.0), ok(0.985, 0.008, 70.0), ok(0.86, 0.032, 56.0)] } else { [ok(0.17, 0.024, 48.0), ok(0.34, 0.058, 50.0), ok(0.25, 0.044, 46.0)] };
    let hinter = if hell { g.licht2 } else { misch(g.boden, g.licht1, 0.7) };
    x.unterlage(hinter);
    x
}

fn schwarz(hell: bool, dreh: f32) -> Farben {
    let mut x = Bau { h: 250.0, c: if hell { 0.12 } else { 0.16 }, dl: 0.0, h2: 250.0, c2: if hell { 0.03 } else { 0.052 }, l2: if hell { 0.36 } else { 0.90 }, hell }.fertig();
    let nichts = [0.0; 4];
    let s = &mut x.stoffe;
    [s.glas_saum, s.innen_oben, s.innen_unten, s.glanz_oben, s.glanz_unten, s.haarlinie] = [nichts; 6];
    let grund;
    if hell {
        let t = |a: f32| rgba(0x141822, a);
        grund = [0.965, 0.968, 0.975, 1.0];
        [s.glas_a, s.glas_b, s.glas_c] = [WEISS; 3];
        s.glas_decke = WEISS;
        s.glas_schatten = voll(t(0.05));
        s.kante_setzen(&[(0.0, t(0.50)), (0.24, t(0.16)), (0.70, t(0.12)), (1.0, t(0.34))]);
        s.mulde = voll(t(0.055));
        [s.mulde_licht, s.mulde_schatten, s.mulde_saum] = [nichts, voll(t(0.10)), voll(t(0.14))];
        [s.taste_a, s.taste_b, s.taste_schatten, s.taste_naht] = [WEISS, rgb(0xeceef2), voll(t(0.17)), voll(t(0.12))];
        [s.rahmen_a, s.rahmen_b, s.rahmen_c, s.rahmen_d] = [rgb(0xd7dae0), rgb(0x9ea3ae), rgb(0x7c818d), rgb(0xc0c4cc)];
    } else {
        let t = |f: u32, a: f32| rgba(f, a);
        grund = [0.0, 0.0, 0.0, 1.0];
        [s.glas_a, s.glas_b, s.glas_c, s.glas_decke] = [grund; 4];
        s.glas_schatten = nichts;
        s.kante_setzen(&[(0.0, t(0xecf2ff, 0.86)), (0.10, t(0xc8d6f0, 0.34)), (0.32, t(0xb4c4e2, 0.17)), (0.70, t(0xb4c4e2, 0.13)), (1.0, t(0xc8d6f0, 0.42))]);
        s.mulde = rgb(0x0a0b0e);
        [s.mulde_licht, s.mulde_schatten, s.mulde_saum] = [voll(t(0xbecbec, 0.14)), nichts, voll(t(0xbecbec, 0.15))];
        [s.taste_a, s.taste_b] = [rgb(0x24272e), rgb(0x08090b)];
        [s.taste_glanz, s.taste_naht, s.taste_schatten] = [voll(t(0xe2ecff, 0.5)), [0.0, 0.0, 0.0, 0.7], [0.0, 0.0, 0.0, 1.0]];
        [s.wahl, s.wahl_saum] = [voll(t(0xb4c4e2, 0.16)), voll(t(0xe2ecff, 0.16))];
        [s.rahmen_a, s.rahmen_b, s.rahmen_c, s.rahmen_d] = [rgb(0x4a505c), rgb(0x15171b), rgb(0x0a0b0d), rgb(0x2a2e36)];
        s.rahmen_licht = voll(t(0xe2ecff, 0.4));
        (x.schrift.t2, x.schrift.t3) = (rgb(0xd3d8e2), rgb(0x9aa3b4));
        x.schrift.petrol[2] = 0.42;
    }
    s.licht[2] = 1.0;
    let g = &mut x.grund;
    [g.boden, g.licht1, g.licht2] = [grund; 3];
    x.unterlage(grund);
    rot_drehen(&mut x, hell, dreh);
    x
}

fn nordlicht(hell: bool, dreh: f32) -> Farben {
    let mut x = Bau { h: 288.0, c: if hell { 0.8 } else { 0.98 }, dl: -0.03, h2: 306.0, c2: 0.1, l2: if hell { 0.46 } else { 0.84 }, hell }.fertig();
    x.haupt(Haupt { l: if hell { 0.52 } else { 0.8 }, c: if hell { 0.13 } else { 0.175 }, h: 156.0 + dreh, dreh: -22.0 }, hell);
    x.leuchtet(rgb(0x5cf6a0));
    x.stoffe.glas_decke[3] = 1.0;
    x.stoffe.licht[3] = 2.6;
    let g = &mut x.grund;
    if hell {
        [g.zen, g.hor, g.glut, g.wolke_hell, g.wolke_dunkel] = [ok(0.88, 0.05, 300.0), ok(0.95, 0.03, 170.0), ok(0.85, 0.17, 155.0), ok(0.80, 0.12, 190.0), ok(0.72, 0.16, 305.0)];
        x.unterlage(ok(0.80, 0.05, 300.0));
    } else {
        [g.zen, g.hor, g.glut, g.wolke_hell, g.wolke_dunkel] = [ok(0.13, 0.055, 288.0), ok(0.20, 0.075, 284.0), [0.16, 0.86, 0.5, 1.0], [0.12, 0.52, 0.62, 1.0], [0.5, 0.16, 0.78, 1.0]];
        // Gruen ist hier schon die Hauptfarbe, „laeuft“ ist deshalb hellblau
        x.schrift.gut = rgb(0x8fd8ff);
        x.stoffe.glas_a = voll(rgba(0xd6c4ff, 0.17));
        x.stoffe.glas_b = voll(rgba(0x785cbe, 0.13));
        x.stoffe.glas_c = voll(rgba(0x5c46a0, 0.20));
        x.unterlage([GRENZE + 0.03, GRENZE + 0.03, GRENZE + 0.03, 1.0]);
    }
    x
}
/// So hell wird es hinter dunklem Glas hoechstens, looks_grund.wgsl begrenzt es darauf
const GRENZE: f32 = 0.25;

fn porzellan(hell: bool, dreh: f32) -> Farben {
    let mut x = if hell { Bau { h: 258.0, c: 0.34, dl: 0.0, h2: 264.0, c2: 0.165, l2: 0.40, hell } } else { Bau { h: 262.0, c: 0.6, dl: -0.04, h2: 250.0, c2: 0.07, l2: 0.88, hell } }.fertig();
    x.haupt(if hell { Haupt { l: 0.42, c: 0.185, h: 264.0 + dreh, dreh: -30.0 } } else { Haupt { l: 0.55, c: 0.2, h: 264.0 + dreh, dreh: -30.0 } }, hell);
    let s = &mut x.stoffe;
    // Regler aus weisser Glasur
    [s.mantel_a, s.mantel_b, s.mantel_c] = [WEISS, rgb(0xd3d9e5), rgb(0x8691a6)];
    [s.deckel_a, s.deckel_b, s.deckel_glanz] = [rgb(0xf6f8fc), rgb(0xdbe1ec), [1.0, 1.0, 1.0, 1.2]];
    s.zeiger = ok(0.42, 0.185, 264.0 + dreh);
    let g = &mut x.grund;
    if hell {
        s.rot_glanz = voll(rgba(0xbed4ff, 0.95));
        s.rot_saum = voll(rgba(0x96b6ff, 0.5));
        [s.glas_a, s.glas_b, s.glas_c] = [voll([1.0, 1.0, 1.0, 0.94]), voll([1.0, 1.0, 1.0, 0.70]), voll([1.0, 1.0, 1.0, 0.86])];
        [s.rahmen_a, s.rahmen_b, s.rahmen_c, s.rahmen_d] = [WEISS, rgb(0xe4e8f0), rgb(0xc9d0de), rgb(0xf4f6fa)];
        [s.taste_a, s.taste_b] = [WEISS, rgb(0xe3e7ef)];
        (x.schrift.t1, x.schrift.t2, x.schrift.t3) = (rgb(0x0e1a3c), rgb(0x24315a), rgb(0x4a587f));
        [g.boden, g.licht1, g.licht2, g.glut] = [ok(0.93, 0.008, 255.0), ok(0.99, 0.003, 255.0), ok(0.89, 0.016, 258.0), ok(0.45, 0.17, 264.0)];
        let hinter = g.licht2;
        x.unterlage(hinter);
    } else {
        [g.boden, g.licht1, g.licht2, g.glut] = [ok(0.16, 0.045, 264.0), ok(0.27, 0.09, 264.0), ok(0.22, 0.07, 262.0), ok(0.70, 0.12, 258.0)];
        let hinter = misch(g.boden, g.licht1, 0.7);
        x.unterlage(hinter);
    }
    x.leuchtet(rgb(0x8ebaff));
    x
}

// ---------- Echter Himmel ----------
/// Hoehe der Sonne: oben, Horizont, Glut, Wolke im Licht, Wolke im Schatten, Zweitfarbe, Ton des Glases
const TAGESLAUF: [(f32, [u32; 6], f32); 6] = [
    (-14.0, [0x050a1c, 0x14244a, 0x0a1430, 0x33436b, 0x0b1226, 0xbfd3fa], 262.0),
    (-7.0, [0x0c1a40, 0x493f70, 0x6e3b55, 0x5b5480, 0x171b3c, 0xd3cdf7], 276.0),
    (-2.0, [0x1d3568, 0xd98764, 0xf0743c, 0xf0a07e, 0x453c63, 0xffc9ac], 300.0),
    (3.0, [0x36639f, 0xf2ba8a, 0xff9e50, 0xffd9b4, 0x6e6a8c, 0xffd7ae], 262.0),
    (10.0, [0x3c78bd, 0xb9d3e6, 0xffd592, 0xfff4e2, 0x7e94b2, 0xffe9c4], 244.0),
    (35.0, [0x2b6fc2, 0xa4d0f2, 0xffefc8, 0xffffff, 0x8fa9c6, 0xfff3d6], 242.0),
];
/// Stand der Sonne in Grad, auf ein Zehntel genau: Hoehe, und Richtung von Sueden aus (Westen ist plus)
pub fn sonne(unix: f64, breite: f64, laenge: f64) -> (f32, f32) {
    let d = unix / 86400.0 - 10957.5;
    let g = (357.529 + 0.985_600_28 * d).to_radians();
    let l = (280.459 + 0.985_647_36 * d + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let e = 23.439f64.to_radians();
    let (ra, dk) = ((e.cos() * l.sin()).atan2(l.cos()), (e.sin() * l.sin()).asin());
    let w = ((18.697_374_558 + 24.065_709_824_419_08 * d) * 15.0 + laenge).to_radians() - ra;
    let b = breite.to_radians();
    let hoehe = (b.sin() * dk.sin() + b.cos() * dk.cos() * w.cos()).asin();
    let az = w.sin().atan2(w.cos() * b.sin() - dk.tan() * b.cos());
    (hoehe.to_degrees() as f32, az.to_degrees() as f32)
}
/// 0 Neumond, 0,5 Vollmond. Auf einen halben Tag genau
pub fn mondphase(unix: f64) -> f32 {
    // Vollmond am 24.12.2026 um 01:28 UTC
    ((unix - 1_798_075_680.0) / 86400.0 / 29.530_588 + 0.5).rem_euclid(1.0) as f32
}
/// Wolken, Grau, Nebel und wie viel Licht uebrig bleibt
fn wetterlage(code: i32) -> [f32; 4] {
    match code {
        0 => [0.16, 0.0, 0.0, 1.0],
        1 => [0.28, 0.03, 0.0, 1.0],
        2 => [0.50, 0.12, 0.0, 1.0],
        3 => [0.90, 0.48, 0.0, 0.92],
        45 | 48 => [0.50, 0.60, 1.0, 1.0],
        51..=57 => [0.94, 0.66, 0.0, 0.82],
        71..=77 | 85 | 86 => [0.94, 0.62, 0.0, 0.94],
        95..=99 => [1.0, 0.90, 0.0, 0.62],
        58..=99 => [1.0, 0.82, 0.0, 0.72],
        _ => [0.35, 0.06, 0.0, 1.0],
    }
}
fn himmel(w: &Welt, hell: bool, dreh: f32) -> Farben {
    let i = TAGESLAUF.iter().rposition(|k| w.hoehe > k.0).unwrap_or(0).min(TAGESLAUF.len() - 2);
    let (a, b) = (&TAGESLAUF[i], &TAGESLAUF[i + 1]);
    let t = ((w.hoehe - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let f = |k: usize| misch(rgb(a.1[k]), rgb(b.1[k]), t);
    let nacht = 1.0 - weich(-10.0, -1.0, w.hoehe);
    let [dichte, grau, nebel, licht] = wetterlage(w.wetter);
    let blass = |c: Farbe, m: f32, d: f32| {
        let g = leuchtdichte(c).powf(0.45);
        let z = [g * 0.92, g * 0.99, g * 1.08];
        let r: [f32; 3] = std::array::from_fn(|j| (c[j] + (z[j] - c[j]) * m) * d);
        [r[0], r[1], r[2], 1.0]
    };
    let d = if hell { 1.0 } else { mix(0.68, 1.0, nacht) } * licht;
    // Der Mond steht nicht genau, nur seine Phase stimmt
    let (sx, sy) = (klemm(0.5 + w.richtung / 150.0, 0.04, 0.96), klemm(0.86 - w.hoehe / 62.0 * 1.05, 0.08, 1.12));
    let mx = klemm(0.64 + (w.stunde + if w.stunde < 12.0 { 24.0 } else { 0.0 } - 24.4) * 0.055, 0.06, 0.94);
    let my = 0.3 + 0.8 * (mx - 0.6) * (mx - 0.6);
    let ton = mix(a.2, b.2, t);
    let zweit = blass(f(5), grau * 0.75, 1.0);
    let [_, c2, h2] = nach_ok(zweit);
    let kr = mix(1.0, 0.42, grau) * if nacht > 0.5 { 0.95 } else { 0.8 };
    let mut x = Bau {
        h: ton,
        c: if hell { kr * 0.7 } else { kr },
        dl: -0.03,
        h2: if hell { mix(292.0, 252.0, weich(-6.0, 8.0, w.hoehe)) } else { h2 },
        c2: if hell { 0.12 * kr + 0.01 } else { c2.min(0.1) },
        l2: if hell { 0.44 } else { 0.9 },
        hell,
    }
    .fertig();
    x.grund = Grund {
        zen: blass(f(0), grau, d),
        hor: blass(f(1), grau * 0.86, d),
        glut: blass(f(2), grau * 0.7, 0.8 * licht * (1.0 - nacht * 0.9)),
        wolke_hell: blass(f(3), grau * 0.8, d),
        wolke_dunkel: blass(f(4), grau * 0.8, d),
        wetter: [dichte, nacht, nebel, grau],
        himmel: [w.mond * std::f32::consts::TAU, if hell { 1.02 } else { mix(0.56, 0.92, nacht) }, if hell { 1.35 } else { mix(1.5, 1.2, nacht) }, if hell { 1.0 } else { 0.0 }],
        orte: [sx, sy, mx, my],
        ..x.grund
    };
    let s = &mut x.stoffe;
    s.glas_decke[3] = 1.0;
    // Das Licht auf Tasten und Kanten kommt von der Sonne, nachts vom Mond
    let n = weich(0.35, 0.65, nacht);
    let lx = mix(klemm((sx - 0.5) * 2.3, -1.0, 1.0), (mx - 0.5) * 2.0, n) * 0.82;
    let ly = (1.0 - lx * lx * 0.86).sqrt();
    s.licht = [-lx / 0.66, ly / 0.75, 1.4, 2.4];
    if hell {
        // Das Dunkelste, was hell hinter Glas stehen kann: der Nachthimmel, zu drei Vierteln aufgehellt, am Tag eine Wolke im Schatten
        let h = if nacht > 0.5 { misch(x.grund.zen, WEISS, 0.46 + 0.26 * nacht) } else { misch(misch(x.grund.zen, x.grund.wolke_dunkel, 0.5), WEISS, 0.46 + 0.26 * nacht) };
        x.unterlage(h);
    } else {
        s.glas_a = voll(mit(ok(0.78, 0.05 * kr, ton), 0.13));
        s.glas_b = voll(mit(ok(0.30, 0.05 * kr, ton), 0.10));
        s.glas_c = voll(mit(ok(0.50, 0.06 * kr, ton), 0.12));
        s.mulde = voll(mit(ok(0.10, 0.03 * kr, ton), 0.58));
        x.unterlage([GRENZE + 0.03, GRENZE + 0.03, GRENZE + 0.03, 1.0]);
    }
    rot_drehen(&mut x, hell, dreh);
    x
}

// ---------- Farben vom Cover ----------
/// Was aus einem Titelbild gelesen wird: der haeufigste Ton und der kraeftigste mit Abstand dazu (Helligkeit, Kraft, Ton)
#[derive(Clone, PartialEq, Debug)]
pub struct Cover {
    pub grund: [f32; 3],
    pub akzent: [f32; 3],
    pub bild: [Farbe; 64],
}
impl Default for Cover {
    /// Noch keine Musik: wie „Polarlicht“
    fn default() -> Self {
        let bild = std::array::from_fn(|i| {
            let (x, y) = ((i % 8) as f32 / 7.0, (i / 8) as f32 / 7.0);
            misch(rgb(0x04303c), rgb(0x0c6a7c), (x * 0.7 + (1.0 - y) * 0.5).min(1.0))
        });
        Self { grund: [0.35, 0.063, 218.0], akzent: ROT_AKZENT, bild }
    }
}
const ROT_AKZENT: [f32; 3] = [0.60, 0.19, 23.0];
impl Cover {
    /// `rgba` ist quadratisch oder nicht, jede Groesse ab 8 mal 8. `None`: Das Bild hat keine Farbe, dann bleiben die vorigen
    pub fn aus(b: usize, h: usize, rgba: &[u8]) -> Option<Self> {
        if b < 8 || h < 8 || rgba.len() < b * h * 4 {
            return None;
        }
        // Flaeche mitteln: erst 64 mal 64 zum Zaehlen, daraus 8 mal 8 fuer den Hintergrund
        let feld = |n: usize, i: usize, von: usize| (i * von / n, ((i + 1) * von).div_ceil(n).min(von));
        let klein: Vec<Farbe> = (0..64 * 64)
            .map(|i| {
                let ((x0, x1), (y0, y1)) = (feld(64, i % 64, b), feld(64, i / 64, h));
                let mut s = [0u32; 3];
                for y in y0..y1 {
                    for p in rgba[(y * b + x0) * 4..(y * b + x1) * 4].chunks_exact(4) {
                        (0..3).for_each(|k| s[k] += p[k] as u32);
                    }
                }
                let n = ((x1 - x0) * (y1 - y0)) as f32 * 255.0;
                [s[0] as f32 / n, s[1] as f32 / n, s[2] as f32 / n, 1.0]
            })
            .collect();
        // Farbtoene in 24 Faechern: Zahl, Kraft, Summe von Helligkeit und Kraft, Richtung
        let mut f = [[0f32; 6]; 24];
        for p in &klein {
            let [l, c, h] = nach_ok(*p);
            if c >= 0.02 {
                let e = &mut f[(h / 15.0) as usize % 24];
                let r = h.to_radians();
                for (e, x) in e.iter_mut().zip([1.0, c * c * l.max(0.0).sqrt(), l, c, r.cos() * c, r.sin() * c]) {
                    *e += x;
                }
            }
        }
        let bunt: f32 = f.iter().map(|e| e[0]).sum();
        if bunt < 64.0 * 64.0 * 0.03 {
            return None;
        }
        let lies = |e: &[f32; 6]| [e[2] / e[0], e[3] / e[0], e[5].atan2(e[4]).to_degrees().rem_euclid(360.0)];
        let grund = lies(f.iter().max_by(|a, b| a[0].total_cmp(&b[0]))?);
        let weit = |a: f32, b: f32| ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs();
        let akzent = f.iter().filter(|e| e[0] > bunt * 0.015).filter(|e| weit(lies(e)[2], grund[2]) > 34.0).max_by(|a, b| a[1].total_cmp(&b[1])).map_or([0.7, 0.15, grund[2]], lies);
        let bild = std::array::from_fn(|i| {
            let mut s = [0f32; 4];
            for k in 0..64 {
                let p = klein[(i / 8 * 8 + k / 8) * 64 + i % 8 * 8 + k % 8];
                (0..4).for_each(|j| s[j] += p[j] / 64.0);
            }
            s
        });
        Some(Self { grund, akzent, bild })
    }
}
fn cover_look(v: &Cover, hell: bool, dreh: f32) -> Farben {
    let (g, a) = (v.grund, v.akzent);
    let c = klemm(g[1] / 0.085, 0.5, 1.15);
    let mut x = Bau { h: g[2], c, dl: -0.03, h2: a[2], c2: 0.075, l2: if hell { 0.44 } else { 0.89 }, hell }.fertig();
    let (l, kraft) = (klemm(a[0], if hell { 0.46 } else { 0.60 }, if hell { 0.60 } else { 0.84 }), klemm(a[1] * 1.12, 0.13, 0.22));
    x.haupt(Haupt { l, c: kraft, h: a[2] + dreh, dreh: 18.0 }, hell);
    let s = ok(0.72, kraft, a[2] + dreh);
    x.leuchtet(mit(s.map(|v| klemm(v * 1.12 + 0.04, 0.0, 1.0)), 1.0));
    x.stoffe.glas_decke[3] = 1.0;
    x.stoffe.licht[3] = 3.4;
    x.grund.boden = ok(0.2, 0.04, g[2]);
    x.grund.bild = v.bild;
    if hell {
        // `max` wird 1 und zu drei Vierteln mit Weiss gemischt, dunkler als das wird es nicht
        x.unterlage([0.74, 0.74, 0.74, 1.0]);
    } else {
        x.stoffe.glas_a = voll(mit(ok(0.6, 0.06, g[2]), 0.20));
        x.stoffe.glas_b = voll(mit(ok(0.18, 0.04, g[2]), 0.34));
        x.stoffe.glas_c = voll(mit(ok(0.26, 0.05, g[2]), 0.34));
        x.unterlage([GRENZE + 0.03, GRENZE + 0.03, GRENZE + 0.03, 1.0]);
    }
    x
}
