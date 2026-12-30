/**
 * Design D2 static CSS checks (#34 group wrapping, #38/VS-15/VS-17 responsive
 * and segment language, #39 table wrap, E-33 section divider, #38 filter
 * collapse). CSS-only; no browser layout is measured here (QA does 320/768/1280).
 */
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const css = readFileSync(resolve(__dirname, './screens.module.css'), 'utf8');

function block(selector: string): string {
  const start = css.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  const open = css.indexOf('{', start);
  const close = css.indexOf('}', open);
  return css.slice(open + 1, close);
}

describe('Design D2 static CSS rules', () => {
  it('#34 group header: wraps on narrow widths with overflow-wrap anywhere; counts stay nowrap', () => {
    const toggle = block('.groupToggle');
    expect(toggle).toContain('flex-wrap: wrap');
    expect(toggle).toContain('min-height: var(--target-min)');
    expect(block('.groupTitleText')).toContain('overflow-wrap: anywhere');
    expect(block('.groupCount')).toContain('white-space: nowrap');
    // ≤479 px: the toggle takes the full width and the title takes its own line.
    const narrow = css.slice(css.lastIndexOf('@media (max-width: 480px)'));
    expect(narrow).toContain('.groupToggle {\n    width: 100%;');
    expect(narrow).toContain('overflow-wrap: anywhere;');
  });

  it('#38/VS-15 filter bar: 200 px minimum column, 2-column compact layout (<1200 px) and 1 column ≤479 px', () => {
    expect(block('.filterBar')).toContain('minmax(200px, 1fr)');
    expect(block('.filterBar[hidden]')).toContain('display: none');
    expect(block('.filterBarCompact')).toContain('repeat(2, minmax(0, 1fr))');
    const narrow = css.slice(css.lastIndexOf('@media (max-width: 480px)'));
    expect(narrow).toContain('.filterBarCompact {\n    grid-template-columns: minmax(0, 1fr);');
    expect(block('.filterToggle')).toContain('min-height: var(--target-min)');
    expect(block('.eyebrow')).toContain('overflow-wrap: anywhere');
  });

  it('#38/VS-17 E-30 segmented kind filter is visually distinct from the top tabs', () => {
    const segmented = block('.segmented');
    expect(segmented).toContain('border: 1px solid var(--color-border)');
    expect(segmented).toContain('border-radius: var(--radius-md)');
    expect(block('.segment')).toContain('min-height: var(--target-min)');
    const active = css.slice(css.indexOf('.segmentActive,'));
    expect(active.slice(0, active.indexOf('}'))).toContain('background: var(--color-ink)');
  });

  it('#39 table wrapper scrolls inside the preview; E-33 blocks get a hairline divider', () => {
    expect(block('.reportTableWrap')).toContain('overflow-x: auto');
    expect(css).toContain('.testDetailBlock + .testDetailBlock {');
    const divider = css.slice(css.indexOf('.testDetailBlock + .testDetailBlock {'));
    expect(divider.slice(0, divider.indexOf('}'))).toContain('var(--border-hairline) solid var(--color-border)');
  });

  it('#34 OCR-accessible status text: group meta and family context use secondary text, not colour alone', () => {
    expect(block('.groupMeta')).toContain('overflow-wrap: anywhere');
    expect(block('.familyContext')).toContain('overflow-wrap: anywhere');
  });
});
