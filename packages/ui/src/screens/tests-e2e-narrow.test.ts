/**
 * 320 px structural CSS guard for the round-9 Angular e2e flow (#17).
 *
 * jsdom cannot measure layout, so this test reads `screens.module.css` and
 * checks that the failure-moment screenshot stays within the viewport
 * (figure max-width/min-width:0, image max-width:100%/height:auto) and that
 * the e2e form textarea + kind filter take full width under 479 px.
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
const round9Start = source.indexOf('.testGenTextarea');
if (round9Start === -1) throw new Error('round-9 styles missing from screens.module.css');
const mediaMarker = '@media (max-width: 479px) {';
const mediaStart = source.indexOf(mediaMarker, round9Start);
if (mediaStart === -1) throw new Error('narrow test media query missing');
const narrowRules = parseRules(blockAt(source, mediaStart + mediaMarker.length - 1));
const baseRules = parseRules(source.slice(round9Start, mediaStart));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const matching = rules.filter((candidate) => candidate.selectors.includes(selector));
  if (matching.length === 0) throw new Error(`no CSS rule for ${selector}`);
  return Object.assign({}, ...matching.map((rule) => rule.declarations)) as Record<string, string>;
}

describe('round-9 Angular e2e / screenshot styles at 320 px (#17)', () => {
  it('keeps the screenshot figure and image inside the viewport and responsive', () => {
    const figure = declarationsFor(baseRules, '.testScreenshotFigure');
    expect(figure['max-width']).toBe('100%');
    expect(figure['min-width']).toBe('0');
    expect(figure['display']).toBe('flex');

    const image = declarationsFor(baseRules, '.testScreenshotImage');
    expect(image['max-width']).toBe('100%');
    expect(image['height']).toBe('auto');
    expect(image['display']).toBe('block');

    const caption = declarationsFor(baseRules, '.testScreenshotCaption');
    expect(caption['overflow-wrap']).toBe('anywhere');

    const narrowFigure = declarationsFor(narrowRules, '.testScreenshotFigure');
    expect(narrowFigure['width']).toBe('100%');
    const narrowImage = declarationsFor(narrowRules, '.testScreenshotImage');
    expect(narrowImage['max-width']).toBe('100%');
    expect(narrowImage['height']).toBe('auto');
  });

  it('stacks the e2e form textarea and kind filter full width under 479 px', () => {
    const baseTextarea = declarationsFor(baseRules, '.testGenTextarea');
    expect(baseTextarea['width']).toBe('100%');
    expect(baseTextarea['min-height']).toBe('5.5rem');

    const narrowTextarea = declarationsFor(narrowRules, '.testGenTextarea');
    expect(narrowTextarea['width']).toBe('100%');
    expect(narrowTextarea['max-width']).toBe('100%');

    const baseKind = declarationsFor(baseRules, '.testKindRow');
    expect(baseKind['display']).toBe('flex');
    expect(baseKind['flex-wrap']).toBe('wrap');
    expect(baseKind['min-width']).toBe('0');
    const narrowKind = declarationsFor(narrowRules, '.testKindRow');
    expect(narrowKind['width']).toBe('100%');
    const narrowKindChildren = declarationsFor(narrowRules, '.testKindRow > *');
    expect(narrowKindChildren['flex']).toBe('1 1 auto');
  });
});
