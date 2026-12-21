"""Duyarga brand kit — shared geometry (symbol A + wordmark C) as filled paths. Stdlib only.

Coordinate systems
  symbol  : viewBox 0 0 256 256, glyph bbox x 52..204, y 72..225 (optical centre 128,148.5)
  wordmark: viewBox 0 0 832 256, x-height top 66, baseline 170, ascender top 18,
            content x 24..808, y 18..240 (sensing bulb r 16 at 264,222)
"""
import math

# ---------------------------------------------------------------------------
# Symbol "a" (A — Odak)
#   std      : bowl outer R 76 / counter r 42 (stroke 34), stem 34 (x 170..204), core dot r 18
#   reversed : optically thinned for light-on-dark: counter r 45 (stroke 31), stem 31 (x 173..204), dot r 18
#   small    : 16-24 px cut: counter r 46 (stroke 30), stem 30 (x 174..204), core dot r 23
# ---------------------------------------------------------------------------
SYMBOL_CUTS = {
    "std": dict(counter=42, stem_x=170, stem_w=34, dot_r=18),
    "reversed": dict(counter=45, stem_x=173, stem_w=31, dot_r=18),
    "small": dict(counter=46, stem_x=174, stem_w=30, dot_r=23),
}

def symbol_body_path(cut="std"):
    c = SYMBOL_CUTS[cut]
    r = c["counter"]
    return ("M128 73 A76 76 0 1 0 128 225 A76 76 0 1 0 128 73 Z "
            "M128 %s A%d %d 0 1 1 128 %s A%d %d 0 1 1 128 %s Z"
            % (128 - r, r, r, 128 + r, r, r, 128 - r))

def symbol_markup(cut="std", body="#000000", dot=None, indent="  "):
    """Returns SVG elements for the symbol (no <g> wrapper for plain fills)."""
    c = SYMBOL_CUTS[cut]
    if dot is None:
        dot = body
    s = []
    s.append('%s<path fill="%s" fill-rule="evenodd" d="%s"/>' % (indent, body, symbol_body_path(cut)))
    s.append('%s<rect x="%s" y="72" width="%s" height="152" fill="%s"/>' % (indent, c["stem_x"], c["stem_w"], body))
    s.append('%s<circle cx="128" cy="149" r="%s" fill="%s"/>' % (indent, c["dot_r"], dot))
    return "\n".join(s)

# ---------------------------------------------------------------------------
# Wordmark "duyarga" (C — Duyarga) as filled outlines
# ---------------------------------------------------------------------------
def _f(v):
    return ("%.2f" % v).rstrip("0").rstrip(".")

def _ring(cx, cy, ro=52.0, ri=28.0):
    return ("M%s %s A%s %s 0 1 0 %s %s A%s %s 0 1 0 %s %s Z "
            "M%s %s A%s %s 0 1 0 %s %s A%s %s 0 1 0 %s %s Z") % (
        _f(cx - ro), _f(cy), _f(ro), _f(ro), _f(cx + ro), _f(cy), _f(ro), _f(ro), _f(cx - ro), _f(cy),
        _f(cx - ri), _f(cy), _f(ri), _f(ri), _f(cx + ri), _f(cy), _f(ri), _f(ri), _f(cx - ri), _f(cy))

def _rect(x0, y0, x1, y1):
    return "M%s %s H%s V%s H%s Z" % (_f(x0), _f(y0), _f(x1), _f(y1), _f(x0))

def _y_right_arm_outline():
    P0 = (312.0, 66.0); P1 = (289.0, 148.0); C = (285.0, 190.0); P2 = (266.0, 216.0); w = 12.0
    def unit(vx, vy):
        L = math.hypot(vx, vy); return (vx / L, vy / L)
    u_in = unit(P1[0] - P0[0], P1[1] - P0[1])
    u_out = unit(C[0] - P1[0], C[1] - P1[1])
    nA_in = (-u_in[1], u_in[0]); nB_in = (u_in[1], -u_in[0])
    nA_out = (-u_out[1], u_out[0]); nB_out = (u_out[1], -u_out[0])
    def inter(pa, da, pb, db):
        det = da[0] * (-db[1]) - da[1] * (-db[0])
        rx, ry = pb[0] - pa[0], pb[1] - pa[1]
        t = (rx * (-db[1]) - ry * (-db[0])) / det
        return (pa[0] + t * da[0], pa[1] + t * da[1])
    Av = inter((P1[0] + w * nA_in[0], P1[1] + w * nA_in[1]), u_in, (P1[0] + w * nA_out[0], P1[1] + w * nA_out[1]), u_out)
    Bv = inter((P1[0] + w * nB_in[0], P1[1] + w * nB_in[1]), u_in, (P1[0] + w * nB_out[0], P1[1] + w * nB_out[1]), u_out)
    N = 10
    sideA, sideB = [], []
    for i in range(1, N + 1):
        t = i / float(N)
        x = (1 - t) ** 2 * P1[0] + 2 * t * (1 - t) * C[0] + t ** 2 * P2[0]
        y = (1 - t) ** 2 * P1[1] + 2 * t * (1 - t) * C[1] + t ** 2 * P2[1]
        dx = 2 * (1 - t) * (C[0] - P1[0]) + 2 * t * (P2[0] - C[0])
        dy = 2 * (1 - t) * (C[1] - P1[1]) + 2 * t * (P2[1] - C[1])
        ux, uy = unit(dx, dy)
        sideA.append((x - w * uy, y + w * ux))
        sideB.append((x + w * uy, y - w * ux))
    A0 = (P0[0] + w * nA_in[0], P0[1] + w * nA_in[1])
    B0 = (P0[0] + w * nB_in[0], P0[1] + w * nB_in[1])
    pts = [B0, Bv] + sideB + list(reversed(sideA)) + [Av, A0]
    return "M" + " L".join("%s %s" % (_f(x), _f(y)) for x, y in pts) + " Z"

WM_RINGS = " ".join([_ring(76, 118), _ring(402, 118), _ring(626, 118), _ring(756, 118)])
WM_PLAIN = " ".join([
    _rect(104, 18, 128, 170),                                                            # d stem
    _rect(154, 66, 178, 134),                                                            # u left stem
    "M226 134 A36 36 0 0 1 154 134 L178 134 A12 12 0 0 0 202 134 Z",                     # u bottom bowl
    _rect(202, 66, 226, 170),                                                            # u right stem
    "M252.52 69.5 L275.48 62.5 L300.48 144.5 L277.52 151.5 Z",                           # y left arm
    _y_right_arm_outline(),                                                              # y right arm + feeler tail
    _rect(430, 66, 454, 170),                                                            # a stem
    _rect(480, 66, 504, 170),                                                            # r stem
    "M480 106 A40 40 0 0 1 520 66 L520 90 A16 16 0 0 0 504 106 Z",                       # r shoulder
    _rect(520, 66, 548, 90),                                                             # r stub
    _rect(654, 66, 678, 192),                                                            # g stem
    "M678 192 A34 34 0 0 1 644 226 L644 202 A10 10 0 0 0 654 192 Z",                     # g hook
    _rect(614, 202, 644, 226),                                                           # g tail
    _rect(784, 66, 808, 170),                                                            # a stem
])
WM_BULB = (264, 222, 16)

def wordmark_markup(letters="#000000", bulb=None, indent="  "):
    if bulb is None:
        bulb = letters
    s = []
    s.append('%s<g fill="%s">' % (indent, letters))
    s.append('%s  <path fill-rule="evenodd" d="%s"/>' % (indent, WM_RINGS))
    s.append('%s  <path d="%s"/>' % (indent, WM_PLAIN))
    s.append('%s</g>' % indent)
    s.append('%s<circle cx="%s" cy="%s" r="%s" fill="%s"/>' % (indent, WM_BULB[0], WM_BULB[1], WM_BULB[2], bulb))
    return "\n".join(s)
