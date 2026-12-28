/**
 * E-40 "Otomatik seçim" planı (#23): mode off hides everything and
 * AUTO_SELECT_DISABLED is shown honestly; generate → 5-step stepper with the
 * fixed disclaimer; edit step; approve step (prepareStep → payload → decide);
 * failed step stops the following steps, retry + close; reject a step;
 * [Tümünü reddet] and [Planı kapat] hide the plan; ci_watch auto-progress;
 * reload recovery via the sessionStorage plan hint.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import {
  AUTO_PLAN_CLOSED_STATUS,
  AUTO_PLAN_DISCLAIMER,
  AUTO_PLAN_GENERATE,
  AUTO_PLAN_REGENERATE,
  AUTO_PLAN_REJECT_BODY,
  AUTO_PLAN_REJECT_TITLE,
  AUTO_PLAN_REJECTED_STATUS,
  AUTO_PLAN_STEP_REJECTED_STATUS,
  AUTO_SELECT_LABEL,
} from '../../domain/git';
import { rememberAutoPlanId, recallAutoPlanId } from '../../state/autoPlanHint';
import type { MockGitPreset, MockTransport } from '../../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

type Mock = MockTransport;

async function ask<T = any>(mock: Mock, method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function setupAuto(
  options: { preset?: MockGitPreset; autoSelect?: boolean; connected?: boolean } = {},
): Promise<Mock> {
  const mock = createMock();
  await seedReady(mock);
  if (options.preset) mock.setGitPreset(options.preset);
  if (options.connected !== false) mock.connectGitHub();
  if (options.autoSelect !== false) {
    await ask(mock, 'settings.set', { key: 'auto_select_enabled', value: true });
  }
  return mock;
}

async function openGit(mock: Mock, route = '/git') {
  const view = renderApp(mock, route);
  await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
  return view;
}

async function generatePlan(user: ReturnType<typeof renderApp>['user']) {
  const panel = await screen.findByTestId('auto-plan-panel');
  await user.click(within(panel).getByRole('button', { name: AUTO_PLAN_GENERATE }));
  await screen.findByTestId('plan-step-1');
}

async function approveStep(
  user: ReturnType<typeof renderApp>['user'],
  stepOrd: number,
  kindLabel: string,
  dialogTitle: string,
) {
  await user.click(screen.getByRole('button', { name: `${stepOrd}. ${kindLabel} adımını onayla` }));
  const dialog = await screen.findByRole('dialog', { name: dialogTitle });
  await within(dialog).findByTestId(/git-payload-/);
  await user.click(within(dialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  await waitFor(() => expect(screen.getByTestId(`plan-step-state-${stepOrd}`)).toHaveTextContent('Tamamlandı'));
}

beforeEach(() => {
  window.sessionStorage.clear();
});

afterEach(() => {
  window.sessionStorage.clear();
});

describe('E-40 "Otomatik seçim" planı', () => {
  it('mode off: no plan text or panel; AUTO_SELECT_DISABLED is shown honestly', async () => {
    const mock = await setupAuto({ autoSelect: false });
    const { user } = await openGit(mock);
    expect(screen.queryByTestId('auto-plan-panel')).not.toBeInTheDocument();
    expect(screen.queryByText(/Bu mod yalnızca sonraki adım planını hazırlar/)).not.toBeInTheDocument();

    // Direct generate while the mode is off is refused.
    const refused = await mock.call({ id: 'gen', method: 'autoPlan.generate', params: {} });
    expect('error' in refused && refused.error.code).toBe('AUTO_SELECT_DISABLED');

    // Turn the mode on: only the switch and [Planı hazırla] appear (no plan yet).
    await user.click(await screen.findByRole('switch', { name: AUTO_SELECT_LABEL }));
    const panel = await screen.findByTestId('auto-plan-panel');
    expect(within(panel).getByRole('button', { name: AUTO_PLAN_GENERATE })).toBeInTheDocument();
    expect(screen.queryByTestId('plan-step-1')).not.toBeInTheDocument();

    // Backend mode flips off without the UI knowing: generate maps AUTO_SELECT_DISABLED.
    await ask(mock, 'settings.set', { key: 'auto_select_enabled', value: false });
    await user.click(within(panel).getByRole('button', { name: AUTO_PLAN_GENERATE }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '"Otomatik seçim" modu kapalı; plan hazırlanmaz. Önce modu açın.',
    );
  });

  it('generates a 5-step plan on a feature branch with the exact disclaimer and skips step 1', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);

    expect(screen.getByTestId('auto-plan-disclaimer')).toHaveTextContent(AUTO_PLAN_DISCLAIMER);
    expect(screen.getByTestId('auto-plan-disclaimer')).toHaveTextContent(
      'Bu mod yalnızca sonraki adım planını hazırlar; onayın olmadan hiçbir adım çalışmaz. Zamanlanmış veya tetikleyicili otomatik çalıştırma yoktur.',
    );
    expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Öneri');
    const list = screen.getByRole('list', { name: 'Plan adımları' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(5);

    // 1) Dal oluştur — skipped (already on a feature branch), no action buttons.
    expect(screen.getByTestId('plan-step-state-1')).toHaveTextContent('Atlandı');
    expect(screen.getByTestId('plan-step-1')).toHaveTextContent('Neden');
    expect(screen.getByTestId('plan-step-1')).toHaveTextContent('Zaten özellik dalındasınız.');
    expect(screen.queryByRole('button', { name: '1. Dal oluştur adımını onayla' })).not.toBeInTheDocument();

    // 2) Commit — awaiting approval with files + message summary and step buttons.
    expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor');
    const step2 = screen.getByTestId('plan-step-2');
    expect(step2).toHaveTextContent('Dosyalar (3)');
    expect(step2).toHaveTextContent('src/Siparis.Api/Services/OrderImportService.cs');
    expect(step2).toHaveTextContent("fix(guvenlik): BinaryFormatter deserialization'ı kaldır (CWE-502)");
    expect(screen.getByTestId('plan-step-a11y-2')).toHaveTextContent('Adım 2/5: Commit - onay bekliyor');
    expect(within(step2).getByRole('button', { name: '2. Commit adımını düzenle' })).toBeInTheDocument();
    expect(within(step2).getByRole('button', { name: '2. Commit adımını onayla' })).toBeInTheDocument();
    expect(within(step2).getByRole('button', { name: '2. Commit adımını reddet' })).toBeInTheDocument();

    // 3) Push, 4) PR, 5) CI watch ("PR bekliyor", no approval buttons).
    expect(screen.getByTestId('plan-step-3')).toHaveTextContent('origin');
    expect(screen.getByTestId('plan-step-4')).toHaveTextContent('Kanıt raporu');
    expect(screen.getByTestId('plan-step-4')).toHaveTextContent('eklenecek');
    expect(screen.getByTestId('plan-step-4')).toHaveTextContent('Hedef dal');
    expect(screen.getByTestId('plan-step-state-5')).toHaveTextContent('PR bekliyor');
    expect(screen.queryByRole('button', { name: /5\. CI durumunu izle adımını onayla/ })).not.toBeInTheDocument();
    // Steps are approved in order: later steps get buttons only after earlier ones succeed.
    expect(screen.queryByRole('button', { name: '3. Push adımını onayla' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '4. PR adımını onayla' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tümünü reddet' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Planı kapat' })).toBeInTheDocument();
  });

  it('approves commit → push → PR step by step and ci_watch completes the plan', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);

    // Commit step: payload dialog with the E-36 fields, then confirm.
    await user.click(screen.getByRole('button', { name: '2. Commit adımını onayla' }));
    const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    expect(within(commitDialog).getByText('Adım 2: Commit — onay')).toBeInTheDocument();
    const commitPayload = await within(commitDialog).findByTestId('git-payload-commit');
    expect(commitPayload).toHaveTextContent('Dosyalar (3)');
    expect(commitPayload).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(commitPayload).toHaveTextContent('origin (github.com/anadolulojistik/siparis-yonetimi)');
    expect(commitPayload).toHaveTextContent('Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok.');
    await user.click(within(commitDialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Tamamlandı'));
    expect(screen.getByTestId('plan-step-result-2')).toHaveTextContent(
      'Commit oluşturuldu: a3f9c21 (duzeltme/CWE-502-order-import)',
    );
    await waitFor(() => expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Sürüyor'));

    // Push step.
    await approveStep(user, 3, 'Push', 'Bu dal uzak depoya gönderilsin mi?');
    expect(screen.getByTestId('plan-step-result-3')).toHaveTextContent(
      'Push tamamlandı: duzeltme/CWE-502-order-import → origin',
    );

    // PR step → ci_watch auto-starts and completes with the default passed CI.
    await approveStep(user, 4, 'PR', 'Bu PR açılsın mı?');
    expect(screen.getByTestId('plan-step-result-4')).toHaveTextContent('PR açıldı: #42');
    await waitFor(
      () => expect(screen.getByTestId('plan-step-state-5')).toHaveTextContent('Tamamlandı'),
      { timeout: 4000 },
    );
    expect(screen.getByTestId('plan-step-result-5')).toHaveTextContent('CI geçti — 4/4 adım');
    await waitFor(() => expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Tamamlandı'));
    expect(screen.getByTestId('auto-plan-completed')).toHaveTextContent('Plan tamamlandı.');

    // The plan record on the backend agrees.
    const plan = await ask(mock, 'autoPlan.get', { plan_id: 'plan-1' });
    expect(plan.state).toBe('completed');
    expect(plan.steps.map((step: { state: string }) => step.state)).toEqual([
      'skipped',
      'succeeded',
      'succeeded',
      'succeeded',
      'succeeded',
    ]);
  });

  it('cancelling a step approval dialog keeps the step awaiting approval', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);

    await user.click(screen.getByRole('button', { name: '2. Commit adımını onayla' }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor');
    expect(mock.getState().approvals.at(-1)!.status).toBe('cancelled');
  });

  it('edits a commit step (message + files) and keeps it awaiting approval', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);

    await user.click(screen.getByRole('button', { name: '2. Commit adımını düzenle' }));
    const dialog = await screen.findByRole('dialog', { name: 'Adımı düzenle' });
    const messageField = within(dialog).getByLabelText('Commit mesajı');
    expect(messageField).toHaveValue("fix(guvenlik): BinaryFormatter deserialization'ı kaldır (CWE-502)");
    // Empty message → validation copy, dialog stays open.
    await user.clear(messageField);
    await user.click(within(dialog).getByRole('button', { name: 'Kaydet' }));
    expect(await within(dialog).findByText('Commit mesajı boş olamaz.')).toBeInTheDocument();

    await user.type(messageField, 'fix(guvenlik): yeni mesaj (CWE-502)');
    await user.click(within(dialog).getByRole('checkbox', { name: /package\.json/ }));
    await user.click(within(dialog).getByRole('button', { name: 'Kaydet' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await waitFor(() => expect(screen.getByTestId('plan-step-2')).toHaveTextContent('Dosyalar (2)'));
    const step2 = screen.getByTestId('plan-step-2');
    expect(step2).toHaveTextContent('fix(guvenlik): yeni mesaj (CWE-502)');
    expect(step2).toHaveTextContent('düzenlendi');
    expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor');

    const plan = await ask(mock, 'autoPlan.get', { plan_id: 'plan-1' });
    const commitStep = plan.steps.find((step: { kind: string }) => step.kind === 'commit');
    expect(commitStep.params_edited).toBe(true);
    expect(commitStep.params.message).toBe('fix(guvenlik): yeni mesaj (CWE-502)');
    expect(commitStep.params.files).toHaveLength(2);
  });

  it('on the main branch step 1 is an approvable branch_create step', async () => {
    const mock = await setupAuto({ preset: 'on_main' });
    const { user } = await openGit(mock);
    await generatePlan(user);

    expect(screen.getByTestId('plan-step-state-1')).toHaveTextContent('Onay bekliyor');
    const step1 = screen.getByTestId('plan-step-1');
    expect(step1).toHaveTextContent('Yeni dal');
    expect(step1).toHaveTextContent('duzeltme/cwe-502-siparis-json-ice-aktarma');
    expect(screen.getByTestId('plan-step-a11y-1')).toHaveTextContent('Adım 1/5: Dal oluştur - onay bekliyor');

    await user.click(screen.getByRole('button', { name: '1. Dal oluştur adımını onayla' }));
    const dialog = await screen.findByRole('dialog', { name: 'Yeni dal oluşturulsun mu?' });
    const payload = await within(dialog).findByTestId('git-payload-branch');
    expect(payload).toHaveTextContent('duzeltme/cwe-502-siparis-json-ice-aktarma');
    expect(payload).toHaveTextContent('main');
    expect(payload).toHaveTextContent('Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok.');
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
    await waitFor(() => expect(screen.getByTestId('plan-step-state-1')).toHaveTextContent('Tamamlandı'));
    expect(screen.getByTestId('plan-step-result-1')).toHaveTextContent(
      'Dal oluşturuldu: duzeltme/cwe-502-siparis-json-ice-aktarma',
    );

    const status = await ask(mock, 'git.status', { workspace_id: mock.getState().workspaces[0]!.id });
    expect(status.branch).toBe('duzeltme/cwe-502-siparis-json-ice-aktarma');
    expect(status.is_protected_branch).toBe(false);
  });

  it('a failed step stops the following steps; [Yeniden dene] resets them and a new approval succeeds', async () => {
    const mock = await setupAuto();
    mock.queueGitCommitFailure('pre-commit hook reddetti: lint hatası');
    const { user } = await openGit(mock);
    await generatePlan(user);

    await user.click(screen.getByRole('button', { name: '2. Commit adımını onayla' }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
    expect(
      await within(dialog).findByText('Commit oluşturulamadı: pre-commit hook reddetti: lint hatası'),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Başarısız');
    expect(screen.getByTestId('plan-step-error-2')).toHaveTextContent(
      'Commit oluşturulamadı: pre-commit hook reddetti: lint hatası',
    );
    expect(screen.getByTestId('plan-step-2')).toHaveTextContent(
      '2. adım başarısız oldu; sonraki adımlar durduruldu.',
    );
    for (const ord of [3, 4, 5]) {
      expect(screen.getByTestId(`plan-step-state-${ord}`)).toHaveTextContent('Durduruldu');
    }
    expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Durduruldu (adım başarısız)');
    expect(screen.queryByRole('button', { name: '3. Push adımını onayla' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '2. Commit adımını yeniden dene' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Planı kapat' })).toBeInTheDocument();

    // Retry: step 2 and the stopped later steps return to awaiting approval.
    await user.click(screen.getByRole('button', { name: '2. Commit adımını yeniden dene' }));
    await waitFor(() => expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor'));
    for (const ord of [3, 4]) {
      expect(screen.getByTestId(`plan-step-state-${ord}`)).toHaveTextContent('Onay bekliyor');
    }
    expect(screen.getByTestId('plan-step-state-5')).toHaveTextContent('PR bekliyor');
    await waitFor(() => expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Öneri'));

    // A fresh approval runs the commit (no failure queued anymore).
    await approveStep(user, 2, 'Commit', 'Bu commit oluşturulsun mu?');
    expect(screen.getByTestId('plan-step-result-2')).toHaveTextContent('Commit oluşturuldu: a3f9c21');
  });

  it('rejecting a step stops the rest (BE closes the plan with step_rejected) and allows regeneration', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);
    expect(recallAutoPlanId()).not.toBeNull();

    await user.click(screen.getByRole('button', { name: '2. Commit adımını reddet' }));
    await waitFor(() => expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Reddedildi'));
    for (const ord of [3, 4, 5]) {
      expect(screen.getByTestId(`plan-step-state-${ord}`)).toHaveTextContent('Durduruldu');
    }
    // BE closes the plan with close_reason "step_rejected": the terminal view stays visible.
    await waitFor(() => expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Kapatıldı'));
    expect(screen.getByTestId('auto-plan-step-rejected')).toHaveTextContent(
      AUTO_PLAN_STEP_REJECTED_STATUS,
    );
    expect(screen.queryByRole('button', { name: 'Tümünü reddet' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Planı kapat' })).not.toBeInTheDocument();
    const closed = await ask(mock, 'autoPlan.get', { plan_id: 'plan-1' });
    expect(closed).toMatchObject({ state: 'closed', close_reason: 'step_rejected' });

    // Regenerating creates a brand new plan.
    await user.click(screen.getByRole('button', { name: AUTO_PLAN_REGENERATE }));
    await waitFor(() => expect(screen.getByTestId('plan-step-2')).toBeInTheDocument());
    await waitFor(() => expect(recallAutoPlanId()).toBe('plan-2'));
    expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor');
    expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Öneri');
  });

  it('[Tümünü reddet] hides the plan, clears the hint and allows regeneration', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);
    expect(recallAutoPlanId()).toBe('plan-1');

    await user.click(screen.getByRole('button', { name: 'Tümünü reddet' }));
    const confirm = await screen.findByRole('dialog', { name: AUTO_PLAN_REJECT_TITLE });
    expect(within(confirm).getByText(AUTO_PLAN_REJECT_BODY)).toBeInTheDocument();
    await user.click(within(confirm).getByRole('button', { name: 'Tümünü reddet' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // The rejected plan stays hidden; the status line explains what happened.
    await waitFor(() => expect(screen.queryByTestId('plan-step-2')).not.toBeInTheDocument());
    expect(screen.getByTestId('auto-plan-status')).toHaveTextContent(AUTO_PLAN_REJECTED_STATUS);
    expect(recallAutoPlanId()).toBeNull();
    const rejected = await ask(mock, 'autoPlan.get', { plan_id: 'plan-1' });
    expect(rejected.state).toBe('rejected');
    expect(rejected.close_reason).toBe('rejected_all');

    // Regenerating creates a brand new plan.
    await user.click(screen.getByRole('button', { name: AUTO_PLAN_REGENERATE }));
    await screen.findByTestId('plan-step-1');
    await waitFor(() => expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor'));
    expect(recallAutoPlanId()).toBe('plan-2');
  });

  it('closing a plan hides it and clears the reload hint', async () => {
    const mock = await setupAuto();
    const { user } = await openGit(mock);
    await generatePlan(user);

    await user.click(screen.getByRole('button', { name: 'Planı kapat' }));
    await waitFor(() => expect(screen.queryByTestId('plan-step-1')).not.toBeInTheDocument());
    expect(screen.getByTestId('auto-plan-status')).toHaveTextContent(AUTO_PLAN_CLOSED_STATUS);
    expect(recallAutoPlanId()).toBeNull();
    const closed = await ask(mock, 'autoPlan.get', { plan_id: 'plan-1' });
    expect(closed.state).toBe('closed');
  });

  it('restores the plan after a reload via autoPlan.get and the sessionStorage hint', async () => {
    const mock = await setupAuto();
    const first = await openGit(mock);
    await generatePlan(first.user);
    expect(recallAutoPlanId()).toBe('plan-1');
    first.unmount();

    renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    expect(await screen.findByTestId('plan-step-1')).toBeInTheDocument();
    expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Onay bekliyor');
    expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Öneri');
  });

  it('a rejected plan restored from the hint stays hidden', async () => {
    const mock = await setupAuto();
    const plan = await ask(mock, 'autoPlan.generate', {});
    await ask(mock, 'autoPlan.rejectAll', { plan_id: plan.id });
    rememberAutoPlanId(plan.id);

    await openGit(mock);
    expect(await screen.findByTestId('auto-plan-status')).toHaveTextContent(AUTO_PLAN_REJECTED_STATUS);
    expect(screen.queryByTestId('plan-step-1')).not.toBeInTheDocument();
    expect(recallAutoPlanId()).toBeNull();
    expect(screen.getByRole('button', { name: 'Planı yeniden hazırla' })).toBeInTheDocument();
  });

  it('clean tree: [Planı hazırla] is disabled with the note; API generate yields an all-skipped completed plan', async () => {
    const mock = await setupAuto({ preset: 'clean' });
    await openGit(mock);
    const panel = await screen.findByTestId('auto-plan-panel');
    expect(within(panel).getByText('Hazırlanacak değişiklik yok.')).toBeInTheDocument();
    expect(within(panel).getByRole('button', { name: AUTO_PLAN_GENERATE })).toBeDisabled();

    const plan = await ask(mock, 'autoPlan.generate', {});
    expect(plan.state).toBe('completed');
    expect(plan.steps).toHaveLength(5);
    expect(plan.steps.every((step: { state: string }) => step.state === 'skipped')).toBe(true);
  });
});
