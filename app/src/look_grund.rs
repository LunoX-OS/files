//! Standbilder der Hintergründe der sechs neuen Looks, übertragen aus looks_grund.wgsl von Lunox Deck.
//! Files zeigt sie ohne Bewegung (Zeit 0); die weiche Fassung hinter dem Glas entsteht wie bei allen Motiven in `grund.rs`.

use crate::looks::{Farbe, Grund};

/// So groß wird gerechnet; `PUNKTE` ist das Fenster, für das die Maße im Shader gedacht sind.
const BREITE: u32 = 1280;
const HOEHE: u32 = 720;
const PUNKTE: [f32; 2] = [1600.0, 900.0];

type C = [f32; 3];

fn rgb(f: Farbe) -> C {
    [f[0], f[1], f[2]]
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn misch(a: C, b: C, t: f32) -> C {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}
fn plus(a: C, b: C, t: f32) -> C {
    std::array::from_fn(|i| a[i] + b[i] * t)
}
fn weich(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn h21(x: f32, y: f32) -> f32 {
    let mut p = [(x * 0.1031).fract(), (y * 0.1031).fract(), (x * 0.1031).fract()];
    let d = p[0] * (p[1] + 33.33) + p[1] * (p[2] + 33.33) + p[2] * (p[0] + 33.33);
    p.iter_mut().for_each(|v| *v += d);
    ((p[0] + p[1]) * p[2]).rem_euclid(1.0)
}
fn h22(x: f32, y: f32) -> [f32; 2] {
    [h21(x, y), h21(x + 171.0, y + 171.0)]
}
fn vnoise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (weich(0.0, 1.0, x - i), weich(0.0, 1.0, y - j));
    mix(mix(h21(i, j), h21(i + 1.0, j), u), mix(h21(i, j + 1.0), h21(i + 1.0, j + 1.0), u), v)
}
fn fbm(mut x: f32, mut y: f32) -> f32 {
    let (mut a, mut r) = (0.5, 0.0);
    for _ in 0..5 {
        r += a * vnoise(x, y);
        (x, y) = ((0.8 * x - 0.6 * y) * 2.03 + 7.1, (0.6 * x + 0.8 * y) * 2.03 + 7.1);
        a *= 0.5;
    }
    r
}
fn sterne(px: f32, py: f32, n: f32) -> C {
    let (x, y) = (px / 17.0, py / 17.0);
    let (i, j) = (x.floor(), y.floor());
    let o = h22(i, j);
    let (fx, fy) = (x - i - 0.2 - 0.6 * o[0], y - j - 0.2 - 0.6 * o[1]);
    let v = h21(i + 33.0, j + 33.0);
    if v < 0.62 {
        return [0.0; 3];
    }
    let r = 0.035 + 0.05 * v * v;
    let k = (1.0 - weich(r * 0.3, r, fx.hypot(fy))) * (0.35 + 0.65 * h21(i + 91.0, j + 91.0)) * n;
    [0.86 * k, 0.92 * k, k]
}
/// Licht oben rechts und unten links auf dem Boden
fn verlauf(g: &Grund, u: f32, v: f32) -> C {
    let (x, y) = (u * 1920.0, v * 1032.0);
    let rechts = (1.0 - ((x - 1596.0) / 1440.0).hypot((y + 138.0) / 803.0)).clamp(0.0, 1.0);
    let links = (1.0 - ((x - 312.0) / 1200.0).hypot((y - 1158.0) / 780.0)).clamp(0.0, 1.0);
    misch(misch(rgb(g.boden), rgb(g.licht2), links), rgb(g.licht1), rechts)
}

fn himmel(g: &Grund, u: f32, v: f32) -> C {
    let hell = g.himmel[3];
    let [dichte, nacht, nebel, grau] = g.wetter;
    let a = PUNKTE[0] / PUNKTE[1];
    let (qx, qy) = ((u - 0.5) * a, v);
    let (sx, sy) = ((g.orte[0] - 0.5) * a, g.orte[1]);
    let (mx, my) = ((g.orte[2] - 0.5) * a, g.orte[3]);
    let mut c = misch(rgb(g.zen), rgb(g.hor), weich(0.0, 1.0, v.powf(1.15)));
    let ds = (qx - sx).hypot((qy - sy) * 1.25);
    c = plus(c, rgb(g.glut), ((-ds * ds * 3.2).exp() * 0.55 + (-ds * 1.7).exp() * 0.22) * (1.0 - 0.75 * grau));
    c = plus(c, sterne(u * PUNKTE[0], v * PUNKTE[1], nacht * (1.0 - dichte) * (1.0 - v * 0.5)), 1.0);
    // Mond mit seiner echten Phase
    c = plus(c, [0.55, 0.66, 0.9], (-(qx - mx).hypot(qy - my) * 5.0).exp() * 0.28 * nacht * (1.0 - dichte * 0.7));
    let (kx, ky) = ((qx - mx) / 0.052, (qy - my) / 0.052);
    let r2 = kx * kx + ky * ky;
    if r2 < 1.0 {
        let li = weich(-0.06, 0.16, kx * g.himmel[0].sin() - (1.0 - r2).sqrt() * g.himmel[0].cos());
        let fleck = 0.8 + 0.2 * vnoise(kx * 3.0 + 4.0, ky * 3.0 + 4.0) - 0.16 * weich(0.45, 0.7, vnoise(kx * 2.1 + 9.0, ky * 2.1 + 9.0));
        c = misch(c, [0.97 * fleck, 0.95 * fleck, 0.9 * fleck], li * nacht * (1.0 - weich(0.93, 1.0, r2)) * (1.0 - dichte * 0.75));
    }
    let ks = (qx - sx).hypot(qy - sy);
    let da = (1.0 - nacht) * (1.0 - dichte * 0.9) * (1.0 - grau);
    let sonne = misch([1.06, 1.0, 0.88], [1.06, 0.85, 0.62], weich(0.45, 0.8, g.orte[1]));
    c = misch(c, sonne, (1.0 - weich(0.042, 0.05, ks)) * da);
    // Wolken, zum Horizont hin flacher
    let hh = 1.32 - v;
    let (wx, wy) = (qx / hh * 1.15 + 40.0, 1.7 / hh * 1.15 + 40.0);
    let zug = [0.55 * fbm(wx * 1.3 + 3.0, wy * 1.3 + 3.0), 0.55 * fbm(wx * 1.3 + 8.0, wy * 1.3 + 8.0)];
    let weg = (sx - qx).hypot(sy - qy) + 0.22;
    let zur = [(sx - qx) / weg * 0.17, (sy - qy) / weg * 0.17];
    let n1 = fbm(wx + zug[0], wy + zug[1]);
    let n2 = fbm(wx + zur[0] + zug[0], wy + zur[1] + zug[1]);
    let d = weich(0.72 - 0.62 * dichte, 1.02 - 0.62 * dichte, n1 + 0.06);
    let wolke = misch(rgb(g.wolke_dunkel), rgb(g.wolke_hell), (0.48 + (n1 - n2) * 3.4).clamp(0.0, 1.0));
    c = misch(c, wolke, d * (0.35 + 0.6 * dichte));
    let dunst = nebel * weich(-0.1, 1.0, v + 0.35 * (fbm(qx * 1.3, v * 2.6) - 0.5));
    let mitte = (g.hor[0] + g.hor[1] + g.hor[2]) * 0.33;
    c = misch(c, misch(rgb(g.hor), [mitte; 3], 0.7).map(|x| x * 1.12), dunst * 0.85);
    // Oben steht die Kopfzeile mit Schrift: am Tag dort etwas dunkler
    let oben = (0.34 + 0.16 * grau) * (1.0 - nacht) * (1.0 - weich(0.0, 0.075, v));
    misch(c.map(|x| x * (1.0 - oben)), misch(c, [1.0; 3], 0.46 + 0.26 * nacht), hell)
}

/// Gebürstetes Metall, die Rillen laufen um einen Punkt weit unten rechts
fn kupfer(g: &Grund, u: f32, v: f32) -> C {
    let hell = g.himmel[3];
    let (zx, zy) = (u * PUNKTE[0] - PUNKTE[0] * 1.198, v * PUNKTE[1] - PUNKTE[1] * 1.647);
    let (r, w) = (zx.hypot(zy), zy.atan2(zx));
    let n = vnoise(r * 0.9, w * 7.0 + 30.0) * 0.5 + vnoise(r * 0.33, w * 4.0 + 40.0) * 0.5;
    let glanz = (0.5 + 0.5 * (w * 9.0 + 1.2).cos()).powi(6) * 0.8 + (0.5 + 0.5 * (w * 17.0 + 4.0).cos()).powi(10) * 0.35;
    let c = verlauf(g, u, v).map(|x| x * (1.0 + (n - 0.5) * mix(0.34, 0.05, hell)));
    plus(c, rgb(g.licht1), glanz * (0.28 + n * 0.3) * 0.55 * (1.0 - hell))
}

/// Drei Vorhänge, unten grün, oben violett
fn nordlicht(g: &Grund, u: f32, v: f32) -> C {
    let hell = g.himmel[3];
    let x = (u - 0.5) * PUNKTE[0] / PUNKTE[1];
    let c = plus(misch(rgb(g.zen), rgb(g.hor), v.powf(1.3)), sterne(u * PUNKTE[0], v * PUNKTE[1], 0.75 * (1.0 - hell)), 1.0 - v * 0.6);
    let mut su = [0.0; 3];
    for i in 0..3 {
        let f = i as f32;
        let wu = x + 0.22 * (x * 1.7 + f * 2.1).sin() + 0.12 * (x * 3.9 - f).sin();
        let yb = 0.62 - 0.17 * f + 0.13 * (x * 1.25 + f * 1.9).sin() + 0.07 * (x * 3.1 + f * 4.0).sin() + 0.05 * (vnoise(x * 2.0 + f * 9.0 + 20.0, 0.0) - 0.5);
        let st = 0.42 + 0.58 * vnoise(wu * 13.0 + f * 31.0 + 60.0, 0.0) * (0.55 + 0.45 * vnoise(wu * 41.0 + f * 7.0 + 160.0, 0.0));
        let ho = yb - v;
        let hof = if ho > 0.0 { (-ho * (3.1 + 1.4 * f)).exp() } else { (ho * 26.0).exp() };
        let br = (0.35 + 0.65 * weich(0.2, 0.8, vnoise(x * 0.9 + f * 5.3 + 10.0, 3.0))) * (1.0 - 0.24 * f);
        let farbe = misch(misch(rgb(g.glut), rgb(g.wolke_hell), weich(0.02, 0.3, ho)), rgb(g.wolke_dunkel), weich(0.26, 0.66, ho));
        su = plus(su, farbe, hof * st * br);
    }
    let teiler = 0.2 + su[0].max(su[1]).max(su[2]);
    let blatt = misch(c, misch([1.0; 3], su.map(|x| x / teiler), 0.2), 0.72);
    misch(plus(c, su, 0.95), blatt, hell)
}

/// Feine Risse in der Glasur
fn porzellan(g: &Grund, u: f32, v: f32) -> C {
    let (px, py) = (u * PUNKTE[0], v * PUNKTE[1]);
    let (x, y) = (px / 118.0 + 0.35 * vnoise(px / 90.0, py / 90.0), py / 118.0 + 0.35 * vnoise(px / 90.0 + 5.0, py / 90.0 + 5.0));
    let (i, j) = (x.floor(), y.floor());
    let (mut d1, mut d2) = (9.0f32, 9.0f32);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (ox, oy) = (dx as f32, dy as f32);
            let o = h22(i + ox, j + oy);
            let (rx, ry) = (ox + o[0] - (x - i), oy + o[1] - (y - j));
            let d = rx * rx + ry * ry;
            d2 = d2.min(d.max(d1));
            d1 = d1.min(d);
        }
    }
    let k = 1.0 - weich(0.0, 0.02, d2.sqrt() - d1.sqrt());
    misch(verlauf(g, u, v), rgb(g.glut), k * mix(0.3, 0.24, g.himmel[3]) * weich(0.35, 0.7, vnoise(px / 260.0 + 2.0, py / 260.0 + 2.0)))
}

/// `nr`: Stelle in `looks::NEUE`. `None` bei „Cover“: Files kennt kein Titelbild, dort gilt der Grund von „Polarlicht“.
pub fn bild(nr: usize, g: &Grund) -> Option<image::RgbImage> {
    let farbe: fn(&Grund, f32, f32) -> C = match nr {
        0 => himmel,
        1 => kupfer,
        2 => |g, _, _| rgb(g.boden),
        3 => nordlicht,
        5 => porzellan,
        _ => return None,
    };
    let breite = BREITE as usize;
    let mut bytes = vec![0u8; breite * HOEHE as usize * 3];
    // Auf alle Kerne verteilt: Der Himmel mit seinen Wolken braucht sonst sichtbar lange
    let zeilen = (HOEHE as usize).div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get()));
    std::thread::scope(|s| {
        for (k, streifen) in bytes.chunks_mut(zeilen * breite * 3).enumerate() {
            s.spawn(move || {
                for (i, p) in streifen.chunks_exact_mut(3).enumerate() {
                    let (x, y) = (i % breite, k * zeilen + i / breite);
                    let c = farbe(g, (x as f32 + 0.5) / BREITE as f32, (y as f32 + 0.5) / HOEHE as f32);
                    p.copy_from_slice(&c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
                }
            });
        }
    });
    image::RgbImage::from_raw(BREITE, HOEHE, bytes)
}
