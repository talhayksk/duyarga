import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady } from './renderApp';
import {
  CONTEXT_DIALOG_TITLE,
  FIX_APPROVAL_TITLE,
  FIX_REJECT,
  LEAVE_EXPLANATION,
  OWN_PROPOSAL_LABEL,
  OWN_PROPOSAL_SUBMIT_EDIT,
  OWN_PROPOSAL_TITLE,
  OWN_EDITOR_TITLE,
} from '../domain/decisions';

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';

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

  it('E-13 context dialog: aria-modal, focus on heading (not the primary button), focus trap and Esc returns focus to the trigger', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const { user } = renderApp(mock, '/security/report');
    const article = await screen.findByRole('article', { name: CRITICAL });
    const trigger = within(article).getByRole('button', { name: 'Çöz' });
    trigger.focus();
    await user.click(trigger);

    const dialog = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const heading = within(dialog).getByRole('heading', { level: 2, name: CONTEXT_DIALOG_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(within(dialog).getByRole('button', { name: 'Onayla ve gönder' })).not.toHaveFocus();

    for (let i = 0; i < 12; i += 1) await user.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('E-20 approval dialog: heading focus, primary not autofocused and focus trapped inside the modal', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const { user } = renderApp(mock, '/security/report');
    const article = await screen.findByRole('article', { name: CRITICAL });
    await user.click(within(article).getByRole('button', { name: 'Çöz' }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: 'Onayla ve gönder' }));

    const dialog = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const heading = within(dialog).getByRole('heading', { level: 2, name: FIX_APPROVAL_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(within(dialog).getByRole('button', { name: 'Onayla ve uygula' })).not.toHaveFocus();

    for (let i = 0; i < 14; i += 1) await user.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);

    await user.click(within(dialog).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('#06 decision status changes are announced with role="status" (polite live region)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/security/report');
    const article = await screen.findByRole('article', { name: CRITICAL });
    await user.click(within(article).getByRole('button', { name: 'Öyle kalsın / Dokunma' }));

    const explanation = await within(await screen.findByRole('article', { name: CRITICAL })).findByText(
      LEAVE_EXPLANATION,
    );
    expect(explanation).toHaveAttribute('role', 'status');
  });

  it('E-19 instruction dialog and B-03 editor: aria-modal, heading focus, focus trap and Esc returns focus to the trigger (#09)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/security/report');
    const article = await screen.findByRole('article', { name: CRITICAL });
    const trigger = within(article).getByRole('button', { name: 'Kendi önerimi uygula' });
    trigger.focus();
    await user.click(trigger);

    const dialog = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const heading = within(dialog).getByRole('heading', { level: 2, name: OWN_PROPOSAL_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT })).not.toHaveFocus();

    for (let i = 0; i < 10; i += 1) await user.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);

    // Textarea is labelled and linked to its hint/counter via aria-describedby.
    const textarea = within(dialog).getByLabelText(OWN_PROPOSAL_LABEL);
    expect(textarea.getAttribute('aria-describedby')).toContain('own-proposal-hint');
    expect(textarea.getAttribute('aria-describedby')).toContain('own-proposal-counter');

    // Esc closes E-19 and returns focus to the card trigger.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());

    // B-03 editor is also a modal dialog with heading focus.
    await user.click(trigger);
    const again = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    await user.type(within(again).getByLabelText(OWN_PROPOSAL_LABEL), 'System.Text.Json kullan');
    await user.click(within(again).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    const editor = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
    expect(editor).toHaveAttribute('aria-modal', 'true');
    await waitFor(() =>
      expect(within(editor).getByRole('heading', { level: 2, name: OWN_EDITOR_TITLE })).toHaveFocus(),
    );
  });
});
