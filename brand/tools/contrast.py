"""Duyarga brand kit — colour contrast + palette checks (Python stdlib only).

Run:  python brand/tools/contrast.py
Outputs WCAG 2.x contrast ratios for the final brand palette on light and dark
UI surfaces, naive CMYK approximations, and a rough deuteranopia simulation.
Not a substitute for a colour-managed proof or a professional accessibility audit.
"""
import sys

def hex_to_rgb(h):
    h = h.strip().lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))

def _lin(c):
    c = c / 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

def luminance(h):
    r, g, b = hex_to_rgb(h)
    return 0.2126 * _lin(r) + 0.7152 * _lin(g) + 0.0722 * _lin(b)

def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)

def cmyk_naive(h):
    r, g, b = [v / 255.0 for v in hex_to_rgb(h)]
    k = 1 - max(r, g, b)
    if k >= 1:
        return (0, 0, 0, 100)
    c = (1 - r - k) / (1 - k)
    m = (1 - g - k) / (1 - k)
    y = (1 - b - k) / (1 - k)
    return tuple(round(v * 100) for v in (c, m, y, k))

def rgb_str(h):
    return "rgb(%d, %d, %d)" % hex_to_rgb(h)

# --- final palette (tokens) -------------------------------------------------
P = {
    "ink":         "#0E1F26",   # Mürekkep 900 — primary brand colour / dark UI surface
    "ink_800":     "#16303A",   # Mürekkep 800 — raised dark surface
    "ink_700":     "#1E4150",   # Mürekkep 700 — dark hover / decorative hairline (not a boundary)
    "petrol_600":  "#155263",   # Petrol 600 — secondary dark brand tone (large fills only)
    "amber":       "#CC641C",   # Kehribar 600 — core dot / graphic accent on light
    "amber_700":   "#A8500F",   # Kehribar 700 — link, small text & focus on light
    "amber_300":   "#F4B45F",   # Kehribar 300 — accent & focus on dark
    "amber_200":   "#F8CF96",   # Kehribar 200 — soft accent on dark
    "paper":       "#F6F4EF",   # Kâğıt — light UI surface
    "white":       "#FFFFFF",
    "mist":        "#E9EEEF",   # light subtle fill
    "hairline":    "#DAD5CA",   # decorative hairline on light (NOT a boundary)
    "border":      "#74868E",   # UI boundary / input border (light surfaces)
    "slate_600":   "#52646C",   # secondary text on light
    "slate_300":   "#A9B9BF",   # secondary text on dark
    "black":       "#000000",
}

pairs = [
    ("ink", "paper"), ("ink", "white"), ("slate_600", "paper"), ("slate_600", "white"),
    ("amber_700", "paper"), ("amber_700", "white"), ("amber", "paper"), ("amber", "white"),
    ("ink", "mist"), ("slate_600", "mist"),
    ("paper", "ink"), ("white", "ink"), ("paper", "ink_800"), ("slate_300", "ink"), ("slate_300", "ink_800"),
    ("amber_300", "ink"), ("amber_300", "ink_800"), ("amber_200", "ink"), ("amber", "ink"),
    ("ink", "amber_300"), ("ink", "amber"), ("black", "white"), ("white", "black"),
    ("border", "paper"), ("border", "white"), ("border", "mist"), ("border", "ink"), ("border", "ink_800"),
    ("petrol_600", "paper"), ("hairline", "paper"), ("ink_700", "ink"),
]

print("== FINAL tokens ==")
for k, v in P.items():
    print("%-11s %s  %-18s approx CMYK %s" % (k, v, rgb_str(v), cmyk_naive(v)))

print("\n== WCAG 2.x contrast ratios (computed, sRGB, no dithering) ==")
for a, b in pairs:
    r = contrast(P[a], P[b])
    if r >= 7: tag = "AAA text"
    elif r >= 4.5: tag = "AA text"
    elif r >= 3: tag = "AA large/UI (>=3:1)"
    else: tag = "below 3:1"
    print("%-11s on %-11s %5.2f:1  %s" % (a, b, r, tag))

print("\n== grayscale lightness (CIE L* from relative luminance) ==")
order = ["ink", "black", "petrol_600", "slate_600", "amber_700", "amber", "border", "slate_300", "amber_300", "amber_200", "hairline", "mist", "paper", "white"]
for k in order:
    y = luminance(P[k])
    L = 116 * (y ** (1 / 3)) - 16 if y > 0.008856 else 903.3 * y
    print("%-11s L* = %5.1f" % (k, L))

# deuteranopia approximation (Machado et al. 2009, severity 1.0, linear RGB)
M = ((0.367322, 0.860646, -0.227968),
     (0.280085, 0.672501, 0.047413),
     (-0.011820, 0.042940, 0.968881))

def sim(h):
    r, g, b = hex_to_rgb(h)
    lin = [_lin(r), _lin(g), _lin(b)]
    out = []
    for row in M:
        v = sum(row[i] * lin[i] for i in range(3))
        v = max(0.0, min(1.0, v))
        s = 12.92 * v if v <= 0.0031308 else 1.055 * (v ** (1 / 2.4)) - 0.055
        out.append(int(round(s * 255)))
    return "#%02X%02X%02X" % tuple(out)

print("\n== rough deuteranopia simulation (approx matrix; not a certified simulator) ==")
for k in ["ink", "amber", "amber_700", "amber_300", "slate_600", "slate_300", "border"]:
    print("%-11s %s -> deutan ~%s" % (k, P[k], sim(P[k])))
print("deutan ~amber on paper:  %.2f:1" % contrast(sim(P["amber"]), P["paper"]))
print("deutan ~amber on white:  %.2f:1" % contrast(sim(P["amber"]), P["white"]))
print("deutan ~amber_700 paper: %.2f:1" % contrast(sim(P["amber_700"]), P["paper"]))
print("deutan ~amber_300 on ink:%.2f:1" % contrast(sim(P["amber_300"]), P["ink"]))
print("deutan ~ink vs paper:    %.2f:1" % contrast(sim(P["ink"]), P["paper"]))
print("deutan ~ink vs amber:    %.2f:1" % contrast(sim(P["ink"]), sim(P["amber"])))
