from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
import sys
fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder([".notdef", "A"])
fb.setupCharacterMap({ord("A"): "A"})
def square(full):
    p = TTGlyphPen(None)
    if full:
        p.moveTo((0, -200)); p.lineTo((0, 800)); p.lineTo((1000, 800)); p.lineTo((1000, -200)); p.closePath()
    return p.glyph()
fb.setupGlyf({".notdef": square(False), "A": square(True)})
fb.setupHorizontalMetrics({".notdef": (500, 0), "A": (1000, 0)})
fb.setupHorizontalHeader(ascent=800, descent=-200)
fb.setupNameTable({"familyName": "BoxFont", "styleName": "Regular"})
fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
fb.setupPost()
for flavor, out in [("woff2", "box.woff2"), ("woff", "box.woff")]:
    fb.font.flavor = flavor
    fb.save(out)
