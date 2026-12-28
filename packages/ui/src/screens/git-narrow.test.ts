/**
 * 320 px structural CSS guard for the Git/CI screens (E-35…E-40, #21/#22/#23).
 *
 * jsdom cannot measure layout, so this test reads `screens.module.css` and
 * checks the round-11 base + narrow-viewport rules: long branch names, file
 * paths, messages, remote URLs and device codes wrap instead of overflowing
 * (`overflow-wrap: anywhere` / `word-break: break-word`), definition rows
 * stack in one column under 479 px, external links and device-code inputs keep
 * the 44 px target height, and the round-11 narrow block touches only `.git*`
 * selectors (earlier modules stay untouched).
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
const gitStart = source.indexOf('.gitHeader');
if (gitStart === -1) throw new Error('round-11 git styles missing from screens.module.css');
const mediaMarker = '@media (max-width: 479px) {';
const mediaStart = source.indexOf(mediaMarker, gitStart);
if (mediaStart === -1) throw new Error('narrow git media query missing');
const narrowRules = parseRules(blockAt(source, mediaStart + mediaMarker.length - 1));
const baseRules = parseRules(source.slice(gitStart, mediaStart));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const matching = rules.filter((candidate) => candidate.selectors.includes(selector));
  if (matching.length === 0) throw new Error(`no CSS rule for ${selector}`);
  return Object.assign({}, ...matching.map((rule) => rule.declarations)) as Record<string, string>;
}

describe('round-11 git styles at 320 px (#21/#22/#23)', () => {
  it('base: long branch/file/message text wraps and interactive targets keep 44 px', () => {
    for (const selector of [
      '.gitBranchRow',
      '.gitFileRow',
      '.gitMessage',
      '.gitParamRow dd',
      '.gitDisclaimer',
      '.gitStepTitle',
      '.gitErrorText',
      '.gitPrMain',
      '.gitCheckRow',
      '.gitFileRow .inlineCode',
    ]) {
      const declarations = declarationsFor(baseRules, selector);
      expect(
        declarations['overflow-wrap'] === 'anywhere' || declarations['word-break'] === 'break-word',
        `${selector} must wrap long text`,
      ).toBe(true);
    }

    // Definition rows: label column + wrapping value, never a fixed-width table.
    expect(declarationsFor(baseRules, '.gitParamRow')['display']).toBe('grid');
    expect(declarationsFor(baseRules, '.gitParamRow')['grid-template-columns']).toContain('minmax');

    // Step actions and approval lists wrap in flex rows.
    expect(declarationsFor(baseRules, '.gitStepActions')['flex-wrap']).toBe('wrap');
    expect(declarationsFor(baseRules, '.gitFileRow')['flex-wrap']).toBe('wrap');
    expect(declarationsFor(baseRules, '.gitSectionHead')['flex-wrap']).toBe('wrap');

    // 44 px targets for device code, external links and code inputs.
    expect(declarationsFor(baseRules, '.gitDeviceCodeInput')['min-height']).toBe('var(--target-min)');
    expect(declarationsFor(baseRules, '.gitExternalLink')['min-height']).toBe('var(--target-min)');
    expect(declarationsFor(baseRules, '.gitDeviceCodeRow')['flex-wrap']).toBe('wrap');

    // Textarea keeps pre-wrap so the commit message/body never forces horizontal scroll.
    expect(declarationsFor(baseRules, '.gitTextarea')['white-space']).toBe('pre-wrap');
    expect(declarationsFor(baseRules, '.gitTextarea')['overflow-wrap']).toBe('anywhere');
  });

  it('narrow (<=479 px): header stacks, param rows become one column and long text wraps', () => {
    const header = declarationsFor(narrowRules, '.gitHeader');
    expect(header['flex-direction']).toBe('column');
    expect(header['align-items']).toBe('stretch');

    const paramRow = declarationsFor(narrowRules, '.gitParamRow');
    expect(paramRow['grid-template-columns']).toBe('1fr');

    const wrapRule = narrowRules.find(
      (rule) =>
        rule.selectors.includes('.gitFileRow') &&
        rule.declarations['word-break'] === 'break-word' &&
        rule.declarations['overflow-wrap'] === 'anywhere',
    );
    expect(wrapRule, 'narrow long-text wrap rule missing').toBeDefined();
    for (const selector of [
      '.gitDisclaimer',
      '.gitStep',
      '.gitStepTitle',
      '.gitPrRow',
      '.gitPrMain',
      '.gitDeviceCodeInput',
      '.gitParamRow dd',
      '.gitCheckRow',
      '.gitBranchRow',
      '.gitSectionHead',
      '.gitStepHead',
      '.gitFileRow',
      '.gitDeviceCodeRow',
    ]) {
      expect(wrapRule!.selectors, selector).toContain(selector);
    }

    const buttonChildren = declarationsFor(narrowRules, '.gitStepActions > *');
    expect(buttonChildren['flex']).toBe('0 0 auto');
    expect(buttonChildren['max-width']).toBe('100%');
  });

  it('the round-11 narrow block only touches .git* selectors (earlier modules stay untouched)', () => {
    for (const rule of narrowRules) {
      for (const selector of rule.selectors) {
        expect(selector.startsWith('.git'), selector).toBe(true);
      }
    }
  });
});
