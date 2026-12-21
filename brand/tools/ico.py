"""Duyarga brand kit — minimal ICO packer / verifier (Python stdlib only; no PIL, no ImageMagick).

Usage
  python brand/tools/ico.py out.ico in1.png in2.png ...
  python brand/tools/ico.py --verify out.ico

Entries <= 128 px are stored as 32-bit BMP/DIB (BITMAPINFOHEADER + BGRA XOR + 1-bit AND mask);
a 256 px entry is stored as PNG (the standard Windows Vista+ form). PNG inputs must be
8-bit RGBA, non-interlaced (Chrome headless screenshots are).
"""
import struct
import sys
import zlib

PNG_SIG = b"\x89PNG\r\n\x1a\n"

def decode_png_rgba(path):
    data = open(path, "rb").read()
    if data[:8] != PNG_SIG:
        raise ValueError("not a PNG: %s" % path)
    pos = 8
    idat = b""
    w = h = None
    while pos < len(data):
        ln, typ = struct.unpack(">I4s", data[pos:pos + 8])
        chunk = data[pos + 8:pos + 8 + ln]
        pos += 12 + ln
        if typ == b"IHDR":
            w, h, depth, ctype, comp, filt, inter = struct.unpack(">IIBBBBB", chunk)
            if not (depth == 8 and ctype == 6 and comp == 0 and filt == 0 and inter == 0):
                raise ValueError("unsupported PNG format (need 8-bit RGBA, non-interlaced): %s" % path)
        elif typ == b"IDAT":
            idat += chunk
        elif typ == b"IEND":
            break
    raw = zlib.decompress(idat)
    bpp = 4
    stride = w * bpp
    out = bytearray()
    prev = bytearray(stride)
    p = 0
    for _ in range(h):
        ft = raw[p]; p += 1
        line = bytearray(raw[p:p + stride]); p += stride
        if ft == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif ft == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif ft == 3:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif ft == 4:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                pa = abs(b - c); pb = abs(a - c); pc = abs(a + b - 2 * c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 0xFF
        elif ft != 0:
            raise ValueError("bad PNG filter %d" % ft)
        out += line
        prev = line
    return w, h, bytes(out)

def bmp_dib(rgba, w, h):
    hdr = struct.pack("<IiiHHIIiiII", 40, w, h * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    xor = bytearray()
    for y in range(h - 1, -1, -1):
        base = y * w * 4
        for x in range(w):
            r, g, b, a = rgba[base + x * 4: base + x * 4 + 4]
            xor += bytes((b, g, r, a))
    and_stride = ((w + 31) // 32) * 4
    andm = bytearray()
    for y in range(h - 1, -1, -1):
        row = bytearray(and_stride)
        base = y * w * 4
        for x in range(w):
            if rgba[base + x * 4 + 3] < 128:
                row[x // 8] |= 0x80 >> (x % 8)
        andm += row
    return hdr + bytes(xor) + bytes(andm)

def pack(out_path, png_paths):
    entries = []
    for p in png_paths:
        w, h, rgba = decode_png_rgba(p)
        if w != h or w > 256:
            raise ValueError("icon must be square and <= 256 px: %s (%dx%d)" % (p, w, h))
        if w == 256:
            blob = open(p, "rb").read()
            kind = "PNG"
        else:
            blob = bmp_dib(rgba, w, h)
            kind = "BMP"
        entries.append((w, h, kind, blob))
    entries.sort(key=lambda e: e[0])
    n = len(entries)
    offset = 6 + 16 * n
    out = bytearray(struct.pack("<HHH", 0, 1, n))
    for w, h, kind, blob in entries:
        out += struct.pack("<BBBBHHII", 0 if w == 256 else w, 0 if h == 256 else h, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
    for w, h, kind, blob in entries:
        out += blob
    with open(out_path, "wb") as fh:
        fh.write(out)
    return [(w, h, kind, len(blob)) for w, h, kind, blob in entries]

def verify(path, expect=None):
    data = open(path, "rb").read()
    reserved, typ, count = struct.unpack("<HHH", data[:6])
    assert reserved == 0 and typ == 1, "bad ICONDIR"
    print("%s: %d bytes, type=%d, entries=%d" % (path, len(data), typ, count))
    seen = []
    for i in range(count):
        w, h, cc, res, planes, bits, size, off = struct.unpack("<BBBBHHII", data[6 + 16 * i:22 + 16 * i])
        w = w or 256; h = h or 256
        blob = data[off:off + size]
        if blob[:8] == PNG_SIG:
            pw, ph = struct.unpack(">II", blob[16:24])
            kind = "PNG %dx%d" % (pw, ph)
            ok = (pw == w and ph == h)
        else:
            hs, bw, bh2, pl, bc, comp = struct.unpack("<IiiHHI", blob[:20])
            kind = "BMP %dx%d (biHeight=%d, %d-bit, compression=%d)" % (bw, bh2 // 2, bh2, bc, comp)
            ok = (hs == 40 and bw == w and bh2 == 2 * h and bc == 32 and comp == 0)
        seen.append((w, h))
        print("  entry %d: %3dx%-3d  %6d B  offset %6d  %s  %s" % (i + 1, w, h, size, off, kind, "OK" if ok else "MISMATCH"))
        assert ok
    assert data[6 + 16 * count:][:0] == b""
    if expect is not None:
        assert sorted(seen) == sorted(expect), "entries %s != expected %s" % (seen, expect)
        print("  entries as expected:", ", ".join("%dx%d" % s for s in sorted(seen)))
    return seen

if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "--verify":
        verify(sys.argv[2])
    elif len(sys.argv) >= 3:
        res = pack(sys.argv[1], sys.argv[2:])
        print("wrote %s with %d entries: %s" % (sys.argv[1], len(res), ", ".join("%dx%d %s" % (w, h, k) for w, h, k, _ in res)))
        verify(sys.argv[1])
    else:
        print(__doc__)
