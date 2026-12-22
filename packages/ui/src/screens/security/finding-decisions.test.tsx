/**
 * #06 — interactive finding decisions (file-non-changing):
 * leave / accept_risk / clearDecision, bulk selection, counts refresh,
 * decision history, per-card pending, mapped errors and the deterministic
 * "Çöz" guidance panel when no AI key is connected (no file changes).
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';
import {
  GUIDANCE_PANEL_TITLE,
  LEAVE_EXPLANATION,
  OWN_PROPOSAL_SOON,
  RISK_ACCEPT_BODY,
  RISK_ACCEPT_NOTE_LABEL,
  RISK_ACCEPT_TITLE,
} from '../../domain/decisions';

const CRITICAL_ID = '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44';
const SECRET_ID = '0193b7c4-9a02-7d52-8e10-71c2a4b6d909';
const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const SECRET = 'Gömülü sır: AWS erişim anahtarı';
const NEWTONSOFT = 'Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3';

async function openReport() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  const rendered = renderApp(mock, '/security/report');
  await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
  await screen.findByRole('article', { name: CRITICAL });
  return { mock, ...rendered };
}

function card(name: string): HTMLElement {
  return screen.getByRole('article', { name });
}

async function leaveCard(user: ReturnType<typeof renderApp>['user'], name: string) {
  await user.click(within(card(name)).getByRole('button', { name: 'Öyle kalsın / Dokunma' }));
}

describe('#06 E-17 cards expose the B-07 decision actions', () => {
  it('renders Çöz, Öyle kalsın / Dokunma, Risk kabul edildi and a disabled "Kendi önerimi uygula" (yakında)', async () => {
    await openReport();
    const article = card(CRITICAL);

    expect(within(article).getByRole('button', { name: 'Çöz' })).toBeEnabled();
    expect(within(article).getByRole('button', { name: 'Öyle kalsın / Dokunma' })).toBeEnabled();
    expect(
      within(article).getByRole('button', { name: 'Risk kabul edildi olarak işaretle' }),
    ).toBeEnabled();
    const own = within(article).getByRole('button', { name: /Kendi önerimi uygula/ });
    expect(own).toBeDisabled();
    expect(own).toHaveTextContent('yakında');
    expect(within(article).getByText(OWN_PROPOSAL_SOON)).toBeInTheDocument();
    expect(within(article).queryByRole('button', { name: 'Kararı geri al' })).not.toBeInTheDocument();
    // Card checkbox for bulk selection with an accessible name.
    expect(within(article).getByRole('checkbox', { name: `Seç: ${CRITICAL}` })).toBeInTheDocument();
  });
});

describe('#06 "Öyle kalsın / Dokunma" (findings.decide leave) and "[Kararı geri al]"', () => {
  it('sets dokunulmadı (kullanıcı kararı), explains it, refreshes counts and records the history without touching files', async () => {
    const { mock, user } = await openReport();

    await leaveCard(user, CRITICAL);

    await waitFor(() =>
      expect(within(card(CRITICAL)).getByText('dokunulmadı (kullanıcı kararı)')).toBeInTheDocument(),
    );
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('untouched_user_decision');
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getState().aiCalls).toHaveLength(0);

    // Not shown as open / fixed / verified; the fixed explanation is visible.
    expect(within(card(CRITICAL)).queryByText('açık')).not.toBeInTheDocument();
    expect(within(card(CRITICAL)).getByText(LEAVE_EXPLANATION)).toBeInTheDocument();
    expect(within(card(CRITICAL)).getByRole('button', { name: 'Kararı geri al' })).toBeInTheDocument();

    // Counts refresh via evt.findings.updated / invalidation.
    expect(screen.getByRole('button', { name: 'Açık 5' })).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'Dokunulmadı (kullanıcı kararı) 1' }),
    ).toBeInTheDocument();

    // E-18 Karar geçmişi shows who / when / option.
    await user.click(within(card(CRITICAL)).getByRole('button', { name: CRITICAL }));
    const dialog = await screen.findByRole('dialog', { name: CRITICAL });
    await waitFor(() =>
      expect(
        within(dialog).getByText(
          new RegExp(`${TEST_NOW_DISPLAY} • yerel kullanıcı • Öyle kalsın / Dokunma`),
        ),
      ).toBeInTheDocument(),
    );
    expect(within(dialog).queryByText('Henüz karar yok.')).not.toBeInTheDocument();
  });

  it('[Kararı geri al] calls findings.clearDecision and returns the finding to açık', async () => {
    const { mock, user } = await openReport();
    await leaveCard(user, CRITICAL);
    await waitFor(() => expect(mock.getFindingStatus(CRITICAL_ID)).toBe('untouched_user_decision'));

    await user.click(within(card(CRITICAL)).getByRole('button', { name: 'Kararı geri al' }));

    await waitFor(() => expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open'));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Açık 6' })).toBeInTheDocument(),
    );
    expect(within(card(CRITICAL)).getByText('açık')).toBeInTheDocument();
    expect(within(card(CRITICAL)).queryByRole('button', { name: 'Kararı geri al' })).not.toBeInTheDocument();
  });

  it('keeps the decision after a relaunch (same store session)', async () => {
    const { mock, user, unmount } = await openReport();
    await leaveCard(user, SECRET);
    await waitFor(() => expect(mock.getFindingStatus(SECRET_ID)).toBe('untouched_user_decision'));
    unmount();

    renderApp(mock, '/security/report');
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
    const article = await screen.findByRole('article', { name: SECRET });
    expect(within(article).getByText('dokunulmadı (kullanıcı kararı)')).toBeInTheDocument();
    expect(within(article).getByText(LEAVE_EXPLANATION)).toBeInTheDocument();
  });
});

describe('#06 "Risk kabul edildi olarak işaretle" confirmation dialog', () => {
  it('shows the fixed confirmation copy, optional note, [Vazgeç] keeps the status, [İşaretle] records the decision + note', async () => {
    const { mock, user } = await openReport();
    await user.click(
      within(card(CRITICAL)).getByRole('button', { name: 'Risk kabul edildi olarak işaretle' }),
    );

    const dialog = await screen.findByRole('dialog', { name: RISK_ACCEPT_TITLE });
    // Focus starts on the heading; the primary action is not autofocused.
    await waitFor(() =>
      expect(within(dialog).getByRole('heading', { level: 2, name: RISK_ACCEPT_TITLE })).toHaveFocus(),
    );
    expect(within(dialog).getByRole('button', { name: 'İşaretle' })).not.toHaveFocus();
    expect(within(dialog).getByText(RISK_ACCEPT_BODY)).toBeInTheDocument();
    expect(within(dialog).getByLabelText(RISK_ACCEPT_NOTE_LABEL)).toBeInTheDocument();

    // Esc / Vazgeç does nothing.
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: RISK_ACCEPT_TITLE })).not.toBeInTheDocument());
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');

    // Confirm with a note.
    await user.click(
      within(card(CRITICAL)).getByRole('button', { name: 'Risk kabul edildi olarak işaretle' }),
    );
    const dialog2 = await screen.findByRole('dialog', { name: RISK_ACCEPT_TITLE });
    await user.type(within(dialog2).getByLabelText(RISK_ACCEPT_NOTE_LABEL), 'Q1 planinda kabul edildi');
    await user.click(within(dialog2).getByRole('button', { name: 'İşaretle' }));

    await waitFor(() => expect(mock.getFindingStatus(CRITICAL_ID)).toBe('risk_accepted'));
    await waitFor(() =>
      expect(within(card(CRITICAL)).getByText('risk kabul edildi')).toBeInTheDocument(),
    );
    expect(within(card(CRITICAL)).getByRole('button', { name: 'Kararı geri al' })).toBeInTheDocument();

    // History carries the option, note and actor.
    await user.click(within(card(CRITICAL)).getByRole('button', { name: CRITICAL }));
    const drawer = await screen.findByRole('dialog', { name: CRITICAL });
    await waitFor(() =>
      expect(within(drawer).getByText(/Not: Q1 planinda kabul edildi/)).toBeInTheDocument(),
    );
    expect(within(drawer).getAllByText(/Risk kabul edildi olarak işaretle/).length).toBeGreaterThan(0);
  });
});

describe('#06 "Çöz" without an AI key (deterministic guidance, no file change)', () => {
  it('opens the guidance panel with steps + safe example and never calls the AI/fix endpoints', async () => {
    const { mock, user } = await openReport();

    await user.click(within(card(CRITICAL)).getByRole('button', { name: 'Çöz' }));

    const article = card(CRITICAL);
    expect(within(article).getByText(GUIDANCE_PANEL_TITLE)).toBeInTheDocument();
    expect(
      within(article).getByText('BinaryFormatter yerine tür listesiyle sınırlı bir serileştirici kullanın.'),
    ).toBeInTheDocument();
    expect(within(article).getByText('BinaryFormatter kullanımını kaldırın.')).toBeInTheDocument();
    expect(within(article).getByText(/JsonSerializerOptions/)).toBeInTheDocument();
    const panel = within(article).getByRole('region', {
      name: 'Deterministik düzeltme yönlendirmesi',
    });
    expect(within(panel).getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();
    expect(within(panel).getByRole('button', { name: /Kendi önerimi uygula/ })).toBeDisabled();
    expect(within(panel).getByRole('button', { name: 'Kapat' })).toBeInTheDocument();

    // Nothing changed: no AI call, no fix, no decision; status stays açık.
    expect(mock.getState().aiCalls).toHaveLength(0);
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    await user.click(within(panel).getByRole('button', { name: 'Kapat' }));
    expect(within(article).queryByText(GUIDANCE_PANEL_TITLE)).not.toBeInTheDocument();
  });

  it('[AI anahtarı bağla] in the guidance panel opens Settings → AI (E-07)', async () => {
    const { user } = await openReport();
    await user.click(within(card(CRITICAL)).getByRole('button', { name: 'Çöz' }));
    const article = card(CRITICAL);
    await user.click(
      within(article).getByRole('button', { name: 'AI anahtarı bağla' }),
    );
    expect(await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' })).toBeInTheDocument();
  });
});

describe('#06 bulk selection bar', () => {
  it('applies the same non-file-changing option to all selected findings, refreshes counts and clears the selection', async () => {
    const { mock, user } = await openReport();

    await user.click(within(card(CRITICAL)).getByRole('checkbox', { name: `Seç: ${CRITICAL}` }));
    await user.click(within(card(SECRET)).getByRole('checkbox', { name: `Seç: ${SECRET}` }));

    const bulk = screen.getByTestId('bulk-bar');
    expect(bulk).toHaveTextContent('2 seçildi');
    // Bulk "Çöz" is not enabled in this round; leave/accept_risk are.
    expect(within(bulk).getByRole('button', { name: /Çöz/ })).toBeDisabled();

    await user.click(within(bulk).getByRole('button', { name: 'Öyle kalsın / Dokunma' }));

    await waitFor(() => expect(mock.getFindingStatus(CRITICAL_ID)).toBe('untouched_user_decision'));
    expect(mock.getFindingStatus(SECRET_ID)).toBe('untouched_user_decision');
    await waitFor(() => expect(screen.queryByTestId('bulk-bar')).not.toBeInTheDocument());
    expect(within(card(CRITICAL)).getByText('dokunulmadı (kullanıcı kararı)')).toBeInTheDocument();
    expect(within(card(SECRET)).getByText('dokunulmadı (kullanıcı kararı)')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Açık 4' })).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'Dokunulmadı (kullanıcı kararı) 2' }),
    ).toBeInTheDocument();
  });

  it('bulk risk acceptance uses one confirmation dialog and one decide call for all selected ids', async () => {
    const { mock, user } = await openReport();
    await user.click(within(card(CRITICAL)).getByRole('checkbox', { name: `Seç: ${CRITICAL}` }));
    await user.click(within(card(NEWTONSOFT)).getByRole('checkbox', { name: `Seç: ${NEWTONSOFT}` }));
    await user.click(
      within(screen.getByTestId('bulk-bar')).getByRole('button', {
        name: 'Risk kabul edildi olarak işaretle',
      }),
    );
    const dialog = await screen.findByRole('dialog', { name: RISK_ACCEPT_TITLE });
    await user.click(within(dialog).getByRole('button', { name: 'İşaretle' }));
    await waitFor(() =>
      expect(mock.getFindingStatus(CRITICAL_ID)).toBe('risk_accepted'),
    );
    expect(
      mock.getFindingStatus('0193b7c4-9a03-7d52-8e10-71c2a4b6d910'),
    ).toBe('risk_accepted');
    expect(await screen.findByRole('button', { name: 'Risk kabul edildi 2' })).toBeInTheDocument();
  });
});

describe('#06 per-card pending state, errors and status filters', () => {
  it('disables the card actions while the decision is in flight and shows Kaydediliyor…', async () => {
    const { mock, user } = await openReport();
    const release = mock.hold('findings.decide');
    await user.click(within(card(CRITICAL)).getByRole('button', { name: 'Öyle kalsın / Dokunma' }));

    expect(within(card(CRITICAL)).getByRole('button', { name: 'Öyle kalsın / Dokunma' })).toBeDisabled();
    expect(within(card(CRITICAL)).getByText('Kaydediliyor…')).toBeInTheDocument();
    // Other cards stay usable.
    expect(within(card(SECRET)).getByRole('button', { name: 'Öyle kalsın / Dokunma' })).toBeEnabled();

    await act(async () => {
      release();
    });
    await waitFor(() => expect(mock.getFindingStatus(CRITICAL_ID)).toBe('untouched_user_decision'));
    expect(within(card(CRITICAL)).queryByText('Kaydediliyor…')).not.toBeInTheDocument();
  });

  it('maps a decide failure to Turkish copy and leaves the status unchanged (English diagnostic hidden)', async () => {
    const { mock, user } = await openReport();
    mock.failNext('findings.decide', {
      code: 'DB_WRITE_FAILED',
      message: 'database is locked: raw diagnostic',
    });

    await leaveCard(user, CRITICAL);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Karar kaydedilemedi; durum değişmedi.');
    expect(alert).toHaveTextContent('Kayıt yazılamadı (disk dolu veya klasör izni yok)');
    expect(alert.textContent).not.toContain('database is locked');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(within(card(CRITICAL)).getByText('açık')).toBeInTheDocument();
  });

  it('filters by all five status chips (including statuses with zero counts)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    // Seed three statuses through the core-shaped API before opening the report.
    await mock.call({
      id: 'decide-leave',
      method: 'findings.decide',
      params: { finding_ids: [SECRET_ID], option: 'leave' },
    });
    await mock.call({
      id: 'decide-risk',
      method: 'findings.decide',
      params: { finding_ids: [CRITICAL_ID], option: 'accept_risk', note: 'kabul' },
    });
    const { user } = renderApp(mock, '/security/report');
    await screen.findByRole('article', { name: CRITICAL });

    expect(screen.getByRole('button', { name: 'Açık 4' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Dokunulmadı (kullanıcı kararı) 1' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Risk kabul edildi 1' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Düzeltildi (doğrulanmadı) 0' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Doğrulandı 0' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Dokunulmadı (kullanıcı kararı) 1' }));
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: SECRET })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Dokunulmadı (kullanıcı kararı) 1' }));
    await user.click(screen.getByRole('button', { name: 'Risk kabul edildi 1' }));
    await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(1));
    expect(screen.getByRole('article', { name: CRITICAL })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Risk kabul edildi 1' }));
    await user.click(screen.getByRole('button', { name: 'Doğrulandı 0' }));
    expect(await screen.findByText('Filtreye uyan bulgu yok.')).toBeInTheDocument();
  });
});
