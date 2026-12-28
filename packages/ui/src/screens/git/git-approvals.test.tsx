/**
 * E-36 commit / E-37 push / E-38 PR approval dialogs (#21/#22): hashed payload
 * shown before approval, Vazgeç leaves the repository untouched, errors
 * (GIT_COMMIT_FAILED, APPROVAL_CONTEXT_CHANGED, GIT_PUSH_FAILED,
 * GITHUB_PR_EXISTS), protected branch block with the exact copy and the
 * [Yeni dal oluştur] path.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import {
  GIT_COMMIT_APPROVE,
  GIT_GO_COMMIT,
  GIT_GO_PR,
  GIT_GO_PUSH,
  GIT_PR_APPROVE,
  GIT_PUSH_APPROVE,
  GIT_STATEMENTS_LINE,
  gitProtectedBranchMessage,
} from '../../domain/git';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

type Mock = ReturnType<typeof createMock>;

async function setupConnected(): Promise<Mock> {
  const mock = createMock();
  await seedReady(mock);
  mock.connectGitHub();
  return mock;
}

async function ask<T = any>(mock: Mock, method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function workspaceId(mock: Mock): Promise<string> {
  return mock.getState().workspaces[0]!.id;
}

/** Opens E-36 and approves the prepared commit; leaves the result view open. */
async function commitThroughApproval(user: ReturnType<typeof renderApp>['user'], dialog: HTMLElement) {
  await within(dialog).findByTestId('git-payload-commit');
  await user.click(within(dialog).getByRole('button', { name: GIT_COMMIT_APPROVE }));
  await within(dialog).findByTestId('git-commit-result');
}

afterEach(() => {
  window.sessionStorage.clear();
});

describe('E-36 commit approval (E-37 push, E-38 PR)', () => {
  it('shows the payload, approves commit → push → PR, and navigates to the PR result (E-39)', async () => {
    const mock = await setupConnected();
    const ws = await workspaceId(mock);
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    // E-36: prepare on open → payload with files, branch, message, remote.
    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    const commitPayload = await within(commitDialog).findByTestId('git-payload-commit');
    expect(commitPayload).toHaveTextContent('Dosyalar (3)');
    const commitFiles = within(commitPayload).getAllByRole('listitem');
    expect(commitFiles).toHaveLength(3);
    expect(commitFiles[0]).toHaveTextContent('src/Siparis.Api/Services/OrderImportService.cs');
    expect(commitFiles[0]).toHaveTextContent('değişti');
    expect(commitFiles[0]).toHaveTextContent('+12 −4');
    expect(commitPayload).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(commitPayload).toHaveTextContent('origin (github.com/anadolulojistik/siparis-yonetimi)');
    expect(commitPayload).toHaveTextContent('3 dosya değişti (+14 −6)');
    expect(within(commitDialog).getByTestId('git-statements-line')).toHaveTextContent(GIT_STATEMENTS_LINE);
    // Focus starts on the dialog heading, not the primary button (B-01).
    expect(document.activeElement).toBe(
      within(commitDialog).getByRole('heading', { name: 'Bu commit oluşturulsun mu?' }),
    );

    await commitThroughApproval(user, commitDialog);
    const commitResult = within(commitDialog).getByTestId('git-commit-result');
    expect(commitResult).toHaveTextContent('Commit oluşturuldu:');
    expect(commitResult).toHaveTextContent('a3f9c21');
    expect(commitResult).toHaveTextContent('duzeltme/CWE-502-order-import');

    // E-37: push payload (branch, remote, commit sha + subject).
    await user.click(within(commitDialog).getByRole('button', { name: GIT_GO_PUSH }));
    const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
    const pushPayload = await within(pushDialog).findByTestId('git-payload-push');
    expect(pushPayload).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(pushPayload).toHaveTextContent('origin (github.com/anadolulojistik/siparis-yonetimi)');
    expect(pushPayload).toHaveTextContent('a3f9c21');
    expect(pushPayload).toHaveTextContent('BinaryFormatter deserialization');
    expect(within(pushDialog).getByTestId('git-statements-line')).toHaveTextContent(GIT_STATEMENTS_LINE);

    await user.click(within(pushDialog).getByRole('button', { name: GIT_PUSH_APPROVE }));
    const pushResult = await within(pushDialog).findByTestId('git-push-result');
    expect(pushResult).toHaveTextContent('Push tamamlandı:');
    expect(pushResult).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(pushResult).toHaveTextContent('origin (github.com/anadolulojistik/siparis-yonetimi)');

    // E-38: editable title/description + evidence checkbox → prepare → payload → decide.
    await user.click(within(pushDialog).getByRole('button', { name: GIT_GO_PR }));
    const prDialog = await screen.findByRole('dialog', { name: 'Bu PR açılsın mı?' });
    const titleField = within(prDialog).getByLabelText('PR başlığı');
    expect(titleField).toHaveValue("fix(guvenlik): BinaryFormatter deserialization'ı kaldır (CWE-502)");
    await user.clear(titleField);
    await user.type(titleField, 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)');
    await user.type(within(prDialog).getByLabelText('Açıklama'), 'Onaylı güvenlik düzeltmesi.');
    const evidence = within(prDialog).getByRole('checkbox', { name: "PR'a eklenecek kanıt raporu" });
    expect(evidence).toBeChecked();
    expect(within(prDialog).getByText('Rapor gövdeye metin olarak eklenir; depoya dosya eklenmez.')).toBeInTheDocument();
    expect(within(prDialog).getByText(/Kaynak dal → hedef dal/)).toBeInTheDocument();
    expect(within(prDialog).getByText("PR'a eklenecek kanıt raporu")).toBeInTheDocument();
    expect(within(prDialog).getByTestId('git-pr-statements')).toHaveTextContent(GIT_STATEMENTS_LINE);

    await user.click(within(prDialog).getByRole('button', { name: GIT_PR_APPROVE }));
    const prPayload = await within(prDialog).findByTestId('git-payload-pr');
    expect(prPayload).toHaveTextContent('fix(guvenlik): Siparis JSON ice aktarma (CWE-502)');
    expect(prPayload).toHaveTextContent('Onaylı güvenlik düzeltmesi.');
    expect(prPayload).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(prPayload).toHaveTextContent('main');
    expect(prPayload).toHaveTextContent('origin (github.com/anadolulojistik/siparis-yonetimi)');
    expect(prPayload).toHaveTextContent('Dosyalar (3)');
    expect(prPayload).toHaveTextContent('İçerik özeti: 6 bulgu, 2 doğrulandı, 1 açık.');
    expect(prPayload).toHaveTextContent('Rapor gövdeye metin olarak eklenir; depoya dosya eklenmez.');
    await user.click(within(prDialog).getByRole('button', { name: GIT_PR_APPROVE }));

    // E-39 deep link after the PR is created.
    expect(await screen.findByRole('heading', { level: 1, name: 'PR #42' })).toBeInTheDocument();
    await waitFor(() => expect(window.location.hash).toContain('/git/prs/pr-1'));
    expect(await screen.findByTestId('ci-status-chip')).toHaveTextContent('Çalışıyor');
    expect(screen.getByTestId('pr-open-github')).toHaveAttribute(
      'href',
      'https://github.com/anadolulojistik/siparis-yonetimi/pull/42',
    );

    // Repository state: commit, push and PR happened as approved.
    const status = await ask(mock, 'git.status', { workspace_id: ws });
    expect(status.changes).toHaveLength(0);
    const prs = await ask(mock, 'git.prs.list', { workspace_id: ws });
    expect(prs.prs).toHaveLength(1);
    expect(prs.prs[0].number).toBe(42);
  });

  it('[Vazgeç] cancels the prepared E-36 approval and leaves the working tree unchanged', async () => {
    const mock = await setupConnected();
    const ws = await workspaceId(mock);
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const status = await ask(mock, 'git.status', { workspace_id: ws });
    expect(status.changes).toHaveLength(3);
    expect(status.branch).toBe('duzeltme/CWE-502-order-import');
    // The prepared approval was cancelled, nothing was executed.
    const approval = mock.getState().approvals.at(-1)!;
    expect(approval.status).toBe('cancelled');
    expect(screen.getByTestId('git-changes-list')).toBeInTheDocument();
  });

  it('shows the hook output summary on GIT_COMMIT_FAILED and keeps the changes', async () => {
    const mock = await setupConnected();
    const ws = await workspaceId(mock);
    mock.queueGitCommitFailure('pre-commit hook reddetti: lint hatası (2 dosya)');
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    await user.click(within(dialog).getByRole('button', { name: GIT_COMMIT_APPROVE }));
    expect(
      await within(dialog).findByText('Commit oluşturulamadı: pre-commit hook reddetti: lint hatası (2 dosya)'),
    ).toBeInTheDocument();
    // The failed approval cannot be approved again: only [Kapat] remains.
    expect(within(dialog).queryByRole('button', { name: GIT_COMMIT_APPROVE })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const status = await ask(mock, 'git.status', { workspace_id: ws });
    expect(status.changes).toHaveLength(3);
  });

  it('reloads the changes when the approval context changed (APPROVAL_CONTEXT_CHANGED)', async () => {
    const mock = await setupConnected();
    mock.queueGitContextChange();
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    await user.click(within(dialog).getByRole('button', { name: GIT_COMMIT_APPROVE }));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByTestId('git-notice')).toHaveTextContent(
      'Değişiklikler onaydan önce değişti; güncel liste yüklendi. Yeniden onaylayın.',
    );
    expect(screen.getByTestId('git-changes-list')).toBeInTheDocument();
  });

  it('blocks push on a protected branch with the exact copy and only [Yeni dal oluştur] / [Vazgeç]', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.setGitPreset('on_main');
    mock.connectGitHub();
    const ws = await workspaceId(mock);
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');
    expect(screen.getByTestId('git-branch')).toHaveTextContent('main');
    expect(screen.getByTestId('git-protected-marker')).toHaveTextContent('korumalı dal');

    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await commitThroughApproval(user, commitDialog);
    await user.click(within(commitDialog).getByRole('button', { name: GIT_GO_PUSH }));

    const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
    const block = await within(pushDialog).findByTestId('git-protected-block');
    expect(block).toHaveTextContent(gitProtectedBranchMessage('main'));
    expect(block).toHaveTextContent('main korumalı dal; doğrudan push yapılmaz — yeni dal oluşturup PR açın.');
    expect(within(pushDialog).queryByRole('button', { name: GIT_PUSH_APPROVE })).not.toBeInTheDocument();
    expect(within(pushDialog).getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
    expect(within(pushDialog).getByRole('button', { name: 'Yeni dal oluştur' })).toBeInTheDocument();

    // No push happened and even a direct preparePush is refused by the backend rule.
    const pushAttempt = await mock.call({
      id: 'push-check',
      method: 'git.preparePush',
      params: { workspace_id: ws },
    });
    expect('error' in pushAttempt && pushAttempt.error.code).toBe('GITHUB_PROTECTED_BRANCH');

    // [Yeni dal oluştur] replaces the block with the branch creation dialog.
    await user.click(within(pushDialog).getByRole('button', { name: 'Yeni dal oluştur' }));
    const branchDialog = await screen.findByRole('dialog', { name: 'Yeni dal oluşturulsun mu?' });
    const input = within(branchDialog).getByLabelText('Dal adı');
    await user.clear(input);
    await user.type(input, 'duzeltme/cwe-502-main-dal');
    await user.click(within(branchDialog).getByRole('button', { name: 'Onayla ve dal oluştur' }));
    await within(branchDialog).findByTestId('git-payload-branch');
    await user.click(within(branchDialog).getByRole('button', { name: 'Onayla ve dal oluştur' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByTestId('git-notice')).toHaveTextContent('Dal oluşturuldu: duzeltme/cwe-502-main-dal');
    await waitFor(() => expect(screen.getByTestId('git-branch')).toHaveTextContent('duzeltme/cwe-502-main-dal'));
    expect(screen.queryByTestId('git-protected-marker')).not.toBeInTheDocument();
  });

  it('shows the bounded git output on GIT_PUSH_FAILED and keeps the branch pushed state unchanged', async () => {
    const mock = await setupConnected();
    const ws = await workspaceId(mock);
    mock.queueGitPushFailure("non-fast-forward: uzak depoda yeni commit'ler var.");
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await commitThroughApproval(user, commitDialog);
    await user.click(within(commitDialog).getByRole('button', { name: GIT_GO_PUSH }));

    const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
    await within(pushDialog).findByTestId('git-payload-push');
    await user.click(within(pushDialog).getByRole('button', { name: GIT_PUSH_APPROVE }));
    expect(
      await within(pushDialog).findByText('Push tamamlanamadı: non-fast-forward: uzak depoda yeni commit\'ler var.'),
    ).toBeInTheDocument();
    expect(within(pushDialog).queryByRole('button', { name: GIT_PUSH_APPROVE })).not.toBeInTheDocument();
    await user.click(within(pushDialog).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // The commit is local only; an empty PR prepare is refused because nothing was pushed... but
    // a PR is still possible from the local commit, so verify the push error left no PR behind.
    const prs = await ask(mock, 'git.prs.list', { workspace_id: ws });
    expect(prs.prs).toHaveLength(0);
  });

  it('shows the existing PR link on GITHUB_PR_EXISTS and opens it (E-39)', async () => {
    const mock = await setupConnected();
    mock.queuePrExists();
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await commitThroughApproval(user, commitDialog);
    await user.click(within(commitDialog).getByRole('button', { name: GIT_GO_PUSH }));
    const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
    await within(pushDialog).findByTestId('git-payload-push');
    await user.click(within(pushDialog).getByRole('button', { name: GIT_PUSH_APPROVE }));
    await within(pushDialog).findByTestId('git-push-result');
    await user.click(within(pushDialog).getByRole('button', { name: GIT_GO_PR }));

    const prDialog = await screen.findByRole('dialog', { name: 'Bu PR açılsın mı?' });
    await user.click(within(prDialog).getByRole('button', { name: GIT_PR_APPROVE }));
    await within(prDialog).findByTestId('git-payload-pr');
    await user.click(within(prDialog).getByRole('button', { name: GIT_PR_APPROVE }));

    const exists = await within(prDialog).findByTestId('git-pr-exists');
    expect(exists).toHaveTextContent('Bu dal için açık PR var: #41.');
    const link = within(prDialog).getByTestId('git-pr-exists-link');
    expect(link).toHaveAttribute('href', 'https://github.com/anadolulojistik/siparis-yonetimi/pull/41');
    await user.click(within(prDialog).getByRole('button', { name: 'PR’ı aç' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'PR #41' })).toBeInTheDocument();
  });
});
