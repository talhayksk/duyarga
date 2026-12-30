/**
 * #38 UX-15: Settings heading hierarchy — h1 "Ayarlar" → tab strip → screen h2;
 * no eyebrow above the tabs, focus moves to the screen h2.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

describe('#38 UX-15 settings heading hierarchy', () => {
  it('renders h1 Ayarlar, then the tabs nav, then the screen h2 (focused); no eyebrow', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/settings/privacy');

    const h1 = await screen.findByRole('heading', { level: 1, name: 'Ayarlar' });
    const h2 = await screen.findByRole('heading', { level: 2, name: 'Gizlilik' });
    await waitFor(() => expect(h2).toHaveFocus());

    const nav = screen.getByRole('navigation', { name: 'Ayarlar bölümleri' });
    expect(h1.nextElementSibling).toBe(nav);
    expect(nav.compareDocumentPosition(h2) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.queryByText('AYARLAR')).not.toBeInTheDocument();

    // Each settings screen uses the same h2 layout.
    for (const [tab, heading] of [
      ['Bilgi tabanı', 'Bilgi tabanı ve kural paketleri'],
      ['AI', 'AI anahtarı'],
    ] as const) {
      await user.click(screen.getByRole('link', { name: tab }));
      const screenHeading = await screen.findByRole('heading', { level: 2, name: heading });
      await waitFor(() => expect(screenHeading).toHaveFocus());
      expect(screen.getByRole('heading', { level: 1, name: 'Ayarlar' })).toBeInTheDocument();
    }
  });
});
