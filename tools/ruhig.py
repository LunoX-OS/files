"""Rechnet die sechs ruhigen Hintergruende neu: app/res/hg/<id>.jpg, 1600x900.

Die Formeln sind `fs_anthrazit` bis `fs_sterne` aus `shader/bilder.wgsl` von Lunox Deck.
Gespeichert ist wie bei den anderen Motiven die Wurzel der angezeigten Farbe. Braucht numpy und Pillow.
"""
from pathlib import Path

import numpy as np
from PIL import Image
from numpy import abs as betrag, clip, cos, exp, floor, maximum, minimum, sin, sqrt

B, H = 1600, 900
DECKEL = 0.17  # wie die Startseite von Lunox Deck; im Fenster nimmt `lesbar` zu helle Stellen zurueck

u = (np.arange(B) + 0.5) / B + np.zeros((H, 1))
v = (np.arange(H)[:, None] + 0.5) / H + np.zeros(B)
x, y = (u - 0.5) * B / H, 0.5 - v  # Bildmitte 0, y nach oben, eine Hoehe ist 1
PX = 1.0 / H


def glatt(a, b, w):
    t = clip((w - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def farbe(r, g, b):
    return np.array([r, g, b])


def mische(a, b, t):
    return a + (b - a) * np.asarray(t)[..., None]


def mal(c, t):
    return c * t[..., None]


def weich(px, py, mx, my, r):
    return exp(-(((px - mx) / r) ** 2 + ((py - my) / r) ** 2))


def h21(px, py):
    qx = px.astype(np.int64).astype(np.uint32) * np.uint32(1664525) + np.uint32(1013904223)
    qy = py.astype(np.int64).astype(np.uint32) * np.uint32(1664525) + np.uint32(1013904223)
    k = np.uint32(1664525)
    for _ in range(2):
        qx = qx + qy * k
        qy = qy + qx * k
        qx, qy = qx ^ (qx >> np.uint32(16)), qy ^ (qy >> np.uint32(16))
    return (qx >> np.uint32(8)) / 16777216.0


def vnoise(px, py):
    ix, iy = floor(px), floor(py)
    fx, fy = px - ix, py - iy
    fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    a = h21(ix, iy) + (h21(ix + 1, iy) - h21(ix, iy)) * fx
    b = h21(ix, iy + 1) + (h21(ix + 1, iy + 1) - h21(ix, iy + 1)) * fx
    return a + (b - a) * fy


def fbm(px, py):
    r, a = 0.0, 0.5
    for _ in range(4):
        r = r + a * vnoise(px, py)
        px, py = 1.6 * px - 1.2 * py, 1.2 * px + 1.6 * py
        a *= 0.5
    return r * 1.033


def dreh(a, px, py):
    return cos(a) * px - sin(a) * py, sin(a) * px + cos(a) * py


def stern(sx, sy, ab, eng):
    ix, iy = floor(sx), floor(sy)
    z = h21(ix, iy)
    versatz = 137.0 + floor(z * 911.0)
    z2 = h21(ix + versatz, iy + versatz)
    d = sqrt((sx - ix - 0.5 - (z - 0.5) * 0.6) ** 2 + (sy - iy - 0.5 - (z2 - 0.5) * 0.6) ** 2)
    return (z >= ab) * exp(-d * d * eng), z


def anthrazit():
    return mische(farbe(0.0098, 0.0100, 0.0112), farbe(0.066, 0.067, 0.073), weich(x, y, -0.55, 0.62, 0.95))


def verlauf():
    qx, qy = x + 0.16 * sin(y * 2.3 + 0.6), y + 0.16 * cos(x * 1.9 + 0.3)
    c = np.zeros((H, B, 3)) + farbe(0.0110, 0.0068, 0.0078)
    c += farbe(0.150, 0.026, 0.022) * weich(qx, qy, -0.78, 0.42, 0.62)[..., None]
    c += farbe(0.060, 0.014, 0.060) * weich(qx, qy, 0.30, -0.50, 0.66)[..., None]
    c += farbe(0.105, 0.046, 0.016) * weich(qx, qy, 0.98, 0.46, 0.50)[..., None]
    return c


def falten(px, py):
    wx, wy = px + 0.62 * sin(py * 1.25 + 0.5), py + 0.40 * sin(px * 0.95 - 0.8)
    return (0.46 * sin(wx * 2.3 + 1.5 * sin(wy * 1.15 + 0.7)) + 0.25 * sin(wx * 4.3 - wy * 1.6 + 1.8 * sin(wy * 0.9))
            + 0.085 * sin(wx * 9.7 + wy * 2.4 + 1.2 * sin(wy * 2.1)))


def seide():
    px, py = (0.86 * x - 0.51 * y) * 1.55 + 0.4, (0.51 * x + 0.86 * y) * 1.55 + 0.2
    d = 0.004
    h = falten(px, py)
    nx = -(falten(px + d, py) - h) / d * 0.80
    ny = -(falten(px, py + d) - h) / d * 0.80
    n = np.stack([nx, ny, np.ones_like(nx)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    richtung = lambda a: farbe(*a) / np.linalg.norm(a)
    l = maximum(n @ richtung((-0.55, 0.62, 0.60)), 0.0)
    gegen = maximum(n @ richtung((0.80, -0.35, 0.45)), 0.0)
    tiefe = 0.45 + 0.55 * glatt(-0.7, 0.6, h)
    c = (farbe(0.120, 0.024, 0.023) * (l * l)[..., None] + farbe(0.150, 0.066, 0.060) * (l ** 18)[..., None]
         + farbe(0.036, 0.008, 0.018) * (gegen * gegen)[..., None])
    return farbe(0.0060, 0.0028, 0.0034) + mal(c, tiefe)


def schichten():
    c = mische(farbe(0.066, 0.040, 0.040), farbe(0.092, 0.046, 0.043), u)
    for i in range(5):
        f = float(i)
        kante = 0.33 - f * 0.175 + (0.115 - 0.010 * f) * sin(x * (1.35 + 0.22 * f) + f * 2.15 + 0.4) + 0.030 * sin(x * 3.1 - f * 1.7)
        d = y - kante
        c = mal(c, 1.0 - 0.52 * exp(-maximum(d, 0.0) * 16.0))
        ton = farbe(0.056, 0.030, 0.030) + (farbe(0.0085, 0.0062, 0.0070) - farbe(0.056, 0.030, 0.030)) * f / 4.0
        lage = ton * (1.0 + 0.38 * exp(minimum(d, 0.0) * 5.0))[..., None] + farbe(0.030, 0.016, 0.015) * exp(minimum(d, 0.0) * 150.0)[..., None]
        c = mische(lage, c, glatt(-PX, PX, d))
    return c


def horizont():
    r = sqrt((x - 0.18) ** 2 + (y + 2.62) ** 2) - 2.34
    seite = weich(x, 0.0, 0.34, 0.0, 0.72)
    aussen = exp(-maximum(r, 0.0) * 5.2) * 0.075 + exp(-maximum(r, 0.0) * 30.0) * 0.20
    c = farbe(0.0060, 0.0052, 0.0066) + farbe(1.0, 0.33, 0.24) * (aussen * seite)[..., None]
    c = c + farbe(1.0, 0.80, 0.72) * (exp(-betrag(r) * 330.0) * 0.42 * seite)[..., None]
    kugel = farbe(0.0040, 0.0036, 0.0044) + farbe(0.30, 0.085, 0.062) * (exp(minimum(r, 0.0) * 26.0) * 0.12 * seite)[..., None]
    return mische(kugel, c, glatt(-1.5 / H, 1.5 / H, r))


def sterne():
    qx, qy = dreh(0.62, x, y)
    band = exp(-qy * qy * 9.0) * (0.35 + 0.65 * fbm(qx * 2.2 + 3.0, qy * 4.6 + 3.0))
    c = mische(farbe(0.0045, 0.0044, 0.0062), farbe(0.0150, 0.0125, 0.0165), v) + farbe(0.040, 0.023, 0.026) * band[..., None]
    lagen = []
    for a, teil, ab, eng in ((0.41, 13.0, 0.88, 520.0), (0.93, 31.0, 0.80, 300.0), (1.3, 66.0, 0.60, 150.0)):
        sx, sy = dreh(a, x, y)
        lagen.append(stern(sx * teil, sy * teil, ab, eng))
    (a, az), (b, _), (f, _) = lagen
    licht = a * (0.25 + 0.55 * ((az * 37.0) % 1.0)) + b * 0.20 * (0.4 + band) + f * 0.10 * (0.2 + 1.4 * band)
    return c + farbe(1.0, 0.93, 0.90) * licht[..., None]


def fertig(c):
    c = mal(maximum(c, 0.0), 1.0 - 0.7 * ((u - 0.5) ** 2 + (v - 0.5) ** 2))
    hell = c @ farbe(0.2126, 0.7152, 0.0722)
    c = c / (1.0 + hell)[..., None] * DECKEL * 0.98 + farbe(0.0008, 0.0008, 0.0009)
    return minimum(c, 1.0) ** (1.0 / 2.2)


if __name__ == "__main__":
    ziel = Path(__file__).resolve().parent.parent / "app" / "res" / "hg"
    korn = np.random.default_rng(1).random((H, B, 1))  # gegen Stufen in den dunklen Verlaeufen
    for bild in (anthrazit, verlauf, seide, schichten, horizont, sterne):
        wurzel = sqrt(fertig(bild())) * 255.0
        p = ziel / f"{bild.__name__}.jpg"
        Image.fromarray(clip(floor(wurzel + korn), 0, 255).astype(np.uint8)).save(p, quality=88, optimize=True)
        print(bild.__name__, p.stat().st_size, wurzel.mean().round(1), wurzel.max().round(1))
