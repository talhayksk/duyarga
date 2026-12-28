/**
 * E-35 Git/CI — Değişiklikler (#21): navigation, workspace states (not a git
 * repo, non-GitHub remote, no remote, GitHub remote not connected, offline,
 * empty, populated), commit message prefill/validation, auto-select switch and
 * the branch creation dialog entry point.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import {
  AUTO_SELECT_LABEL,
  AUTO_SELECT_SWITCH_DESCRIPTION,
  GIT_COMMIT_MESSAGE_REQUIRED,
  GIT_COMMIT_MESSAGE_TOO_LONG,
  GIT_EMPTY_CHANGES_HEADLINE,
  GIT_GO_COMMIT,
  GIT_NEW_BRANCH,
  GIT_NOT_A_REPO,
  GIT_NOT_CONNECTED,
  GIT_NOT_CONNECTED_NOTE,
  GIT_NO_REMOTE,
  GIT_OFFLINE_NOTE,
  GIT_ONLY_GITHUB,
  GIT_SCREEN_TITLE,
  GIT_TAB_CHANGES,
  GIT_TAB_PRS,
  PR_LIST_EMPTY,
  PR_LIST_EMPTY_DETAIL,
  gitOtherRemoteMessage,
  validateBranchName,
} from '../../domain/git';
import { MOCK_GIT_SUGGESTED_MESSAGE } from '../../ipc/mock/fixtures';
import type { MockGitPreset } from '../../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady, setOffline } from '../../test/renderApp';

async function setupGit(options: { preset?: MockGitPreset; connected?: boolean } = {}) {
  const mock = createMock();
  await seedReady(mock);
  if (options.preset) mock.setGitPreset(options.preset);
  if (options.connected) mock.connectGitHub();
  return mock;
}

afterEach(() => {
  setOffline(false);
  window.sessionStorage.clear();
});

describe('E-35 Git/CI — Değişiklikler', () => {
  it('enables Git/CI in the shell navigation and opens E-35 through the sidebar', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    const link = within(nav).getByRole('link', { name: 'Git/CI' });
    await user.click(link);
    expect(await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: GIT_TAB_CHANGES })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: GIT_TAB_PRS })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Git/CI' })).toHaveAttribute('aria-current', 'page');
  });

  it('shows the not-a-git-repository state without commit actions', async () => {
    const mock = await setupGit({ preset: 'no_repo', connected: true });
    renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    expect(await screen.findByTestId('git-not-a-repo')).toHaveTextContent(GIT_NOT_A_REPO);
    expect(screen.queryByRole('button', { name: GIT_GO_COMMIT })).not.toBeInTheDocument();
    expect(screen.queryByTestId('git-changes-list')).not.toBeInTheDocument();
  });

  it('explains that a non-GitHub remote is out of scope for v1.0 and disables commit', async () => {
    const mock = await setupGit({ preset: 'other_remote', connected: true });
    mock.connectGitHub();
    // ensure the status reflects the connection regardless of subscription timing
    await mock.call({
      id: 'check',
      method: 'git.status',
      params: { workspace_id: mock.getState().workspaces[0]!.id },
    });
    const status = await mock.call({
      id: 'check-status',
      method: 'git.status',
      params: { workspace_id: mock.getState().workspaces[0]!.id },
    });
    const remote = (status as { result: { remote: Parameters<typeof gitOtherRemoteMessage>[0] } }).result.remote;
    renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    const message = await screen.findByTestId('git-other-remote-message');
    expect(message).toHaveTextContent(gitOtherRemoteMessage(remote));
    expect(message).toHaveTextContent('gitlab.com/anadolulojistik/siparis-yonetimi');
    expect(screen.getAllByText(GIT_ONLY_GITHUB).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole('button', { name: GIT_GO_COMMIT })).toBeDisabled();
    expect(screen.queryByTestId('git-connect-state')).not.toBeInTheDocument();
  });

  it('shows a clear note when the repository has no remote and disables commit', async () => {
    const mock = await setupGit({ preset: 'no_remote', connected: true });
    renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    expect(await screen.findByTestId('git-no-remote-message')).toHaveTextContent(GIT_NO_REMOTE);
    expect(screen.getByRole('button', { name: GIT_GO_COMMIT })).toBeDisabled();
  });

  it('shows the GitHub remote not connected state with the disabled note and [GitHub bağla]', async () => {
    const mock = await setupGit();
    renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    expect(await screen.findByTestId('git-not-connected-message')).toHaveTextContent(GIT_NOT_CONNECTED);
    expect(screen.getAllByText(GIT_NOT_CONNECTED_NOTE).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('anadolulojistik/siparis-yonetimi')).toBeInTheDocument();
    expect(screen.getByTestId('git-connect-state')).toHaveTextContent('Bağlı değil');
    expect(screen.getByRole('button', { name: 'GitHub bağla' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: GIT_GO_COMMIT })).toBeDisabled();
    // Changes are still listed read-only.
    expect(screen.getByTestId('git-changes-list')).toBeInTheDocument();
    expect(screen.getByLabelText('Commit mesajı')).toBeDisabled();
  });

  it('lists changed files with status and +/− counts, prefills the suggested message and validates it', async () => {
    const mock = await setupGit({ connected: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });

    expect(await screen.findByTestId('git-branch')).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(screen.queryByTestId('git-protected-marker')).not.toBeInTheDocument();
    const list = screen.getByTestId('git-changes-list');
    const rows = within(list).getAllByRole('listitem');
    expect(rows).toHaveLength(3);
    expect(rows[0]).toHaveTextContent('src/Siparis.Api/Services/OrderImportService.cs');
    expect(rows[0]).toHaveTextContent('değişti');
    expect(rows[0]).toHaveTextContent('+12 −4');
    expect(rows[1]).toHaveTextContent('src/Siparis.Api/Siparis.Api.csproj');
    expect(rows[2]).toHaveTextContent('src/Siparis.Web/package.json');
    expect(screen.getByTestId('git-diff-summary')).toHaveTextContent('3 dosya değişti (+14 −6)');
    expect(screen.getByTestId('git-connected-line')).toHaveTextContent('Bağlı: elif-kaya');

    const messageField = screen.getByLabelText('Commit mesajı');
    expect(messageField).toHaveValue(MOCK_GIT_SUGGESTED_MESSAGE);

    // Empty message → inline validation, no dialog.
    await user.clear(messageField);
    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    expect(await screen.findByText(GIT_COMMIT_MESSAGE_REQUIRED)).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(messageField).toHaveAttribute('aria-invalid', 'true');

    // First line over 72 characters → validation copy, no dialog.
    const longTitle = 'fix(guvenlik): ' + 'x'.repeat(75);
    await user.type(messageField, longTitle);
    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    expect(await screen.findByText(GIT_COMMIT_MESSAGE_TOO_LONG)).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    // Edited valid message is passed to the E-36 dialog payload.
    await user.clear(messageField);
    await user.type(messageField, 'fix(guvenlik): ozel mesaj (CWE-502)');
    await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
    const dialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
    await within(dialog).findByTestId('git-payload-commit');
    expect(within(dialog).getByText('fix(guvenlik): ozel mesaj (CWE-502)')).toBeInTheDocument();
  });

  it('shows the empty changes state with [Yenile] and refreshes on demand', async () => {
    const mock = await setupGit({ preset: 'clean', connected: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    const empty = await screen.findByTestId('git-empty-changes');
    expect(empty).toHaveTextContent(GIT_EMPTY_CHANGES_HEADLINE);
    expect(screen.getByRole('button', { name: GIT_GO_COMMIT })).toBeDisabled();
    expect(screen.queryByLabelText('Commit mesajı')).not.toBeInTheDocument();

    // Switching the workspace preset makes changes appear after a manual refresh.
    mock.setGitPreset('github_changes');
    await user.click(screen.getByRole('button', { name: 'Yenile' }));
    await waitFor(() => expect(screen.getByTestId('git-changes-list')).toBeInTheDocument());
    expect(screen.queryByTestId('git-empty-changes')).not.toBeInTheDocument();
  });

  it('keeps the workspace untouched and actions disabled when offline', async () => {
    setOffline(true);
    const mock = await setupGit({ connected: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    await screen.findByTestId('git-changes-list');
    expect(screen.getAllByText(GIT_OFFLINE_NOTE).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole('button', { name: GIT_GO_COMMIT })).toBeDisabled();
    expect(screen.getByRole('button', { name: GIT_NEW_BRANCH })).toBeDisabled();
    expect(screen.getByLabelText('Commit mesajı')).toBeDisabled();
    // No commit was attempted and the working tree stays as it was.
    const ws = mock.getState().workspaces[0]!.id;
    const status = await mock.call({ id: 's', method: 'git.status', params: { workspace_id: ws } });
    expect((status as { result: { changes: unknown[] } }).result.changes).toHaveLength(3);
    expect(user).toBeTruthy();
  });

  it('toggles "Otomatik seçim" via settings.set; the plan panel appears only while ON', async () => {
    const mock = await setupGit({ connected: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });

    const toggle = await screen.findByRole('switch', { name: AUTO_SELECT_LABEL });
    expect(toggle).not.toBeChecked();
    expect(screen.getByText(AUTO_SELECT_SWITCH_DESCRIPTION)).toBeInTheDocument();
    expect(screen.getByTestId('git-auto-select-state')).toHaveTextContent('Kapalı');
    expect(screen.queryByTestId('auto-plan-panel')).not.toBeInTheDocument();

    await user.click(toggle);
    await waitFor(() => expect(mock.getState().settings.auto_select_enabled).toBe(true));
    await waitFor(() => expect(screen.getByTestId('git-auto-select-state')).toHaveTextContent('Açık'));
    const panel = await screen.findByTestId('auto-plan-panel');
    expect(within(panel).getByRole('button', { name: 'Planı hazırla' })).toBeInTheDocument();
    expect(within(panel).queryByText(/Bu mod yalnızca sonraki adım planını hazırlar/)).not.toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: AUTO_SELECT_LABEL }));
    await waitFor(() => expect(mock.getState().settings.auto_select_enabled).toBe(false));
    await waitFor(() => expect(screen.queryByTestId('auto-plan-panel')).not.toBeInTheDocument());
  });

  it('creates a branch through validation → payload → approval (E-35 [Yeni dal oluştur])', async () => {
    const mock = await setupGit({ connected: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    await screen.findByTestId('git-changes-list');

    await user.click(screen.getByRole('button', { name: GIT_NEW_BRANCH }));
    const dialog = await screen.findByRole('dialog', { name: 'Yeni dal oluşturulsun mu?' });
    const input = within(dialog).getByLabelText('Dal adı');
    expect(input).toHaveValue('duzeltme/cwe-502-siparis-json-ice-aktarma');

    // Client-side validation matches the safe branch-name rule.
    expect(validateBranchName('bad..name')).not.toBeNull();
    await user.clear(input);
    await user.type(input, 'bad..name');
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve dal oluştur' }));
    expect(await within(dialog).findByText(/Dal adı geçersiz/)).toBeInTheDocument();
    expect(within(dialog).queryByTestId('git-payload-branch')).not.toBeInTheDocument();

    await user.clear(input);
    await user.type(input, 'duzeltme/CWE-503-yeni-dal');
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve dal oluştur' }));
    const payload = await within(dialog).findByTestId('git-payload-branch');
    expect(payload).toHaveTextContent('duzeltme/CWE-503-yeni-dal');
    expect(payload).toHaveTextContent('duzeltme/CWE-502-order-import');
    expect(payload).toHaveTextContent('Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok.');

    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve dal oluştur' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByTestId('git-notice')).toHaveTextContent('Dal oluşturuldu: duzeltme/CWE-503-yeni-dal');
    await waitFor(() => expect(screen.getByTestId('git-branch')).toHaveTextContent('duzeltme/CWE-503-yeni-dal'));
  });

  it('shows the empty PR list on the "PR ve CI" tab', async () => {
    const mock = await setupGit({ connected: true });
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: GIT_SCREEN_TITLE });
    await user.click(await screen.findByRole('tab', { name: GIT_TAB_PRS }));
    expect(await screen.findByText(PR_LIST_EMPTY)).toBeInTheDocument();
    expect(screen.getByText(PR_LIST_EMPTY_DETAIL)).toBeInTheDocument();
    expect(window.location.hash).toContain('tab=prs');
    expect(mock).toBeTruthy();
  });
});
