/**
 * 320 px structural CSS guard for the test screens (E-30 / E-33, #13/#15).
 *
 * jsdom cannot measure layout, so this test reads `screens.module.css` and
 * checks the round-7 base + narrow-viewport rules: long test names, failure
 * messages, stack traces and file paths wrap instead of overflowing; the
 * result row button stacks under 479 px; the top-bar test box fits; row
 * buttons keep the 44 px target height. Narrow rules only touch `.test*`
 * selectors so the active-test / discovery narrow blocks stay untouched.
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
const testsStart = source.indexOf('.testRunBox');
if (testsStart === -1) throw new Error('round-7 test styles missing from screens.module.css');
const mediaMarker = '@media (max-width: 479px) {';
const mediaStart = source.indexOf(mediaMarker, testsStart);
if (mediaStart === -1) throw new Error('narrow test media query missing');
const narrowRules = parseRules(blockAt(source, mediaStart + mediaMarker.length - 1));
const baseRules = parseRules(source.slice(testsStart, mediaStart));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const matching = rules.filter((candidate) => candidate.selectors.includes(selector));
  if (matching.length === 0) throw new Error(`no CSS rule for ${selector}`);
  return Object.assign({}, ...matching.map((rule) => rule.declarations)) as Record<string, string>;
}

describe('round-7 test styles at 320 px (#13/#15)', () => {
  it('narrow (<=479 px): test rows, history select and the top-bar box stack in one column', () => {
    const box = declarationsFor(narrowRules, '.testRunBox');
    expect(box['flex-direction']).toBe('column');
    expect(box['align-items']).toBe('flex-start');
    expect(box['width']).toBe('100%');
    expect(declarationsFor(narrowRules, '.testRunBox > *')['max-width']).toBe('100%');

    const historyRow = declarationsFor(narrowRules, '.testHistoryRow');
    expect(historyRow['flex-direction']).toBe('column');
    expect(historyRow['align-items']).toBe('stretch');

    const historySelect = declarationsFor(narrowRules, '.testHistoryRow select');
    expect(historySelect['flex']).toBe('0 0 auto');
    expect(historySelect['width']).toBe('100%');
    expect(historySelect['max-width']).toBe('100%');
    expect(historySelect['min-width']).toBe('0');

    const rowButton = declarationsFor(narrowRules, '.testResultButton');
    expect(rowButton['flex-direction']).toBe('column');
    expect(rowButton['align-items']).toBe('flex-start');

    const rowName = declarationsFor(narrowRules, '.testResultName');
    expect(rowName['flex']).toBe('0 0 auto');
    expect(rowName['width']).toBe('100%');

    expect(declarationsFor(narrowRules, '.testFilters > *')['flex']).toBe('1 1 auto');
  });

  it('narrow rules only touch round-7 test selectors', () => {
    for (const rule of narrowRules) {
      for (const selector of rule.selectors) {
        expect(selector.startsWith('.test'), selector).toBe(true);
      }
    }
  });

  it('long names, messages, stack traces and paths wrap; row buttons keep the 44 px target and min-width 0', () => {
    const rowButton = declarationsFor(baseRules, '.testResultButton');
    expect(rowButton['min-height']).toBe('var(--target-min)');
    expect(rowButton['width']).toBe('100%');
    expect(rowButton['min-width']).toBe('0');

    const row = declarationsFor(baseRules, '.testResultRow');
    expect(row['min-width']).toBe('0');

    const name = declarationsFor(baseRules, '.testResultName');
    expect(name['overflow-wrap']).toBe('anywhere');
    expect(name['min-width']).toBe('0');

    const message = declarationsFor(baseRules, '.testResultMessage');
    expect(message['overflow-wrap']).toBe('anywhere');
    expect(message['word-break']).toBe('break-word');

    const locationCode = declarationsFor(baseRules, '.testResultLocation .inlineCode');
    expect(locationCode['overflow-wrap']).toBe('anywhere');
    expect(locationCode['word-break']).toBe('break-word');
    expect(locationCode['max-width']).toBe('100%');

    for (const selector of ['.testFailureMessage', '.testOutput', '.testStackTrace']) {
      const block = declarationsFor(baseRules, selector);
      expect(block['white-space'], selector).toBe('pre-wrap');
      expect(block['overflow-wrap'], selector).toBe('anywhere');
      expect(block['word-break'], selector).toBe('break-word');
      expect(block['max-width'], selector).toBe('100%');
      expect(block['min-width'], selector).toBe('0');
    }
    expect(declarationsFor(baseRules, '.testStackTrace')['overflow']).toBe('auto');
    expect(declarationsFor(baseRules, '.testStackTrace')['max-height']).toBe('20rem');

    const step = declarationsFor(baseRules, '.testSteps li');
    expect(step['overflow-wrap']).toBe('anywhere');

    const filters = declarationsFor(baseRules, '.testFilters');
    expect(filters['flex-wrap']).toBe('wrap');

    const historyRow = declarationsFor(baseRules, '.testHistoryRow');
    expect(historyRow['flex-wrap']).toBe('wrap');
    expect(historyRow['min-width']).toBe('0');

    const summaryLine = declarationsFor(baseRules, '.testSummaryLine');
    expect(summaryLine['overflow-wrap']).toBe('anywhere');

    const aiPanel = declarationsFor(baseRules, '.testAiPanel');
    expect(aiPanel['min-width']).toBe('0');

    const box = declarationsFor(baseRules, '.testRunBox');
    expect(box['flex-wrap']).toBe('wrap');
  });
});
