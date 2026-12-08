#!/usr/bin/env python3
"""Draws PwnDave's pictures (images/*.png). Needs rsvg-convert.

Why pictures: GMNB hands GTK each vector path as a new object every time it
paints, and GTK's GPU renderer keeps a texture for each. A picture is uploaded
once. So theme.luau draws no paths: shapes live here.
"""
import math
import pathlib
import subprocess

OUT = pathlib.Path(__file__).resolve().parent / "images"
FUR, WHITE, GREY, CORAL, LINE = "#22272b", "#f1f4f6", "#b9c3ca", "#f08a78", "#14181b"


def chance(n, salt):
    v = math.sin(n * 127.1 + salt * 311.7) * 43758.5453
    return v - math.floor(v)


def mix(a, b, t):
    pa, pb = ([int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in (a, b))
    return "#%02x%02x%02x" % tuple(round(x + (y - x) * t) for x, y in zip(pa, pb))


def fill(d, color, o=1):
    return f'<path d="{d}" fill="{color}" fill-opacity="{o}"/>'


def stroke(d, w, color, o=1):
    return (f'<path d="{d}" fill="none" stroke="{color}" stroke-opacity="{o}" stroke-width="{w}" '
            'stroke-linecap="round" stroke-linejoin="round"/>')


def circle(x, y, r, color, o=1):
    return f'<circle cx="{x}" cy="{y}" r="{r}" fill="{color}" fill-opacity="{o}"/>'


def group(transform, body):
    return f'<g transform="{transform}">{body}</g>'


def save(name, box, scale, body, defs=""):
    """box: x, y, w, h in drawing units; scale: pixels to a unit."""
    x, y, w, h = box
    pw, ph = round(w * scale), round(h * scale)
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{pw}" height="{ph}" viewBox="{x} {y} {w} {h}" '
           f'preserveAspectRatio="none"><defs>{defs}</defs>{body}</svg>')
    subprocess.run(["rsvg-convert", "-o", OUT / f"{name}.png"], input=svg.encode(), check=True)


# --- Dave, in a box 128 wide and 126 high, with 8 spare on each side -------
EAR_OUT = "M19 58 C13 40 10 20 12 5 C28 9 43 20 52 33 Z"
EAR_IN = "M23 46 C18 33 17 22 17 13 C27 17 36 24 42 33 Z"
EAR_TUFT = "M22 48 L25 26 L29 37 L34 27 L36 38 L43 34 L38 48 Z"
HEAD = "M60 27 C78 27 92 38 95 55 L103 61 L96 65 L101 74 L92 75 L93 83 L84 81 C78 89 70 93 60 93 C50 93 42 89 36 81 L27 83 L28 75 L19 74 L24 65 L17 61 L25 55 C28 38 42 27 60 27 Z"
MASK = "M60 67 C58 60 55 51 47 47 C38 43 30 50 29 59 C29 64 30 68 27 72 L34 72 L33 78 L40 79 C45 87 52 91 60 91 C68 91 75 87 80 79 L87 78 L86 72 L93 72 C90 68 91 64 91 59 C90 50 82 43 73 47 C65 51 62 60 60 67 Z"
CHEEK = "M40 79 C45 87 52 91 60 91 C68 91 75 87 80 79 C74 84 67 86 60 86 C53 86 46 84 40 79 Z"
FRINGE = "M84 37 C78 26 70 22 64 23 L67 15 L58 22 L56 13 L50 23 L41 19 L43 27 C34 31 28 40 26 52 L33 46 L31 58 C35 52 38 49 42 47 L42 54 C47 49 50 45 53 42 L55 50 C58 44 62 40 67 38 L70 44 C73 40 78 37 84 37 Z"
SHEEN = "M36 42 C41 33 49 29 58 29 M46 43 C51 36 58 33 66 32"
NOSE = "M54.5 69.5 C57 68 63 68 65.5 69.5 C65 73 62.5 75.5 60 76 C57.5 75.5 55 73 54.5 69.5 Z"
SMILE = "M60 76 L60 78.5 C57.5 82.5 52 82.5 49 79 M60 78.5 C62.5 82.5 68 82.5 71 79"
GRIN = "M50 78.5 C54 80.5 57 80 60 78.5 C63 80 66 80.5 70 78.5 C69.5 86 65 90 60 90 C55 90 50.5 86 50 78.5 Z"
TONGUE = "M54.5 86.5 C57 83.5 63 83.5 65.5 86.5 C64 89 62 90 60 90 C58 90 56 89 54.5 86.5 Z"
FANGS = "M53 79.8 L54.6 84 L56.4 80 Z M63.6 80 L65.4 84 L67 79.8 Z"
WOBBLE = "M60 76 L60 79 M51 84 C53 80.5 55 80.5 57 83 C59 85.5 61 85.5 63 83 C65 80.5 67 80.5 69 84"
WHISKERS = "M42 74 C30 70 18 69 5 71 M42 77 C30 77 18 79 7 84 M78 74 C90 70 102 69 115 71 M78 77 C90 77 102 79 113 84"
COAT = "M16 126 C17 106 32 98 48 94 L72 94 C88 98 103 106 104 126 Z"
CHECK = "M28 103 L26 126 M36 99 L35 126 M92 103 L94 126 M84 99 L85 126 M17 114 L44 111 M103 114 L76 111"
SHIRT = "M42 126 L45 96 C52 106 68 106 75 96 L78 126 Z"
NECK = "M47 84 L73 84 L74 97 C67 105 53 105 46 97 Z"
BAND = "M46 94 C52 102 68 102 74 94"
LID = "M-9.6 -8.4 L9.6 -8.4 L9.8 -2.8 C5 -5.6 -4 -6.2 -9.6 -4.2 Z"
LID_LINE = "M-9.6 -4.2 C-4 -6.2 5 -5.6 9.8 -2.8"
BOX, SCALE = (-8, 0, 136, 126), 2.5


def dave():
    save("body", BOX, SCALE, fill(COAT, "#28434f") + stroke(CHECK, 2.4, "#5f9aa8", .5) + stroke(COAT, 1, LINE)
         + fill(SHIRT, "#7fc4c6") + fill(NECK, WHITE) + stroke(BAND, 5.6, LINE) + stroke(BAND, 4, "#3f6f93"))
    for mode, edge, eo, hair, ho in (("dark", "#7fb9c0", .6, "#ffffff", .85), ("light", LINE, 1, "#4b575d", .85)):
        for pose, back in (("up", 0), ("back", 20)):
            ear = group(f"rotate({-back} 36 46)", fill(EAR_OUT, FUR) + stroke(EAR_OUT, 1, edge, eo)
                        + fill(EAR_IN, "#c98f88") + fill(EAR_TUFT, GREY))
            save(f"head-{pose}-{mode}", BOX, SCALE, ear + group("translate(120 0) scale(-1 1)", ear) + fill(HEAD, FUR)
                 + stroke(HEAD, 1, edge, eo) + fill(MASK, WHITE) + fill(CHEEK, GREY))
        dots = "".join(circle(x, y, .7, "#6d777d") for x, y in ((48, 75), (45, 78), (50, 78), (72, 75), (75, 78), (70, 78)))
        save(f"front-{mode}", BOX, SCALE, fill(FRINGE, FUR) + stroke(SHEEN, 1.6, "#8fa3ad", .45) + fill(NOSE, CORAL)
             + dots + stroke(WHISKERS, 1, hair, ho))
    mouth = (46, 74, 28, 18)
    save("mouth-smile", mouth, 4, stroke(SMILE, 1.5, LINE))
    save("mouth-worried", mouth, 4, stroke(WOBBLE, 1.5, LINE))
    save("mouth-grin", mouth, 4, fill(GRIN, "#6b2430") + fill(TONGUE, CORAL) + fill(FANGS, "#ffffff") + stroke(GRIN, 1.2, LINE))
    eyes = (32, 48, 56, 18)
    lid = fill(LID, WHITE) + stroke(LID_LINE, 2, LINE)
    save("lids", eyes, 4, group("translate(44 60)", lid) + group("translate(76 60) scale(-1 1)", lid))
    shut = stroke("M-9 0 C-5 4 5 4 9 0", 2.2, LINE)
    save("shut", eyes, 4, group("translate(44 60)", shut) + group("translate(76 60)", shut))
    save("iris", (-8, -8, 16, 16), 4, circle(0, 0, 7.3, "url(#i)"),
         '<radialGradient id="i" gradientUnits="userSpaceOnUse" cx="0" cy="2" r="8"><stop offset="0" stop-color="#7ff7ea"/>'
         '<stop offset=".5" stop-color="#22c9c6"/><stop offset="1" stop-color="#0b7f8c"/></radialGradient>')
    save("bell", (-7, -7, 14, 14), 4, circle(0, 0, 5.6, LINE) + circle(0, 0, 4.8, "#d3dbe1") + circle(-1.6, -1.8, 1.4, "#ffffff")
         + f'<rect x="-3.6" y=".6" width="7.2" height="1.1" fill="#4b565d"/>' + circle(0, 2.6, 1, "#4b565d"))

    def limb(d, w):
        return stroke(d, w + 1.8, LINE) + stroke(d, w, GREY)
    save("paw", (100, 60, 30, 76), 3, limb("M114 100 L115 144", 13) + limb("M111 90 L106 68", 7.5) + limb("M118 90 L122 68", 7.5)
         + circle(114.5, 95, 10.9, LINE) + circle(114.5, 95, 10, GREY) + circle(106, 68, 2.6, CORAL) + circle(122, 68, 2.6, CORAL)
         + f'<rect x="109" y="94" width="11" height="8.5" rx="4" fill="{CORAL}"/>'
         + circle(109.5, 91.5, 3.9, "#3a4248") + circle(118.5, 91.5, 3.9, "#3a4248"))


def keys():
    ear = "M0 10 C0 4 1 -2 3 -7 C9 -5 14 -1 18 4 L18 10 Z"
    for mode, accent, ink in (("dark", "#5fe9dc", "#06201f"), ("light", "#0b7a82", "#ffffff")):
        save(f"key-ear-left-{mode}", (-1, -8, 20, 9), 4, fill(ear, accent))
        save(f"key-ear-right-{mode}", (-19, -8, 20, 9), 4, group("scale(-1 1)", fill(ear, accent)))
        for side, s in (("left", -1), ("right", 1)):
            save(f"key-whiskers-{side}-{mode}", (14 if s > 0 else -34, -8, 20, 18), 4,
                 "".join(stroke(f"M{s * 15} {dy * .5 + 1} L{s * 33} {dy * 1.5 + 1}", 1.4, ink, .5) for dy in (-5, 0, 5)))
    pad = "M0 -1 C5 -1 9 4 8 8 C7 12 3 10 0 10 C-3 10 -7 12 -8 8 C-9 4 -5 -1 0 -1 Z"
    for name, color, turn in [(f"print-{i}", CORAL, t) for i, t in enumerate((-15, -6, 4, 13), 1)] + [("print-dark", "#06201f", 0), ("print-light", "#ffffff", 0)]:
        save(name, (-14, -14, 28, 28), 4, group(f"rotate({turn})", fill(pad, color)
             + "".join(circle(x, y, 2.9, color) for x, y in ((-9.5, -2), (-3.7, -7.5), (3.7, -7.5), (9.5, -2)))))


# --- The scenes' pieces: tiles that repeat without a seam, and one palm ----
def wrapped(size, pieces, down=True):
    """Each (x, y, svg) drawn again across the tile's edges."""
    return "".join(group(f"translate({x + i * size} {y + j * size})", body) for x, y, body in pieces
                   for i in (-1, 0, 1) for j in ((-1, 0, 1) if down else (0,)))


def scenes():
    n, leaves = 640, []
    for i in range(1, 196):
        depth = i / 195
        size, turn = .7 + chance(i, 3) * .9, chance(i, 4) * 360
        leaves.append((chance(i, 1) * n, chance(i, 2) * n, group(f"rotate({turn}) scale({size})",
                       fill("M0 0 C9 -13 27 -15 42 0 C27 13 9 12 0 0 Z", mix("#0e1c21", "#24454c", depth * (.45 + .55 * chance(i, 5))))
                       + stroke("M2 0 C14 -2 28 -2 39 0", .8, "#5d949a", .1 + .2 * depth))))
    for i in range(1, 5):
        leaves.append((chance(i, 11) * n, chance(i, 12) * n, "".join(
            circle(math.cos(p * math.pi * .4 + i) * 4, math.sin(p * math.pi * .4 + i) * 4, 3.6, "#73605f") for p in range(5))
            + circle(0, 0, 2.4, "#8d7468")))
    save("leaves", (0, 0, n, n), 1, wrapped(n, leaves))

    n, reeds = 540, []
    for i in range(60):
        tall, lean = 40 + chance(i, 32) * 110, (chance(i, 33) - .5) * 46
        reeds.append((i * 9 + chance(i, 31) * 8, 160, stroke(f"M0 26 Q0 {-tall * .5} {lean} {-tall}", 1.6, "#070d10")))
    save("reeds", (0, 0, n, 190), 1, wrapped(n, reeds, down=False))

    n = 480
    save("lights", (0, 0, n, n), 1, wrapped(n, [(chance(i, 51) * n, chance(i, 52) * n,
         circle(0, 0, 5 + chance(i, 53) * 5, "url(#g)") + circle(0, 0, 1, "#c9fff8", .65)) for i in range(1, 47)]),
         '<radialGradient id="g"><stop offset="0" stop-color="#9ff5ea" stop-opacity=".3"/><stop offset="1" stop-color="#9ff5ea" stop-opacity="0"/></radialGradient>')

    # Mint's folds, stretched over the window.
    folds = ""
    for i in range(7):
        y = 1000 * (.28 + i * .13)
        folds += fill(f"M0 {y} L1000 {y - 252} L1000 {y - 200 + i * 7} L0 {y + 14} Z", "#6fcbc3" if i % 2 == 0 else "#ffffff", .22)
    save("folds", (0, 0, 1000, 1000), 1, folds)

    wave = "M0 {0} Q30 {1} 60 {0} Q90 {2} 120 {0} L120 40 L0 40 Z"
    save("shore", (0, 0, 120, 30), 1, fill(wave.format(10, 22, 2), "#ffffff") + fill(wave.format(18, 30, 10), "#f7ecd4"))
    save("sand", (0, 0, 240, 240), 1, "".join(circle(2 + chance(i, 81) * 236, 2 + chance(i, 82) * 236, 1, "#cdb88f") for i in range(1, 25)))
    frond = "M0 0 C26 -22 66 -24 104 10 C92 7 86 8 82 13 C78 5 70 4 64 9 C60 0 52 0 46 6 C42 -2 34 -2 28 5 C22 0 10 0 0 0 Z"
    palm = "".join(group(f"rotate({a})", fill(frond, "#a9bd72" if i % 2 else "#bccb88")) for i, a in enumerate((-12, 18, 48, 82, 118)))
    save("palm-left", (-14, -44, 124, 156), 2, palm)
    save("palm-right", (-110, -44, 124, 156), 2, group("scale(-1 1)", palm))


OUT.mkdir(exist_ok=True)
dave()
keys()
scenes()
