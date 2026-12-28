/**
 * Accessibility checks for the Git/CI screens (UX §6.1, G10):
 *  - CI status changes are announced in a polite live region; the failed step
 *    is a focusable result region, not an assertive alert;
 *  - approval dialogs are `aria-modal` with focus on the heading and Esc =
 *    cancel (no side effect);
 *  - the protected-branch block is a labelled group;
 *  - the E-40 stepper exposes per-step accessible names ("Adım N/5: ...").
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { MOCK_GIT_FILES } from '../../ipc/mock/fixtures';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

async function ask<T = any>(mock: MockTransport, method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function seedPr(mock: MockTransport): Promise<string> {
  mock.connectGitHub();
  const commit = await ask(mock, 'git.prepareCommit', {
    files: [...MOCK_GIT_FILES],
    message: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
  });
  await ask(mock, 'approvals.decide', { approval_id: commit.approval_id, decision: 'approve' });
  const push = await ask(mock, 'git.preparePush', {});
  await ask(mock, 'approvals.decide', { approval_id: push.approval_id, decision: 'approve' });
  const pr = await ask(mock, 'git.preparePr', {
    title: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
    body: '',
    include_evidence: true,
  });
  const decided = await ask(mock, 'approvals.decide', { approval_id: pr.approval_id, decision: 'approve' });
  return decided.pr_id as string;
}

describe('Git/CI accessibility (G10)', () => {
  it('announces CI status changes politely and keeps the failed step out of assertive alerts', async () => {
    const mock = createMock();
    await seedReady(mock);
    const prId = await seedPr(mock);
    const { user } = renderApp(mock, `/git/prs/${prId}`);
    await screen.findByRole('heading', { level: 1, name: 'PR #42' });

    const announcer = screen.getByTestId('ci-announcer');
    expect(announcer).toHaveAttribute('role', 'status');
    expect(announcer).toHaveAttribute('aria-live', 'polite');

    mock.queueCiOutcome('failed');
    await user.click(await screen.findByRole('button', { name: 'Durumu yenile' }));
    await waitFor(() => expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Kaldı'));
    expect(screen.getByTestId('ci-announcer')).toHaveTextContent('CI kaldı');
    expect(screen.getByTestId('ci-failed-line')).not.toHaveAttribute('role', 'alert');
    expect(screen.getByTestId('ci-failed-line').closest('[role="alert"]')).toBeNull();
    // The expandable failed-step summary is a real button with aria-expanded/controls.
    const toggle = screen.getByRole('button', { name: 'Başarısız adım özeti' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(toggle).toHaveAttribute('aria-controls', 'ci-failed-details');
    // The GitHub link is keyboard reachable with an explicit external target.
    const link = screen.getByTestId('pr-open-github');
    expect(link).toHaveAttribute('rel', 'noreferrer');
    expect(link).toHaveAttribute('target', '_blank');
  });

  it('approval dialogs are modal, focus the heading and Esc cancels without side effects', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectGitHub();
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: 'Commit onayına geç' }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const heading = within(dialog).getByRole('heading', { name: 'Bu commit oluşturulsun mu?' });
    await waitFor(() => expect(document.activeElement).toBe(heading));

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    // Esc = Vazgeç: the prepared approval is cancelled, the changes remain.
    await waitFor(() => expect(mock.getState().approvals.at(-1)!.status).toBe('cancelled'));
    const status = await ask(mock, 'git.status', { workspace_id: mock.getState().workspaces[0]!.id });
    expect(status.changes).toHaveLength(3);
  });

  it('labels the protected-branch block as a labelled group (E-37)', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.setGitPreset('on_main');
    mock.connectGitHub();
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');
    await user.click(screen.getByRole('button', { name: 'Commit onayına geç' }));
    const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(commitDialog).findByTestId('git-payload-commit');
    await user.click(within(commitDialog).getByRole('button', { name: "Onayla ve commit'le" }));
    await within(commitDialog).findByTestId('git-commit-result');
    await user.click(within(commitDialog).getByRole('button', { name: 'Push onayına geç' }));
    const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
    const group = await within(pushDialog).findByRole('group', { name: 'Korumalı dal engeli' });
    expect(group).toHaveTextContent(
      'main korumalı dal; doğrudan push yapılmaz — yeni dal oluşturup PR açın.',
    );
  });

  it('exposes the E-40 stepper names and step-scoped action buttons', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectGitHub();
    await ask(mock, 'settings.set', { key: 'auto_select_enabled', value: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    const panel = await screen.findByTestId('auto-plan-panel');
    await user.click(within(panel).getByRole('button', { name: 'Planı hazırla' }));
    await screen.findByTestId('plan-step-1');
    const steps = within(screen.getByRole('list', { name: 'Plan adımları' })).getAllByRole('listitem');
    expect(steps).toHaveLength(5);
    expect(screen.getByTestId('plan-step-a11y-1')).toHaveTextContent('Adım 1/5: Dal oluştur - atlandı');
    expect(screen.getByTestId('plan-step-a11y-2')).toHaveTextContent('Adım 2/5: Commit - onay bekliyor');
    expect(screen.getByTestId('plan-step-a11y-3')).toHaveTextContent('Adım 3/5: Push - onay bekliyor');
    expect(screen.getByTestId('plan-step-a11y-4')).toHaveTextContent('Adım 4/5: PR - onay bekliyor');
    expect(screen.getByTestId('plan-step-a11y-5')).toHaveTextContent(
      'Adım 5/5: CI durumunu izle - pr bekliyor',
    );
    // Step action buttons carry the step title in their accessible name (UX G10).
    expect(screen.getByRole('button', { name: '2. Commit adımını onayla' })).toBeInTheDocument();
    // No approval buttons for the skipped branch step or the ci_watch step.
    expect(screen.queryByRole('button', { name: '1. Dal oluştur adımını onayla' })).toBeNull();
    expect(screen.queryByRole('button', { name: '5. CI durumunu izle adımını onayla' })).toBeNull();
  });
});
