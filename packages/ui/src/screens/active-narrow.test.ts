/**
 * 320 px structural CSS guard for the active-test screens (E-22..E-25, #11/#12).
 *
 * jsdom cannot measure layout, so this test reads `screens.module.css` and
 * checks the narrow-viewport rules that keep long URLs, evidence code blocks
 * and record rows inside the 320 px viewport: `overflow-wrap: anywhere` +
 * `word-break: break-word` on code, `min-width: 0` on every flex/grid item, a
 * single non-wrapping column under 479 px and full-width stop/target controls.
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
const activeStart = source.indexOf('.activeIntro');
if (activeStart === -1) throw new Error('active-test styles missing from screens.module.css');
const mediaMarker = '@media (max-width: 479px) {';
const mediaStart = source.indexOf(mediaMarker, activeStart);
if (mediaStart === -1) throw new Error('narrow active-test media query missing');
const narrowRules = parseRules(blockAt(source, mediaStart + mediaMarker.length - 1));
const baseRules = parseRules(source.slice(activeStart, mediaStart));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const rule = rules.find((candidate) => candidate.selectors.includes(selector));
  if (rule === undefined) throw new Error(`no CSS rule for ${selector}`);
  return rule.declarations;
}

describe('active-test styles at 320 px (#11/#12)', () => {
  it('narrow (<=479 px): target/probe/limit grids stack, run rows and record rows become one column, the stop button and top-bar box fit', () => {
    for (const selector of ['.activeTargetRow', '.activeProbeRow', '.activeLimitsGrid']) {
      expect(declarationsFor(narrowRules, selector)['grid-template-columns'], selector).toBe(
        'minmax(0, 1fr)',
      );
    }

    const runRow = declarationsFor(narrowRules, '.activeRunRow');
    expect(runRow['flex-direction']).toBe('column');
    expect(runRow['align-items']).toBe('stretch');

    expect(declarationsFor(narrowRules, '.activeRunRow > button')['width']).toBe('100%');
    expect(declarationsFor(narrowRules, '.activeRunRow > button')['max-width']).toBe('100%');
    expect(declarationsFor(narrowRules, '.activeTargetRow > button')['width']).toBe('100%');
    expect(declarationsFor(narrowRules, '.activeProbeRow > button')['width']).toBe('100%');

    const box = declarationsFor(narrowRules, '.activeRunBox');
    expect(box['flex-direction']).toBe('column');
    expect(box['align-items']).toBe('flex-start');
    expect(box['width']).toBe('100%');
    expect(declarationsFor(narrowRules, '.activeRunBox > *')['max-width']).toBe('100%');

    const recordRow = declarationsFor(narrowRules, '.activeRecordRow');
    expect(recordRow['grid-template-columns']).toBe('minmax(0, 1fr)');
    expect(recordRow['gap']).toBe('var(--space-1)');

    const stop = declarationsFor(narrowRules, '.activeStopButton');
    expect(stop['width']).toBe('100%');
    expect(stop['min-width']).toBe('0');
  });

  it('narrow rules only touch active-test selectors (existing screens stay untouched)', () => {
    for (const rule of narrowRules) {
      for (const selector of rule.selectors) {
        expect(selector.startsWith('.active'), selector).toBe(true);
      }
    }
  });

  it('long URLs and evidence code wrap instead of overflowing; rows wrap with min-width 0', () => {
    const targetCode = declarationsFor(baseRules, '.activeTargetViewRow .inlineCode');
    expect(targetCode['overflow-wrap']).toBe('anywhere');
    expect(targetCode['word-break']).toBe('break-word');
    expect(targetCode['max-width']).toBe('100%');

    const evidenceCode = declarationsFor(baseRules, '.activeEvidenceCode');
    expect(evidenceCode['overflow-wrap']).toBe('anywhere');
    expect(evidenceCode['word-break']).toBe('break-word');
    expect(evidenceCode['min-width']).toBe('0');

    const evidenceBlock = declarationsFor(baseRules, '.activeEvidenceCode code');
    expect(evidenceBlock['white-space']).toBe('pre-wrap');
    expect(evidenceBlock['overflow-wrap']).toBe('anywhere');
    expect(evidenceBlock['word-break']).toBe('break-word');

    const step = declarationsFor(baseRules, '.activeStepList li');
    expect(step['overflow-wrap']).toBe('anywhere');

    const runRow = declarationsFor(baseRules, '.activeRunRow');
    expect(runRow['flex-wrap']).toBe('wrap');
    expect(runRow['min-width']).toBe('0');

    const runInfo = declarationsFor(baseRules, '.activeRunInfo');
    expect(runInfo['flex']).toBe('1 1 14rem');
    expect(runInfo['min-width']).toBe('0');

    const runTitle = declarationsFor(baseRules, '.activeRunTitle');
    expect(runTitle['overflow-wrap']).toBe('anywhere');

    const targetRow = declarationsFor(baseRules, '.activeTargetRow');
    expect(targetRow['grid-template-columns']).toBe('repeat(auto-fit, minmax(200px, 1fr))');
    expect(targetRow['min-width']).toBe('0');

    const recordRow = declarationsFor(baseRules, '.activeRecordRow');
    expect(recordRow['grid-template-columns']).toBe('minmax(9rem, max-content) minmax(0, 1fr)');
    expect(recordRow['min-width']).toBe('0');

    const stop = declarationsFor(baseRules, '.activeStopButton');
    expect(stop['min-height']).toBe('56px');
    expect(stop['max-width']).toBe('100%');
    expect(stop['min-width']).toBe('min(100%, 16rem)');

    const lastRequest = declarationsFor(baseRules, '.activeLastRequest');
    expect(lastRequest['overflow-wrap']).toBe('anywhere');
    expect(lastRequest['word-break']).toBe('break-word');

    const targetRowCode = declarationsFor(baseRules, '.activeTargetViewRow code');
    expect(targetRowCode['overflow-wrap']).toBe('anywhere');
    expect(targetRowCode['word-break']).toBe('break-word');
  });
});
