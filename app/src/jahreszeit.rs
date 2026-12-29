//! Was im Look „Polarlicht“ zur Jahreszeit fällt. Farben, Mengen und Bahnen aus `jahreszeit.wgsl` von Lunox Deck,
//! hier als Formen von egui. Fest gewürfelt: Zu einer Zeit liegt jedes Teil immer an derselben Stelle.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Wie in `gemeinsam.json`.
pub const NAMEN: [&str; 6] = ["auto", "winter", "fruehling", "sommer", "herbst", "aus"];
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Art {
    Winter,
    Fruehling,
    Sommer,
    Herbst,
}

/// `monat` 1 bis 12, nur für „auto“.
pub fn art(name: &str, monat: u32) -> Option<Art> {
    use Art::*;
    match name {
        "aus" => None,
        "winter" => Some(Winter),
        "fruehling" => Some(Fruehling),
        "sommer" => Some(Sommer),
        "herbst" => Some(Herbst),
        _ => Some([Winter, Fruehling, Sommer, Herbst][(monat % 12 / 3) as usize]),
    }
}

fn wuerfel(i: u32, n: u32) -> f32 {
    let q = i.wrapping_mul(747_796_405).wrapping_add(n.wrapping_mul(2_891_336_453)).wrapping_add(77);
    let q = ((q >> ((q >> 28) + 4)) ^ q).wrapping_mul(277_803_737);
    (((q >> 22) ^ q) >> 8) as f32 / 16_777_216.0
}
/// Unten hinaus, oben wieder herein.
fn um(y: f32, rand: f32, hoch: f32) -> f32 {
    let l = hoch + 2.0 * rand;
    y - (y / l).floor() * l - rand
}

/// Alles Fallende auf der Fläche `feld`; `deckung` blendet es ab (hinter Kacheln nur ein Hauch).
pub fn fallen(p: &Painter, feld: Rect, art: Art, t: f32, deckung: f32) {
    let zahl = match art {
        Art::Winter => 95.0,
        Art::Fruehling => 24.0,
        Art::Sommer => 22.0,
        Art::Herbst => 17.0,
    } * (feld.width() * feld.height() / (1600.0 * 900.0)).clamp(0.4, 2.5);
    let (b, h) = (feld.width(), feld.height());
    for i in 0..zahl as u32 {
        let (g, ph, q) = (wuerfel(i, 1), wuerfel(i, 2) * std::f32::consts::TAU, wuerfel(i, 3));
        let (x, y) = (wuerfel(i, 4) * (b + 60.0) - 30.0, wuerfel(i, 5) * (h + 60.0) - 30.0);
        let nr = (wuerfel(i, 6) * 5.0) as usize;
        match art {
            Art::Winter => {
                let r = 1.1 + g * g * 4.2;
                let m = feld.min + vec2(x + (t * 0.25 + ph).sin() * (10.0 + 14.0 * q), um(y + t * (9.0 + g * 17.0), 20.0, h));
                let a = 0.85 * if r > 3.6 { 0.5 } else { 0.9 };
                p.circle_filled(m, r * 0.8, Color32::WHITE.gamma_multiply(a * deckung));
                p.circle_filled(m, r, Color32::WHITE.gamma_multiply(0.25 * a * deckung));
            }
            Art::Fruehling => {
                let gr = 9.0 + g * 9.0;
                let m = feld.min + vec2(um(x + t * (5.0 + 6.0 * q), 30.0, b), um(y + t * (9.0 + g * 9.0), 30.0, h) + (t * 0.4 + ph).sin() * 10.0);
                let dreh = ph + t * 0.12 + (t * 0.5 + ph).sin() * 0.7;
                let farbe = [Color32::from_rgb(246, 195, 207), Color32::from_rgb(242, 169, 187), Color32::from_rgb(251, 227, 232)][nr % 3];
                blatt(p, m, gr * 0.5, gr * 0.34, dreh, farbe.gamma_multiply(0.92 * deckung));
            }
            Art::Sommer => {
                let m = feld.min + vec2(x + (t * 0.13 + ph).sin() * 70.0, y + (t * 0.17 + ph * 2.0).sin() * 46.0);
                let an = 0.5 + 0.5 * (t * 0.7 + ph * 3.0).sin();
                let (r, a) = ((9.0 + g * 9.0), (0.25 + 0.75 * an * an) * deckung);
                p.circle_filled(m, r, Color32::from_rgb(255, 228, 130).gamma_multiply(0.14 * a));
                p.circle_filled(m, r * 0.45, Color32::from_rgb(255, 228, 130).gamma_multiply(0.22 * a));
                p.circle_filled(m, r * 0.16, Color32::from_rgb(255, 246, 200).gamma_multiply(a));
            }
            Art::Herbst => {
                let gr = 17.0 + g * 15.0;
                let m = feld.min + vec2(x + (t * 0.32 + ph).sin() * 38.0, um(y + t * (11.0 + g * 10.0), 40.0, h));
                let dreh = ph + (t * 0.4 + ph).sin() * 0.9 + t * 0.06;
                let farbe = [
                    Color32::from_rgb(158, 27, 43),
                    Color32::from_rgb(176, 122, 30),
                    Color32::from_rgb(122, 59, 34),
                    Color32::from_rgb(140, 22, 38),
                    Color32::from_rgb(111, 106, 36),
                ][nr % 5];
                blatt(p, m, gr * 0.6, gr * 0.34, dreh, farbe.gamma_multiply(0.95 * deckung));
                let spitze = Vec2::angled(dreh - std::f32::consts::FRAC_PI_2) * gr * 0.75;
                p.line_segment([m - spitze * 0.5, m + spitze], Stroke::new(1.0, farbe.gamma_multiply(deckung)));
            }
        }
    }
}

/// Spitz zulaufendes Blatt, `lang` und `breit` sind die halben Maße.
fn blatt(p: &Painter, m: Pos2, lang: f32, breit: f32, dreh: f32, farbe: Color32) {
    let (laengs, quer) = (Vec2::angled(dreh - std::f32::consts::FRAC_PI_2), Vec2::angled(dreh));
    let punkte = [(-1.0, 0.0), (-0.5, 0.75), (0.15, 1.0), (0.65, 0.6), (1.0, 0.0), (0.65, -0.6), (0.15, -1.0), (-0.5, -0.75)];
    let punkte = punkte.iter().map(|(l, q)| m + laengs * (l * lang) + quer * (q * breit)).collect();
    p.add(Shape::convex_polygon(punkte, farbe, Stroke::NONE));
}

/// Winter: eine weiche Schneekante oben auf einer Kachel.
pub fn schnee(p: &Painter, r: Rect, radius: f32) {
    let b = r.width() - 2.0 * radius;
    if b < 40.0 {
        return;
    }
    let dick = (b / 80.0).clamp(2.5, 4.5);
    let ph = r.left() * 0.13;
    let mut m = egui::Mesh::default();
    let mut kamm = Vec::new();
    const N: u32 = 48;
    for i in 0..=N {
        let f = i as f32 / N as f32;
        let x = r.left() + radius * 0.5 + f * (b + radius);
        let bogen = (std::f32::consts::PI * f).sin().max(0.0);
        let oben = r.top() + 1.0 - dick * bogen.powf(0.42) * (0.74 + 0.17 * (f * b / 19.0 + ph).sin() + 0.09 * (f * b / 7.0 + ph * 2.0).sin());
        m.colored_vertex(pos2(x, oben), Color32::from_white_alpha(235));
        kamm.push(pos2(x, oben));
        m.colored_vertex(pos2(x, r.top() + 3.0), Color32::from_rgba_unmultiplied(212, 222, 240, 215));
        if i > 0 {
            let n = i * 2;
            m.add_triangle(n - 2, n, n - 1);
            m.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(Shape::mesh(m));
    // Netze haben harte Kanten: Die Linie glättet den Kamm
    p.add(Shape::line(kamm, Stroke::new(1.2, Color32::from_white_alpha(235))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jahreszeit_folgt_dem_monat_und_bleibt_im_feld() {
        use Art::*;
        assert_eq!([12, 2, 3, 6, 9, 11].map(|m| art("auto", m).unwrap()), [Winter, Winter, Fruehling, Sommer, Herbst, Herbst]);
        assert_eq!((art("aus", 1), art("sommer", 1), art("quatsch", 7)), (None, Some(Sommer), Some(Sommer)));
        assert!((0..2000).all(|i| (0.0..1.0).contains(&wuerfel(i, 3))));
        assert!([0.0, 500.0, 1e5].iter().all(|y| (-20.0..=920.0).contains(&um(*y, 20.0, 900.0))));
    }
}
