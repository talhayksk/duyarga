/**
 * E-29 — post-update AI error analysis and fix (#20, UX F5 step 4):
 *  - AI not connected → invite only; deterministic guidance stays visible;
 *  - [AI ile hatayı çöz] → packages.fix.prepareAi → E-13 context approval
 *    (manifest: update summary + build/test error output + file section);
 *    deny leaves files/update untouched;
 *  - approval dialog: root cause + B-02 diff (+/− spoken words), guard block
 *    (test removal/skip → fixed copy + only [Vazgeç]), expectation change with
 *    a separate mandatory checkbox (`confirmations.test_expectation_change`);
 *  - apply → live re-verification → "Düzeltildi ve doğrulandı" / "Hâlâ
 *    başarısız" / "Yeniden çalıştırma tamamlanamadı" with a settled step
 *    indicator (never left on "sürüyor", BUG-R8-01);
 *  - two separate revert actions: [Düzeltmeyi geri al] keeps the update,
 *    [Güncellemeyi geri al] returns to before the update; conflict copy.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import {
  CONTEXT_APPROVE,
  CONTEXT_CANCEL,
  CONTEXT_DENY,
  CONTEXT_DIALOG_TITLE,
} from '../../domain/decisions';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import {
  PACKAGE_FIX_SERVICE_AFTER,
  PACKAGE_FIX_SERVICE_BEFORE,
  PACKAGE_FIX_SERVICE_FILE,
} from '../../ipc/mock/fixtures';
import {
  PKG_AI_FIX,
  PKG_CONTEXT_CHANGED,
  PKG_FIX_AI_WAITING,
  PKG_FIX_APPROVE,
  PKG_FIX_EXPECTATION_CHECKBOX,
  PKG_FIX_NEW_PROPOSAL,
  PKG_FIX_REJECT,
  PKG_FIX_REVERT_FIX,
  PKG_FIX_REVERT_UPDATE,
  PKG_REVERTED_MESSAGE,
  PKG_REVERT_CONFLICT,
} from '../../domain/packages';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const NEWTONSOFT = 'inv-item-dotnet-newtonsoft';
const FIX_DIALOG_TITLE = 'Bu düzeltme uygulansın mı?';

async function call<T = any>(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  const response = await mock.call({ id: `t-${method}-${Math.random()}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function seedUnverifiedUpdate(
  mock: MockTransport,
  options: { connectAi?: boolean } = {},
): Promise<void> {
  await seedReady(mock);
  if (options.connectAi !== false) {
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  }
  await call(mock, 'packages.inventory.refresh', {});
  mock.queuePackageUpdateOutcome('unverified_build');
  const prepared = await call(mock, 'packages.prepareUpdate', {
    inventory_id: 'inv-1',
    items: [{ inventory_item_id: NEWTONSOFT, to_version: '13.0.3' }],
  });
  await call(mock, 'approvals.decide', {
    approval_id: prepared.approval_id,
    decision: 'approve',
    confirmations: { major_ack: true },
  });
  mock.advancePackageUpdateAll();
}

async function openContext(user: ReturnType<typeof renderApp>['user']) {
  await user.click(await screen.findByRole('button', { name: PKG_AI_FIX }));
  return screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
}

async function openFixApproval(user: ReturnType<typeof renderApp>['user']) {
  const context = await openContext(user);
  await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
  return screen.findByRole('dialog', { name: FIX_DIALOG_TITLE });
}

describe('E-29 post-update AI error analysis and fix', () => {
  it('without AI: shows the "AI anahtarı bağla" invite, deterministic guidance and no AI fix button', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock, { connectAi: false });
    renderApp(mock, '/security/packages/updates/update-1');

    expect(await screen.findByTestId('pkg-unverified-banner')).toHaveTextContent(
      'Güncelleme doğrulanmadı',
    );
    expect(screen.getByTestId('pkg-guidance')).toHaveTextContent('Newtonsoft.Json 13.x');
    expect(screen.queryByRole('button', { name: PKG_AI_FIX })).toBeNull();
    const invite = screen.getByTestId('pkg-ai-invite');
    expect(within(invite).getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();
    expect(invite).toHaveTextContent('AI ile hata analizi için AI anahtarı gerekir');
  });

  it('E-13 manifest lists update summary, build/test error output and the file section; [Vazgeç] denies the call and changes nothing', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-1');

    const context = await openContext(user);
    expect(context).toHaveAttribute('aria-modal', 'true');
    const sent = within(context).getByRole('list', { name: 'Gönderilecek' });
    expect(sent).toHaveTextContent('Güncelleme özeti');
    expect(sent).toHaveTextContent('Derleme/test hata çıktısı');
    expect(sent).toHaveTextContent(`İlgili dosya kesiti: ${PACKAGE_FIX_SERVICE_FILE}`);
    expect(within(context).getByRole('list', { name: 'Gönderilmeyecek' })).toHaveTextContent(
      'projenin geri kalanı',
    );
    // Preview toggles reveal the exact manifest contents sent to the provider.
    await user.click(within(sent).getAllByRole('button', { name: 'Önizlemeyi göster' })[0]!);
    expect(context).toHaveTextContent('Paketler: Newtonsoft.Json 12.0.3 → 13.0.3 (major)');
    await user.click(within(sent).getAllByRole('button', { name: 'Önizlemeyi göster' })[0]!);
    expect(context).toHaveTextContent(
      "OrderService.cs(41): 'JObject' türünde 'ToObject' üyesi bulunamadı.",
    );

    await user.click(within(context).getByRole('button', { name: CONTEXT_DENY }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const state = mock.getState();
    expect(state.aiCalls[0]!.status).toBe('denied');
    expect(state.fixes).toHaveLength(0);
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.fix_id).toBeUndefined();
    expect(update.state).toBe('unverified');
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBeNull();
  });

  it('approve context → waiting copy → E-34-like approval (root cause + diff) → apply → live re-run → "Düzeltildi ve doğrulandı" with settled steps', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-1');

    const context = await openContext(user);
    const release = mock.hold('ai.decide');
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    expect(await within(context).findByText(PKG_FIX_AI_WAITING)).toBeInTheDocument();
    expect(within(context).getByRole('button', { name: CONTEXT_CANCEL })).toBeInTheDocument();
    release();

    const fixDialog = await screen.findByRole('dialog', { name: FIX_DIALOG_TITLE });
    expect(within(fixDialog).getByTestId('pkg-fix-root-cause')).toHaveTextContent(
      'Newtonsoft.Json 13.x, JObject.ToObject<T>() uzantı metodunu kaldırdı.',
    );
    const diff = within(fixDialog).getByTestId('diff-viewer');
    expect(within(diff).getAllByText('Eklendi:').length).toBeGreaterThan(0);
    expect(within(diff).getAllByText('Çıkarıldı:').length).toBeGreaterThan(0);
    expect(diff).toHaveTextContent('JsonSerializer.Deserialize<OrderDto>(json, JsonOptions)');
    expect(within(fixDialog).queryByTestId('pkg-fix-guard-blocked')).toBeNull();
    expect(within(fixDialog).queryByTestId('pkg-fix-expectation')).toBeNull();
    expect(within(fixDialog).getByRole('button', { name: PKG_FIX_REJECT })).toBeInTheDocument();

    const fixes = mock.getState().fixes;
    expect(fixes[0]).toMatchObject({ origin: 'ai_update_fix', update_id: 'update-1' });

    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    // Applying: same dialog now shows the live re-run steps.
    const applying = await screen.findByTestId('pkg-fix-steps');
    expect(applying).toBeInTheDocument();
    expect(screen.getByTestId('pkg-fix-applying')).toHaveTextContent(
      'Düzeltme uygulanıyor, derleme ve testler yeniden çalıştırılıyor…',
    );
    const applyingSteps = within(applying).getAllByRole('listitem');
    expect(applyingSteps[0]).toHaveTextContent('Düzeltme uygulanıyor — tamamlandı');
    expect(applyingSteps[1]).toHaveTextContent('Derleme ve testler yeniden çalıştırılıyor — sürüyor');
    expect(applyingSteps[2]).toHaveTextContent('Sonuç — bekliyor');

    mock.advancePackageUpdateAll();
    const headline = await screen.findByTestId('pkg-fix-result-headline');
    expect(headline).toHaveTextContent('Düzeltildi ve doğrulandı');
    expect(screen.getByTestId('pkg-fix-result-message')).toHaveTextContent(
      'Düzeltildi ve doğrulandı — derleme başarılı, testler geçti.',
    );
    // BUG-R8-01: the step indicator is settled, never left on "sürüyor".
    const resultSteps = within(screen.getByTestId('pkg-fix-steps')).getAllByRole('listitem');
    expect(resultSteps.map((step) => step.getAttribute('data-status'))).toEqual([
      'done',
      'done',
      'done',
    ]);
    expect(screen.getByTestId('pkg-fix-steps').textContent).not.toContain('sürüyor');
    expect(resultSteps[2]).toHaveTextContent('Sonuç — tamamlandı');
    expect(screen.getByRole('button', { name: PKG_FIX_REVERT_FIX })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: PKG_FIX_REVERT_UPDATE })).toBeInTheDocument();

    // The rerun wrote the fix into the workspace file; the update is verified.
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_AFTER);
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('verified');
    expect(update.fix_id).toBe('update-fix-1');
  });

  it('still_open outcome: "Hâlâ başarısız" (settled steps, both revert actions stay separate)', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    mock.queuePackageFixOutcome('still_open');
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);
    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();

    expect(await screen.findByTestId('pkg-fix-result-headline')).toHaveTextContent('Hâlâ başarısız');
    expect(screen.getByTestId('pkg-fix-result-message')).toHaveTextContent(
      'Hâlâ başarısız — testler yine kaldı. Yeni öneri isteyebilirsiniz.',
    );
    const steps = within(screen.getByTestId('pkg-fix-steps')).getAllByRole('listitem');
    expect(steps.map((step) => step.getAttribute('data-status'))).toEqual(['done', 'done', 'done']);
    expect(screen.getByTestId('pkg-fix-steps').textContent).not.toContain('sürüyor');
    expect(screen.getByRole('button', { name: PKG_FIX_REVERT_FIX })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: PKG_FIX_REVERT_UPDATE })).toBeInTheDocument();
  });

  it('unverified rerun: "Yeniden çalıştırma tamamlanamadı" with settled "tamamlanamadı" steps', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    mock.queuePackageFixOutcome('unverified');
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);
    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();

    expect(await screen.findByTestId('pkg-fix-result-headline')).toHaveTextContent(
      'Yeniden çalıştırma tamamlanamadı',
    );
    const steps = within(screen.getByTestId('pkg-fix-steps')).getAllByRole('listitem');
    expect(steps.map((step) => step.getAttribute('data-status'))).toEqual([
      'done',
      'stopped',
      'stopped',
    ]);
    expect(steps[1]).toHaveTextContent('Derleme ve testler yeniden çalıştırılıyor — tamamlanamadı');
    expect(steps[2]).toHaveTextContent('Sonuç — tamamlanamadı');
    expect(screen.getByTestId('pkg-fix-steps').textContent).not.toContain('sürüyor');
  });

  it('guard block: fixed copy + only [Vazgeç]; the proposal is rejected and no file changes', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    mock.setNextPackageFixGuard('blocked');
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);

    const blocked = within(fixDialog).getByTestId('pkg-fix-guard-blocked');
    expect(blocked).toHaveAttribute('role', 'alert');
    expect(blocked).toHaveTextContent(
      'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.',
    );
    expect(within(fixDialog).queryByRole('button', { name: PKG_FIX_APPROVE })).toBeNull();
    expect(within(fixDialog).getAllByRole('button').map((b) => b.textContent?.trim())).toEqual([
      PKG_FIX_REJECT,
    ]);

    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(mock.getState().fixes[0]!.state).toBe('rejected');
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('unverified');
    expect(update.fix_id).toBeUndefined();
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBeNull();
  });

  it('expectation change: separate warning + mandatory checkbox; confirmations.test_expectation_change is sent', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    mock.setNextPackageFixGuard('expectation');
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);

    const expectation = within(fixDialog).getByTestId('pkg-fix-expectation');
    expect(expectation).toHaveAttribute('role', 'alert');
    expect(expectation).toHaveTextContent('Test beklentisi değişikliği');
    expect(expectation).toHaveTextContent(
      'Testin beklenen değeri değişiyor — onaylarsan raporda ayrı kalem olarak gösterilir.',
    );
    const approve = within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE });
    expect(approve).toBeDisabled();
    await user.click(within(fixDialog).getByRole('checkbox', { name: PKG_FIX_EXPECTATION_CHECKBOX }));
    expect(approve).toBeEnabled();
    await user.click(approve);
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();
    expect(await screen.findByTestId('pkg-fix-result-headline')).toHaveTextContent(
      'Düzeltildi ve doğrulandı',
    );

    const approval = await call(mock, 'approvals.get', { approval_id: 'approval-2' });
    expect(approval.confirmations).toMatchObject({ test_expectation_change: true });
    const fix = mock.getState().fixes[0]!;
    expect(fix.test_expectation_changed).toBe(true);
    expect(fix.state).toBe('applied');
  });

  it('[Düzeltmeyi geri al] restores the file and keeps the update (unverified); then [Geri dön] reverts the update', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);
    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();
    await screen.findByTestId('pkg-fix-result-headline');
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_AFTER);

    await user.click(screen.getByRole('button', { name: PKG_FIX_REVERT_FIX }));
    expect(await screen.findByTestId('pkg-fix-reverted')).toHaveTextContent(
      'Düzeltme geri alındı; güncelleme duruyor.',
    );
    // Byte-identical file content restored; the update itself is kept.
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_BEFORE);
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('unverified');
    expect(update.fix_id).toBe('update-fix-1');
    expect(mock.getState().fixes[0]!.state).toBe('reverted');

    await user.click(screen.getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Güncelleme doğrulanmadı');
    expect(screen.getByTestId('pkg-fix-reverted-note')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Geri dön (güncelleme öncesine)' }));
    await waitFor(() =>
      expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Geri alındı'),
    );
    const reverted = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(reverted.state).toBe('reverted');
  });

  it('[Güncellemeyi geri al] returns to before the update (also reverts the applied fix)', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);
    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();
    await screen.findByTestId('pkg-fix-result-headline');

    await user.click(screen.getByRole('button', { name: PKG_FIX_REVERT_UPDATE }));
    expect(await screen.findByTestId('pkg-fix-update-reverted')).toHaveTextContent(
      PKG_REVERTED_MESSAGE,
    );
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('reverted');
    expect(mock.getState().fixes[0]!.state).toBe('reverted');
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_BEFORE);
    expect(screen.queryByRole('button', { name: PKG_FIX_REVERT_FIX })).toBeNull();
    expect(screen.getByRole('button', { name: 'Kapat' })).toBeInTheDocument();
  });

  it('UPDATE_REVERT_CONFLICT on [Güncellemeyi geri al] shows the conflict copy and keeps the verified state', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);
    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();
    await screen.findByTestId('pkg-fix-result-headline');
    mock.queuePackageRevertConflict();

    await user.click(screen.getByRole('button', { name: PKG_FIX_REVERT_UPDATE }));
    const alert = await within(screen.getByTestId('pkg-fix-result')).findByRole('alert');
    expect(alert).toHaveTextContent(PKG_REVERT_CONFLICT);
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('verified');
    expect(mock.getState().fixes[0]!.state).toBe('applied');
  });

  it('APPROVAL_CONTEXT_CHANGED on fix approval shows the notice with [AI\'dan yeni öneri iste], which starts a fresh E-13 call', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const fixDialog = await openFixApproval(user);
    mock.queueContextChange();

    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    const changed = await screen.findByTestId('pkg-fix-context-changed');
    expect(changed).toHaveAttribute('role', 'alert');
    expect(changed).toHaveTextContent(PKG_CONTEXT_CHANGED);
    expect(within(screen.getByRole('dialog')).queryByRole('button', { name: PKG_FIX_APPROVE })).toBeNull();
    expect(within(screen.getByRole('dialog')).getByRole('button', { name: PKG_FIX_REJECT })).toBeInTheDocument();
    const newProposal = within(screen.getByRole('dialog')).getByRole('button', {
      name: PKG_FIX_NEW_PROPOSAL,
    });

    await user.click(newProposal);
    await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(mock.getState().aiCalls).toHaveLength(2);
    expect(mock.getState().aiCalls[1]!.status).toBe('awaiting_approval');
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('unverified');
  });

  it('AI provider failure keeps the E-13 dialog in its error phase with mapped copy and no file change', async () => {
    const mock = createMock();
    await seedUnverifiedUpdate(mock);
    mock.queueAiCallFailure('AI_AUTH_FAILED');
    const { user } = renderApp(mock, '/security/packages/updates/update-1');
    const context = await openContext(user);
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));

    const alert = await within(await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE })).findByRole(
      'alert',
    );
    expect(alert).toHaveTextContent('401: anahtar geçersiz');
    expect(alert.textContent).not.toContain('AI_AUTH_FAILED');
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(mock.getState().fixes).toHaveLength(0);
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBeNull();
  });

  it('a verified update offers no AI fix and packages.fix.prepareAi rejects with UPDATE_FIX_NOT_APPLICABLE', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    await call(mock, 'packages.inventory.refresh', {});
    const prepared = await call(mock, 'packages.prepareUpdate', {
      inventory_id: 'inv-1',
      items: [{ inventory_item_id: NEWTONSOFT, to_version: '13.0.3' }],
    });
    await call(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
      confirmations: { major_ack: true },
    });
    mock.advancePackageUpdateAll();
    renderApp(mock, '/security/packages/updates/update-1');

    expect(await screen.findByTestId('pkg-result-heading')).toHaveTextContent('Doğrulandı');
    expect(screen.queryByRole('button', { name: PKG_AI_FIX })).toBeNull();

    const rejected = await mock.call({
      id: 't-prepare-ai-verified',
      method: 'packages.fix.prepareAi',
      params: { update_id: 'update-1' },
    });
    expect('error' in rejected).toBe(true);
    if ('error' in rejected) {
      expect(rejected.error.code).toBe('UPDATE_FIX_NOT_APPLICABLE');
    }
    expect(mock.getState().aiCalls).toHaveLength(0);
  });
});
