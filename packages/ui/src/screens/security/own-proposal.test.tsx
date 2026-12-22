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
  OWN_EDITOR_LOADING,
  OWN_EDITOR_NO_FILE,
  OWN_EDITOR_SUBMIT,
  OWN_EDITOR_TITLE,
  OWN_EDITOR_EMPTY_ERROR,
  OWN_EDITOR_UNCHANGED_ERROR,
  ownEditorFileMeta,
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
import { MOCK_WORKSPACE_FILES } from '../../ipc/mock/fixtures';

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const CRITICAL_ID = '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44';
const CRITICAL_FILE = 'src/Siparis.Api/Services/OrderImportService.cs';
const CRITICAL_SNIPPET = 'var obj = new BinaryFormatter().Deserialize(stream);';
const INSTRUCTION = "BinaryFormatter yerine System.Text.Json kullan ve içe aktarılan türleri beyaz listeye al.";
const EDIT_AFTER = 'var siparis = await JsonSerializer.DeserializeAsync<Siparis>(stream);';

// Full mock workspace file for the finding (never the masked snippet, QA-R4-01).
const CRITICAL_FULL = MOCK_WORKSPACE_FILES[CRITICAL_FILE]!;
const CRITICAL_LINES = CRITICAL_FULL.split('\n');
const CRITICAL_VULN_LINE = CRITICAL_LINES.find((line) => line.includes(CRITICAL_SNIPPET))!;
const CRITICAL_EDITED_LINE = CRITICAL_VULN_LINE.replace(CRITICAL_SNIPPET, EDIT_AFTER).trim();
const CRITICAL_VULN_TEXT = CRITICAL_VULN_LINE.trim();
const CRITICAL_EDITED = CRITICAL_FULL.replace(CRITICAL_SNIPPET, EDIT_AFTER);
const CRITICAL_BYTES = new TextEncoder().encode(CRITICAL_FULL).length;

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

describe('#09 no-AI path — B-03 whole-file editor → fix.prepareUserDiff → E-20 → E-21', () => {
  async function openEditor(user: User): Promise<HTMLElement> {
    const dialog = await openOwnDialog(user);
    await user.type(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), INSTRUCTION);
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    return screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
  }

  it('loads the complete real file via fix.getUserEditBase (never the masked snippet), validates, and applies/reverts a one-token edit as +1 −1', async () => {
    const { mock, user } = await openReport();
    const dialog = await openOwnDialog(user);
    // Instruction with surrounding spaces → trimmed before it is sent/stored.
    fireEvent.change(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), {
      target: { value: `  ${INSTRUCTION}  ` },
    });
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    const editor = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });

    expect(editor).toHaveAttribute('aria-modal', 'true');
    expect(within(editor).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    const fileSelect = within(editor).getByLabelText(OWN_EDITOR_FILE_LABEL);
    expect(fileSelect).toHaveValue(CRITICAL_FILE);
    expect(within(fileSelect).getAllByRole('option')).toHaveLength(1);
    expect(
      within(editor).getByText(ownEditorFileMeta(CRITICAL_BYTES, CRITICAL_LINES.length)),
    ).toBeInTheDocument();

    const before = within(editor).getByLabelText(OWN_EDITOR_BEFORE_LABEL);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(before).toHaveValue(CRITICAL_FULL));
    // Regression guard (QA-R4-01): the base is the full file, not the 46-char snippet.
    expect(CRITICAL_FULL).not.toBe(CRITICAL_SNIPPET);
    expect(CRITICAL_LINES.length).toBeGreaterThan(10);
    expect(CRITICAL_FULL).toContain(CRITICAL_SNIPPET);
    expect(before).toHaveAttribute('readonly');
    await waitFor(() => expect(after).toHaveValue(CRITICAL_FULL));

    // Unchanged content → inline error, no fix created.
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    const unchanged = await within(editor).findByText(OWN_EDITOR_UNCHANGED_ERROR);
    expect(unchanged).toHaveAttribute('role', 'alert');
    expect(after).toHaveAttribute('aria-invalid', 'true');
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getState().aiCalls).toHaveLength(0);

    // Empty content → inline error.
    fireEvent.change(after, { target: { value: '   ' } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    expect(await within(editor).findByText(OWN_EDITOR_EMPTY_ERROR)).toBeInTheDocument();
    expect(mock.getState().fixes).toHaveLength(0);

    // One token edit of the whole file → fix.prepareUserDiff → shared E-20 approval.
    fireEvent.change(after, { target: { value: CRITICAL_EDITED } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));

    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    expect(within(approval).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    expect(
      within(approval).getAllByText(/1 dosya değişecek: src\/Siparis\.Api\/Services\/OrderImportService\.cs/).length,
    ).toBeGreaterThan(0);
    // A single-token edit is +1 −1, not the old full-file wipe (+1 −14).
    expect(within(approval).getAllByText(/\+1 −1/).length).toBeGreaterThan(0);
    const diffViewer = within(approval).getByTestId('diff-viewer');
    expect(diffViewer.querySelectorAll('tr[data-kind="del"]')).toHaveLength(1);
    expect(diffViewer.querySelectorAll('tr[data-kind="add"]')).toHaveLength(1);
    expect(within(approval).getByText(CRITICAL_EDITED_LINE)).toBeInTheDocument();
    expect(within(approval).getByText(CRITICAL_VULN_TEXT)).toBeInTheDocument();
    // Context lines from the rest of the file stay in the diff (file not wiped).
    expect(within(approval).getAllByText('namespace Siparis.Api.Services;').length).toBeGreaterThan(0);

    expect(mock.getState().aiCalls).toHaveLength(0);
    const fixes = mock.getState().fixes;
    expect(fixes).toHaveLength(1);
    expect(fixes[0]!.origin).toBe('user_edited');
    expect(fixes[0]!.state).toBe('proposed');
    expect(fixes[0]!.files[0]!.path).toBe(CRITICAL_FILE);
    expect(fixes[0]!.files[0]!.added).toBe(1);
    expect(fixes[0]!.files[0]!.removed).toBe(1);
    expect(fixes[0]!.summary_added).toBe(1);
    expect(fixes[0]!.summary_removed).toBe(1);
    // The trimmed E-19 instruction is stored as the fix's own-proposal text.
    expect(fixes[0]!.own_proposal_text).toBe(INSTRUCTION);
    expect(fixes[0]!.base_manifest[0]!.path).toBe(CRITICAL_FILE);
    expect(fixes[0]!.base_manifest[0]!.sha256).toMatch(/^[0-9a-f]{64}$/);
    // Nothing is written before approval; the mock workspace file is unchanged.
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(mock.getMockFile(CRITICAL_FILE)).toBe(CRITICAL_FULL);

    // Apply → rescan → verified; history option is "Kendi önerimi uygula" + instruction.
    await user.click(within(approval).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await advanceRescanToResult(mock);
    await screen.findByRole('heading', { level: 3, name: /^Doğrulandı — yeniden tarama/ });
    expect(within(screen.getByRole('dialog')).getByText(ownInstructionLine(INSTRUCTION))).toBeInTheDocument();
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('verified');
    const saved = mock.getState().fixes[0]!;
    expect(saved.state).toBe('applied');
    expect(saved.rescan_outcome).toBe('verified');
    expect(saved.snapshot_id).not.toBeNull();
    // The whole file is kept; only the edited token changed.
    expect(mock.getMockFile(CRITICAL_FILE)).toBe(CRITICAL_EDITED);
    expect(mock.getMockFile(CRITICAL_FILE)!.split('\n')).toHaveLength(CRITICAL_LINES.length);
    expect(mock.getMockFile(CRITICAL_FILE)).toContain('namespace Siparis.Api.Services;');
    const history = await findingHistoryLine(mock, CRITICAL_ID);
    expect(history.at(-1)).toBe(`apply_own|${INSTRUCTION}|verified`);

    // Revert restores the byte-identical original file; instruction stays in history.
    await user.click(screen.getByRole('button', { name: 'Geri al' }));
    await screen.findByText(E21_REVERTED_MESSAGE);
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(mock.getMockFile(CRITICAL_FILE)).toBe(CRITICAL_FULL);
    const historyAfterRevert = await findingHistoryLine(mock, CRITICAL_ID);
    expect(historyAfterRevert.at(-1)).toBe(`apply_own|${INSTRUCTION}|reverted`);

    await user.click(screen.getByRole('button', { name: 'Rapora dön' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // E-18 drawer renders the instruction from the decision history.
    await user.click(within(card()).getByRole('button', { name: CRITICAL }));
    const drawer = await screen.findByRole('dialog', { name: CRITICAL });
    const historyHeading = within(drawer).getByRole('heading', { level: 3, name: 'Karar geçmişi' });
    const historySection = historyHeading.closest('section')!;
    expect(historySection.textContent).toContain('Kendi önerimi uygula');
    expect(historySection.textContent).toContain(`Talimat: ${INSTRUCTION}`);
  });

  it('[Vazgeç] on E-20 rejects the user diff without changing the workspace and records the instruction', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_FULL));
    fireEvent.change(after, { target: { value: CRITICAL_EDITED } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));

    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(approval).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().fixes[0]!.state).toBe('rejected');
    expect(mock.getFindingStatus(CRITICAL_ID)).toBe('open');
    expect(mock.getMockFile(CRITICAL_FILE)).toBe(CRITICAL_FULL);
    expect(screen.getByTestId('app-announcer')).toHaveTextContent('Düzeltme reddedildi');
    const history = await findingHistoryLine(mock, CRITICAL_ID);
    expect(history.at(-1)).toBe(`apply_own|${INSTRUCTION}|not_applicable`);
  });

  it('maps test guard errors (skip / .only) inline, keeps the editor open, and allows fixing the content', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_FULL));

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
    fireEvent.change(after, { target: { value: CRITICAL_EDITED } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    expect(await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE })).toBeInTheDocument();
    expect(mock.getState().fixes).toHaveLength(1);
    expect(mock.getState().fixes[0]!.own_proposal_text).toBe(INSTRUCTION);
  });

  it('requires the test-expectation confirmation on E-20 when the edit changes an expectation', async () => {
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_FULL));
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
    const { mock, user } = await openReport();
    const editor = await openEditor(user);
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_FULL));
    fireEvent.change(after, { target: { value: CRITICAL_EDITED } });

    // Esc with unsaved changes → confirmation instead of closing.
    await user.keyboard('{Escape}');
    const confirm = await screen.findByRole('dialog', { name: OWN_EDITOR_LEAVE_TITLE });
    expect(within(confirm).getByText(/Kaydedilmemiş değişiklikler var/)).toBeInTheDocument();
    await user.click(within(confirm).getByRole('button', { name: OWN_EDITOR_LEAVE_STAY }));

    // Back in the editor with the typed content preserved.
    const editorAgain = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
    expect(within(editorAgain).getByLabelText(OWN_EDITOR_AFTER_LABEL)).toHaveValue(CRITICAL_EDITED);

    // [Vazgeç] → confirm → discard closes everything without any fix.
    await user.click(within(editorAgain).getByRole('button', { name: 'Vazgeç' }));
    const confirm2 = await screen.findByRole('dialog', { name: OWN_EDITOR_LEAVE_TITLE });
    await user.click(within(confirm2).getByRole('button', { name: OWN_EDITOR_LEAVE_CONFIRM }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getMockFile(CRITICAL_FILE)).toBe(CRITICAL_FULL);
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
    expect(within(editor).queryByRole('button', { name: 'Yeniden dene' })).not.toBeInTheDocument();
  });
});

describe('#09 editor base (fix.getUserEditBase) — loading, typed errors and retry', () => {
  it('shows a loading state while fix.getUserEditBase is in flight and loads the full file when it resolves', async () => {
    const { mock, user } = await openReport();
    const dialog = await openOwnDialog(user);
    await user.type(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), INSTRUCTION);
    const release = mock.hold('fix.getUserEditBase');
    await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    const editor = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
    expect(within(editor).getByRole('status')).toHaveTextContent(OWN_EDITOR_LOADING);
    expect(within(editor).getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
    expect(within(editor).queryByLabelText(OWN_EDITOR_AFTER_LABEL)).not.toBeInTheDocument();

    await act(async () => {
      release();
    });
    const after = await within(editor).findByLabelText(OWN_EDITOR_AFTER_LABEL);
    expect(after).toHaveValue(CRITICAL_FULL);
    expect(within(editor).getByLabelText(OWN_EDITOR_BEFORE_LABEL)).toHaveValue(CRITICAL_FULL);

    // Direct shape check: the base command returns the real full file + metadata.
    const response = await mock.call({
      id: 'base',
      method: 'fix.getUserEditBase',
      params: { finding_id: CRITICAL_ID },
    });
    expect('result' in response).toBe(true);
    if ('result' in response) {
      const base = response.result as {
        finding_id: string;
        file_path: string;
        content: string;
        sha256: string;
        byte_len: number;
      };
      expect(base.finding_id).toBe(CRITICAL_ID);
      expect(base.file_path).toBe(CRITICAL_FILE);
      expect(base.content).toBe(CRITICAL_FULL);
      expect(base.content).not.toBe(CRITICAL_SNIPPET);
      expect(base.sha256).toMatch(/^[0-9a-f]{64}$/);
      expect(base.byte_len).toBe(CRITICAL_BYTES);
    }
  });

  it('keeps the masked snippet out of the editor for a secret finding (unmasked base file)', async () => {
    const { mock } = await openReport();
    const secretId = '0193b7c4-9a02-7d52-8e10-71c2a4b6d909';
    const response = await mock.call({
      id: 'base-secret',
      method: 'fix.getUserEditBase',
      params: { finding_id: secretId },
    });
    expect('result' in response).toBe(true);
    if ('result' in response) {
      const base = response.result as { file_path: string; content: string };
      expect(base.file_path).toBe('src/Siparis.Api/appsettings.json');
      expect(base.content).toContain('AKIAZ7Q2M4X9T8K3L5P6');
      expect(base.content).not.toContain('••••');
    }
  });

  const ERROR_CASES = [
    {
      name: 'missing file (FIX_FILE_UNREADABLE not_found)',
      code: 'FIX_FILE_UNREADABLE',
      details: { reason: 'not_found', file_path: CRITICAL_FILE },
      expected: 'Dosya çalışma alanında bulunamadı.',
      retry: true,
    },
    {
      name: 'path outside the workspace (FIX_FILE_UNREADABLE)',
      code: 'FIX_FILE_UNREADABLE',
      details: { reason: 'outside_workspace', file_path: CRITICAL_FILE },
      expected: 'Dosya yolu geçersiz veya çalışma alanının dışında.',
      retry: true,
    },
    {
      name: 'binary file (FIX_UNSUPPORTED_FILE)',
      code: 'FIX_UNSUPPORTED_FILE',
      details: { reason: 'binary', file_path: CRITICAL_FILE },
      expected: 'Bu dosya ikili (binary) veya geçersiz kodlamada olduğu için metin olarak düzenlenemez.',
      retry: true,
    },
    {
      name: 'file too large (FIX_FILE_TOO_LARGE)',
      code: 'FIX_FILE_TOO_LARGE',
      details: { max_bytes: 262144, file_path: CRITICAL_FILE },
      expected: 'Dosya çok büyük; bu düzenleyicide en fazla 256 KB dosya düzenlenebilir.',
      retry: true,
    },
    {
      name: 'unknown finding (FINDING_NOT_FOUND)',
      code: 'FINDING_NOT_FOUND',
      details: { finding_id: CRITICAL_ID },
      expected: 'Bulgu bulunamadı.',
      retry: false,
    },
  ] as const;

  for (const testCase of ERROR_CASES) {
    it(`shows calm Turkish copy and [Vazgeç] when the editor base fails: ${testCase.name}`, async () => {
      const { mock, user } = await openReport();
      mock.failNext('fix.getUserEditBase', {
        code: testCase.code,
        message: 'English diagnostic must never be rendered',
        details: testCase.details,
      });
      const dialog = await openOwnDialog(user);
      await user.type(within(dialog).getByLabelText(OWN_PROPOSAL_LABEL), INSTRUCTION);
      await user.click(within(dialog).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
      const editor = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
      const alert = await within(editor).findByRole('alert');
      expect(alert).toHaveTextContent(testCase.expected);
      expect(alert).not.toHaveTextContent('English diagnostic');
      expect(within(editor).getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
      expect(mock.getState().fixes).toHaveLength(0);
      expect(mock.getState().aiCalls).toHaveLength(0);

      if (testCase.retry) {
        await user.click(within(editor).getByRole('button', { name: 'Yeniden dene' }));
        const after = await within(editor).findByLabelText(OWN_EDITOR_AFTER_LABEL);
        expect(after).toHaveValue(CRITICAL_FULL);
      } else {
        expect(within(editor).queryByRole('button', { name: 'Yeniden dene' })).not.toBeInTheDocument();
        await user.click(within(editor).getByRole('button', { name: 'Vazgeç' }));
        await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      }
    });
  }
});
