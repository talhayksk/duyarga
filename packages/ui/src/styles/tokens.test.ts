/**
 * Design-system foundation guard (#37 FE): token consolidation, contrast
 * thresholds, bundled fonts and global a11y rules. Static checks only - no
 * browser needed; real rendering/measurement is verified by QA.
 */
/// <reference types="node" />
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

function resolveUi(relative: string): string {
  const candidates = [
    resolve(process.cwd(), relative),
    resolve(process.cwd(), 'packages/ui', relative),
  ];
  const found = candidates.find((candidate) => existsSync(candidate));
  if (found === undefined) throw new Error(`${relative} not found from ${process.cwd()}`);
  return found;
}

function read(relative: string): string {
  return readFileSync(resolveUi(relative), 'utf8');
}

const tokensCss = read('src/styles/tokens.css');
const globalCss = read('src/styles/global.css');
const fontsCss = read('src/styles/fonts.css');
const componentsCss = read('src/components/components.module.css');
const screensCss = read('src/screens/screens.module.css');
const dScreensCss = read('src/screens/d/d.module.css');
const indexHtml = read('index.html');

const uiCssFiles: Array<[string, string]> = [
  ['global.css', globalCss],
  ['fonts.css', fontsCss],
  ['components.module.css', componentsCss],
  ['screens.module.css', screensCss],
  ['d.module.css', dScreensCss],
];

function parseTokens(css: string): Map<string, string> {
  const map = new Map<string, string>();
  for (const match of css.matchAll(/(?:^|\n)\s*(--[a-z0-9-]+)\s*:\s*([^;]+);/g)) {
    map.set(match[1]!, match[2]!.trim());
  }
  return map;
}

const tokens = parseTokens(tokensCss);

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace('#', '');
  const full =
    clean.length === 3
      ? clean
          .split('')
          .map((ch) => ch + ch)
          .join('')
      : clean;
  return [
    parseInt(full.slice(0, 2), 16),
    parseInt(full.slice(2, 4), 16),
    parseInt(full.slice(4, 6), 16),
  ];
}

function luminance(hex: string): number {
  const channels = hexToRgb(hex).map((value) => {
    const s = value / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0]! + 0.7152 * channels[1]! + 0.0722 * channels[2]!;
}

function contrast(foreground: string, background: string): number {
  const a = luminance(foreground);
  const b = luminance(background);
  const lighter = Math.max(a, b);
  const darker = Math.min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

function color(name: string): string {
  let raw = tokens.get(name);
  if (raw === undefined) throw new Error(`token ${name} missing`);
  for (let depth = 0; raw.startsWith('var(') && depth < 5; depth += 1) {
    const referenced = raw.replace(/^var\(/, '').replace(/\)$/, '').trim();
    raw = tokens.get(referenced);
    if (raw === undefined) throw new Error(`token ${name} alias missing`);
  }
  if (!raw.startsWith('#')) throw new Error(`token ${name} is not a hex colour: ${raw}`);
  return raw;
}

describe('design tokens (#37, VS-06)', () => {
  it('defines the consolidated semantic, dark-surface, overlay, type, shape and layer tokens', () => {
    for (const name of [
      '--color-text',
      '--color-text-secondary',
      '--color-text-on-dark',
      '--color-text-secondary-on-dark',
      '--color-surface',
      '--color-surface-muted',
      '--color-canvas',
      '--color-link',
      '--color-link-on-dark',
      '--color-focus',
      '--color-focus-on-dark',
      '--color-scrim',
      '--color-diff-add-bg',
      '--color-diff-del-bg',
      '--weight-medium',
      '--weight-semibold',
      '--leading-tight',
      '--leading-body',
      '--leading-code',
      '--measure',
      '--radius-pill',
      '--border-hairline',
      '--border-strong',
      '--border-accent',
      '--border-error',
      '--shadow-card',
      '--shadow-panel',
      '--shadow-modal',
      '--z-bulk',
      '--z-topbar',
      '--z-drawer',
      '--z-menu',
      '--z-modal',
      '--sticky-topbar',
      '--duration-fast',
      '--duration-progress',
    ]) {
      expect(tokens.has(name), name).toBe(true);
    }

    // Brand hex values are unchanged.
    expect(color('--color-ink')).toBe('#0e1f26');
    expect(color('--color-amber')).toBe('#cc641c');
    expect(color('--color-paper')).toBe('#f6f4ef');
    expect(color('--color-border')).toBe('#74868e');
    expect(color('--color-diff-add-bg')).toBe('#e6f0e4');
    expect(color('--color-diff-del-bg')).toBe('#f5e7e2');

    // Dead token removed; brand accent stays reserved (never small text).
    expect(tokens.has('--color-amber-200')).toBe(false);
    expect(
      [...uiCssFiles.map(([, css]) => css), tokensCss].join('\n').match(/var\(--color-amber\)/g),
    ).toBeNull();

    // Stacking scale order: bulk (30) > topbar (20) > modal (70) ... and topbar < modal.
    expect(tokens.get('--z-bulk')).toBe('30');
    expect(tokens.get('--z-topbar')).toBe('20');
    expect(tokens.get('--z-drawer')).toBe('50');
    expect(tokens.get('--z-menu')).toBe('60');
    expect(tokens.get('--z-modal')).toBe('70');
    expect(Number(tokens.get('--z-bulk'))).toBeGreaterThan(Number(tokens.get('--z-topbar')));
    expect(Number(tokens.get('--z-modal'))).toBeGreaterThan(Number(tokens.get('--z-menu')));

    // --sticky-topbar is a topbar-height sized value (QA re-measures at 320 px).
    expect(tokens.get('--sticky-topbar')).toMatch(/^\d+px$/);
    const sticky = Number(tokens.get('--sticky-topbar')!.replace('px', ''));
    expect(sticky).toBeGreaterThanOrEqual(44);
    expect(sticky).toBeLessThanOrEqual(60);
  });

  it('UI CSS outside tokens.css has no raw hex, rgb or rgba colours', () => {
    for (const [name, css] of uiCssFiles) {
      const stripped = css.replace(/\/\*[\s\S]*?\*\//g, '');
      const raw = stripped.match(/#[0-9a-fA-F]{3,8}\b|rgba?\(/g) ?? [];
      expect(raw, `${name} raw colours`).toEqual([]);
    }
  });

  it('every var(--token) is defined and no defined token is dead (allowlist: --color-amber)', () => {
    const allCss = [tokensCss, ...uiCssFiles.map(([, css]) => css)].join('\n');
    for (const match of allCss.matchAll(/var\((--[a-z0-9-]+)\)/g)) {
      expect(tokens.has(match[1]!), `undefined token ${match[1]}`).toBe(true);
    }

    const allowDead = new Set(['--color-amber']);
    const usage = [...allCss.matchAll(/var\((--[a-z0-9-]+)\)/g)].map((m) => m[1]!);
    for (const name of tokens.keys()) {
      if (allowDead.has(name)) continue;
      // A token referenced by another token alias counts as used; every token
      // here must be referenced at least once somewhere in the design system.
      expect(usage.includes(name), `dead token ${name}`).toBe(true);
    }
  });

  it('token migration removed legacy literals (hard-coded diff/shadow/focus fallback, 700, 999px)', () => {
    const strippedScreens = screensCss.replace(/\/\*[\s\S]*?\*\//g, '');
    const strippedComponents = componentsCss.replace(/\/\*[\s\S]*?\*\//g, '');
    expect(strippedScreens).not.toMatch(/font-weight:\s*700/);
    expect(strippedComponents).not.toMatch(/font-weight:\s*700/);
    expect(strippedScreens).not.toContain('999px');
    expect(strippedScreens).not.toContain('#b45309');
    expect(strippedComponents).not.toContain('#b45309');
    // Diff rows use tokens, never raw tones.
    expect(strippedScreens).toContain('background: var(--color-diff-add-bg)');
    expect(strippedScreens).toContain('background: var(--color-diff-del-bg)');
  });
});

describe('contrast thresholds (WCAG 2.1, §4)', () => {
  const textPairs: Array<[string, string, string, number]> = [
    ['ink on paper', '--color-ink', '--color-paper', 15.37],
    ['ink on white', '--color-ink', '--color-white', 16.9],
    ['steel on paper', '--color-steel', '--color-paper', 5.62],
    ['steel on white', '--color-steel', '--color-white', 6.18],
    ['amber-700 on paper', '--color-amber-700', '--color-paper', 5.0],
    ['amber-700 on white', '--color-amber-700', '--color-white', 5.5],
    ['amber-300 on ink (links/focus on dark)', '--color-amber-300', '--color-ink', 9.29],
    ['paper on ink', '--color-paper', '--color-ink', 15.37],
    ['paper on ink-800', '--color-paper', '--color-ink-800', 12.59],
    ['steel-300 on ink', '--color-steel-300', '--color-ink', 8.35],
  ];

  it.each(textPairs)('%s meets the 4.5:1 text threshold', (_label, fg, bg, threshold) => {
    const ratio = contrast(color(fg), color(bg));
    expect(ratio).toBeGreaterThanOrEqual(4.5);
    expect(ratio).toBeGreaterThanOrEqual(threshold - 0.02);
  });

  const uiPairs: Array<[string, string, string, number]> = [
    ['border on white', '--color-border', '--color-white', 3.79],
    ['border on paper', '--color-border', '--color-paper', 3.45],
    ['focus on paper', '--color-focus', '--color-paper', 5.0],
    ['focus-on-dark on ink', '--color-focus-on-dark', '--color-ink', 9.29],
  ];

  it.each(uiPairs)('%s meets the 3:1 UI/contrast threshold', (_label, fg, bg, threshold) => {
    const ratio = contrast(color(fg), color(bg));
    expect(ratio).toBeGreaterThanOrEqual(3.0);
    expect(ratio).toBeGreaterThanOrEqual(threshold - 0.02);
  });

  it('diff row tones stay readable with ink text (>= 13.9:1)', () => {
    expect(contrast(color('--color-ink'), color('--color-diff-add-bg'))).toBeGreaterThanOrEqual(
      13.9,
    );
    expect(contrast(color('--color-ink'), color('--color-diff-del-bg'))).toBeGreaterThanOrEqual(
      13.9,
    );
    expect(contrast(color('--color-steel'), color('--color-diff-add-bg'))).toBeGreaterThanOrEqual(
      4.5,
    );
    expect(contrast(color('--color-steel'), color('--color-diff-del-bg'))).toBeGreaterThanOrEqual(
      4.5,
    );
  });
});

describe('bundled brand typography (#37, VS-03)', () => {
  it('declares Inter 400/500/600 and JetBrains Mono 400/500 from self-hosted woff2 files with OFL licences', () => {
    const faces = [...fontsCss.matchAll(/@font-face\s*\{([^}]*)\}/g)].map((m) => m[1]!);
    expect(faces.length).toBe(10);

    const declared = new Map<string, Set<string>>();
    for (const face of faces) {
      expect(face).toMatch(/font-display:\s*swap/);
      const family = /font-family:\s*'([^']+)'/.exec(face)?.[1];
      const weight = /font-weight:\s*(\d+)/.exec(face)?.[1];
      const file = /url\('\.\.\/assets\/fonts\/([^']+\.woff2)'\)/.exec(face)?.[1];
      expect(family).toBeTruthy();
      expect(weight).toBeTruthy();
      expect(file, 'woff2 url').toBeTruthy();
      expect(face).toMatch(/unicode-range:/);
      expect(existsSync(resolveUi(`src/assets/fonts/${file}`))).toBe(true);
      const key = `${family} ${weight}`;
      if (!declared.has(key)) declared.set(key, new Set());
      declared.get(key)!.add(file!.includes('latin-ext') ? 'ext' : 'latin');
    }

    for (const [key, subsets] of [
      ['Inter 400', ['latin', 'ext']],
      ['Inter 500', ['latin', 'ext']],
      ['Inter 600', ['latin', 'ext']],
      ['JetBrains Mono 400', ['latin', 'ext']],
      ['JetBrains Mono 500', ['latin', 'ext']],
    ] as const) {
      expect(declared.has(key), key).toBe(true);
      expect([...declared.get(key)!].sort()).toEqual([...subsets].sort());
    }

    const interLicense = read('src/assets/fonts/LICENSE-Inter.txt').toUpperCase();
    const monoLicense = read('src/assets/fonts/LICENSE-JetBrainsMono.txt').toUpperCase();
    expect(interLicense).toContain('SIL OPEN FONT LICENSE');
    expect(monoLicense).toContain('SIL OPEN FONT LICENSE');
  });

  it('global.css imports the font stylesheet and index.html preloads bundled fonts + app identity', () => {
    expect(globalCss).toContain("@import './fonts.css'");
    expect(indexHtml).toContain('name="theme-color" content="#0E1F26"');
    expect(indexHtml).toMatch(/<link[^>]+rel="icon"[^>]+favicon\.ico/);
    expect(indexHtml).toMatch(/rel="preload"[\s\S]*?\.woff2/);
    for (const icon of ['favicon.ico', 'favicon-16.png', 'favicon-32.png', 'apple-touch-icon.png']) {
      expect(existsSync(resolveUi(`public/${icon}`)), icon).toBe(true);
    }
  });
});

describe('focus, motion and forced colours rules (#37, VS-05/VS-09/VS-13/VS-21)', () => {
  it('kills the focus ring on programmatic [tabindex=-1] targets while keeping interactive rings', () => {
    expect(globalCss).toMatch(/\[tabindex='-1'\]:focus-visible\s*\{\s*outline:\s*none;/);
    expect(globalCss).toMatch(/:focus-visible\s*\{[\s\S]*?outline:\s*var\(--focus-ring-width\) solid var\(--color-focus\)/);
    // Focus overrides are not duplicated across modules anymore.
    expect(screensCss).not.toMatch(/\.(reportTocLink|testResultButton|pkgRowButton|gitExternalLink):focus-visible/);
    expect(screensCss).not.toMatch(/\.navLink:focus-visible/);
    expect(componentsCss).not.toMatch(/\.kbBannerActions\s*:focus-visible/);
  });

  it('includes hover/active states, disabled/invalid fields and forced-colors blocks', () => {
    expect(globalCss).toContain('a:hover');
    expect(globalCss).toMatch(/@media \(forced-colors: active\)/);
    expect(globalCss).toContain('@media (prefers-reduced-motion: reduce)');
    expect(screensCss).toMatch(/@media \(forced-colors: active\)/);
    expect(componentsCss).toContain('.btnDanger:disabled');
    expect(componentsCss).toContain('.btnLink:disabled');
    expect(componentsCss).toMatch(/\.input:disabled[\s\S]*?border-style:\s*dashed/);
    expect(componentsCss).toContain(".input[aria-invalid='true']");
    expect(componentsCss).toContain('.btnPrimary:active:not(:disabled)');
    expect(componentsCss).toContain('var(--duration-fast)');
  });

  it('dark-surface links and focus use the on-dark tokens (VS-01)', () => {
    expect(screensCss).toMatch(/\.sidebar\s+:focus-visible\s*\{\s*outline-color:\s*var\(--color-focus-on-dark\)/);
    expect(screensCss).toMatch(/\.menuClose\s*\{\s*color:\s*var\(--color-link-on-dark\)/);
    expect(componentsCss).toMatch(/\.kbBanner\s+:focus-visible\s*\{\s*outline-color:\s*var\(--color-focus-on-dark\)/);
    expect(componentsCss).toMatch(/\.kbBanner \.btnLink\s*\{\s*color:\s*var\(--color-link-on-dark\)/);
    expect(screensCss).toMatch(/\.changeLink\s*\{[\s\S]*?color:\s*var\(--color-link-on-dark\)/);
  });
});
