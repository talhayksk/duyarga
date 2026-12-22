/**
 * #08 + #07 — approved AI fix flow:
 * E-13 context approval (items, not-sent, preview, no remember, approve/deny,
 * waiting/İptal, Esc, focus), E-20 diff approval (+/− markers + spoken words,
 * reject, confirmations), E-21 applying/rescan driven by events with the three
 * result variants (verified / still open / unverified) and persistent revert,
 * APPROVAL_CONTEXT_CHANGED reopen, APPROVAL_ALREADY_DECIDED idempotency and
 * mapped AI error states.
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';
import {
  CONTEXT_CANCEL,
  CONTEXT_DENIED_TOAST,
  CONTEXT_DIALOG_TITLE,
  CONTEXT_PREVIEW_HIDE,
  CONTEXT_PREVIEW_SHOW,
  CONTEXT_WAITING,
  E21_BACK_TO_REPORT,
  E21_CANCEL_RESCAN,
  E21_INSPECT_NEW,
  E21_REVERT,
  E21_REVERTED_MESSAGE,
  E21_UNVERIFIED_MESSAGE,
  FIX_APPROVAL_TITLE,
  FIX_APPROVE,
  FIX_AUTO_RESCAN_COPY,
  FIX_CONFIRMATION_HINT,
  FIX_NEW_PROPOSAL,
  FIX_REJECT,
  FIX_REJECTED_TOAST,
  FIX_REVERSIBLE_COPY,
  FIX_TEST_EXPECTATION_CHECKBOX,
  FIX_TEST_EXPECTATION_WARNING,
  e21VerifiedMessage,
  fixContextChangedMessage,
} from '../../domain/decisions';
import type { MockTransport } from '../../ipc/mock/MockTransport';

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const CRITICAL_ID = '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44';
const FIX_FILE = 'src/Siparis.Api/Services/OrderImportService.cs';

async function openReportWithAi() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
  const rendered = renderApp(mock, '/security/report');
  await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
  await screen.findByRole('article', { name: CRITICAL });
  return { mock, ...rendered };
}

type User = ReturnType<typeof renderApp>['user'];

async function startSolve(user: User): Promise<HTMLElement> {
  const article = screen.getByRole('article', { name: CRITICAL });
  await user.click(within(article).getByRole('button', { name: 'Çöz' }));
  return screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
}

async function finishAiCall(_mock: MockTransport): Promise<HTMLElement> {
  return screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
}

async function advanceRescanToResult(mock: MockTransport): Promise<void> {
  for (let i = 0; i < 6; i += 1) {
    await act(async () => {
      mock.advanceRescan();
    });
  }
}

async function openDiffApproval(mock: MockTransport, user: User): Promise<HTMLElement> {
  const context = await startSolve(user);
  await user.click(within(context).getByRole('button', { name: 'Onayla ve gönder' }));
  return finishAiCall(mock);
}

describe('#08 E-13 AI context approval dialog', () => {
  it('shows provider, sent items with sizes + preview toggle, not-sent list, single-use note and no "remember" option; focus starts on the heading', async () => {
    const { mock, user } = await openReportWithAi();
    const dialog = await startSolve(user);

    await waitFor(() =>
      expect(
        within(dialog).getByRole('heading', { level: 2, name: CONTEXT_DIALOG_TITLE }),
      ).toHaveFocus(),
    );
    expect(within(dialog).getByRole('button', { name: 'Onayla ve gönder' })).not.toHaveFocus();
    expect(
      within(dialog).getByText(
        /Aşağıdaki içerik OpenAI sağlayıcısına gönderilecek\. Bu onay yalnızca bu çağrı için geçerlidir\./,
      ),
    ).toBeInTheDocument();

    const sent = within(dialog).getByRole('list', { name: 'Gönderilecek' });
    const sentItems = within(sent).getAllByRole('listitem');
    expect(sentItems).toHaveLength(2);
    expect(sent.textContent).toContain('Bulgu bilgisi: CWE-502, başlık, dosya yolu, satır');
    expect(sent.textContent).toContain('412 B');
    expect(sent.textContent).toContain('Dosya bölümü: OrderImportService.cs satır');
    expect(sent.textContent).toContain('1,2 KB');

    // Preview is optional (collapsed by default) and keyboard-operable.
    expect(within(dialog).queryByLabelText(/Bulgu bilgisi.*önizlemesi/)).not.toBeInTheDocument();
    const previewButtons = within(dialog).getAllByRole('button', { name: CONTEXT_PREVIEW_SHOW });
    expect(previewButtons.length).toBeGreaterThanOrEqual(2);
    await user.click(previewButtons[0]!);
    expect(previewButtons[0]).toHaveAttribute('aria-expanded', 'true');
    expect(within(dialog).getByRole('button', { name: CONTEXT_PREVIEW_HIDE })).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/Bulgu bilgisi.*önizlemesi/)).toHaveTextContent(
      /Başlık: Güvenli olmayan deserialization/,
    );

    const notSent = within(dialog).getByRole('list', { name: 'Gönderilmeyecek' });
    expect(within(notSent).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      'Projenin geri kalanı',
      'Diğer dosyalar',
      'Diğer bulgular',
    ]);

    // No "remember" checkbox anywhere (K2); approval is per call.
    expect(within(dialog).queryByRole('checkbox')).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/hatırla/i)).not.toBeInTheDocument();

    // Nothing is sent before approval; only the ai_calls row exists.
    expect(mock.getState().aiCalls).toHaveLength(1);
    expect(mock.getState().aiCalls[0]!.status).toBe('awaiting_approval');
  });

  it('[Vazgeç] / Esc denies the call, records the ret and sends nothing; focus returns to the trigger', async () => {
    const { mock, user } = await openReportWithAi();
    const trigger = screen.getByRole('article', { name: CRITICAL });
    const solveButton = within(trigger).getByRole('button', { name: 'Çöz' });
    solveButton.focus();
    const dialog = await startSolve(user);
    expect(dialog).toBeInTheDocument();

    await user.keyboard('{Escape}');

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(CONTEXT_DENIED_TOAST);
    expect(mock.getState().aiCalls[0]!.status).toBe('denied');
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    await waitFor(() => expect(solveButton).toHaveFocus());

    // Explicit [Vazgeç] also denies (new call).
    const dialog2 = await startSolve(user);
    await user.click(within(dialog2).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls).toHaveLength(2);
    expect(mock.getState().aiCalls[1]!.status).toBe('denied');
  });

  it('[Onayla ve gönder] shows "Yanıt bekleniyor…" (role=status) while in flight and [İptal] cancels + records the ret', async () => {
    const { mock, user } = await openReportWithAi();
    const dialog = await startSolve(user);
    const release = mock.hold('ai.decide');
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve gönder' }));

    const waiting = await screen.findByText(CONTEXT_WAITING);
    expect(waiting).toHaveAttribute('role', 'status');
    expect(mock.getState().aiCalls[0]!.status).toBe('awaiting_approval');
    const cancel = within(screen.getByRole('dialog')).getByRole('button', { name: CONTEXT_CANCEL });
    await user.click(cancel);
    await act(async () => {
      release();
    });

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls[0]!.status).toBe('denied');
    expect(mock.getState().fixes).toHaveLength(0);
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(CONTEXT_DENIED_TOAST);
  });

  it('maps provider errors to Turkish copy inside the dialog (offline via failed call, timeout via error envelope)', async () => {
    const { mock, user } = await openReportWithAi();
    mock.queueAiCallFailure('AI_OFFLINE');
    const dialog = await startSolve(user);
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve gönder' }));

    const errorDialog = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    const alert = await within(errorDialog).findByRole('alert');
    expect(alert).toHaveTextContent('AI sağlayıcısına ulaşılamadı (çevrimdışı). Bağlam gönderilmedi.');
    expect(mock.getState().aiCalls[0]!.status).toBe('failed');
    expect(mock.getState().fixes).toHaveLength(0);
    await user.click(within(errorDialog).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // ai.decide rejection path (timeout) shows the mapped copy too.
    mock.failNext('ai.decide', { code: 'AI_TIMEOUT', message: 'gateway timeout' });
    const dialog2 = await startSolve(user);
    await user.click(within(dialog2).getByRole('button', { name: 'Onayla ve gönder' }));
    const alert2 = await within(
      await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE }),
    ).findByRole('alert');
    expect(alert2).toHaveTextContent('AI sağlayıcısı zaman aşımına uğradı');
    expect(alert2.textContent).not.toContain('gateway timeout');
  });
});

describe('#08 E-20 diff approval', () => {
  it('renders files, +/− diff rows with screen-reader words (not colour only), reversible + rescan copy and [Vazgeç]/[Onayla ve uygula]', async () => {
    const { mock, user } = await openReportWithAi();
    const approval = await openDiffApproval(mock, user);

    await waitFor(() =>
      expect(
        within(approval).getByRole('heading', { level: 2, name: FIX_APPROVAL_TITLE }),
      ).toHaveFocus(),
    );
    const applyButton = within(approval).getByRole('button', { name: FIX_APPROVE });
    expect(applyButton).not.toHaveFocus();
    expect(within(approval).getByText(/1 dosya değişecek: src\/Siparis\.Api\/Services\/OrderImportService\.cs \(\+\d+ −\d+\)\./)).toBeInTheDocument();
    expect(within(approval).getByText(FIX_REVERSIBLE_COPY)).toBeInTheDocument();
    expect(within(approval).getByText(FIX_AUTO_RESCAN_COPY)).toBeInTheDocument();

    const diff = within(approval).getByTestId('diff-viewer');
    const addRows = diff.querySelectorAll('tr[data-kind="add"]');
    const delRows = diff.querySelectorAll('tr[data-kind="del"]');
    expect(addRows.length).toBeGreaterThan(0);
    expect(delRows.length).toBeGreaterThan(0);
    expect(addRows[0]!.textContent).toContain('Eklendi:');
    expect(addRows[0]!.textContent).toContain('+');
    expect(
      [...addRows].map((row) => row.textContent ?? '').join('\n'),
    ).toContain('JsonSerializerOptions');
    expect(delRows[0]!.textContent).toContain('Çıkarıldı:');
    expect(delRows[0]!.textContent).toContain('−');
    expect(
      [...delRows].map((row) => row.textContent ?? '').join('\n'),
    ).toContain('BinaryFormatter');
    expect(within(diff).getAllByText('Eklendi:').length).toBe(addRows.length);
    expect(within(diff).getByRole('table')).toBeInTheDocument();
    expect(diff.querySelector('caption')?.textContent).toContain('satır satır diff');

    // Still only a pending approval; no file change before approval.
    expect(mock.getState().approvals).toHaveLength(1);
    expect(mock.getState().approvals[0]!.status).toBe('pending');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');

    // [Vazgeç] rejects the proposal: no file changes, finding stays open.
    await user.click(within(approval).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().fixes[0]!.state).toBe('rejected');
    // BE `fix.reject` invalidates the pending approval (reason 'fix_rejected').
    expect(mock.getState().approvals[0]!.status).toBe('invalidated');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(FIX_REJECTED_TOAST);
  });

  it('requires the test expectation confirmation checkbox when the proposal changes test expectations', async () => {
    const { mock, user } = await openReportWithAi();
    mock.setNextFixTestExpectationChange(true);
    const context = await startSolve(user);
    await user.click(within(context).getByRole('button', { name: 'Onayla ve gönder' }));
    const approval = await finishAiCall(mock);

    expect(within(approval).getByText(FIX_TEST_EXPECTATION_WARNING)).toBeInTheDocument();
    const checkbox = within(approval).getByRole('checkbox', {
      name: FIX_TEST_EXPECTATION_CHECKBOX,
    });
    expect(checkbox).not.toBeChecked();
    const applyButton = within(approval).getByRole('button', { name: FIX_APPROVE });
    expect(applyButton).toBeDisabled();
    expect(applyButton).toHaveAccessibleDescription(FIX_CONFIRMATION_HINT);
    expect(within(approval).getByText(FIX_CONFIRMATION_HINT)).toBeInTheDocument();

    await user.click(checkbox);
    expect(applyButton).toBeEnabled();
    await user.click(applyButton);
    expect(await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' })).toBeInTheDocument();
    await advanceRescanToResult(mock);
    await screen.findByRole('heading', { level: 3, name: e21VerifiedMessage(TEST_NOW_DISPLAY) });
    expect(mock.getState().approvals[0]!.status).toBe('executed');
  });

  it('treats APPROVAL_ALREADY_DECIDED as idempotent (no error shown) and closes the dialog', async () => {
    const { mock, user } = await openReportWithAi();
    const approval = await openDiffApproval(mock, user);
    mock.failNext('approvals.decide', {
      code: 'APPROVAL_ALREADY_DECIDED',
      message: 'already decided',
      details: { decision: 'approve' },
    });
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByTestId('app-announcer').textContent ?? '').not.toContain('zaten');
  });
});

describe('#08 E-21 applying + rescan results', () => {
  it('verified: steps advance from events, result is evidence-backed, focus moves to the result heading, [Geri al] reverts and persists', async () => {
    const { mock, user } = await openReportWithAi();
    const approval = await openDiffApproval(mock, user);
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));

    // Applying dialog starts on the E-21 flow (steps are text, not colour-only).
    const flowDialog = await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    expect(within(flowDialog).getByText(/Uygulanıyor — tamamlandı/)).toBeInTheDocument();
    expect(
      within(flowDialog).getByText(/Geri dönüş noktası oluşturuldu — tamamlandı/),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(within(flowDialog).getByText(/Yeniden taranıyor \(1\/6\) — sürüyor/)).toBeInTheDocument(),
    );
    expect(mock.getState().fixes[0]!.state).toBe('applied');
    expect(mock.getState().approvals[0]!.status).toBe('executed');

    // Rescan progress events update the (N/M) counter.
    await act(async () => {
      mock.advanceRescan();
      mock.advanceRescan();
      mock.advanceRescan();
    });
    await waitFor(() =>
      expect(within(screen.getByRole('dialog')).getByText(/Yeniden taranıyor \(4\/6\) — sürüyor/)).toBeInTheDocument(),
    );
    await advanceRescanToResult(mock);

    const resultHeading = await screen.findByRole('heading', {
      level: 3,
      name: e21VerifiedMessage(TEST_NOW_DISPLAY),
    });
    await waitFor(() => expect(resultHeading).toHaveFocus());
    expect(mock.getState().fixes[0]!.rescan_outcome).toBe('verified');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('verified');
    expect(screen.getByRole('button', { name: E21_REVERT })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: E21_BACK_TO_REPORT })).toBeInTheDocument();

    // Persistent [Geri al]: one action, files restored, finding back to açık.
    await user.click(screen.getByRole('button', { name: E21_REVERT }));
    await waitFor(() => expect(screen.getByText(E21_REVERTED_MESSAGE)).toBeInTheDocument());
    expect(mock.getState().fixes[0]!.state).toBe('reverted');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');

    await user.click(screen.getByRole('button', { name: E21_BACK_TO_REPORT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const article = await screen.findByRole('article', { name: CRITICAL });
    await waitFor(() => expect(within(article).getByText('açık')).toBeInTheDocument());
  });

  it('still open: keeps the finding açık with a "hâlâ açık" note, explains the reason and offers a new proposal', async () => {
    const { mock, user } = await openReportWithAi();
    mock.queueRescanOutcome('still_open');
    const approval = await openDiffApproval(mock, user);
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await advanceRescanToResult(mock);

    const heading = await screen.findByRole('heading', {
      level: 3,
      name: 'Hâlâ açık — yeniden taramada bulgu yine üretildi.',
    });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(screen.getByText('Gerekçe: yeniden tarama bulguyu yine üretti.')).toBeInTheDocument();
    expect(screen.getByText('Yeni öneri hazır.')).toBeInTheDocument();
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(mock.getState().fixes[0]!.rescan_outcome).toBe('still_open');
    expect(screen.getByRole('button', { name: E21_INSPECT_NEW })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Kendi önerimi uygula/ })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: E21_BACK_TO_REPORT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const article = await screen.findByRole('article', { name: CRITICAL });
    expect(within(article).getByText('açık')).toBeInTheDocument();
    expect(within(article).getByText('hâlâ açık')).toBeInTheDocument();

    // "Yeni öneriyi incele" starts a fresh AI call (E-13 again, per-call approval).
    mock.queueRescanOutcome('verified');
    const approval2 = await openDiffApproval(mock, user);
    await user.click(within(approval2).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await screen.findByRole('button', { name: E21_CANCEL_RESCAN });
  });

  it('unverified: cancelling the rescan yields "düzeltildi (doğrulanmadı)" and never "doğrulandı"', async () => {
    const { mock, user } = await openReportWithAi();
    const approval = await openDiffApproval(mock, user);
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    const flowDialog = await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await waitFor(() =>
      expect(within(flowDialog).getByText(/Yeniden taranıyor \(1\/6\)/)).toBeInTheDocument(),
    );
    await user.click(screen.getByRole('button', { name: E21_CANCEL_RESCAN }));

    const heading = await screen.findByRole('heading', {
      level: 3,
      name: E21_UNVERIFIED_MESSAGE,
    });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(mock.getState().fixes[0]!.rescan_outcome).toBe('unverified');
    expect(mock.getState().scans[0]!.status).toBe('cancelled');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('fixed_unverified');
    expect(screen.queryByText(/Doğrulandı —/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Yeniden tara' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: E21_REVERT })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: E21_BACK_TO_REPORT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const article = await screen.findByRole('article', { name: CRITICAL });
    await waitFor(() =>
      expect(within(article).getByText('düzeltildi (doğrulanmadı)')).toBeInTheDocument(),
    );
  });
});

describe('#08 APPROVAL_CONTEXT_CHANGED and drawer entry', () => {
  it('reopens E-20 with the refreshed content and the "… onaydan önce değişti; öneri artık uygulanamaz." message; [Yeni öneri iste] starts a new call', async () => {
    const { mock, user } = await openReportWithAi();
    const approval = await openDiffApproval(mock, user);
    mock.queueContextChange(FIX_FILE);

    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(fixContextChangedMessage(FIX_FILE));
    expect(alert).toHaveTextContent(
      `${FIX_FILE} onaydan önce değişti; öneri artık uygulanamaz.`,
    );
    const dialog = screen.getByRole('dialog', { name: FIX_APPROVAL_TITLE });
    // The refreshed E-20 content is still visible while the stale proposal cannot be applied.
    expect(within(dialog).getByTestId('diff-viewer')).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: FIX_APPROVE })).not.toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: FIX_NEW_PROPOSAL })).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: FIX_REJECT })).toBeInTheDocument();
    expect(mock.getState().fixes[0]!.state).toBe('invalidated');
    expect(mock.getState().approvals[0]!.status).toBe('invalidated');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');

    await user.click(within(dialog).getByRole('button', { name: FIX_NEW_PROPOSAL }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(context).toBeInTheDocument();
    expect(mock.getState().aiCalls).toHaveLength(2);
  });

  it('E-18 drawer [Çöz] with AI connected closes the drawer and opens E-13', async () => {
    const { user } = await openReportWithAi();
    await user.click(within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: CRITICAL }));
    const drawer = await screen.findByRole('dialog', { name: CRITICAL });
    await user.click(within(drawer).getByRole('button', { name: 'Çöz' }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(context).toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: CRITICAL })).not.toBeInTheDocument();
  });
});
