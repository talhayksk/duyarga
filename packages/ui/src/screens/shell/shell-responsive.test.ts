/**
 * Responsive shell CSS rules (#35, #37): sticky sidebar, 64 px icon rail
 * (768-1199 px), overlay drawer + compact topbar (<768 px), tab strips, sticky
 * bulk bar and 320 px rules. jsdom cannot measure layout, so this reads the
 * stylesheet like the other *-narrow tests; real screenshots stay QA's job.
 */
/// <reference types="node" />
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

interface CssRule {
  selectors: string[];
  declarations: Record<string, string>;
}

function parseDeclarations(body: string): Record<string, string> {
  const declarations: Record<string, string> = {};
  for (const part of body.split(';')) {
    const colon = part.indexOf(':');
    if (colon === -1) continue;
    const property = part.slice(0, colon).trim();
    const value = part.slice(colon + 1).trim();
    if (property !== '' && value !== '') declarations[property] = value;
  }
  return declarations;
}

function parseRules(block: string): CssRule[] {
  const rules: CssRule[] = [];
  for (const match of block.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = match[1]!
      .split(',')
      .map((selector) => selector.trim().replace(/\s+/g, ' '))
      .filter(Boolean);
    rules.push({ selectors, declarations: parseDeclarations(match[2]!) });
  }
  return rules;
}

function blockAt(source: string, openBraceIndex: number): string {
  let depth = 0;
  for (let index = openBraceIndex; index < source.length; index += 1) {
    const char = source[index];
    if (char === '{') depth += 1;
    else if (char === '}') {
      depth -= 1;
      if (depth === 0) return source.slice(openBraceIndex + 1, index);
    }
  }
  throw new Error('unbalanced braces in screens.module.css');
}

const candidates = [
  resolve(process.cwd(), 'src/screens/screens.module.css'),
  resolve(process.cwd(), 'packages/ui/src/screens/screens.module.css'),
];
const cssPath = candidates.find((candidate) => existsSync(candidate));
if (cssPath === undefined) throw new Error('screens.module.css not found from ' + process.cwd());
const source = readFileSync(cssPath, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');

const railStart = source.indexOf('@media (max-width: 1199px) {');
const drawerStart = source.indexOf('@media (max-width: 767px) {');
const narrowStart = source.indexOf('@media (max-width: 479px) {');
if (railStart === -1 || drawerStart === -1 || narrowStart === -1) {
  throw new Error('shell responsive media queries missing');
}
const baseRules = parseRules(source.slice(0, railStart));
const railRules = parseRules(blockAt(source, railStart + '@media (max-width: 1199px) {'.length - 1));
const drawerRules = parseRules(blockAt(source, drawerStart + '@media (max-width: 767px) {'.length - 1));
const narrowRules = parseRules(blockAt(source, narrowStart + '@media (max-width: 479px) {'.length - 1));

const forcedStart = source.indexOf('@media (forced-colors: active) {');
if (forcedStart === -1) throw new Error('forced-colors block missing');
const forcedRules = parseRules(blockAt(source, forcedStart + '@media (forced-colors: active) {'.length - 1));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const matching = rules.filter((candidate) => candidate.selectors.includes(selector));
  if (matching.length === 0) throw new Error(`no CSS rule for ${selector}`);
  return Object.assign({}, ...matching.map((rule) => rule.declarations)) as Record<string, string>;
}

describe('shell base rules (#35, VS-18)', () => {
  it('sidebar is sticky with its own scroll; topbar sticks with the token layer', () => {
    const sidebar = declarationsFor(baseRules, '.sidebar');
    expect(sidebar['position']).toBe('sticky');
    expect(sidebar['top']).toBe('0');
    expect(sidebar['height']).toBe('100vh');
    expect(sidebar['overflow-y']).toBe('auto');
    expect(sidebar['color']).toBe('var(--color-text-on-dark)');

    const topbar = declarationsFor(baseRules, '.topbar');
    expect(topbar['position']).toBe('sticky');
    expect(topbar['top']).toBe('0');
    expect(topbar['z-index']).toBe('var(--z-topbar)');
    expect(topbar['min-height']).toBe('var(--sticky-topbar)');

    const bulk = declarationsFor(baseRules, '.bulkBar');
    expect(bulk['position']).toBe('sticky');
    expect(bulk['top']).toBe('var(--sticky-topbar)');
    expect(bulk['z-index']).toBe('var(--z-bulk)');

    // Every nav item has a 20 px icon; the dark sidebar focus ring uses the on-dark token.
    expect(declarationsFor(baseRules, '.navIcon')['width']).toBe('20px');
    expect(declarationsFor(baseRules, '.navIcon')['height']).toBe('20px');
    expect(declarationsFor(baseRules, '.sidebar :focus-visible')['outline-color']).toBe(
      'var(--color-focus-on-dark)',
    );
    expect(declarationsFor(baseRules, '.menuClose')['color']).toBe('var(--color-link-on-dark)');

    // Drawer scrim token.
    const scrim = declarationsFor(baseRules, '.navScrim');
    expect(scrim['position']).toBe('fixed');
    expect(scrim['z-index']).toBe('var(--z-drawer)');
    expect(scrim['background']).toBe('var(--color-scrim)');
  });

  it('tab strips hide vertical overflow (no desktop scroll arrows, VS-10)', () => {
    for (const selector of ['.tabList', '.settingsTabs']) {
      const decl = declarationsFor(baseRules, selector);
      expect(decl['overflow-x'], selector).toBe('auto');
      expect(decl['overflow-y'], selector).toBe('hidden');
    }
  });
});

describe('768-1199 px icon rail (#35, VS-02)', () => {
  it('uses the 64 px rail, hides labels visually only and keeps the brand symbol', () => {
    expect(declarationsFor(railRules, '.shell')['grid-template-columns']).toBe(
      'var(--layout-rail) minmax(0, 1fr)',
    );
    const navLabel = declarationsFor(railRules, '.navLabel');
    expect(navLabel['position']).toBe('absolute');
    expect(navLabel['clip']).toBe('rect(0, 0, 0, 0)');
    // Brand wordmark is visually hidden (sr-only) in the rail, never clipped.
    const brandWord = declarationsFor(railRules, '.sidebarBrandMark > span');
    expect(brandWord['position']).toBe('absolute');
    expect(brandWord['clip']).toBe('rect(0, 0, 0, 0)');
    // Icons stay visible and centred.
    expect(railRules.some((rule) => rule.selectors.includes('.navIcon'))).toBe(false);
    const navLink = declarationsFor(railRules, '.navLink');
    expect(navLink['justify-content']).toBe('center');
  });
});

describe('<768 px overlay drawer and compact topbar (#35, UX-05/UX-06)', () => {
  it('drawer is fixed, above the scrim, with the open panel shadow; labels return', () => {
    expect(declarationsFor(drawerRules, '.sidebar')['display']).toBe('none');
    const open = declarationsFor(drawerRules, '.sidebarOpen');
    expect(open['position']).toBe('fixed');
    expect(open['z-index']).toBe('var(--z-menu)');
    expect(open['box-shadow']).toBe('var(--shadow-panel-open)');
    const label = declarationsFor(drawerRules, '.sidebarOpen .navLabel');
    expect(label['position']).toBe('static');
    expect(declarationsFor(drawerRules, '.sidebarOpen .sidebarBrandMark > span')['position']).toBe(
      'static',
    );
    expect(declarationsFor(drawerRules, '.menuButton')['display']).toBe('inline-flex');
  });

  it('topbar is one compact row with brand context and single-line status summaries', () => {
    const topbar = declarationsFor(drawerRules, '.topbar');
    expect(topbar['flex-wrap']).toBe('nowrap');
    expect(declarationsFor(drawerRules, '.topbarBrand')['display']).toBe('inline-flex');
    const status = declarationsFor(drawerRules, '.topbarStatus');
    expect(status['flex-wrap']).toBe('nowrap');
    expect(status['overflow']).toBe('hidden');
    const item = declarationsFor(drawerRules, '.statusItem');
    expect(item['white-space']).toBe('nowrap');
    expect(item['overflow']).toBe('hidden');
    expect(item['text-overflow']).toBe('ellipsis');
    // While work is running the narrow topbar shows only the running box(es) + [Durdur].
    expect(declarationsFor(drawerRules, '.topbarStatus:has(.runningBox) .statusItem')['display']).toBe(
      'none',
    );
    expect(declarationsFor(drawerRules, '.runningBox')['flex']).toBe('none');
  });
});

describe('320 px rules (#35, UX-16) and forced colours', () => {
  it('tabs wrap, stepper collapses to "Adım N/3" text', () => {
    expect(declarationsFor(narrowRules, '.tabList')['flex-wrap']).toBe('wrap');
    expect(declarationsFor(narrowRules, '.settingsTabs')['flex-wrap']).toBe('wrap');
    expect(declarationsFor(narrowRules, '.stepperList')['display']).toBe('none');
    expect(declarationsFor(narrowRules, '.stepperCompact')['display']).toBe('block');
    // Base stepper compact text is hidden above 479 px; current step is bold.
    expect(declarationsFor(baseRules, '.stepperCompact')['display']).toBe('none');
    expect(declarationsFor(baseRules, '.stepperCompact')['font-weight']).toBe(
      'var(--weight-semibold)',
    );
    expect(declarationsFor(baseRules, '.stepperCurrent')['font-weight']).toBe(
      'var(--weight-semibold)',
    );
  });

  it('forced-colors outlines the active nav/tab/chip with system Highlight', () => {
    const active = forcedRules.find((rule) => rule.selectors.includes('.navLinkActive'));
    expect(active?.declarations['outline']).toContain('Highlight');
    for (const selector of ['.tab[data-selected]', '.settingsTabActive', '.chipActive']) {
      expect(
        forcedRules.some((rule) => rule.selectors.includes(selector)),
        selector,
      ).toBe(true);
    }
  });
});
