/**
 * 320 px structural CSS guard for the package screens (E-26/E-27/E-28/E-29,
 * #18/#19/#20).
 *
 * jsdom cannot measure layout, so this test reads `screens.module.css` and
 * checks the round-10 base + narrow-viewport rules: long package names,
 * versions, versions ranges, file paths and advisory ids wrap instead of
 * overflowing (`overflow-wrap: anywhere`), rows/approval lists stack in one
 * column under 479 px, there is no fixed-width table, and row buttons keep the
 * 44 px target height. The narrow block only touches `.pkg*` selectors so the
 * earlier modules' narrow blocks stay untouched.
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
const packagesStart = source.indexOf('.pkgToolbar');
if (packagesStart === -1) throw new Error('round-10 package styles missing from screens.module.css');
const mediaMarker = '@media (max-width: 479px) {';
const mediaStart = source.indexOf(mediaMarker, packagesStart);
if (mediaStart === -1) throw new Error('narrow package media query missing');
const narrowRules = parseRules(blockAt(source, mediaStart + mediaMarker.length - 1));
const baseRules = parseRules(source.slice(packagesStart, mediaStart));

function declarationsFor(rules: CssRule[], selector: string): Record<string, string> {
  const matching = rules.filter((candidate) => candidate.selectors.includes(selector));
  if (matching.length === 0) throw new Error(`no CSS rule for ${selector}`);
  return Object.assign({}, ...matching.map((rule) => rule.declarations)) as Record<string, string>;
}

describe('round-10 package styles at 320 px (#18/#19/#20)', () => {
  it('base: long package names/versions/paths/advisory rows wrap and row buttons keep the 44 px target', () => {
    const rowButton = declarationsFor(baseRules, '.pkgRowButton');
    expect(rowButton['overflow-wrap']).toBe('anywhere');
    expect(rowButton['min-height']).toBe('var(--target-min)');
    expect(rowButton['flex-wrap']).toBe('wrap');
    expect(rowButton['min-width']).toBe('0');

    for (const selector of [
      '.pkgName',
      '.pkgVersion',
      '.pkgTag',
      '.pkgSourceNote',
      '.pkgAdvisory',
      '.pkgMetaList dd',
      '.pkgApprovalRow',
      '.pkgStepList',
      '.pkgRowHead',
      '.pkgDetail',
      '.pkgApprovalList',
    ]) {
      const declarations = declarationsFor(baseRules, selector);
      expect(
        declarations['overflow-wrap'] === 'anywhere' || declarations['min-width'] === '0',
        `${selector} must wrap or allow shrinking`,
      ).toBe(true);
    }

    // Diff / error blocks never force horizontal page scroll.
    expect(declarationsFor(baseRules, '.pkgErrorDetails pre')['white-space']).toBe('pre-wrap');
    expect(declarationsFor(baseRules, '.pkgErrorDetails pre')['overflow-wrap']).toBe('anywhere');
    expect(declarationsFor(baseRules, '.pkgApprovalRow .inlineCode')['overflow-wrap']).toBe('anywhere');

    // The approval list wraps in flex rows (no fixed-width table).
    expect(declarationsFor(baseRules, '.pkgApprovalRow')['flex-wrap']).toBe('wrap');
    // Tap targets for the expandable details summaries.
    expect(declarationsFor(baseRules, '.pkgSdkDetails summary')['min-height']).toBe(
      'var(--target-min)',
    );
    expect(declarationsFor(baseRules, '.pkgErrorDetails summary')['min-height']).toBe(
      'var(--target-min)',
    );
  });

  it('narrow (<=479 px): toolbar, rows and details stack in one column and text wraps', () => {
    const toolbar = declarationsFor(narrowRules, '.pkgToolbar');
    expect(toolbar['flex-direction']).toBe('column');
    expect(toolbar['align-items']).toBe('stretch');
    const toolbarChildren = declarationsFor(narrowRules, '.pkgToolbar > *');
    expect(toolbarChildren['width']).toBe('100%');
    expect(toolbarChildren['max-width']).toBe('100%');
    expect(toolbarChildren['min-width']).toBe('0');

    const rowButton = declarationsFor(narrowRules, '.pkgRowButton');
    expect(rowButton['width']).toBe('100%');
    expect(rowButton['flex']).toBe('0 0 auto');

    for (const selector of ['.pkgList', '.pkgRow', '.pkgDetail', '.pkgSdkDetails', '.pkgErrorDetails']) {
      const declarations = declarationsFor(narrowRules, selector);
      expect(declarations['width'], selector).toBe('100%');
      expect(declarations['max-width'], selector).toBe('100%');
      expect(declarations['min-width'], selector).toBe('0');
    }

    const wrapRule = narrowRules.find((rule) =>
      rule.selectors.includes('.pkgRowButton') && rule.declarations['word-break'] === 'break-word',
    );
    expect(wrapRule, 'narrow long-text wrap rule missing').toBeDefined();
    for (const selector of [
      '.pkgName',
      '.pkgVersion',
      '.pkgTag',
      '.pkgSourceNote',
      '.pkgAdvisory',
      '.pkgMetaList dd',
      '.pkgApprovalRow',
      '.pkgStepList',
    ]) {
      expect(wrapRule!.selectors, selector).toContain(selector);
    }
  });

  it('the round-10 narrow block only touches .pkg* selectors (earlier modules stay untouched)', () => {
    for (const rule of narrowRules) {
      for (const selector of rule.selectors) {
        expect(selector.startsWith('.pkg'), selector).toBe(true);
      }
    }
  });
});
