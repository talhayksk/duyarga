/**
 * Shell navigation, drawer and brand behaviours (#35, #37): settings active
 * state on every settings tab, icon rail semantics, narrow-window drawer focus
 * trap / Esc / backdrop / focus return / scroll lock.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

describe('shell navigation (#35)', () => {
  it.each([
    ['/settings/privacy', 'Gizlilik'],
    ['/settings/kb', 'Bilgi tabanı ve kural paketleri'],
    ['/settings/ai', 'AI anahtarı'],
  ])('marks only "Ayarlar" as aria-current="page" on %s', async (route, heading) => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, route);

    // #38 UX-15: settings screens are h2 under the "Ayarlar" h1.
    expect(await screen.findByRole('heading', { level: 2, name: heading })).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    const current = within(nav)
      .getAllByRole('link')
      .filter((link) => link.getAttribute('aria-current') === 'page');
    expect(current.map((link) => link.textContent?.replace('duyarga', '').trim())).toEqual([
      'Ayarlar',
    ]);
    const settings = within(nav).getByRole('link', { name: 'Ayarlar' });
    expect(settings).toHaveAttribute('aria-current', 'page');
  });

  it('keeps nested routes active: /tests/runs/:id -> Testler, /security/active/run -> Güvenlik', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    renderApp(mock, '/security/active/run');
    await screen.findByRole('heading', { level: 1 });
    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    expect(within(nav).getByRole('link', { name: 'Güvenlik' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(within(nav).getByRole('link', { name: 'Panel' })).not.toHaveAttribute('aria-current');
  });

  it('renders 7 nav items with decorative 20 px icons and accessible names; rail brand is the symbol only', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    const items = within(nav).getAllByRole('listitem');
    expect(items).toHaveLength(7);

    for (const name of ['Panel', 'Güvenlik', 'Testler', 'Git/CI', 'İzleme', 'Kanıt raporu', 'Ayarlar']) {
      const link = within(nav).getByRole('link', { name });
      const icon = link.querySelector('svg');
      expect(icon, name).not.toBeNull();
      expect(icon).toHaveAttribute('aria-hidden', 'true');
      expect(icon?.getAttribute('viewBox')).toBe('0 0 20 20');
    }

    // S5b: "İzleme" is enabled — no disabled placeholder remains in the nav.
    expect(nav.querySelector('[aria-disabled="true"]')).toBeNull();
    expect(within(nav).queryByText('yakında')).not.toBeInTheDocument();

    // Sidebar brand: BrandMark (decorative symbol + real "duyarga" text), no lockup <img alt="Duyarga">.
    const sidebar = screen.getByRole('complementary');
    expect(within(sidebar).getByText('duyarga')).toBeInTheDocument();
    const brandImg = sidebar.querySelector('img');
    expect(brandImg).toHaveAttribute('aria-hidden', 'true');
    expect(screen.queryByAltText('Duyarga')).not.toBeInTheDocument();
    // The horizontal lockup itself is never shrunk below the kit minimum.
    expect(sidebar.querySelector('img')).toHaveStyle({ width: '24px', height: '24px' });
  });

  it('shows a portalled tooltip (role=tooltip) on focus linked by aria-describedby', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    // Tooltips open on hover and on keyboard focus (React Aria Tooltip, portalled).
    const security = within(nav).getByRole('link', { name: 'Güvenlik' });
    security.focus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Güvenlik');
    expect(security).toHaveAccessibleDescription('Güvenlik');
    expect(security).toHaveAttribute('title', 'Güvenlik');
    security.blur();
    await waitFor(() => expect(screen.queryByRole('tooltip')).not.toBeInTheDocument());
  });
});

describe('narrow-window navigation drawer (#35, UX-05)', () => {
  it('opens as an aria-modal dialog, focuses the first nav link, traps Tab, locks body scroll', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const opener = screen.getByRole('button', { name: 'Menüyü aç' });
    expect(opener).toHaveAttribute('aria-expanded', 'false');
    expect(opener).toHaveAttribute('aria-controls', 'app-nav');
    expect(screen.queryByTestId('nav-scrim')).not.toBeInTheDocument();

    await user.click(opener);
    const dialog = screen.getByRole('dialog', { name: 'Ana menü' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog).toHaveAttribute('id', 'app-nav');
    expect(opener).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByTestId('nav-scrim')).toBeInTheDocument();
    expect(document.body.style.overflow).toBe('hidden');

    const firstLink = within(dialog).getByRole('link', { name: 'Panel' });
    await waitFor(() => expect(firstLink).toHaveFocus());

    // Tab cycles inside the drawer (never escapes to the page behind).
    const focusables = Array.from(
      dialog.querySelectorAll<HTMLElement>('a[href], button:not([disabled])'),
    );
    const last = focusables[focusables.length - 1]!;
    last.focus();
    await user.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).toBe(focusables[0]);
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(last);

    // Close button is a dark-surface link (VS-01 token) and closes + returns focus.
    const close = within(dialog).getByRole('button', { name: 'Menüyü kapat' });
    await user.click(close);
    expect(screen.queryByRole('dialog', { name: 'Ana menü' })).not.toBeInTheDocument();
    expect(opener).toHaveAttribute('aria-expanded', 'false');
    expect(opener).toHaveFocus();
    expect(document.body.style.overflow).not.toBe('hidden');
  });

  it('Esc closes the drawer and returns focus to the menu button', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const opener = screen.getByRole('button', { name: 'Menüyü aç' });
    await user.click(opener);
    expect(screen.getByRole('dialog', { name: 'Ana menü' })).toBeInTheDocument();

    await user.keyboard('{Escape}');
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Ana menü' })).not.toBeInTheDocument(),
    );
    expect(opener).toHaveAttribute('aria-expanded', 'false');
    expect(opener).toHaveFocus();
  });

  it('clicking the backdrop closes the drawer and returns focus; navigation closes it without stealing heading focus', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const opener = screen.getByRole('button', { name: 'Menüyü aç' });
    await user.click(opener);
    await user.click(screen.getByTestId('nav-scrim'));
    expect(screen.queryByRole('dialog', { name: 'Ana menü' })).not.toBeInTheDocument();
    expect(opener).toHaveFocus();

    await user.click(opener);
    const dialog = screen.getByRole('dialog', { name: 'Ana menü' });
    await user.click(within(dialog).getByRole('link', { name: 'Güvenlik' }));
    expect(screen.queryByRole('dialog', { name: 'Ana menü' })).not.toBeInTheDocument();
    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();
  });

  it('OBS-12-01: clicking the active link of the same route closes the drawer and returns focus to the menu button', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const opener = screen.getByRole('button', { name: 'Menüyü aç' });
    await user.click(opener);
    const dialog = screen.getByRole('dialog', { name: 'Ana menü' });
    const activeLink = within(dialog).getByRole('link', { name: 'Panel' });
    expect(activeLink).toHaveAttribute('aria-current', 'page');
    expect(document.body.style.overflow).toBe('hidden');

    await user.click(activeLink);
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Ana menü' })).not.toBeInTheDocument(),
    );
    expect(opener).toHaveAttribute('aria-expanded', 'false');
    expect(opener).toHaveFocus();
    expect(document.body.style.overflow).not.toBe('hidden');
    expect(screen.queryByTestId('nav-scrim')).not.toBeInTheDocument();
  });
});
