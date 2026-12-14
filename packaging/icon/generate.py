#!/usr/bin/env python3
"""Dessine l'icône de ShelfCraft : un écureuil gravé qui engrange une photo.

Dessin original, entièrement procédural : contours posés à la main en béziers, pelage et
queue semés par champ d'orientation. Outils de tracé repris de l'icône de StoryCraft.
Bibliothèque standard seule, graine fixe : deux exécutions donnent exactement les mêmes fichiers.

    python3 -I packaging/icon/generate.py [dossier]
"""

import math
import random
import sys
from pathlib import Path

INK, PAPER, FIELD = "#0b0b0c", "#efe9dc", "#19b5ac"
SEED = 1907

# ------------------------------------------------------------------ géométrie


def lerp(a, b, t):
    return a + (b - a) * t


def clamp(v, lo=0.0, hi=1.0):
    return max(lo, min(hi, v))


def smooth(lo, hi, v):
    t = clamp((v - lo) / (hi - lo))
    return t * t * (3 - 2 * t)


def polar(x, y, deg, r):
    a = math.radians(deg)
    return x + math.cos(a) * r, y + math.sin(a) * r


def bezier(p0, p1, p2, p3, n=16):
    out = []
    for i in range(1, n + 1):
        t, u = i / n, 1 - i / n
        out.append(tuple(u**3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t**3 * d
                         for a, b, c, d in zip(p0, p1, p2, p3)))
    return out


def curve(start, *segments):
    """Chaîne de cubiques : un point de départ puis des triplets (c1, c2, fin)."""
    pts = [start]
    for c1, c2, end in segments:
        pts += bezier(pts[-1], c1, c2, end)
    return pts


def spline(points, n=10):
    """Catmull-Rom ouvert passant par tous les points."""
    out = [points[0]]
    ext = [points[0], *points, points[-1]]
    for i in range(1, len(ext) - 2):
        a, b, c, d = ext[i - 1:i + 3]
        c1 = (b[0] + (c[0] - a[0]) / 6, b[1] + (c[1] - a[1]) / 6)
        c2 = (c[0] - (d[0] - b[0]) / 6, c[1] - (d[1] - b[1]) / 6)
        out += bezier(b, c1, c2, c, n)
    return out


def inside(poly, x, y):
    hit, j = False, len(poly) - 1
    for i, (xi, yi) in enumerate(poly):
        xj, yj = poly[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi) + xi:
            hit = not hit
        j = i
    return hit


def edge_distance(line, x, y):
    best = 1e9
    for (ax, ay), (bx, by) in zip(line, line[1:]):
        dx, dy = bx - ax, by - ay
        t = clamp(((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy or 1))
        best = min(best, math.hypot(x - ax - t * dx, y - ay - t * dy))
    return best


def resample(line, step):
    """Points régulièrement espacés : (x, y, angle de la tangente)."""
    out, carry = [], 0.0
    for (ax, ay), (bx, by) in zip(line, line[1:]):
        seg = math.hypot(bx - ax, by - ay)
        if not seg:
            continue
        ang = math.degrees(math.atan2(by - ay, bx - ax))
        while carry <= seg:
            out.append((lerp(ax, bx, carry / seg), lerp(ay, by, carry / seg), ang))
            carry += step
        carry -= seg
    return out


class Field:
    """Champ d'orientation : moyenne de vecteurs guides pondérée par la distance."""

    def __init__(self, *guides, power=3.0):
        self.guides, self.power = guides, power

    def __call__(self, x, y):
        sx = sy = 0.0
        for gx, gy, deg in self.guides:
            w = 1 / (math.hypot(x - gx, y - gy) + 8) ** self.power
            sx += math.cos(math.radians(deg)) * w
            sy += math.sin(math.radians(deg)) * w
        return math.degrees(math.atan2(sy, sx))


def blobs(x, y, spots):
    """Somme de taches elliptiques (x, y, rx, ry, rotation, force)."""
    total = 0.0
    for cx, cy, rx, ry, rot, force in spots:
        a = math.radians(rot)
        dx, dy = x - cx, y - cy
        u = (dx * math.cos(a) + dy * math.sin(a)) / rx
        v = (-dx * math.sin(a) + dy * math.cos(a)) / ry
        total += force * math.exp(-(u * u + v * v))
    return total


# ----------------------------------------------------------------- écriture


def num(v):
    s = f"{v:.1f}"
    return s[:-2] if s.endswith(".0") else s


def pt(p):
    return f"{num(p[0])} {num(p[1])}"


def poly_d(points, close=True):
    return "M" + "L".join(pt(p) for p in points) + ("Z" if close else "")


class Canvas:
    """Accumule des chemins, en fusionnant les aplats consécutifs de même couleur."""

    def __init__(self):
        self.items = []

    def fill(self, color, d):
        if self.items and self.items[-1][0] == color:
            self.items[-1][1].append(d)
        else:
            self.items.append((color, [d]))

    def stroke_line(self, points, w0, w1, color=INK):
        """Trait d'épaisseur variable : nulle aux bouts, w0 puis w1 au corps."""
        self.fill(color, ribbon(points, w0, w1))

    def group(self, clip, other):
        self.items.append((None, (clip, other)))

    def svg(self):
        out = []
        for color, body in self.items:
            if color is None:
                out.append(f'<g clip-path="url(#{body[0]})">{body[1].svg()}</g>')
            else:
                out.append(f'<path fill="{color}" d="{"".join(body)}"/>')
        return "\n".join(out)


def ribbon(points, w0, w1, taper=0.22):
    left, right = [], []
    n = len(points) - 1
    for i, (x, y) in enumerate(points):
        ax, ay = points[max(0, i - 1)]
        bx, by = points[min(n, i + 1)]
        length = math.hypot(bx - ax, by - ay) or 1
        nx, ny = -(by - ay) / length, (bx - ax) / length
        t = i / n
        w = lerp(w0, w1, t) / 2 * min(1.0, smooth(0, taper, t) + .12, smooth(0, taper, 1 - t) + .12)
        left.append((x + nx * w, y + ny * w))
        right.append((x - nx * w, y - ny * w))
    return poly_d(left + right[::-1])


def blade(x, y, deg, length, width, bend=0.0, base=0.35, offset=0.0):
    """Lame effilée : deux quadratiques, large près du pied, pointue au bout."""
    tx, ty = polar(x, y, deg, length)
    nx, ny = polar(0, 0, deg + 90, 1)
    tx, ty = tx + nx * bend * length, ty + ny * bend * length
    mx, my = polar(x, y, deg, length * .45)
    h = width / 2
    mx, my = mx + nx * offset, my + ny * offset
    return ("M" + pt((x + nx * h * base, y + ny * h * base))
            + "Q" + pt((mx + nx * h * 1.7, my + ny * h * 1.7)) + " " + pt((tx, ty))
            + "Q" + pt((mx - nx * h * 1.7, my - ny * h * 1.7)) + " "
            + pt((x - nx * h * base, y - ny * h * base)) + "Z")


def hair(x, y, deg, length, width, bend=0.0):
    """Poil : fuseau fin, pointu aux deux bouts."""
    tx, ty = polar(x, y, deg, length)
    nx, ny = polar(0, 0, deg + 90, 1)
    cx, cy = (x + tx) / 2 + nx * bend * length, (y + ty) / 2 + ny * bend * length
    return (f"M{pt((x, y))}Q{pt((cx + nx * width, cy + ny * width))} {pt((tx, ty))}"
            f"Q{pt((cx - nx * width, cy - ny * width))} {pt((x, y))}Z")


def sow(rng, poly, spacing, tries=60000):
    """Semis de Poisson dans un polygone, espacement variable."""
    xs, ys = [p[0] for p in poly], [p[1] for p in poly]
    x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
    grid, out, cell = {}, [], 6.0
    for _ in range(tries):
        x, y = rng.uniform(x0, x1), rng.uniform(y0, y1)
        r = spacing(x, y)
        gx, gy, k = int(x // cell), int(y // cell), int(r // cell) + 1
        if any((x - a) ** 2 + (y - b) ** 2 < r * r
               for i in range(gx - k, gx + k + 1) for j in range(gy - k, gy + k + 1)
               for a, b in grid.get((i, j), ())):
            continue
        if not inside(poly, x, y):
            continue
        grid.setdefault((gx, gy), []).append((x, y))
        out.append((x, y))
    return out


# ------------------------------------------------------------------ anatomie

# Profil : du sommet du crâne à la truffe, puis le menton, la gorge et le poitrail.
PROFILE_TOP = curve((226, 112),
                    ((196, 104), (166, 116), (146, 140)),
                    ((132, 158), (120, 176), (100, 192)),
                    ((88, 201), (76, 208), (66, 216)))
MUZZLE = curve((66, 216),
               ((54, 216), (48, 226), (51, 238)),
               ((54, 246), (60, 250), (66, 252)),
               ((66, 262), (72, 270), (84, 274)))
JAW = curve((84, 274),
            ((98, 290), (122, 298), (144, 300)),
            ((150, 318), (138, 336), (124, 360)),
            ((104, 392), (92, 440), (96, 530)))
NAPE = spline([(236, 114), (266, 128), (286, 158), (294, 200), (296, 244), (306, 290),
               (328, 342), (346, 400), (354, 462), (352, 530)])
FIGURE = PROFILE_TOP + MUZZLE + JAW + NAPE[::-1]

FUR = Field((60, 236, 8), (84, 216, -22), (104, 200, -36), (130, 170, -50), (160, 138, -42),
            (200, 118, -10), (240, 126, 24), (268, 156, 54), (284, 204, 76), (150, 220, -10),
            (190, 180, -14), (210, 230, 24), (240, 260, 44), (90, 262, 14), (120, 286, 22),
            (160, 290, 34), (210, 300, 48), (270, 300, 64), (140, 360, 106), (200, 380, 84),
            (270, 380, 66), (320, 400, 70), (120, 470, 96), (200, 480, 90), (310, 490, 78), power=3)

EYE = (154, 196)

# Queue : un axe qui monte puis s'enroule, et sa demi-largeur.
TAIL = spline([(404, 560), (428, 480), (436, 400), (428, 320), (408, 246), (392, 180), (388, 120),
               (404, 72), (438, 50)], 14)


def tail_width(t):
    return lerp(62, 96, smooth(0, .3, t)) * lerp(1, .62, smooth(.6, 1, t))


# Photo tenue entre les pattes : centre, demi-côtés, inclinaison.
CARD = (118, 420, 66, 74, -9)


def face_tone(x, y):
    t = .34
    t += blobs(x, y, [
        (156, 198, 34, 24, -24, .35),      # autour de l'œil
        (108, 206, 34, 8, -34, .4),        # arête du museau
        (214, 124, 40, 16, 10, .3),        # sommet du crâne
        (250, 172, 34, 34, 0, .45),        # pied de l'oreille
        (180, 306, 70, 16, 10, .8),        # ombre sous la mâchoire
        (286, 260, 26, 70, 10, .4),        # nuque
        (330, 420, 34, 100, -10, .6),      # dos
        (250, 350, 50, 30, 30, .25),
        (186, 244, 40, 20, 14, -.36),      # joue éclairée
        (96, 248, 30, 12, 12, -.4),        # babine claire
        (166, 172, 24, 8, -30, -.4),       # sourcil clair
        (160, 400, 40, 90, 0, -.34),       # ventre clair
    ])
    return clamp(t)


def tufts(cv, rng, line, step, length, width, shift, outline=1.5, field=FUR, jitter=9, shade=0.0):
    """Mèches claires cernées, posées le long d'une ligne."""
    pts = resample(line, step)
    rng.shuffle(pts)
    for x, y, _ in pts:
        lock(cv, rng, x, y, field(x, y) + shift + rng.gauss(0, jitter), length * rng.uniform(.75, 1.25),
             width, rng.uniform(-.1, .1), outline, shade)


def lock(cv, rng, x, y, a, ln, width, bend, outline=1.5, shade=0.0):
    cv.fill(INK, blade(x, y, a, ln + outline * 2.5, width + outline * 2, bend, .4))
    bx, by = polar(x, y, a, -4)
    cv.fill(PAPER, blade(bx, by, a, ln + 4, width, bend, .7))
    if shade > 0:
        # Le côté à l'ombre est celui qui regarde en bas à droite.
        nx, ny = polar(0, 0, a + 90, 1)
        s = 1 if nx * .6 + ny * .8 > 0 else -1
        k = width * .42 * (1 - shade * .55) * s
        cv.fill(INK, blade(bx + nx * k, by + ny * k, a, ln + 2, width * shade, bend, .8))
    cv.fill(INK, hair(x, y, a + 3, ln * .7, .8, bend))


# ------------------------------------------------------------------- queue


def draw_tail(cv, rng):
    axis = resample(TAIL, 5)
    n = len(axis) - 1
    edge = lambda s: [polar(x, y, a + 90 * s, tail_width(i / n) * .8) for i, (x, y, a) in enumerate(axis)]
    cv.fill(INK, poly_d(edge(1) + edge(-1)[::-1]))
    # Mèches en tuiles, de la pointe vers la racine, s'ouvrant de part et d'autre de l'axe.
    locks = []
    for i in range(0, n + 1, 2):
        x, y, a = axis[i]
        t = i / n
        w = tail_width(t)
        for k in range(-5, 6):
            s = clamp(k / 5 + rng.gauss(0, .06), -1, 1)
            px, py = polar(x, y, a + 90, s * w * .8)
            locks.append((t + rng.gauss(0, .012) - abs(s) * .05, px, py, a + s * 46 + rng.gauss(0, 6), s))
    for t, x, y, a, s in sorted(locks, key=lambda q: -q[0]):
        # Cœur sombre, franges claires : les anneaux d'une vraie queue.
        tone = clamp(.62 - abs(s) * .5 + .3 * smooth(.45, 0, t) + (.16 if s > .3 else 0) + rng.gauss(0, .08))
        lock(cv, rng, x, y, a, rng.uniform(46, 66), rng.uniform(10, 13), s * .1 + rng.gauss(0, .03), 1.7, tone)


# -------------------------------------------------------------------- tête


def draw_ear(cv, rng, dx, dy, k, far=False):
    """Oreille dressée, terminée par un pinceau de poils."""
    at = lambda line: [(dx + a * k, dy + b * k) for a, b in line]
    tip = at([(6, -92)])[0]
    # Le pinceau d'abord : l'oreille en recouvre le pied.
    for i in range(15):
        a = lerp(-118, -62, i / 14) + rng.gauss(0, 3)
        x, y = polar(*tip, a + 180, 16 * k)
        cv.fill(INK, blade(x, y, a, lerp(64, 46, abs(i - 6) / 8) * k * rng.uniform(.85, 1.12), 8 * k, .05, .6))
    shell = curve((-34, 0), ((-42, -34), (-22, -78), (6, -96)), ((28, -74), (42, -34), (32, 8)))
    cv.fill(INK, poly_d(at([(a * 1.1, -44 + (b + 44) * 1.07) for a, b in shell])))
    cv.fill(PAPER, poly_d(at(shell)))
    conch = curve((-20, 0), ((-26, -30), (-12, -60), (4, -76)), ((18, -56), (24, -26), (18, 4)))
    cv.fill(INK, poly_d(at(conch)))
    for i in range(6 if far else 11):
        t = i / (5 if far else 10)
        x, y = at([(lerp(-20, 12, t), 4)])[0]
        cv.fill(PAPER, hair(x, y, lerp(-84, -98, t) + rng.gauss(0, 4), lerp(56, 34, t) * k * rng.uniform(.8, 1.1), 1.8, .06))
    for px, py, _ in resample(at(shell), 4):
        a = math.degrees(math.atan2(dy - 34 * k - py, dx - px))
        cv.fill(INK, hair(px, py, a + rng.gauss(0, 10), rng.uniform(4, 8), .9))


def draw_eye(cv):
    x, y = EYE

    def p(dx, dy):
        return x + dx, y + dy

    # Paupière claire, puis un grand œil d'encre, caroncule vers la truffe.
    halo = curve(p(-34, 14), (p(-26, -14), p(-8, -31), p(12, -28)), (p(30, -24), p(38, -4), p(32, 12)),
                 (p(24, 27), p(6, 31), p(-8, 26)), (p(-18, 23), p(-26, 18), p(-34, 14)))
    cv.fill(PAPER, poly_d(halo))
    lid = curve(p(-29, 12), (p(-21, -8), p(-9, -24), p(8, -22)), (p(22, -19), p(29, -5), p(26, 8)),
                (p(19, 21), p(6, 24), p(-5, 20)), (p(-14, 17), p(-21, 14), p(-29, 12)))
    cv.fill(INK, poly_d(lid))
    cv.fill(PAPER, poly_d([polar(*p(-4, -8), a, 6) for a in range(0, 360, 18)]))
    cv.fill(PAPER, poly_d([polar(*p(6, 2), a, 2.2) for a in range(0, 360, 30)]))
    cv.fill(PAPER, poly_d(curve(p(0, 16), (p(9, 16), p(17, 10), p(19, 1)), (p(14, 9), p(8, 13), p(0, 16)))))
    for dx, dy, a, ln in ((12, -22, -58, 12), (20, -17, -42, 13), (26, -9, -28, 12)):
        cv.fill(INK, hair(*p(dx, dy), a, ln, 1.6, .1))


def draw_nose(cv):
    cv.fill(INK, poly_d(curve((74, 220), ((66, 210), (48, 212), (43, 226)), ((41, 238), (50, 247), (62, 247)),
                              ((71, 246), (78, 238), (78, 230)), ((78, 226), (76, 222), (74, 220)))))
    cv.fill(PAPER, poly_d(curve((51, 224), ((54, 217), (63, 215), (69, 219)), ((62, 220), (56, 221), (51, 224)))))


def draw_body(cv, rng):
    cv.fill(INK, poly_d(FIGURE))
    cv.fill(PAPER, poly_d(FIGURE))
    # Le pelage déborde sur la queue.
    for dx, dy, ln in ((0, 0, 26), (-12, 4, 26), (-24, 8, 24)):
        tufts(cv, rng, [(x + dx, y + dy) for x, y in NAPE[6:]], 6.5, ln, 7, -24, 1.4, shade=.3)
    chest = Canvas()
    for x, y in sorted(((x, y) for x, y in sow(rng, FIGURE, lambda a, b: 15) if y > 326),
                       key=lambda q: -q[1] + rng.gauss(0, 5)):
        tufts(chest, rng, [(x, y), (x + .1, y)], 50, 34, 10, 0, 1, jitter=8, shade=.5 * smooth(230, 330, x))
    cv.group("figure", chest)
    body = Canvas()
    for x, y in sow(rng, FIGURE, lambda a, b: lerp(7.2, 2.3, face_tone(a, b))):
        t = face_tone(x, y)
        ln = (lerp(10, 18, smooth(300, 380, y)) if y > 300 else lerp(5.5, 12, smooth(60, 200, x))) * rng.uniform(.8, 1.2)
        body.fill(INK, hair(x, y, FUR(x, y) + rng.gauss(0, 8), ln, lerp(.5, 1.85, t), rng.uniform(-.06, .1)))
    cv.group("figure", body)


def draw_contour(cv, rng):
    cv.stroke_line(PROFILE_TOP[2:], 4.4, 3.6)
    cv.stroke_line(MUZZLE[18:], 3, 3.8)
    cv.stroke_line(JAW[:18], 3.8, 4.6)
    for x, y, _ in resample(PROFILE_TOP[2:40], 4.5):
        cv.fill(INK, hair(x, y, FUR(x, y) - 16 + rng.gauss(0, 6), rng.uniform(6, 11), 1.1, -.05))
    for x, y, _ in resample(JAW[6:18], 4):
        cv.fill(INK, hair(x, y - 1, FUR(x, y) + 36 + rng.gauss(0, 10), rng.uniform(8, 14), 1.2, .08))
    for x, y, ang in reversed(resample(JAW[22:], 9)):
        a, ln = ang + 18 + rng.gauss(0, 5), rng.uniform(20, 30)
        bx, by = polar(x + 6, y - 8, a, -6)
        cv.fill(INK, blade(bx, by, a, ln + 11, 11.5, -.05, .6))
        cv.fill(PAPER, blade(bx + 1.2, by, a, ln + 6, 8.4, -.05, .9))
    # Bouche et moustaches.
    cv.stroke_line(curve((62, 250), ((66, 260), (74, 267), (86, 268)), ((98, 269), (108, 265), (114, 258))), 2.8, 2.4)
    for x, y, a, ln, b in ((88, 244, 150, 78, -.12), (92, 250, 136, 84, -.1), (98, 255, 122, 80, -.08)):
        cv.fill(INK, hair(x, y, a, ln, 1.1, b))
    for i in range(12):
        x = 84 + (i % 4) * 8 + (i // 4) * 3.5 + rng.gauss(0, .9)
        y = 232 + (i // 4) * 6.5 + (i % 4) * .6 + rng.gauss(0, .7)
        cv.fill(INK, poly_d([polar(x, y, k, 1.4) for k in range(0, 360, 45)]))


# ------------------------------------------------------------------- photo


def card_point(u, v):
    """De -1 à 1 dans la photo vers la tuile."""
    x, y, w, h, deg = CARD
    a = math.radians(deg)
    return x + u * w * math.cos(a) - v * h * math.sin(a), y + u * w * math.sin(a) + v * h * math.cos(a)


def draw_card(cv, rng, bold=1.0):
    box = lambda x0, y0, x1, y1: [card_point(x0, y0), card_point(x1, y0), card_point(x1, y1), card_point(x0, y1)]
    o = .06 * bold
    cv.fill(INK, poly_d(box(-1 - o, -1 - o, 1 + o * 1.6, 1 + o * 1.6)))
    cv.fill(PAPER, poly_d(box(-1, -1, 1, 1)))
    cv.fill(INK, poly_d(box(-.84, -.86, .84, .52)))
    cv.fill(FIELD, poly_d(box(-.78, -.8, .78, .46)))
    # Un soleil et deux crêtes : la photo à ranger.
    sun = card_point(.34, -.42)
    cv.fill(PAPER, poly_d([polar(*sun, a, 11 if bold < 2 else 14) for a in range(0, 360, 12)]))
    far = [(-.78, .1), (-.5, -.12), (-.3, .02), (.12, -.2), (.4, .06), (.6, -.04), (.78, .12), (.78, .46), (-.78, .46)]
    near = [(-.78, -.02), (-.46, -.42), (-.22, -.06), (-.08, .06), (.2, .3), (.5, .4), (.78, .34), (.78, .46), (-.78, .46)]
    if bold < 2:
        cv.fill(PAPER, poly_d([card_point(*p) for p in far]))
        for i in range(26):
            u = lerp(-.2, .76, i / 25)
            cv.fill(INK, hair(*card_point(u, lerp(.06, .3, abs(math.sin(i * 1.7)))), 62 + rng.gauss(0, 4), rng.uniform(8, 16), 1))
    cv.fill(INK, poly_d([card_point(*p) for p in near]))
    cv.fill(PAPER, poly_d([card_point(*p) for p in [(-.46, -.36), (-.36, -.2), (-.44, -.14), (-.5, -.2), (-.58, -.16)]]))


def draw_paw(cv, rng, x, y, deg, k=1.0):
    """Patte : avant-bras en mèches, quatre doigts posés sur la photo."""
    for i in range(4):
        a = deg + lerp(-34, 30, i / 3)
        fx, fy = polar(x, y, deg + 90, lerp(-15, 15, i / 3) * k)
        tip = polar(fx, fy, a, 27 * k)
        mid = polar(fx, fy, a - 12, 15 * k)
        line = bezier((fx, fy), mid, mid, tip, 10)
        cv.fill(INK, ribbon([(fx, fy)] + line, 17 * k, 14 * k, .02))
        cv.fill(PAPER, ribbon([(fx, fy)] + line, 11.5 * k, 8.5 * k, .02))
        cv.fill(INK, blade(*polar(*tip, a, -2), a + 6, 14 * k, 6 * k, .08, .8))
    # Bras : du poignet vers l'épaule, chaque mèche recouvre le pied de la précédente.
    arm = resample(spline([polar(x, y, deg + 180, 8), polar(x, y, deg + 176, 44), polar(x, y, deg + 190, 92)]), 8)
    for i, (px, py, a) in enumerate(arm):
        t = i / (len(arm) - 1)
        half = lerp(15, 27, t) * k
        for j in rng.sample(range(7), 7):
            s = j / 3 - 1
            bx, by = polar(px, py, a + 90, s * half)
            g = a + 180 + s * lerp(20, 34, t) + rng.gauss(0, 5)
            cv.fill(INK, blade(bx, by, g, lerp(26, 34, t) * k + 4, 12.6 * k, 0, .15))
            cv.fill(PAPER, blade(bx, by, g, lerp(26, 34, t) * k, 9.4 * k, 0, .15))
            cv.fill(INK, hair(bx, by, g + 3, 18, .8 + .9 * (s < 0)))


# ------------------------------------------------------------------- tuiles


def build_full():
    rng = random.Random(SEED)
    cv = Canvas()
    draw_tail(cv, rng)
    draw_ear(cv, rng, 194, 128, .8, far=True)
    draw_body(cv, rng)
    draw_ear(cv, rng, 246, 160, 1.0)
    tufts(cv, rng, spline([(204, 150), (220, 164), (246, 172), (272, 168), (288, 156)]), 5, 24, 7, 20, 1.3)
    tufts(cv, rng, spline([(212, 170), (232, 180), (258, 184), (280, 178)]), 6, 22, 6.5, 20, 1.1)
    draw_contour(cv, rng)
    draw_eye(cv)
    draw_nose(cv)
    draw_card(cv, rng)
    draw_paw(cv, rng, 212, 398, 188)
    return cv


def build_small():
    """Variante ≤ 32 px : mêmes contours, aucun pelage."""
    rng = random.Random(SEED)
    cv = Canvas()
    axis = resample(TAIL, 5)
    n = len(axis) - 1
    for grow, color in ((14, INK), (-4, PAPER)):
        edge = lambda s: [polar(x, y, a + 90 * s, tail_width(i / n) + grow) for i, (x, y, a) in enumerate(axis)]
        cv.fill(color, poly_d(edge(1) + spline([edge(1)[-1], polar(*TAIL[-1], -20, 46 + grow), edge(-1)[-1]]) + edge(-1)[::-1]))
    for i in range(8, n - 4, 9):
        x, y, a = axis[i]
        cv.fill(INK, blade(*polar(x, y, a + 90, 10), a + 34, 92, 24, .1, .6))
    for dx, dy, k in ((190, 130, .8), (248, 166, 1.1)):
        at = lambda line: [(dx + p * k, dy + q * k) for p, q in line]
        cv.fill(INK, poly_d(at([(-52, 10), (-44, -50), (8, -140), (44, -60), (48, 16)])))
        cv.fill(PAPER, poly_d(at([(-30, 10), (-24, -44), (6, -88), (24, -44), (28, 12)])))
    cv.fill(INK, outline_d(FIGURE, 12))
    cv.fill(PAPER, poly_d(FIGURE))
    cv.fill(INK, poly_d(curve((128, 300), ((180, 312), (230, 300), (276, 262)), ((280, 310), (250, 344), (210, 346)),
                              ((176, 346), (148, 326), (128, 300)))))
    cv.fill(INK, poly_d([polar(EYE[0] + 4, EYE[1] + 4, a, 34) for a in range(0, 360, 12)]))
    cv.fill(PAPER, poly_d([polar(EYE[0] - 5, EYE[1] - 8, a, 11) for a in range(0, 360, 20)]))
    cv.fill(INK, poly_d([(62 + math.cos(a / 5) * 28, 228 + math.sin(a / 5) * 24) for a in range(32)]))
    draw_card(cv, rng, 2.4)
    return cv


def outline_d(poly, grow):
    """Polygone grossi : chaque sommet est poussé le long de sa normale."""
    out, n = [], len(poly)
    for i, (x, y) in enumerate(poly):
        ax, ay = poly[i - 2]
        bx, by = poly[(i + 2) % n]
        d = math.hypot(bx - ax, by - ay) or 1
        out.append((x - (by - ay) / d * -grow, y + (bx - ax) / d * -grow))
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(poly, poly[1:] + poly[:1]))
    if area < 0:
        out = [(2 * p[0] - q[0], 2 * p[1] - q[1]) for p, q in zip(poly, out)]
    return poly_d(out)


def document(cv):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">\n'
            f'<title>ShelfCraft</title>\n'
            f'<defs><clipPath id="tile"><rect width="512" height="512" rx="112"/></clipPath>'
            f'<clipPath id="figure"><path d="{poly_d(FIGURE)}"/></clipPath></defs>\n'
            f'<g clip-path="url(#tile)">\n<path fill="{FIELD}" d="M0 0H512V512H0Z"/>\n{cv.svg()}\n</g>\n</svg>\n')


def main():
    default = Path(__file__).resolve().parents[2] / "assets/app-icon"
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else default
    for name, build in (("shelfcraft.svg", build_full), ("shelfcraft-small.svg", build_small)):
        (out / name).write_text(document(build()), encoding="utf-8")


if __name__ == "__main__":
    main()
