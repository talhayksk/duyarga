# Duyarga — brand/final (Faz 7 kiti, v1.0 · 2026-12-21)

Yön: **A — Odak** (simge, uygulama ikonu, favicon, menü çubuğu / tepsi) + **C — Duyarga** (sözcük markası).
Kullanıcı kararı: `.team/memory/decisions/2026-12-21-brand-yonu-a-plus-c.md`. Kılavuz: `guide/brand-guide.pdf` (4 sayfa) · özet: `.team/05-brand.md` §7.

```
brand/final/
├─ svg/        29 SVG master (dolgu yolu; canlı metin / font / gradyan / filtre yok)
│   ├─ duyarga-symbol-{black,white,mono,brand,brand-reversed}.svg    simge A · 256×256
│   ├─ duyarga-symbol-small{,-brand}.svg                             16–24 px küçük kesit
│   ├─ duyarga-wordmark-{black,white,mono,brand,brand-reversed}.svg  sözcük markası C · 832×256 (outline)
│   ├─ duyarga-lockup-horizontal-{black,white,mono,brand,brand-reversed}.svg  1004×256
│   ├─ duyarga-lockup-stacked-{black,white,mono,brand,brand-reversed}.svg     680×430
│   ├─ duyarga-icon-square{,-mono,-black}.svg                        uygulama ikonu / PWA (512)
│   ├─ duyarga-icon-small.svg                                        favicon tile 16–48 px
│   ├─ duyarga-icon-maskable.svg                                     maskable 512 (tam kare, güvenli daire)
│   ├─ duyarga-icon-apple-touch.svg                                  apple-touch 180 (opak kare)
│   └─ duyarga-tray-template.svg                                     menü çubuğu / tepsi template (siyah + alfa)
├─ png/        32 PNG (şeffaf zemin; Chrome headless ile üretildi)
│   ├─ duyarga-symbol-brand-{16,24,32,48,64,128,256,512}.png         16/24 = küçük kesit
│   ├─ duyarga-symbol-brand-reversed-{32,256,512}.png · -black/-white/-mono-512.png · small-black-{16,24}.png
│   ├─ duyarga-wordmark-{brand-1040,brand-520,brand-reversed-520,black-1040,mono-1040,white-1040}.png
│   ├─ duyarga-lockup-horizontal-{black,mono,brand,brand-reversed,white}-1004.png
│   └─ duyarga-lockup-stacked-{black,mono,brand,brand-reversed,white}-680.png
├─ icons/
│   ├─ favicon-16.png · favicon-32.png · favicon-48.png · favicon.ico (16/32/48 BMP)
│   ├─ apple-touch-icon.png (180) · icon-192.png · icon-512.png · icon-maskable-512.png · site.webmanifest
│   ├─ windows/  duyarga.ico (16/24/32 küçük kesit + 48/64/128 BMP + 256 PNG) · duyarga-{16,24,32,48,64,128,256}.png
│   ├─ linux/    duyarga-{16,24,32,48,64,128,256}.png · duyarga.svg (hicolor)
│   └─ tray/     duyarga-tray.ico (16/24/32) · tray-16.png · tray-24.png · tray-32.png
├─ menubar/    duyargaTemplate-{16,18,22}.png (1×) · duyargaTemplate-{32,36,44}.png (2×)  — siyah + alfa, macOS template
└─ guide/      brand-guide.html · brand-guide.png (1400×4000) · brand-guide-p1…p4.png · brand-guide.pdf (4 sayfa)
               presentation.html · presentation.png (1400×1060, temsilî README/terminal/uygulama penceresi/tepsi)
```

Üretim araçları (Python stdlib + headless Chrome): `brand/tools/duyarga_geometry.py`, `build_wordmark.py`, `build_svgs.py`, `ico.py`, `contrast.py`, `exact.html`.
Kontrast sayıları: `python brand/tools/contrast.py`. SVG'ler: `python brand/tools/build_wordmark.py` + `python brand/tools/build_svgs.py`. ICO'lar: `python brand/tools/ico.py <out.ico> <png...>`.

Renkler: Mürekkep `#0E1F26` · Kehribar `#CC641C` (açık zemin noktası) / `#A8500F` (metin, odak) / `#F4B45F` (koyu zemin noktası, odak) · Kâğıt `#F6F4EF` · Kenarlık `#74868E`.

Açık maddeler: marka tescili / alan adı taraması yapılmadı; Pantone/ICC doğrulanmadı; ICO ve template simgeler yalnız yapısal doğrulandı (gerçek OS kabuğunda denenmedi); Inter / JetBrains Mono bu makinede kurulu değil (kılavuz render'ları Segoe UI / Consolas yedeğiyle üretildi).
