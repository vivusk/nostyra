"""Makes assets/fonts/NotoSansJP-Letters.ttf, the Japanese letters of our own PSP core.

    python -I scripts/make-japanese-letters.py <NotoSansJP-Regular.otf> <result.ttf>

Needs fontTools 4.60.1 (in a virtual environment, for example). Where the font comes from is in
assets/fonts/SOURCE.txt. The result has only the letters of JIS X 0208 and what Microsoft's
code page 932 adds to them, coarser outlines made of quadratic curves, and none of the tables
that crates/nostyra-psp/src/letters.rs does not read. The same input always gives the same file.
"""

import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.misc.roundTools import otRound
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

# Units of the outlines in the size of a letter, and how far a curve may be off, in units.
# Letters are drawn with 18 dots.
UNITS = 512
FAR = 1.2


def letters():
    """All codes with two bytes, and the narrow kana. Signs of Latin fonts are elsewhere."""
    codes = set()
    for first in range(0x81, 0xFD):
        for second in range(0x40, 0xFD):
            try:
                text = bytes([first, second]).decode("cp932")
            except UnicodeDecodeError:
                continue
            if len(text) == 1:
                codes.add(ord(text))
    codes.update(range(0xFF61, 0xFFA0))
    # What the same signs are in the table of JIS X 0208 itself.
    codes.update((0x2014, 0x2016, 0x2212, 0x301C, 0x00A2, 0x00A3, 0x00AC))
    # Half of the pairs are for letters that users make themselves.
    return sorted(code for code in codes if not 0xE000 <= code < 0xF900)


def main(source, result):
    old = TTFont(source)
    names, glyph_set, widths = old.getBestCmap(), old.getGlyphSet(), old["hmtx"]
    scale = UNITS / old["head"].unitsPerEm
    codes = [code for code in letters() if code in names]
    missing = [f"{code:04X}" for code in letters() if code not in names]
    order, glyphs, metrics, cmap = [".notdef"], {".notdef": TTGlyphPen(None).glyph()}, {}, {}
    metrics[".notdef"] = (UNITS, 0)
    for code in codes:
        name = names[code]
        cmap[code] = name
        if name in glyphs:
            continue
        pen = TTGlyphPen(None)
        curves = Cu2QuPen(pen, FAR)
        glyph_set[name].draw(TransformPen(curves, (scale, 0, 0, scale, 0, 0)))
        glyph = pen.glyph(round=otRound)
        order.append(name)
        glyphs[name] = glyph
        metrics[name] = (otRound(widths[name][0] * scale), 0)
    font = FontBuilder(UNITS, isTTF=True)
    font.setupGlyphOrder(order)
    font.setupCharacterMap(cmap)
    font.setupGlyf(glyphs)
    glyf = font.font["glyf"]
    font.setupHorizontalMetrics(
        {name: (wide, getattr(glyf[name], "xMin", 0)) for name, (wide, _) in metrics.items()}
    )
    font.setupHorizontalHeader(ascent=otRound(0.88 * UNITS), descent=otRound(-0.12 * UNITS))
    copyright = old["name"].getDebugName(0)
    font.setupNameTable(
        {
            "copyright": copyright,
            "familyName": "Noto Sans JP Letters",
            "styleName": "Regular",
            "licenseDescription": old["name"].getDebugName(13),
            "licenseInfoURL": old["name"].getDebugName(14),
        },
        mac=False,
    )
    font.setupPost(keepGlyphNames=False)
    # Always the same file.
    font.font.recalcTimestamp = False
    font.font["head"].created = old["head"].created
    font.font["head"].modified = old["head"].modified
    # letters.rs reads places of 32 bits.
    font.font["head"].indexToLocFormat = 1
    font.save(result)
    points = sum(len(g.coordinates) for g in glyphs.values() if hasattr(g, "coordinates"))
    print(f"{len(codes)} letters, {points} points, not in the font: {' '.join(missing) or '-'}")
    print(copyright)


if __name__ == "__main__":
    main(*sys.argv[1:])
