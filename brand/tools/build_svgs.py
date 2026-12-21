"""Duyarga brand kit — symbol, lockup, app-icon and tray masters (SVG). Stdlib only.

Run:  python brand/tools/build_svgs.py     (run build_wordmark.py too, or use build_all)
Writes brand/final/svg/*.svg
"""
import os
from duyarga_geometry import symbol_markup, wordmark_markup

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "final", "svg"))

INK = "#0E1F26"; INK_800 = "#16303A"; PAPER = "#F6F4EF"; WHITE = "#FFFFFF"; BLACK = "#000000"
AMBER = "#CC641C"; AMBER_300 = "#F4B45F"

# variant table: (name suffix, body colour, dot colour, symbol cut)
VARIANTS = [
    ("black",          BLACK, BLACK,     "std"),
    ("white",          WHITE, WHITE,     "reversed"),
    ("mono",           INK,   INK,       "std"),
    ("brand",          INK,   AMBER,     "std"),
    ("brand-reversed", PAPER, AMBER_300, "reversed"),
]

def wrap(viewbox, title, body, w=None, h=None, label="Duyarga"):
    wv, hv = viewbox.split()[2], viewbox.split()[3]
    dims = ' width="%s" height="%s"' % (w or wv, h or hv)
    return "\n".join([
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="%s"%s role="img" aria-label="%s">' % (viewbox, dims, label),
        '  <!-- %s -->' % title,
        body,
        '</svg>', ''])

FILES = {}

# ---- symbol only -----------------------------------------------------------
for suffix, body, dot, cut in VARIANTS:
    FILES["duyarga-symbol-%s.svg" % suffix] = wrap(
        "0 0 256 256",
        "Duyarga symbol (A — Odak), %s. cut=%s, body %s, core dot %s." % (suffix, cut, body, dot),
        symbol_markup(cut, body, dot, indent="  "),
        label="Duyarga simgesi")

FILES["duyarga-symbol-small.svg"] = wrap(
    "0 0 256 256",
    "Duyarga symbol (A — Odak) — 16–24 px SMALL cut, single colour #000000: ring stroke 30 (was 34), core dot r 23 (was 18), gap to ring 23 (was 24). Use at <= 24 px.",
    symbol_markup("small", BLACK, BLACK, indent="  "),
    label="Duyarga simgesi (küçük boy)")

FILES["duyarga-symbol-small-brand.svg"] = wrap(
    "0 0 256 256",
    "Duyarga symbol (A — Odak) — 16–24 px SMALL cut in colour: Mürekkep body + Kehribar core dot (same geometry as duyarga-symbol-small.svg).",
    symbol_markup("small", INK, AMBER, indent="  "),
    label="Duyarga simgesi (küçük boy)")

# ---- lockups ---------------------------------------------------------------
def lockup_horizontal(suffix, body, dot, cut):
    # symbol glyph height 128 units (84% of ascender = 123% of x-height), sitting on the baseline;
    # gap 44 units between the symbol stem and the "d" bowl; total 1004 x 256.
    sym = '  <g transform="translate(-19.79,-18.63) scale(0.8421)">\n%s\n  </g>' % symbol_markup(cut, body, dot, indent="    ")
    wm = '  <g transform="translate(172,0)">\n%s\n  </g>' % wordmark_markup(body, dot, indent="    ")
    return wrap("0 0 1004 256",
                "Duyarga horizontal lockup, %s. Symbol = A (cut=%s) at 128 units (84%% of ascender height, on baseline); wordmark = C; gap 44 units." % (suffix, cut),
                sym + "\n" + wm, label="Duyarga")

def lockup_stacked(suffix, body, dot, cut):
    sym = '  <g transform="translate(197.79,-51.98) scale(1.111)">\n%s\n  </g>' % symbol_markup(cut, body, dot, indent="    ")
    wm = '  <g transform="translate(40.5,229) scale(0.72)">\n%s\n  </g>' % wordmark_markup(body, dot, indent="    ")
    return wrap("0 0 680 430",
                "Duyarga stacked lockup, %s. Symbol = A (cut=%s, scale 1.111) above wordmark = C (scale 0.72); gap 44 units." % (suffix, cut),
                sym + "\n" + wm, label="Duyarga")

for suffix, body, dot, cut in VARIANTS:
    FILES["duyarga-lockup-horizontal-%s.svg" % suffix] = lockup_horizontal(suffix, body, dot, cut)
    FILES["duyarga-lockup-stacked-%s.svg" % suffix] = lockup_stacked(suffix, body, dot, cut)

# ---- app icon / tile masters ----------------------------------------------
def tile(body, dot, cut, transform, size=512, radius=112, bg=INK, label="Duyarga uygulama simgesi"):
    rect = ('<rect width="%d" height="%d" rx="%d" fill="%s"/>' % (size, size, radius, bg)) if radius else \
           ('<rect width="%d" height="%d" fill="%s"/>' % (size, size, bg))
    g = '  <g transform="%s">\n%s\n  </g>' % (transform, symbol_markup(cut, body, dot, indent="    "))
    return rect + "\n" + g

FILES["duyarga-icon-square.svg"] = wrap("0 0 512 512",
    "App icon / PWA 192-512 master: rounded tile r 112 (21.9%%), Mürekkep bg, std symbol at scale 2.105 (glyph 320 wide = 62.5%%), Kâğıt body + Kehribar 300 core dot.",
    tile(PAPER, AMBER_300, "std", "translate(256,256) scale(2.105) translate(-128,-148.5)"),
    label="Duyarga uygulama simgesi")

FILES["duyarga-icon-square-mono.svg"] = wrap("0 0 512 512",
    "App icon mono: rounded tile, Mürekkep bg, single Kâğıt mark (core dot same colour).",
    tile(PAPER, PAPER, "std", "translate(256,256) scale(2.105) translate(-128,-148.5)"),
    label="Duyarga uygulama simgesi (tek renk)")

FILES["duyarga-icon-square-black.svg"] = wrap("0 0 512 512",
    "App icon BLACK master: black tile, white mark (core dot same white).",
    tile(WHITE, WHITE, "std", "translate(256,256) scale(2.105) translate(-128,-148.5)", bg=BLACK),
    label="Duyarga uygulama simgesi (siyah)")

FILES["duyarga-icon-small.svg"] = wrap("0 0 256 256",
    "Favicon tile master for 16-48 px: rounded tile r 58 (22.7%), small-cut symbol at scale 1.25 (glyph 190 wide = 74% of tile): ring stroke ~2.9 px at 16 px, core dot ~4.5 px, gap ~1.8 px.",
    tile(PAPER, AMBER_300, "small", "translate(128,128) scale(1.25) translate(-128,-148.5)", size=256, radius=58),
    label="Duyarga favicon")

FILES["duyarga-icon-maskable.svg"] = wrap("0 0 512 512",
    "PWA maskable 512 master: full-bleed Mürekkep, symbol bbox 280 wide (54.7%), inscribed circle radius 198.7 < safe-zone 204.8 (80% of 512).",
    tile(PAPER, AMBER_300, "std", "translate(256,256) scale(1.842) translate(-128,-148.5)", size=512, radius=0),
    label="Duyarga")

FILES["duyarga-icon-apple-touch.svg"] = wrap("0 0 180 180",
    "apple-touch-icon master: opaque full-bleed square (no rounding, iOS rounds), symbol bbox 112 wide (62.2%).",
    tile(PAPER, AMBER_300, "std", "translate(90,90) scale(0.7368) translate(-128,-148.5)", size=180, radius=0),
    label="Duyarga")

FILES["duyarga-tray-template.svg"] = wrap("0 0 256 256",
    "Menu-bar / system-tray TEMPLATE master: pure #000000 + alpha, small cut scaled 1.579 so the glyph fills 240 of 256 units (15 of 16 px). Use as template image (macOS: name *Template); OS inverts colour.",
    '  <g transform="translate(128,128) scale(1.579) translate(-128,-148.5)">\n%s\n  </g>' % symbol_markup("small", BLACK, BLACK, indent="    "),
    label="Duyarga")

if __name__ == "__main__":
    os.makedirs(ROOT, exist_ok=True)
    for name in sorted(FILES):
        with open(os.path.join(ROOT, name), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(FILES[name])
        print("wrote", name, len(FILES[name]), "bytes")
