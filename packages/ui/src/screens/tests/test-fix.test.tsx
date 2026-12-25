/**
 * #16 failed .NET test explanation and fix: E-33 AI button states, E-13
 * context approval, E-34 approval (root cause, diff a11y words, guard-blocked
 * variant with fixed copy and no apply, expectation change with a required
 * checkbox + confirmation), single-test rerun outcomes (verified /
 * still_open / skipped-not-verified / unverified), persistent revert and
 * mapped errors.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import type { TestRun } from '../../ipc/contract';
import {
  CONTEXT_APPROVE,
  CONTEXT_DENIED_TOAST,
  CONTEXT_DIALOG_TITLE,
} from '../../domain/decisions';
import {
  TEST_FIX_ANGULAR_NOTE,
  TEST_FIX_APPROVE,
  TEST_FIX_BUTTON,
  TEST_FIX_CONTEXT_CHANGED,
  TEST_FIX_EXPECTATION_CHECKBOX,
  TEST_FIX_EXPECTATION_WARNING,
  TEST_FIX_GUARD_BLOCKED,
  TEST_FIX_NEW_PROPOSAL,
  TEST_FIX_REJECT,
  TEST_FIX_REVERT,
  TEST_FIX_REVERTED,
  TEST_FIX_SKIPPED_NOTE,
  TEST_FIX_STEPS_LABEL,
  TEST_FIX_STILL_FAILED_BODY,
  TEST_FIX_APPLY_STEP,
  TEST_FIX_RESULT_STEP,
  TEST_FIX_RERUN_STEP,
  TEST_FIX_TITLE,
  TEST_FIX_UNVERIFIED_BODY,
} from '../../domain/testAi';
import { TEST_DETAIL_AI_INVITE, TESTS_HISTORY_LABEL, TESTS_SCREEN_TITLE } from '../../domain/tests';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const DOTNET_FAILED_KEY =
  'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir';
const SERVICE_FILE = 'src/Siparis.Api/Services/OrderImportStatusMapper.cs';
const TEST_FILE = 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs';

type User = ReturnType<typeof renderApp>['user'];

async function renderFailedTest(connect = true) {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  if (connect) mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  const started = await mock.call({
    id: 'seed-run',
    method: 'tests.run',
    params: { framework: 'dotnet' },
  });
  if ('error' in started) throw new Error(started.error.code);
  const run = (started.result as { run: TestRun }).run;
  mock.advanceTestRunAll();
  const rendered = renderApp(
    mock,
    `/tests/runs/${encodeURIComponent(run.id)}?test=${encodeURIComponent(DOTNET_FAILED_KEY)}`,
  );
  await screen.findByRole('heading', { level: 2, name: 'Import_Json_Dosyasi_Siparis_Uretir' });
  return { mock, run, ...rendered };
}

async function reachFixContext(user: User): Promise<HTMLElement> {
  await user.click(screen.getByTestId('test-fix-button'));
  return screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
}

async function reachFixApproval(_mock: MockTransport, user: User): Promise<HTMLElement> {
  const context = await reachFixContext(user);
  await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
  return screen.findByRole('dialog', { name: TEST_FIX_TITLE });
}

describe('#16 E-33 AI states and E-13 context approval', () => {
  it('without AI the button is disabled with the invite; with AI it opens E-13 and deny creates no fix', async () => {
    const { mock } = await renderFailedTest(false);
    const disabled = screen.getByTestId('test-fix-button');
    expect(disabled).toBeDisabled();
    expect(disabled).toHaveTextContent(TEST_FIX_BUTTON);
    expect(screen.getByText(TEST_DETAIL_AI_INVITE)).toBeInTheDocument();
    expect(mock.getState().aiCalls).toHaveLength(0);
  });

  it('AI connected: E-13 manifest lists the failed test + source window; Esc denies without a fix', async () => {
    const { mock, user } = await renderFailedTest();
    const button = screen.getByTestId('test-fix-button');
    expect(button).toBeEnabled();
    expect(button).toHaveTextContent(TEST_FIX_BUTTON);
    expect(screen.queryByText(TEST_DETAIL_AI_INVITE)).not.toBeInTheDocument();

    const dialog = await reachFixContext(user);
    expect(
      within(dialog).getByText(/Aşağıdaki içerik OpenAI sağlayıcısına gönderilecek/),
    ).toBeInTheDocument();
    const sent = within(dialog).getByRole('list', { name: 'Gönderilecek' });
    expect(sent.textContent).toContain('Başarısız test: Import_Json_Dosyasi_Siparis_Uretir');
    expect(sent.textContent).toContain('Test dosyası: tests/Siparis.Api.Tests/OrderImportServiceTests.cs');
    // Preview shows the failure summary sent as context.
    await user.click(within(dialog).getAllByRole('button', { name: 'Önizlemeyi göster' })[0]!);
    const preview = within(dialog).getByLabelText(/Başarısız test.*önizlemesi/);
    expect(preview).toHaveTextContent('Hata: Assert.Equal() Failure: Values differ');
    expect(preview).toHaveTextContent('Konum: tests/Siparis.Api.Tests/OrderImportServiceTests.cs:48');
    expect(mock.getState().aiCalls).toHaveLength(1);
    expect(mock.getState().aiCalls[0]!.status).toBe('awaiting_approval');

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls[0]!.status).toBe('denied');
    expect(mock.getState().fixes.filter((f) => f.origin === 'ai_test_fix')).toHaveLength(0);
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(CONTEXT_DENIED_TOAST);
  });

  it('Angular failed tests show the .NET-only note instead of the AI fix button', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const started = await mock.call({
      id: 'seed',
      method: 'tests.run',
      params: { framework: 'angular' },
    });
    if ('error' in started) throw new Error(started.error.code);
    const run = (started.result as { run: TestRun }).run;
    mock.advanceTestRunAll();
    renderApp(mock, `/tests/runs/${encodeURIComponent(run.id)}`);
    await screen.findByRole('heading', {
      level: 2,
      name: 'liste yüklenirken yükleme göstergesi görünür',
    });
    expect(screen.getByTestId('test-fix-angular-note')).toHaveTextContent(TEST_FIX_ANGULAR_NOTE);
    expect(screen.queryByTestId('test-fix-button')).not.toBeInTheDocument();
  });
});

describe('#16 E-34 approval and single-test rerun outcomes', () => {
  it('shows root cause + diff (markers/spoken words), reruns only the related test, verifies and reverts byte-identically', async () => {
    const { mock, run, user } = await renderFailedTest();
    const before = mock.getMockFile(SERVICE_FILE)!;
    const approval = await reachFixApproval(mock, user);

    expect(within(approval).getByTestId('test-fix-root-cause')).toHaveTextContent(
      'Sipariş içe aktarma servisi başarılı kayıtta 500 döndürüyor',
    );
    expect(within(approval).getByRole('heading', { level: 3, name: 'Kök neden' })).toBeInTheDocument();
    expect(within(approval).getByRole('heading', { level: 3, name: 'Önerilen değişiklik' })).toBeInTheDocument();
    expect(approval.textContent).toContain('1 dosya değişecek');
    expect(approval.textContent).toContain('Geri alınabilir');
    expect(approval.textContent).toContain('yalnız ilgili başarısız test yeniden çalıştırılır');

    const diff = within(approval).getByTestId('diff-viewer');
    const delRow = diff.querySelector('[data-kind="del"]')!;
    const addRow = diff.querySelector('[data-kind="add"]')!;
    expect(within(delRow as HTMLElement).getByText('Çıkarıldı:')).toBeInTheDocument();
    expect(within(addRow as HTMLElement).getByText('Eklendi:')).toBeInTheDocument();
    expect((delRow as HTMLElement).textContent).toContain('return StatusCode(500);');
    expect((addRow as HTMLElement).textContent).toContain('return StatusCode(201);');

    // Approve → single-test rerun (only the related test).
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));
    const rerunning = await screen.findByRole('dialog', { name: 'Test yeniden çalıştırılıyor' });
    expect(within(rerunning).getByTestId('test-fix-rerun-running')).toHaveTextContent(
      'Test yeniden çalıştırılıyor…',
    );
    // While rerunning, only the rerun step is "sürüyor"; the result step is still pending.
    const runningSteps = within(rerunning).getByRole('list', { name: TEST_FIX_STEPS_LABEL });
    const runningItems = within(runningSteps).getAllByRole('listitem');
    expect(runningItems[0]).toHaveTextContent(`${TEST_FIX_APPLY_STEP} — tamamlandı`);
    expect(runningItems[1]).toHaveTextContent(`${TEST_FIX_RERUN_STEP} — sürüyor`);
    expect(runningItems[2]).toHaveTextContent(`${TEST_FIX_RESULT_STEP} — bekliyor`);
    const rerunRun = mock.getState().testRuns[1]!;
    expect(rerunRun.trigger).toBe('fix_rerun');
    expect(rerunRun.filter).toBe(DOTNET_FAILED_KEY);
    expect(rerunRun.totals_total).toBe(1);
    mock.advanceTestRunAll();

    const result = await screen.findByRole('dialog', { name: 'Düzeltildi ve doğrulandı' });
    await waitFor(() =>
      expect(within(result).getByTestId('test-fix-result-headline')).toHaveFocus(),
    );
    // BUG-R8-01: once the outcome is shown the final step is settled ("tamamlandı"),
    // never left at the in-progress "sürüyor" label.
    const resultSteps = within(result).getByRole('list', { name: TEST_FIX_STEPS_LABEL });
    expect(within(resultSteps).getAllByRole('listitem').map((item) => item.textContent)).toEqual([
      `${TEST_FIX_APPLY_STEP} — tamamlandı`,
      `${TEST_FIX_RERUN_STEP} — tamamlandı`,
      `${TEST_FIX_RESULT_STEP} — tamamlandı`,
    ]);
    expect(resultSteps.textContent).not.toContain('sürüyor');
    const message = within(result).getByTestId('test-fix-result-message');
    expect(message).toHaveTextContent(
      'Düzeltildi ve doğrulandı — Import_Json_Dosyasi_Siparis_Uretir artık geçti',
    );
    const rerunBlock = within(result).getByTestId('test-fix-rerun-result');
    expect(rerunBlock).toHaveTextContent('Import_Json_Dosyasi_Siparis_Uretir');
    expect(within(rerunBlock).getByTestId('test-fix-rerun-status')).toHaveTextContent('geçti');
    expect(mock.getMockFile(SERVICE_FILE)).toContain('StatusCode(201)');
    const fixAfter = mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!;
    expect(fixAfter.state).toBe('applied');
    expect(fixAfter.rescan_outcome).toBe('verified');
    expect(fixAfter.rerun_outcome).toBe('passed');

    // Revert is persistent and restores the byte-identical file.
    await user.click(within(result).getByRole('button', { name: TEST_FIX_REVERT }));
    const reverted = await screen.findByRole('dialog', { name: 'Geri alındı' });
    expect(within(reverted).getByTestId('test-fix-reverted')).toHaveTextContent(TEST_FIX_REVERTED);
    // BUG-R8-01: after revert the step indicator also completes (no lingering "sürüyor").
    const revertedSteps = within(reverted).getByRole('list', { name: TEST_FIX_STEPS_LABEL });
    expect(within(revertedSteps).getAllByRole('listitem').map((item) => item.textContent)).toEqual([
      `${TEST_FIX_APPLY_STEP} — tamamlandı`,
      `${TEST_FIX_RERUN_STEP} — tamamlandı`,
      `${TEST_FIX_RESULT_STEP} — tamamlandı`,
    ]);
    expect(revertedSteps.textContent).not.toContain('sürüyor');
    expect(mock.getMockFile(SERVICE_FILE)).toBe(before);
    expect(mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!.state).toBe('reverted');

    // Back to E-30 with the original run selected.
    await user.click(within(reverted).getByRole('button', { name: 'Testlere dön' }));
    expect(await screen.findByRole('heading', { level: 1, name: TESTS_SCREEN_TITLE })).toBeInTheDocument();
    expect(await screen.findByLabelText(TESTS_HISTORY_LABEL)).toHaveValue(run.id);
  });

  it('guard block: fixed copy, diff still shown, only Vazgeç (no apply) and the fix is rejected', async () => {
    const { mock, user } = await renderFailedTest();
    mock.setNextTestFixGuard('blocked');
    const dialog = await reachFixApproval(mock, user);

    const block = within(dialog).getByTestId('test-fix-guard-blocked');
    expect(block).toHaveAttribute('role', 'alert');
    expect(block).toHaveTextContent(TEST_FIX_GUARD_BLOCKED);
    expect(block).toHaveTextContent(
      'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.',
    );
    expect(within(dialog).queryByRole('button', { name: TEST_FIX_APPROVE })).not.toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: TEST_FIX_REJECT })).toBeEnabled();
    const diff = within(dialog).getByTestId('diff-viewer');
    expect(diff.textContent).toContain('[Fact(Skip = "geçici olarak atlandı")]');

    await user.click(within(dialog).getByRole('button', { name: TEST_FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!.state).toBe('rejected');
    expect(mock.getMockFile(TEST_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(1);
  });

  it('expectation change: warning + required checkbox; approval passes the confirmation and is reported', async () => {
    const { mock, user } = await renderFailedTest();
    mock.setNextTestFixGuard('expectation');
    const dialog = await reachFixApproval(mock, user);

    const block = within(dialog).getByTestId('test-fix-expectation');
    expect(block).toHaveTextContent(TEST_FIX_EXPECTATION_WARNING);
    expect(block).toHaveTextContent(
      'Testin beklenen değeri değişiyor — onaylarsan raporda ayrı kalem olarak gösterilir',
    );
    const approve = within(dialog).getByRole('button', { name: TEST_FIX_APPROVE });
    expect(approve).toBeDisabled();
    expect(within(dialog).getByText(/Devam etmek için gerekli onay kutularını işaretleyin/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText(TEST_FIX_EXPECTATION_CHECKBOX)).not.toBeChecked();

    await user.click(within(dialog).getByLabelText(TEST_FIX_EXPECTATION_CHECKBOX));
    expect(approve).toBeEnabled();
    mock.queueTestFixRerunOutcome('verified');
    await user.click(approve);
    await screen.findByTestId('test-fix-rerun-running');
    mock.advanceTestRunAll();
    await screen.findByRole('dialog', { name: 'Düzeltildi ve doğrulandı' });

    // The confirmation was carried by the approval (stored on the approval row).
    const approvalRow = [...mock.getState().approvals].reverse().find((a) => a.fix_id === 'test-fix-1')!;
    expect(approvalRow).toBeDefined();
    const detail = mock.getState();
    const fixRecord = detail.fixes.find((f) => f.fix_id === 'test-fix-1')!;
    expect(fixRecord.test_expectation_changed).toBe(true);
    expect(mock.getMockFile(TEST_FILE)).toContain('Assert.Equal(400, response.StatusCode);');
  });

  it('still_open shows "Hâlâ başarısız", rerun "kaldı", and [Yeni öneri iste] starts a fresh E-13', async () => {
    const { mock, user } = await renderFailedTest();
    const approval = await reachFixApproval(mock, user);
    mock.queueTestFixRerunOutcome('still_open');
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));
    await screen.findByTestId('test-fix-rerun-running');
    mock.advanceTestRunAll();

    const result = await screen.findByRole('dialog', { name: 'Hâlâ başarısız' });
    expect(within(result).getByTestId('test-fix-result-message')).toHaveTextContent(TEST_FIX_STILL_FAILED_BODY);
    expect(within(result).getByTestId('test-fix-rerun-status')).toHaveTextContent('kaldı');
    expect(within(result).getByRole('button', { name: TEST_FIX_NEW_PROPOSAL })).toBeEnabled();
    expect(
      mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!.rescan_outcome,
    ).toBe('still_open');

    await user.click(within(result).getByRole('button', { name: TEST_FIX_NEW_PROPOSAL }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(within(context).getByRole('button', { name: CONTEXT_APPROVE })).toBeEnabled();
    expect(mock.getState().aiCalls).toHaveLength(2);
  });

  it('skipped rerun is never verified: shows the skipped note and "atlandı"', async () => {
    const { mock, user } = await renderFailedTest();
    const approval = await reachFixApproval(mock, user);
    mock.queueTestFixRerunOutcome('skipped');
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));
    await screen.findByTestId('test-fix-rerun-running');
    mock.advanceTestRunAll();

    const result = await screen.findByRole('dialog', { name: 'Hâlâ başarısız' });
    expect(within(result).getByTestId('test-fix-skipped-note')).toHaveTextContent(TEST_FIX_SKIPPED_NOTE);
    expect(within(result).getByTestId('test-fix-result-message')).toHaveTextContent(
      'Atlanan test doğrulanmış sayılmaz'.toLowerCase(),
    );
    expect(within(result).getByTestId('test-fix-rerun-status')).toHaveTextContent('atlandı');
    const fix = mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!;
    expect(fix.rescan_outcome).toBe('still_open');
    expect(fix.rerun_outcome).toBe('skipped');
    expect(within(result).queryByText('Düzeltildi ve doğrulandı')).not.toBeInTheDocument();
  });

  it('unverified rerun shows the honest "Yeniden çalıştırma tamamlanamadı" outcome', async () => {
    const { mock, user } = await renderFailedTest();
    const approval = await reachFixApproval(mock, user);
    mock.queueTestFixRerunOutcome('unverified');
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));

    const result = await screen.findByRole('dialog', { name: 'Yeniden çalıştırma tamamlanamadı' });
    expect(within(result).getByTestId('test-fix-result-headline')).toHaveTextContent(
      'Yeniden çalıştırma tamamlanamadı',
    );
    // BUG-R8-01: an incomplete rerun settles the final step as "tamamlanamadı", not "sürüyor".
    const steps = within(result).getByRole('list', { name: TEST_FIX_STEPS_LABEL });
    const items = within(steps).getAllByRole('listitem');
    expect(items[1]).toHaveTextContent(`${TEST_FIX_RERUN_STEP} — tamamlanamadı`);
    expect(items[2]).toHaveTextContent(`${TEST_FIX_RESULT_STEP} — tamamlanamadı`);
    expect(steps.textContent).not.toContain('sürüyor');
    expect(within(result).getByTestId('test-fix-result-message')).toHaveTextContent(
      TEST_FIX_UNVERIFIED_BODY,
    );
    expect(within(result).getByRole('button', { name: TEST_FIX_REVERT })).toBeEnabled();
    expect(within(result).queryByText('Düzeltildi ve doğrulandı')).not.toBeInTheDocument();
    const fix = mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!;
    expect(fix.rescan_outcome).toBe('unverified');
  });
});

describe('#16 error states and recovery', () => {
  it('prepareAi failure shows the test-specific Turkish copy with retry; provider failure at E-13 is mapped', async () => {
    const { mock, user } = await renderFailedTest();
    mock.failNext('tests.fix.prepareAi', {
      code: 'FIX_NOT_APPLICABLE',
      message: 'only failed tests',
      details: { test_result_id: 'x', reason: 'test_not_failed' },
    });
    await user.click(screen.getByTestId('test-fix-button'));
    const errorDialog = await screen.findByRole('dialog', { name: 'Öneri üretilemedi' });
    const alert = within(errorDialog).getByRole('alert');
    expect(alert).toHaveTextContent(
      'Bu test için AI düzeltmesi uygulanamaz (test başarısız değil veya desteklenen .NET testi değil). Durum değişmedi.',
    );
    expect(alert).not.toHaveTextContent('only failed tests');
    await user.click(within(errorDialog).getByRole('button', { name: 'Yeniden dene' }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });

    // Provider timeout on approve → E-13 error state with mapped copy.
    mock.queueAiCallFailure('AI_TIMEOUT');
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const failed = await within(screen.getByRole('dialog')).findByRole('alert');
    expect(failed).toHaveTextContent('AI sağlayıcısı zaman aşımına uğradı');
    expect(mock.getState().fixes.filter((f) => f.origin === 'ai_test_fix')).toHaveLength(0);
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('APPROVAL_CONTEXT_CHANGED reopens E-34 with the refreshed content and [Yeni öneri iste]', async () => {
    const { mock, user } = await renderFailedTest();
    const approval = await reachFixApproval(mock, user);
    mock.queueContextChange(SERVICE_FILE);
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));

    const dialog = await screen.findByRole('dialog', { name: TEST_FIX_TITLE });
    const alert = await within(dialog).findByTestId('test-fix-context-changed');
    expect(alert).toHaveTextContent(TEST_FIX_CONTEXT_CHANGED);
    expect(within(dialog).queryByRole('button', { name: TEST_FIX_APPROVE })).not.toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: TEST_FIX_REJECT })).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: TEST_FIX_NEW_PROPOSAL })).toBeInTheDocument();
    expect(within(dialog).getByTestId('diff-viewer')).toBeInTheDocument();
    expect(mock.getState().testRuns).toHaveLength(1);

    await user.click(within(dialog).getByRole('button', { name: TEST_FIX_NEW_PROPOSAL }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(within(context).getByRole('button', { name: CONTEXT_APPROVE })).toBeEnabled();
    expect(mock.getState().aiCalls).toHaveLength(2);
  });

  it('revert conflict keeps the result dialog open with the mapped error', async () => {
    const { mock, user } = await renderFailedTest();
    const approval = await reachFixApproval(mock, user);
    mock.queueTestFixRerunOutcome('verified');
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));
    await screen.findByTestId('test-fix-rerun-running');
    mock.advanceTestRunAll();
    const result = await screen.findByRole('dialog', { name: 'Düzeltildi ve doğrulandı' });

    mock.failNext('fix.revert', { code: 'FIX_REVERT_CONFLICT', message: 'changed after apply' });
    await user.click(within(result).getByRole('button', { name: TEST_FIX_REVERT }));
    const alert = await within(result).findByRole('alert');
    expect(alert).toHaveTextContent('Dosya uygulamadan sonra değiştiği için geri alınamadı');
    expect(alert).not.toHaveTextContent('changed after apply');
    expect(mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!.state).toBe('applied');
  });
});
