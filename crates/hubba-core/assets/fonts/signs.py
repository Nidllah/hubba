"""Draws hubba's own signs (the lock, the bin, the folder...) into hubba-symbols.ttf.

    pip install fonttools shapely
    python3 signs.py hubba-symbols.ttf

Run it again after changing a sign: it replaces the ones that are there. Every sign is thin
lines in a box of 16 x 16, y down, and has a name in `src/signs.rs`.
"""

import sys
from math import cos, pi, sin

from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from shapely import affinity
from shapely.geometry import LineString, Point, Polygon, box
from shapely.geometry.polygon import orient
from shapely.ops import unary_union

PEN = 1.25  # how thick the lines are
SIZE = 1.15  # the box of 16, in ems
MIDDLE = 0.35  # the middle of the box above the baseline, in ems: that of capital letters


def line(*points):
    return LineString(points)


def closed(*points):
    return Polygon(points).exterior


def rounded(x0, y0, x1, y1, r=1.2):
    return box(x0 + r, y0 + r, x1 - r, y1 - r).buffer(r).exterior


def ring(x, y, r):
    return Point(x, y).buffer(r).exterior


def arc(x, y, r, start, end):
    steps = [start + (end - start) * i / 12 for i in range(13)]
    return [(x + r * cos(a * pi / 180), y + r * sin(a * pi / 180)) for a in steps]


def ink(*lines):
    return unary_union([l.buffer(PEN / 2, quad_segs=3) for l in lines])


def star(x, y, r):
    spots = [(r if i % 2 == 0 else r * 0.3, i * pi / 4) for i in range(8)]
    return Polygon([(x + d * sin(a), y - d * cos(a)) for d, a in spots])


def link():
    half = line((-1.3, 2.4), *arc(-3.4, 0, 2.4, 90, 270), (-1.3, -2.4))
    other = affinity.scale(half, -1, 1, origin=(0, 0))
    sign = ink(half, other, line((-2.6, 0), (2.6, 0)))
    return affinity.translate(affinity.rotate(sign, -45, origin=(0, 0)), 8, 8)


def clipboard():
    clip = box(5.6, 1.6, 10.4, 4.6)
    return ink(rounded(3.2, 3.1, 12.8, 14.2)).difference(clip).union(ink(clip.exterior))


page = [(3.6, 1.8), (9.2, 1.8), (12.4, 5.0), (12.4, 14.2), (3.6, 14.2)]
moon = Point(8, 8).buffer(6).difference(Point(11.2, 5.4).buffer(5.2))

SIGNS = [
    ("lock", ink(rounded(3.5, 7.2, 12.5, 13.8), line((5.3, 7.2), *arc(8, 4.9, 2.7, 180, 360), (10.7, 7.2)))),
    ("bin", ink(
        line((2, 4), (14, 4)),
        line((5.7, 4), (5.7, 1.7), (10.3, 1.7), (10.3, 4)),
        line((3.4, 4), (4, 14.3), (12, 14.3), (12.6, 4)),
        line((6.6, 6.9), (6.6, 11.6)),
        line((9.4, 6.9), (9.4, 11.6)),
    )),
    ("moon", ink(moon.exterior)),
    ("computer", ink(rounded(3, 3, 13, 10.6), line((1.4, 13.2), (14.6, 13.2)))),
    ("folder", ink(closed((1.8, 3.2), (6.2, 3.2), (7.8, 5.2), (14.2, 5.2), (14.2, 13), (1.8, 13)))),
    ("folder_open", ink(
        line((1.8, 13), (1.8, 3.2), (6, 3.2), (7.6, 5.2), (12.4, 5.2), (12.4, 7.6)),
        closed((1.8, 13), (4.4, 7.6), (15, 7.6), (12.4, 13)),
    )),
    ("file", ink(closed(*page), line((9.0, 1.8), (9.0, 5.2), (12.4, 5.2)))),
    ("picture", ink(
        rounded(1.8, 2.8, 14.2, 13.2),
        line((2.4, 11.8), (6, 8.6), (8.3, 10.6), (10.8, 7.8), (14, 10.8)),
    ).union(Point(5.4, 6).buffer(1.2))),
    ("music", ink(ring(4.2, 12.2, 1.9), ring(11.4, 10.8, 1.9), line((6.1, 12.2), (6.1, 3.8), (13.3, 2.2), (13.3, 10.8)))),
    ("film", ink(
        rounded(1.8, 2.8, 14.2, 13.2),
        line((5, 2.8), (5, 13.2)), line((11, 2.8), (11, 13.2)),
        line((1.8, 8), (5, 8)), line((11, 8), (14.2, 8)),
    )),
    ("package", ink(closed((1.8, 2.8), (14.2, 2.8), (14.2, 6), (1.8, 6)), line((3, 6), (3, 13.4), (13, 13.4), (13, 6)), line((6.4, 9), (9.6, 9)))),
    ("clipboard", clipboard()),
    ("link", link()),
    ("together", ink(ring(6, 5.4, 2.6), line(*arc(6, 14.2, 4.6, 180, 360))).union(star(12.6, 4.6, 3.2))),
    ("chat", ink(closed((1.8, 2.8), (14.2, 2.8), (14.2, 11), (8, 11), (4.8, 14), (4.8, 11), (1.8, 11)))),
]


def main(path):
    font = TTFont(path)
    em = font["head"].unitsPerEm
    unit = em * SIZE / 16
    width = round(em * SIZE)
    order = font.getGlyphOrder()
    for i, (name, shape) in enumerate(SIGNS):
        glyph = f"hubba.{name}"
        if glyph not in order:
            order.append(glyph)
        pen = TTGlyphPen(None)
        for part in getattr(shape, "geoms", [shape]):
            part = orient(part.simplify(0.02), -1)
            for edge in [part.exterior, *part.interiors]:
                # y turns over, and with it which way round an edge goes.
                spots = [(round(x * unit), round((8 - y) * unit + MIDDLE * em)) for x, y in edge.coords[:-1]]
                spots.reverse()
                pen.moveTo(spots[0])
                for spot in spots[1:]:
                    pen.lineTo(spot)
                pen.closePath()
        font["glyf"][glyph] = pen.glyph()
        font["glyf"][glyph].recalcBounds(font["glyf"])
        font["hmtx"][glyph] = (width, font["glyf"][glyph].xMin)
        for table in font["cmap"].tables:
            table.cmap[0xE000 + i] = glyph
    font.setGlyphOrder(order)
    font.save(path)


main(sys.argv[1])
