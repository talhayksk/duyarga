import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { BrandLockup, BrandMark } from './Brand';

describe('BrandMark / BrandLockup (VS-02 / VS-04, #37)', () => {
  it('BrandMark renders the approved symbol (decorative) plus the real "duyarga" wordmark', () => {
    const { container } = render(<BrandMark />);
    const img = container.querySelector('img');
    expect(img).not.toBeNull();
    expect(img).toHaveAttribute('aria-hidden', 'true');
    expect(img).toHaveAttribute('alt', '');
    const src = decodeURIComponent(img?.getAttribute('src') ?? '');
    expect(src).toContain('Duyarga symbol');
    expect(src).toContain('#0E1F26');
    expect(img).toHaveAttribute('width', '24');
    expect(img).toHaveAttribute('height', '24');
    expect(screen.getByText('duyarga')).toBeInTheDocument();
    // The symbol is never announced twice: the wordmark text is the name.
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
  });

  it('BrandMark on a dark surface uses the reversed symbol and honours the requested size', () => {
    const { container } = render(<BrandMark size={28} tone="dark" />);
    const img = container.querySelector('img')!;
    const src = decodeURIComponent(img.getAttribute('src') ?? '');
    expect(src).toContain('brand-reversed');
    expect(src).toContain('#F6F4EF');
    expect(img).toHaveAttribute('width', '28');
    expect(img).toHaveAttribute('height', '28');
    expect(screen.getByText('duyarga')).toBeInTheDocument();
  });

  it('BrandLockup never renders below the brand kit minimum (240 px wide)', () => {
    const { rerender } = render(<BrandLockup height={26} />);
    const img = screen.getByAltText('Duyarga');
    expect(Number(img.getAttribute('width'))).toBeGreaterThanOrEqual(240);
    expect(Number(img.getAttribute('height'))).toBeGreaterThanOrEqual(62);

    rerender(<BrandLockup height={64} />);
    expect(screen.getByAltText('Duyarga')).toHaveAttribute('width', '251');
    expect(screen.getByAltText('Duyarga')).toHaveAttribute('height', '64');
  });
});
