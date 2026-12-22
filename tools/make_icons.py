#!/usr/bin/env python3
"""Draws the ribbon icons in assets/icons/: isometric, in SolidCraft's icon style and colour roles.

The app accepts only its own SVG subset (64 x 64 view box, absolute paths, colours by role), so
these are written from boxes and polygons rather than drawn by hand. Run it again after a change:
    python3 tools/make_icons.py
"""
import math
import os

INK = "#34465b"
P1, P2, P3 = "#e2e8ef", "#b8c3cf", "#8e9faf"   # passive faces: top, left, right
A1, A2, A3 = "#b9ddf8", "#328bd3", "#236ead"   # active (result) faces
STROKE = 'fill="none" stroke="%s" stroke-width="2.55" stroke-linejoin="round" stroke-linecap="round"'

K = math.cos(math.radians(30))


class Icon:
    def __init__(self, title, scale, ox, oy):
        self.title, self.s, self.ox, self.oy = title, scale, ox, oy
        self.items = []

    def p(self, x, y, z):
        return (self.ox + (x - y) * K * self.s, self.oy + (x + y) * 0.5 * self.s - z * self.s)

    def path(self, pts, attrs, close=True):
        self.items.append((pts, attrs, close))

    def poly(self, pts3, fill):
        self.path([self.p(*q) for q in pts3], 'fill="%s"' % fill)

    def outline(self, pts3, close=True, colour=INK):
        self.path([self.p(*q) for q in pts3], STROKE % colour, close)

    def box(self, x0, y0, z0, dx, dy, dz, faces=(P1, P2, P3), top=True):
        x1, y1, z1 = x0 + dx, y0 + dy, z0 + dz
        t, l, r = faces
        self.poly([(x0, y1, z0), (x1, y1, z0), (x1, y1, z1), (x0, y1, z1)], l)   # +y face, left
        self.poly([(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)], r)   # +x face, right
        if top:
            self.poly([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], t)
        self.outline([(x0, y0, z1), (x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0), (x0, y1, z1)])
        self.outline([(x0, y1, z1), (x1, y1, z1), (x1, y0, z1)], close=False)
        self.outline([(x1, y1, z1), (x1, y1, z0)], close=False)

    def svg(self):
        # Fit the drawing to the view box, 4 units in from each edge (room for the strokes).
        xs = [x for pts, _, _ in self.items for x, _ in pts]
        ys = [y for pts, _, _ in self.items for _, y in pts]
        f = min(56 / (max(xs) - min(xs)), 56 / (max(ys) - min(ys)))
        dx = 32 - (max(xs) + min(xs)) / 2 * f
        dy = 32 - (max(ys) + min(ys)) / 2 * f
        lines = []
        for pts, attrs, close in self.items:
            d = "M" + "L".join("%.2f %.2f" % (x * f + dx, y * f + dy) for x, y in pts) + ("Z" if close else "")
            lines.append('<path d="%s" %s/>' % (d, attrs))
        body = "\n  ".join(lines)
        return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">\n  <title>%s</title>\n  %s\n</svg>\n'
                % (self.title, body))


def injection():
    # Core insert below, cavity insert lifted off it, the part (blue) between them and the
    # nozzle coming down into the sprue at the top.
    i = Icon("Injection mold", 2.55, 32, 22)
    i.box(0, 0, -9, 12, 12, 5)                                  # core insert
    i.box(3, 3, -4, 6, 6, 3.5, faces=(A1, A2, A3))          # the part
    i.box(0, 0, 2.5, 12, 12, 5)                                 # cavity insert, lifted
    # Sprue hole in the top and the nozzle above it.
    cx, cy, z = 6, 6, 7.5
    hole = [(cx - 1.2, cy, z), (cx, cy - 1.2, z), (cx + 1.2, cy, z), (cx, cy + 1.2, z)]
    i.poly(hole, P3)
    i.outline(hole)
    nx, ny = i.p(cx, cy, z)
    tip = ny - 1.5
    i.path([(nx - 7, tip - 18), (nx + 7, tip - 18), (nx + 2.2, tip - 3), (nx - 2.2, tip - 3)], 'fill="%s"' % A2)
    i.path([(nx - 7, tip - 18), (nx + 7, tip - 18), (nx + 2.2, tip - 3), (nx - 2.2, tip - 3)], STROKE % INK)
    i.path([(nx - 2.2, tip - 3), (nx + 2.2, tip - 3), (nx, tip)], 'fill="%s"' % A3)
    i.path([(nx - 2.2, tip - 3), (nx + 2.2, tip - 3), (nx, tip)], STROKE % INK)
    return i


def casting():
    # A two-part block mold, the halves side by side along the split, with resin (blue) pouring
    # into the spout in the top.
    i = Icon("Casting mold", 2.7, 30, 25)
    i.box(0, 0, -9, 6, 12, 10)                                  # back half
    i.box(7.2, 0, -9, 6, 12, 10)                                # front half
    cx, cy, z = 6.6, 6, 1
    spout = [(cx - 1.8, cy, z), (cx, cy - 1.8, z), (cx + 1.8, cy, z), (cx, cy + 1.8, z)]
    i.poly(spout, A3)
    i.outline(spout)
    sx, sy = i.p(cx, cy, z)
    # The stream from above and a drop.
    top = sy - 16
    i.path([(sx - 1.8, top), (sx + 1.8, top), (sx + 1.8, sy), (sx - 1.8, sy)], 'fill="%s"' % A2)
    i.path([(sx - 1.8, top), (sx - 1.8, sy)], STROKE % A3, close=False)
    i.path([(sx + 1.8, top), (sx + 1.8, sy)], STROKE % A3, close=False)
    return i


def silicone():
    # An open pour box, silicone (blue) filling it, the part standing up out of it.
    i = Icon("Silicone pour box", 2.75, 32, 26)
    w, t, h = 13, 1.4, 8
    x0 = y0 = 0
    # Outer walls (no top) and the rim.
    i.box(x0, y0, -h, w, w, h, top=False)
    rim_o = [(0, 0, 0), (w, 0, 0), (w, w, 0), (0, w, 0)]
    rim_i = [(t, t, 0), (w - t, t, 0), (w - t, w - t, 0), (t, w - t, 0)]
    i.poly(rim_o, P1)
    # Silicone surface a little below the rim, seen through the opening.
    i.poly(rim_i, P3)
    fill = [(t, t, -1.6), (w - t, t, -1.6), (w - t, w - t, -1.6), (t, w - t, -1.6)]
    i.poly([(t, t, 0), (t, t, -1.6), (w - t, t, -1.6), (w - t, t, 0)], P2)
    i.poly([(t, t, 0), (t, t, -1.6), (t, w - t, -1.6), (t, w - t, 0)], P3)
    i.poly(fill, A1)
    i.outline(rim_o)
    i.outline(rim_i)
    # The part: a post standing out of the silicone.
    i.box(w / 2 - 1.8, w / 2 - 1.8, -1.6, 3.6, 3.6, 7, faces=(P1, P2, P3))
    return i


def modular():
    # A box built from a snap-together kit: corner posts and blocks in two layers, open at the
    # top. The seams show the pieces; the preview only needs plain walls of the right size.
    i = Icon("Modular box", 2.75, 32, 26)
    w, h = 13, 9
    i.box(0, 0, -h, w, w, h, top=False)
    # The layer seam, halfway up the two faces seen.
    i.path([i.p(0, w, -h / 2), i.p(w, w, -h / 2)], STROKE % INK, close=False)
    i.path([i.p(w, 0, -h / 2), i.p(w, w, -h / 2)], STROKE % INK, close=False)
    # The block seams: a corner post at each end of a side, a block between.
    for t in (w / 4, 3 * w / 4):
        i.path([i.p(w, t, -h), i.p(w, t, 0)], STROKE % INK, close=False)
        i.path([i.p(t, w, -h), i.p(t, w, 0)], STROKE % INK, close=False)
    return i


def main():
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icons")
    os.makedirs(out, exist_ok=True)
    for name, make in (("injection-mold", injection), ("casting-mold", casting), ("silicone-box", silicone), ("modular-box", modular)):
        with open(os.path.join(out, name + ".svg"), "w") as f:
            f.write(make().svg())


if __name__ == "__main__":
    main()
