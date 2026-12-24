/**
 * 320 px structural CSS guard for the round-8 AI test flow (#14/#16).
 *
 * jsdom cannot measure layout, so this test reads `screens.module.css` and
 * checks the base + narrow-viewport rules added for the E-31 form rows, E-32
 * file list/tag and E-34 rerun result: long paths and file names wrap instead
 * of overflowing; form rows stack under 479 px; narrow rules only touch
 * `.test*` selectors so earlier narrow blocks stay untouched.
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

describe('round-8 AI test flow styles at 320 px (#14/#16)', () => {
  it('narrow (<=479 px): form rows stack full-width; generated tags wrap instead of nowrap', () => {
    const rowFields = declarationsFor(narrowRules, '.testGenRowFields');
    expect(rowFields['flex-direction']).toBe('column');
    expect(rowFields['align-items']).toBe('stretch');

    const rowChildren = declarationsFor(narrowRules, '.testGenRowFields > *');
    expect(rowChildren['flex']).toBe('0 0 auto');
    expect(rowChildren['width']).toBe('100%');
    expect(rowChildren['max-width']).toBe('100%');

    const generatedTag = declarationsFor(narrowRules, '.testGeneratedTag');
    expect(generatedTag['white-space']).toBe('normal');
    const writeTag = declarationsFor(narrowRules, '.testWriteTag');
    expect(writeTag['white-space']).toBe('normal');
  });

  it('narrow rules only touch .test* selectors', () => {
    for (const rule of narrowRules) {
      for (const selector of rule.selectors) {
        expect(selector.startsWith('.test'), selector).toBe(true);
      }
    }
  });

  it('base rules: form rows, file rows, tags and rerun dl wrap with min-width 0 and no overflow', () => {
    expect(declarationsFor(baseRules, '.testGenRow')['min-width']).toBe('0');
    expect(declarationsFor(baseRules, '.testGenRow')['flex-direction']).toBe('column');
    expect(declarationsFor(baseRules, '.testGenRows')['min-width']).toBe('0');

    const rowFields = declarationsFor(baseRules, '.testGenRowFields');
    expect(rowFields['flex-wrap']).toBe('wrap');
    expect(rowFields['min-width']).toBe('0');
    expect(declarationsFor(baseRules, '.testGenRowFields > *')['min-width']).toBe('0');

    const generatedTag = declarationsFor(baseRules, '.testGeneratedTag');
    expect(generatedTag['max-width']).toBe('100%');
    expect(generatedTag['white-space']).toBe('nowrap');

    const writeTag = declarationsFor(baseRules, '.testWriteTag');
    expect(writeTag['max-width']).toBe('100%');

    const fileRow = declarationsFor(baseRules, '.testWriteFileRow');
    expect(fileRow['flex-wrap']).toBe('wrap');
    expect(fileRow['min-width']).toBe('0');
    const filePath = declarationsFor(baseRules, '.testWriteFileRow .inlineCode');
    expect(filePath['overflow-wrap']).toBe('anywhere');
    expect(filePath['word-break']).toBe('break-word');
    expect(filePath['max-width']).toBe('100%');

    const rerunList = declarationsFor(baseRules, '.testFixRerunList');
    expect(rerunList['min-width']).toBe('0');
    expect(declarationsFor(baseRules, '.testFixRerunList > div')['flex-wrap']).toBe('wrap');
    expect(declarationsFor(baseRules, '.testFixRerunList dd')['overflow-wrap']).toBe('anywhere');
  });
});
