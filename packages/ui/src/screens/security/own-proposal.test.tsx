/**
 * #09 — "Kendi önerimi uygula" flow:
 *  - E-19 instruction dialog (label, example placeholder, char counter, validation
 *    linked with aria-describedby/aria-invalid, AI vs no-AI action buttons).
 *  - AI path: [Diff'e çevir] → fix.prepareAi({mode:'own_proposal', instruction})
 *    → E-13 (manifest includes the instruction) → E-20 (instruction shown) →
 *    E-21 verified → revert; typed instruction recorded in the decision history.
 *  - No-AI path (B-03 editor): [Düzeltmeyi kendim düzenleyeceğim] → before/after
 *    textareas + finding file → fix.prepareUserDiff → E-20 → apply/rescan/revert;
 *    unsaved-changes confirmation; guard error mapped to Turkish; expectation
 *    confirmation on E-20; instruction preserved into the flow.
 *  - Entry points: card, E-18 drawer, guidance panel and E-21 "hâlâ açık".
 */
import { describe, expect, it } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import {
  CONTEXT_DIALOG_TITLE,
  CONTEXT_PREVIEW_SHOW,
  E21_REVERTED_MESSAGE,
  FIX_APPROVAL_TITLE,
  FIX_APPROVE,
  FIX_REJECT,
  FIX_TEST_EXPECTATION_CHECKBOX,
  OWN_EDITOR_AFTER_LABEL,
  OWN_EDITOR_BEFORE_LABEL,
  OWN_EDITOR_FILE_LABEL,
  OWN_EDITOR_LEAVE_CONFIRM,
  OWN_EDITOR_LEAVE_STAY,
  OWN_EDITOR_LEAVE_TITLE,
  OWN_EDITOR_NO_FILE,
  OWN_EDITOR_SUBMIT,
  OWN_EDITOR_TITLE,
  OWN_EDITOR_EMPTY_ERROR,
  OWN_EDITOR_UNCHANGED_ERROR,
  OWN_PROPOSAL_CANCEL,
  OWN_PROPOSAL_EMPTY_ERROR,
  OWN_PROPOSAL_LABEL,
  OWN_PROPOSAL_MAX,
  OWN_PROPOSAL_NO_AI_NOTE,
  OWN_PROPOSAL_PLACEHOLDER,
  OWN_PROPOSAL_PREPARING,
  OWN_PROPOSAL_PREPARING_TITLE,
  OWN_PROPOSAL_SUBMIT_AI,
  OWN_PROPOSAL_SUBMIT_EDIT,
  OWN_PROPOSAL_TITLE,
  OWN_PROPOSAL_TOO_LONG_ERROR,
  ownInstructionLine,
} from '../../domain/decisions';

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const CRITICAL_ID = '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44';
const CRITICAL_FILE = 'src/Siparis.Api/Services/OrderImportService.cs';
const CRITICAL_SNIPPET = 'var obj = new BinaryFormatter().Deserialize(stream);';
const INSTRUCTION = "BinaryFormatter yerine System.Text.Json kullan ve içe aktarılan türleri beyaz listeye al.";
const EDIT_AFTER = 'var siparis = await JsonSerializer.DeserializeAsync<Siparis>(stream);';

type User = ReturnType<typeof renderApp>['user'];

async function openReport() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  const rendered = renderApp(mock, '/security/report');
  await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
  await screen.findByRole('article', { name: CRITICAL });
  return { mock, ...rendered };
}

async function openReportWithAi() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
  const rendered = renderApp(mock, '/security/report');
  await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
  await screen.findByRole('article', { name: CRITICAL });
  return { mock, ...rendered };
}

function card(): HTMLElement {
  return screen.getByRole('article', { name: CRITICAL });
}

async function openOwnDialog(user: User): Promise<HTMLElement> {
  await user.click(within(card()).getByRole('button', { name: 'Kendi önerimi uygula' }));
  return screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
}

async function advanceRescanToResult(mock: MockTransport): Promise<void> {
  for (let i = 0; i < 6; i += 1) {
    await act(async () => {
      mock.advanceRescan();
    });
  }
}

async function findingHistoryLine(mock: MockTransport, findingId: string): Promise<string[]> {
  const response = await mock.call({
    id: 'history',
    method: 'findings.get',
    params: { finding_id: findingId },
  });
  if ('error' in response) throw new Error('findings.get failed');
  const detail = response.result as { decision_history: Array<Record<string, unknown>> };
  return detail.decision_history.map((row) =>
    [row.option, row.own_proposal_text ?? '', row.outcome ?? ''].join('|'),
  );
}

describe('#09 E-19 "Kendi önerimi uygula" — instruction dialog and validation', () => {
  it('opens E-19 with the labelled textarea, example placeholder and counter; AI off shows [Düzeltmeyi kendim düzenleyeceğim]', async () => {
    const { mock, user } = await openReport();
    const dialog = await openOwnDialog(user);

    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const heading = within(dialog).getByRole('heading', { level: 2, name: OWN_PROPOSAL_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());

    const textarea = within(dialog).getByLabelText(OWN_PROPOSAL_LABEL);
    expect(textarea).toHaveAttribute('placeholder', OWN_PROPOSAL_PLACEHOLDER);
    expect(textarea).toHaveValue('');
    expect(within(dialog).getByText(`0 / ${OWN_PROPOSAL_MAX} karakter`)).toBeInTheDocument();
    expect(within(dialog).getByText(/Bulgu:/)).toHaveTextContent(CRITICAL);

    // No AI key: no [Diff'e çevir]; editor action + note instead.
    expect(within(dialog).queryByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI })).not.toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT })).toBeInTheDocument();
    expect(within(dialog).getByText(OWN_PROPOSAL_NO_AI_NOTE)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();

    // Nothing is persisted before submitting.
    expect(mock.getState().aiCalls).toHaveLength(0);
    expect(mock.getState().fixes).toHaveLength(0);
  });

  it('validates empty and too-long instructions inline (aria-invalid + aria-describedby) and clears the error on edit', async () => {
    const { mock, user } = await openReport();
    const dialog = await openOwnDialog(user);
    const textarea = within(dialog).getByLabelText(OWN_PROPOSAL_LABEL);

    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    const emptyError = await within(dialog).findByText(OWN_PROPOSAL_EMPTY_ERROR);
    expect(emptyError).toHaveAttribute('role', 'alert');
    expect(textarea).toHaveAttribute('aria-invalid', 'true');
    expect(textarea.getAttribute('aria-describedby')).toContain('own-proposal-error');

    // Too long (over the BE 4000-char bound) → inline error, still in E-19.
    fireEvent.change(textarea, { target: { value: 'a'.repeat(OWN_PROPOSAL_MAX + 1) } });
    expect(within(dialog).getByText(`${OWN_PROPOSAL_MAX + 1} / ${OWN_PROPOSAL_MAX} karakter`)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    expect(await within(dialog).findByText(OWN_PROPOSAL_TOO_LONG_ERROR)).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: OWN_PROPOSAL_TITLE })).toBeInTheDocument();

    // Editing clears both the error and aria-invalid.
    fireEvent.change(textarea, { target: { value: INSTRUCTION } });
    await waitFor(() => expect(within(dialog).queryByText(OWN_PROPOSAL_TOO_LONG_ERROR)).not.toBeInTheDocument());
    expect(textarea).not.toHaveAttribute('aria-invalid');
    expect(screen.queryByRole('dialog', { name: OWN_EDITOR_TITLE })).not.toBeInTheDocument();
    expect(mock.getState().aiCalls).toHaveLength(0);
    expect(mock.getState().fixes).toHaveLength(0);

    // Space-only input is empty after trim.
    fireEvent.change(textarea, { target: { value: '   ' } });
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    expect(await within(dialog).findByText(OWN_PROPOSAL_EMPTY_ERROR)).toBeInTheDocument();

    // [Vazgeç] / Esc closes without any call.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls).toHaveLength(0);
  });

  it('opens E-19 from the E-18 drawer and from the guidance panel (no-AI "Çöz")', async () => {
    const { user } = await openReport();

    // Guidance panel → [Kendi önerimi uygula].
    await user.click(within(card()).getByRole('button', { name: 'Çöz' }));
    const panel = within(card()).getByRole('region', { name: 'Deterministik düzeltme yönlendirmesi' });
    await user.click(within(panel).getByRole('button', { name: 'Kendi önerimi uygula' }));
    const dialog = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    expect(dialog).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // E-18 drawer → [Kendi önerimi uygula] closes the drawer and opens E-19.
    await user.click(within(card()).getByRole('button', { name: CRITICAL }));
    const drawer = await screen.findByRole('dialog', { name: CRITICAL });
    await user.click(within(drawer).getByRole('button', { name: 'Kendi önerimi uygula' }));
    expect(await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE })).toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: CRITICAL })).not.toBeInTheDocument();
  });
});

describe('#09 AI path — instruction → E-13 → E-20 → E-21 and history', () => {
  it('shows the AI button, a preparing state with [İptal], and records the instruction in the manifest and decision history', async () => {
    const { mock, user } = await openReportWithAi();
    const dialog = await openOwnDialog(user);
    expect(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI })).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT })).not.toBeInTheDocument();

    const textarea = within(dialog).getByLabelText(OWN_PROPOSAL_LABEL);
    await user.type(textarea, INSTRUCTION);

    // Preparing state while `fix.prepareAi` is in flight: "Öneriniz diff'e çevriliyor…" + [İptal].
    const release = mock.hold('fix.prepareAi');
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI }));
    const preparing = await screen.findByRole('dialog', { name: OWN_PROPOSAL_PREPARING_TITLE });
    expect(within(preparing).getByRole('status')).toHaveTextContent(OWN_PROPOSAL_PREPARING);
    expect(within(preparing).getByRole('button', { name: OWN_PROPOSAL_CANCEL })).toBeInTheDocument();
    await act(async () => {
      release();
    });

    // E-13 context approval: manifest carries the typed instruction as a sent item.
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    const sent = within(context).getByRole('list', { name: 'Gönderilecek' });
    expect(sent.textContent).toContain('Kullanıcının kendi önerisi');
    const previewButtons = within(context).getAllByRole('button', { name: CONTEXT_PREVIEW_SHOW });
    await user.click(previewButtons[0]!);
    expect(within(context).getByLabelText(/Kullanıcının kendi önerisi.*önizlemesi/)).toHaveTextContent(INSTRUCTION);

    // Approve → E-20 shows the diff and the typed instruction.
    await user.click(within(context).getByRole('button', { name: 'Onayla ve gönder' }));
    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(within(approval).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    expect(within(approval).getAllByText(/OrderImportService\.cs/).length).toBeGreaterThan(0);
    expect(mock.getState().fixes).toHaveLength(1);
    expect(mock.getState().fixes[0]!.origin).toBe('ai_own_proposal');
    expect(mock.getState().fixes[0]!.own_proposal_text).toBe(INSTRUCTION);

    // Apply → rescan → verified → revert (same #08 result flow).
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await advanceRescanToResult(mock);
    const resultHeading = await screen.findByRole('heading', {
      level: 3,
      name: `Doğrulandı — yeniden tarama bulguyu artık üretmedi (${TEST_NOW_DISPLAY}).`,
    });
    expect(resultHeading).toBeInTheDocument();
    expect(within(screen.getByRole('dialog')).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('verified');

    await user.click(screen.getByRole('button', { name: 'Geri al' }));
    await screen.findByText(E21_REVERTED_MESSAGE);
    await user.click(screen.getByRole('button', { name: 'Rapora dön' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // Decision history carries option apply_own + the typed instruction (BE shape).
    const history = await findingHistoryLine(mock, CRITICAL_ID);
    expect(history.some((row) => row.startsWith('apply_own|' + INSTRUCTION))).toBe(true);
    expect(history.at(-1)).toBe(`apply_own|${INSTRUCTION}|reverted`);

    // E-18 drawer renders who/when/option + "Talimat: …" from decision_history.
    await user.click(within(card()).getByRole('button', { name: CRITICAL }));
    const drawer = await screen.findByRole('dialog', { name: CRITICAL });
    const historyHeading = within(drawer).getByRole('heading', { level: 3, name: 'Karar geçmişi' });
    const historySection = historyHeading.closest('section')!;
    expect(historySection.textContent).toContain('Kendi önerimi uygula');
    expect(historySection.textContent).toContain(`Talimat: ${INSTRUCTION}`);
    expect(historySection.textContent).toContain('yerel kullanıcı');
    expect(historySection.textContent).toContain(TEST_NOW_DISPLAY);
  });

  it('[İptal] in the preparing state denies the late AI call and stays closed', async () => {
    const { mock, user } = await openReportWithAi();
    const dialog = await openOwnDialog(user);
    await user.type(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), INSTRUCTION);
    const release = mock.hold('fix.prepareAi');
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI }));
    const preparing = await screen.findByRole('dialog', { name: OWN_PROPOSAL_PREPARING_TITLE });
    await user.click(within(preparing).getByRole('button', { name: OWN_PROPOSAL_CANCEL }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await act(async () => {
      release();
    });
    await waitFor(() => expect(mock.getState().aiCalls).toHaveLength(1));
    await waitFor(() => expect(mock.getState().aiCalls[0]!.status).toBe('denied'));
    expect(mock.getState().fixes).toHaveLength(0);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('still-open E-21 offers an active [Kendi önerimi uygula] that opens E-19 for that finding', async () => {
    const { mock, user } = await openReportWithAi();
    mock.queueRescanOutcome('still_open');
    await user.click(within(card()).getByRole('button', { name: 'Çöz' }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: 'Onayla ve gönder' }));
    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await advanceRescanToResult(mock);
    await screen.findByRole('heading', {
      level: 3,
      name: 'Hâlâ açık — yeniden taramada bulgu yine üretildi.',
    });

    await user.click(screen.getByRole('button', { name: 'Kendi önerimi uygula' }));
    const dialog = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    expect(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI })).toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: 'Hâlâ açık' })).not.toBeInTheDocument();
  });
});

describe('#09 no-AI path — B-03 diff editor → fix.prepareUserDiff → E-20', () => {
  async function openEditor(user: User): Promise<HTMLElement> {
    const dialog = await openOwnDialog(user);
    await user.type(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), INSTRUCTION);
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    return screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
  }

  it('loads the finding file, before/after textareas, validates, and continues to E-20 with the instruction preserved', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);

    expect(editor).toHaveAttribute('aria-modal', 'true');
    expect(within(editor).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    const fileSelect = within(editor).getByLabelText(OWN_EDITOR_FILE_LABEL);
    expect(fileSelect).toHaveValue(CRITICAL_FILE);
    expect(within(fileSelect).getAllByRole('option')).toHaveLength(1);

    const before = within(editor).getByLabelText(OWN_EDITOR_BEFORE_LABEL);
    expect(before).toHaveValue(CRITICAL_SNIPPET);
    expect(before).toHaveAttribute('readonly');
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_SNIPPET));

    // Unchanged content → inline error, no fix created.
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    const unchanged = await within(editor).findByText(OWN_EDITOR_UNCHANGED_ERROR);
    expect(unchanged).toHaveAttribute('role', 'alert');
    expect(after).toHaveAttribute('aria-invalid', 'true');
    expect(mock.getState().fixes).toHaveLength(0);

    // Empty content → inline error.
    fireEvent.change(after, { target: { value: '   ' } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    expect(await within(editor).findByText(OWN_EDITOR_EMPTY_ERROR)).toBeInTheDocument();
    expect(mock.getState().fixes).toHaveLength(0);

    // Valid edit → fix.prepareUserDiff → shared E-20 approval; no AI call at all.
    fireEvent.change(after, { target: { value: EDIT_AFTER } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));

    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(within(approval).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    expect(within(approval).getAllByText(/1 dosya değişecek: src\/Siparis\.Api\/Services\/OrderImportService\.cs/).length).toBeGreaterThan(0);
    expect(within(approval).getAllByText(/\+\d+ −\d+/).length).toBeGreaterThan(0);
    expect(within(approval).getAllByText(/JsonSerializer\.DeserializeAsync/).length).toBeGreaterThan(0);

    expect(mock.getState().aiCalls).toHaveLength(0);
    const fixes = mock.getState().fixes;
    expect(fixes).toHaveLength(1);
    expect(fixes[0]!.origin).toBe('user_edited');
    expect(fixes[0]!.state).toBe('proposed');
    expect(fixes[0]!.files[0]!.path).toBe(CRITICAL_FILE);
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');

    // Apply → rescan → verified; history option is "Kendi önerimi uygula" (apply_own).
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await advanceRescanToResult(mock);
    await screen.findByRole('heading', { level: 3, name: /^Doğrulandı — yeniden tarama/ });
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('verified');
    const saved = mock.getState().fixes[0]!;
    expect(saved.state).toBe('applied');
    expect(saved.rescan_outcome).toBe('verified');
    expect(saved.snapshot_id).not.toBeNull();
    const history = await findingHistoryLine(mock, CRITICAL_ID);
    expect(history.at(-1)).toBe('apply_own||verified');

    // Revert works exactly like #08.
    await user.click(screen.getByRole('button', { name: 'Geri al' }));
    await screen.findByText(E21_REVERTED_MESSAGE);
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    await user.click(screen.getByRole('button', { name: 'Rapora dön' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('[Vazgeç] on E-20 rejects the user diff without changing the workspace', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_SNIPPET));
    fireEvent.change(after, { target: { value: EDIT_AFTER } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));

    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(approval).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().fixes[0]!.state).toBe('rejected');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(screen.getByTestId('app-announcer')).toHaveTextContent('Düzeltme reddedildi');
  });

  it('maps test guard errors (skip / .only) inline, keeps the editor open, and allows fixing the content', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_SNIPPET));

    // Adding a skipped test → FIX_GUARD_BLOCKED (test removal/skip).
    fireEvent.change(after, { target: { value: "it.skip('OrderImport', () => {});" } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    const skipError = await within(editor).findByText(
      /Bu öneri testi siliyor veya atlıyor\. Duyarga testleri onayınız olmadan silemez veya atlayamaz; öneri uygulanamaz\./,
    );
    expect(skipError).toHaveAttribute('role', 'alert');
    expect(after).toHaveAttribute('aria-invalid', 'true');
    expect(mock.getState().fixes).toHaveLength(0);
    expect(within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL)).toHaveValue("it.skip('OrderImport', () => {});");

    // `.only` directive → distinct Turkish copy.
    fireEvent.change(after, { target: { value: "describe.only('OrderImport', () => {});" } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    expect(
      await within(editor).findByText(
        'Bu düzenleme testte .only bırakıyor; diğer testler atlanır. Öneri uygulanamaz; .only kaldırıp yeniden deneyin.',
      ),
    ).toBeInTheDocument();
    expect(mock.getState().fixes).toHaveLength(0);

    // Fixing the content clears the error and reaches E-20.
    fireEvent.change(after, { target: { value: EDIT_AFTER } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    expect(await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE })).toBeInTheDocument();
    expect(mock.getState().fixes).toHaveLength(1);
  });

  it('requires the test-expectation confirmation on E-20 when the edit changes an expectation', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_SNIPPET));
    fireEvent.change(after, {
      target: { value: "it('siparis', () => { Assert.Equal(1, siparis.Items.Count); });" },
    });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));

    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(mock.getState().fixes[0]!.guard_result).toBe('expectation_requires_confirm');
    expect(within(approval).getByText('Test beklentisi değişikliği')).toBeInTheDocument();
    const approveButton = within(approval).getByRole('button', { name: FIX_APPROVE });
    expect(approveButton).toBeDisabled();
    const checkbox = within(approval).getByRole('checkbox', { name: FIX_TEST_EXPECTATION_CHECKBOX });
    await user.click(checkbox);
    expect(approveButton).toBeEnabled();
    await user.click(approveButton);
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    expect(mock.getState().approvals[0]!.status).toBe('executed');
  });

  it('asks "Değişiklikler kaybolacak" before leaving the editor with unsaved changes', async () => {
    const { user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_SNIPPET));
    fireEvent.change(after, { target: { value: EDIT_AFTER } });

    // Esc with unsaved changes → confirmation instead of closing.
    await user.keyboard('{Escape}');
    const confirm = await screen.findByRole('dialog', { name: OWN_EDITOR_LEAVE_TITLE });
    expect(within(confirm).getByText(/Kaydedilmemiş değişiklikler var/)).toBeInTheDocument();
    await user.click(within(confirm).getByRole('button', { name: OWN_EDITOR_LEAVE_STAY }));

    // Back in the editor with the typed content preserved.
    const editorAgain = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
    expect(within(editorAgain).getByLabelText(OWN_EDITOR_AFTER_LABEL)).toHaveValue(EDIT_AFTER);

    // [Vazgeç] → confirm → discard closes everything without any fix.
    await user.click(within(editorAgain).getByRole('button', { name: 'Vazgeç' }));
    const confirm2 = await screen.findByRole('dialog', { name: OWN_EDITOR_LEAVE_TITLE });
    await user.click(within(confirm2).getByRole('button', { name: OWN_EDITOR_LEAVE_CONFIRM }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows the no-file message for a dependency finding without a file location', async () => {
    const { user } = await openReport();
    const newtonsoft = screen.getByRole('article', { name: 'Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3' });
    await user.click(within(newtonsoft).getByRole('button', { name: 'Kendi önerimi uygula' }));
    const dialog = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    await user.type(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), INSTRUCTION);
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    const editor = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
    expect(await within(editor).findByText(OWN_EDITOR_NO_FILE)).toBeInTheDocument();
    expect(within(editor).getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
  });
});
