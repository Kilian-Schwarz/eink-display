"""Erzeugt die Beispielbilder des Entwicklungsservers. Alles erfunden, nichts stammt von einem echten Rahmen.
Aufruf: python3 bilder.py   (braucht Pillow und NumPy)"""
import os
import numpy as np
from PIL import Image, ImageDraw, ImageFont

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "bilder")
F = lambda s: ImageFont.truetype(os.path.join(os.path.dirname(OUT), "../assets/css/fonts/atkinson.woff2"), s)


def landscape(seed, w=800, h=480):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:h, 0:w] / np.array([h, w]).reshape(2, 1, 1)
    top, low = rng.uniform(.35, .75, 3), rng.uniform(.75, 1, 3)
    img = top + (low - top) * np.clip(y * 1.5, 0, 1)[..., None]
    sx, sy = rng.uniform(.2, .8), rng.uniform(.15, .35)
    r = np.hypot((x - sx) * w / h, y - sy)
    img = np.where((r < .07)[..., None], [1, .97, .85], img + np.exp(-r * 5)[..., None] * .25)
    for i in range(4):
        base = .42 + i * .13
        ridge = base + sum(rng.uniform(.02, .07) / k * np.sin(x * 6.28 * k * rng.uniform(.6, 1.3) + rng.uniform(0, 6)) for k in range(1, 6))
        shade = (rng.uniform(.3, .55, 3) * (1 - i * .17)) + (y - base)[..., None] * .25
        img = np.where((y > ridge)[..., None], shade, img)
    return Image.fromarray((np.clip(img + rng.normal(0, .012, img.shape), 0, 1) * 255).astype("uint8"))


def dither(img, levels):
    a = np.asarray(img.convert("L"), float) / 255
    a = np.clip((a - a.min()) / (a.max() - a.min()), 0, 1)
    h, w = a.shape
    for y in range(h):
        for x in range(w):
            old = a[y, x]; new = round(old * (levels - 1)) / (levels - 1); a[y, x] = new; e = old - new
            if x + 1 < w: a[y, x + 1] += e * 7 / 16
            if y + 1 < h:
                if x: a[y + 1, x - 1] += e * 3 / 16
                a[y + 1, x] += e * 5 / 16
                if x + 1 < w: a[y + 1, x + 1] += e / 16
    return Image.fromarray((np.clip(a, 0, 1) * 255).astype("uint8"))


def text_page():
    img = Image.new("L", (800, 480), 255); d = ImageDraw.Draw(img); d.fontmode = "1"
    d.text((40, 26), "Freitag, 25. Dezember", font=F(44), fill=0)
    d.line((40, 92, 760, 92), fill=0, width=3)
    for i, (t, s) in enumerate([("Heute", "Frühstück mit Oma"), ("15:00", "Spaziergang am See"), ("Morgen", "Kinderturnen"), ("Mo 28.12.", "Zahnarzt")]):
        d.text((40, 116 + i * 58), t, font=F(28), fill=0); d.text((200, 116 + i * 58), s, font=F(28), fill=0)
    d.rectangle((40, 368, 760, 448), outline=0, width=3)
    d.text((64, 384), "3°C, leicht bewölkt", font=F(34), fill=0); d.text((520, 390), "Müll: Mi", font=F(28), fill=0)
    return img


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    save = lambda im, n, c: im.quantize(c).save(f"{OUT}/{n}.png", optimize=True)
    save(dither(landscape(7), 2), "panel-foto", 2)
    save(dither(landscape(21), 4), "panel-foto-grau", 4)
    save(text_page(), "panel-seite", 2)
    for i in range(8):
        landscape(100 + i).resize((320, 192), Image.LANCZOS).save(f"{OUT}/foto-{i + 1}.jpg", quality=72)
