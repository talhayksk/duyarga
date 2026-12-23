/**
 * QA-R5-01 regression guard (E-07 "Sistemde bulunanlar", 320 px viewport).
 *
 * jsdom cannot measure layout, so this test reads the stylesheet source and
 * checks the narrow-viewport rules that keep the discovery rows inside the
 * card: under `@media (max-width: 479px)` the row is a single non-wrapping
 * column, every direct row block is width-constrained, and the row note no
 * longer keeps the base `flex-basis: 100%` (which wrapped it into an implicit
 * second column and pushed the local-endpoint row to a 471 px document width).
 * Wide (desktop) rules must stay untouched.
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

const cssCandidates = [
  resolve(process.cwd(), 'src/screens/screens.module.css'),
  resolve(process.cwd(), 'packages/ui/src/screens/screens.module.css'),
];
const cssPath = cssCandidates.find((candidate) => existsSync(candidate));
if (cssPath === undefined) throw new Error('screens.module.css not found from ' + process.cwd());
const source = readFileSync(cssPath, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
const discoverStart = source.indexOf('.discoverSection');
if (discoverStart === -1) throw new Error('discovery styles missing from screens.module.css');
const narrowMarker = '@media (max-width: 479px) {';
const narrowStart = source.indexOf(narrowMarker, discoverStart);
if (narrowStart === -1) throw new Error('narrow discovery media query missing');
const narrowBlock = blockAt(source, narrowStart + narrowMarker.length - 1);
const narrowRules = parseRules(narrowBlock);
const baseRules = parseRules(source.slice(discoverStart, narrowStart));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const rule = rules.find((candidate) => candidate.selectors.includes(selector));
  if (rule === undefined) throw new Error(`no CSS rule for ${selector}`);
  return rule.declarations;
}

describe('E-07 discovery styles at 320 px (QA-R5-01)', () => {
  it('narrow (<=479 px): the row is a single non-wrapping column and nested controls stack', () => {
    const head = declarationsFor(narrowRules, '.discoverHead');
    expect(head['flex-direction']).toBe('column');
    expect(head['flex-wrap']).toBe('nowrap');
    expect(head['align-items']).toBe('stretch');

    const row = declarationsFor(narrowRules, '.discoverRow');
    expect(row['flex-direction']).toBe('column');
    expect(row['flex-wrap']).toBe('nowrap');
    expect(row['align-items']).toBe('stretch');

    const info = declarationsFor(narrowRules, '.discoverInfo');
    expect(info['flex']).toBe('0 0 auto');
    expect(info['width']).toBe('100%');
    expect(info['max-width']).toBe('100%');
    expect(info['min-width']).toBe('0');

    const controls = declarationsFor(narrowRules, '.discoverControls');
    expect(controls['flex']).toBe('0 0 auto');
    expect(controls['flex-direction']).toBe('column');
    expect(controls['flex-wrap']).toBe('nowrap');
    expect(controls['align-items']).toBe('stretch');
    expect(controls['width']).toBe('100%');
    expect(controls['max-width']).toBe('100%');
    expect(controls['min-width']).toBe('0');
  });

  it('narrow (<=479 px): the row note, model select and buttons are width-constrained and long text can break', () => {
    const note = declarationsFor(narrowRules, '.discoverRowNote');
    expect(note['flex-basis']).toBe('auto');
    expect(note['width']).toBe('100%');
    expect(note['max-width']).toBe('100%');
    expect(note['min-width']).toBe('0');
    expect(note['overflow-wrap']).toBe('anywhere');

    const modelField = declarationsFor(narrowRules, '.discoverModelField');
    expect(modelField['flex']).toBe('0 0 auto');
    expect(modelField['width']).toBe('100%');
    expect(modelField['max-width']).toBe('100%');
    expect(modelField['min-width']).toBe('0');

    const rowButton = declarationsFor(narrowRules, '.discoverRow > .discoverButton');
    expect(rowButton['width']).toBe('100%');
    expect(rowButton['max-width']).toBe('100%');
    expect(rowButton['min-width']).toBe('0');

    const controlsButton = declarationsFor(narrowRules, '.discoverControls .discoverButton');
    expect(controlsButton['width']).toBe('100%');
    expect(controlsButton['max-width']).toBe('100%');

    const chip = declarationsFor(narrowRules, '.connectedChip');
    expect(chip['align-self']).toBe('flex-start');
    expect(chip['max-width']).toBe('100%');

    // The narrow block only touches discovery selectors; other screens are unaffected.
    for (const rule of narrowRules) {
      for (const selector of rule.selectors) {
        expect(selector.startsWith('.discover') || selector === '.connectedChip').toBe(true);
      }
    }
  });

  it('wide layout rules are unchanged: base row still wraps and the note keeps flex-basis 100%', () => {
    const baseRow = declarationsFor(baseRules, '.discoverRow');
    expect(baseRow['flex-wrap']).toBe('wrap');
    expect(baseRow['flex-direction']).toBeUndefined();

    const baseNote = declarationsFor(baseRules, '.discoverRowNote');
    expect(baseNote['flex-basis']).toBe('100%');

    const baseInfo = declarationsFor(baseRules, '.discoverInfo');
    expect(baseInfo['flex']).toBe('1 1 12rem');

    const baseModelField = declarationsFor(baseRules, '.discoverModelField');
    expect(baseModelField['flex']).toBe('1 1 12rem');

    const baseAddress = declarationsFor(baseRules, '.discoverAddress');
    expect(baseAddress['overflow-wrap']).toBe('anywhere');
  });
});
