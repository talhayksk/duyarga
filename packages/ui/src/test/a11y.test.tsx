import { describe, expect, it } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { createMock, renderApp, seedReady } from './renderApp';

describe('accessibility behaviours (WCAG 2.1 AA subset)', () => {
  it('moves focus to the screen heading on load and after navigating to the next screen', async () => {
    const mock = createMock();
    const { user } = renderApp(mock);

    const heading = await screen.findByRole('heading', {
      level: 1,
      name: 'Verileriniz cihazınızda kalır',
    });
    await waitFor(() => expect(heading).toHaveFocus());

    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));
    const nextHeading = await screen.findByRole('heading', {
      level: 1,
      name: 'Çalışma klasörü seçimi',
    });
    await waitFor(() => expect(nextHeading).toHaveFocus());
  });

  it('"İçeriğe geç" skip link moves focus to the main landmark of the shell', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');

    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    await user.click(screen.getByRole('link', { name: 'İçeriğe geç' }));
    expect(screen.getByRole('main')).toHaveFocus();
  });

  it('the E-18 drawer is a modal dialog with focus trapped and returns focus on close', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/security/report');

    const trigger = await screen.findByRole('button', {
      name: 'Güvenli olmayan deserialization (BinaryFormatter)',
    });
    await user.click(trigger);

    const dialog = await screen.findByRole('dialog', {
      name: 'Güvenli olmayan deserialization (BinaryFormatter)',
    });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog.contains(document.activeElement)).toBe(true);

    await user.click(screen.getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('E-01 consent heading uses a real heading hierarchy (h1 followed by h2 blocks)', async () => {
    const mock = createMock();
    renderApp(mock);
    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });
    const h2s = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent);
    expect(h2s).toEqual([
      'Cihazınızda kalır',
      'Dışarı yalnız şu durumlarda veri çıkar:',
      'Kullanım verisi/telemetri',
      'Sonradan okuyabilirsiniz',
    ]);
  });
});
