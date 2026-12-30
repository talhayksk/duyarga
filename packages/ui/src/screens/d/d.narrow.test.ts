/**
 * 320 px structural CSS guard for the D module screens (E-41..E-48, S5a).
 *
 * jsdom cannot measure layout, so this test reads `d.module.css` together with
 * `styles/tokens.css` and checks:
 *  - token-only colours: no raw hex / rgb / rgba, no raw z-index;
 *  - every `var(--token)` used is defined in tokens.css;
 *  - 768 px and 480 px media blocks exist and stack containers to one column
 *    with `minmax(0, 1fr)` (no fixed widths wider than 320 px);
 *  - long hosts / paths / values wrap (`overflow-wrap: anywhere`) and the
 *    event table turns into stacked cards (`data-label`) under 480 px;
 *  - controls keep the 44 px target height and the table wrapper scrolls
 *    inside its box as a fallback.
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

const css = readFileSync(resolveUi('src/screens/d/d.module.css'), 'utf8');
const stripped = css.replace(/\/\*[\s\S]*?\*\//g, '');
const tokensCss = readFileSync(resolveUi('src/styles/tokens.css'), 'utf8');

function declaredTokens(): Set<string> {
  const names = new Set<string>();
  for (const match of tokensCss.matchAll(/(?:^|\n)\s*(--[a-z0-9-]+)\s*:/g)) names.add(match[1]!);
  return names;
}

function block(source: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = new RegExp(`(?:^|\\n)${escaped}\\s*\\{`).exec(source);
  expect(match, selector).not.toBeNull();
  const open = source.indexOf('{', match!.index);
  return source.slice(open + 1, source.indexOf('}', open));
}

function mediaBlock(maxWidth: number): string {
  const marker = `@media (max-width: ${maxWidth}px) {`;
  const start = stripped.indexOf(marker);
  expect(start, marker).toBeGreaterThanOrEqual(0);
  let depth = 0;
  for (let index = start + marker.length - 1; index < stripped.length; index += 1) {
    const char = stripped[index];
    if (char === '{') depth += 1;
    else if (char === '}') {
      depth -= 1;
      if (depth === 0) return stripped.slice(start + marker.length, index);
    }
  }
  throw new Error(`unbalanced braces for ${marker}`);
}

describe('D module CSS: tokens only', () => {
  it('has no raw hex, rgb or rgba colours', () => {
    const raw = stripped.match(/#[0-9a-fA-F]{3,8}\b|rgba?\(/g) ?? [];
    expect(raw).toEqual([]);
  });

  it('uses no raw z-index and only defined design tokens', () => {
    expect(stripped).not.toMatch(/z-index:\s*(?!var\(--z-)/);
    const declared = declaredTokens();
    const used = [...stripped.matchAll(/var\((--[a-z0-9-]+)\)/g)].map((match) => match[1]!);
    expect(used.length).toBeGreaterThan(0);
    for (const token of used) {
      expect(declared.has(token), `undefined token ${token}`).toBe(true);
    }
  });
});

describe('D module CSS: 320 px safety', () => {
  it('defines 768 px and 480 px breakpoints and never fixes a width wider than 320 px', () => {
    expect(stripped).toContain('@media (max-width: 768px) {');
    expect(stripped).toContain('@media (max-width: 480px) {');
    expect(stripped).not.toMatch(/(?<![a-z-])width:\s*\d+px/);
    expect(stripped).not.toMatch(/min-width:\s*[1-9]\d*px/);
    // Grid children are allowed to shrink.
    expect(block(stripped, '.dStack')).toContain('min-width: 0');
    expect(block(stripped, '.dFilterGrid')).toContain('minmax(180px, 1fr)');
    expect(block(stripped, '.dFilterGrid')).toContain('min-width: 0');
  });

  it('stacks filters, summary, meta rows and the toolbar on narrow widths', () => {
    const narrow768 = mediaBlock(768);
    expect(narrow768).toContain('.dMetaRow');
    expect(narrow768).toContain('grid-template-columns: minmax(0, 1fr)');
    expect(narrow768).toContain('.dAlertRow');
    expect(narrow768).toContain('flex-direction: column');

    const narrow480 = mediaBlock(480);
    expect(narrow480).toContain('.dFilterGrid');
    expect(narrow480).toContain('.dSummaryGrid');
    expect(narrow480).toContain('grid-template-columns: minmax(0, 1fr)');
    expect(narrow480).toContain('.dToolbar');
    expect(narrow480).toContain('flex-direction: column');
  });

  it('turns the event table into stacked cards with data-label prefixes under 480 px', () => {
    const narrow480 = mediaBlock(480);
    expect(narrow480).toContain('.dEventTable thead');
    expect(narrow480).toContain('display: none');
    expect(narrow480).toContain('.dEventTable td::before');
    expect(narrow480).toContain('content: attr(data-label)');
    expect(narrow480).toContain('box-sizing: border-box');
    // Fallback for wider tables: scroll inside the wrapper.
    expect(block(stripped, '.dTableWrap')).toContain('overflow-x: auto');
    expect(block(stripped, '.dTableWrap')).toContain('max-width: 100%');
  });

  it('wraps long hosts, paths and values instead of overflowing', () => {
    expect(block(stripped, '.dHeading')).toContain('overflow-wrap: anywhere');
    expect(block(stripped, '.dSubHeading')).toContain('overflow-wrap: anywhere');
    expect(block(stripped, '.dHint')).toContain('overflow-wrap: anywhere');
    expect(block(stripped, '.dAlertCard')).toContain('overflow-wrap: anywhere');
    expect(block(stripped, '.dMetaRow dd')).toContain('overflow-wrap: anywhere');
    expect(block(stripped, '.dBreak')).toContain('overflow-wrap: anywhere');
    const cellStart = stripped.indexOf('.dEventTable th,');
    expect(cellStart).toBeGreaterThanOrEqual(0);
    expect(stripped.slice(cellStart, stripped.indexOf('}', cellStart))).toContain(
      'overflow-wrap: anywhere',
    );
    expect(block(stripped, '.dExtItem')).toContain('overflow-wrap: anywhere');
  });

  it('keeps 44 px targets and full-width inputs', () => {
    expect(block(stripped, '.dInput')).toContain('min-height: var(--target-min)');
    expect(block(stripped, '.dInput')).toContain('width: 100%');
    expect(block(stripped, '.dInput')).toContain('box-sizing: border-box');
    expect(block(stripped, '.dCheck')).toContain('min-height: var(--target-min)');
    expect(block(stripped, '.dRowButton')).toContain('min-height: var(--target-min)');
    expect(block(stripped, '.dRowButton')).toContain('white-space: nowrap');
  });
});
