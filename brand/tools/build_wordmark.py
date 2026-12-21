"""Duyarga brand kit — final wordmark (C) masters as filled outlines (font-independent).

Run:  python brand/tools/build_wordmark.py
Writes brand/final/svg/duyarga-wordmark-{black,white,mono,brand,brand-reversed}.svg
Geometry lives in duyarga_geometry.py (shared with build_svgs.py).
"""
import os
from duyarga_geometry import wordmark_markup

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "final", "svg"))

def svg(letters, bulb, comment):
    return "\n".join([
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 832 256" width="832" height="256" role="img" aria-label="Duyarga">',
        '  <!-- %s -->' % comment,
        '  <!-- Filled outlines: no stroke, no <text>, no font dependency. Same letterforms as concept-c-duyarga-v3.svg. -->',
        wordmark_markup(letters, bulb),
        '</svg>', ''])

FILES = {
    "duyarga-wordmark-black.svg": svg("#000000", "#000000", "Duyarga wordmark — BLACK master (single colour #000000)."),
    "duyarga-wordmark-white.svg": svg("#FFFFFF", "#FFFFFF", "Duyarga wordmark — WHITE master (single colour #FFFFFF, for dark surfaces)."),
    "duyarga-wordmark-mono.svg": svg("#0E1F26", "#0E1F26", "Duyarga wordmark — brand mono (Mürekkep #0E1F26; sensing bulb same ink)."),
    "duyarga-wordmark-brand.svg": svg("#0E1F26", "#CC641C", "Duyarga wordmark — COLOUR on light: letters Mürekkep #0E1F26, sensing bulb Kehribar #CC641C."),
    "duyarga-wordmark-brand-reversed.svg": svg("#F6F4EF", "#F4B45F", "Duyarga wordmark — COLOUR on dark: letters Kâğıt #F6F4EF, sensing bulb Kehribar 300 #F4B45F."),
}

if __name__ == "__main__":
    os.makedirs(ROOT, exist_ok=True)
    for name, content in FILES.items():
        with open(os.path.join(ROOT, name), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(content)
        print("wrote", name, len(content), "bytes")
