/**
 * E-35 — Git/CI ana ekranı — Değişiklikler (#21/#22/#23; UX F7, G10).
 *
 * Tabs: "Değişiklikler" (E-35) and "PR ve CI" (E-39 PR list; PR detail is the
 * deep-linkable `/git/prs/:prId`). States: not a git repository, non-GitHub
 * remote (v1.0 supports GitHub only), no remote, GitHub remote not connected
 * (commit/push disabled + [GitHub bağla]), offline, empty changes and the
 * populated changes list with an editable commit message.
 *
 * "Otomatik seçim" switch persists `auto_select_enabled` via `settings.set`;
 * the E-40 plan panel is rendered only while the mode is ON. Approvals are
 * chained as modal dialogs: E-36 commit → E-37 push → E-38 PR → `/git/prs/:prId`.
 */
import { useEffect, useMemo, useState } from 'react';
import { Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useQueryClient } from '@tanstack/react-query';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import { gitErrorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useGitAuthStatus, useGitPrs, useGitStatus } from '../../app/queries';
import { useOffline } from '../../app/useOffline';
import {
  AUTO_SELECT_LABEL,
  AUTO_SELECT_SWITCH_DESCRIPTION,
  GIT_CHANGES_HEADING,
  GIT_COMMIT_MESSAGE_HINT,
  GIT_COMMIT_MESSAGE_LABEL,
  GIT_CONNECT,
  GIT_EMPTY_CHANGES_DETAIL,
  GIT_EMPTY_CHANGES_HEADLINE,
  GIT_GO_COMMIT,
  GIT_LOADING,
  GIT_NEW_BRANCH,
  GIT_NOT_A_REPO,
  GIT_NOT_A_REPO_DETAIL,
  GIT_NOT_CONNECTED,
  GIT_NOT_CONNECTED_NOTE,
  GIT_NO_REMOTE,
  GIT_OFFLINE_NOTE,
  GIT_ONLY_GITHUB,
  GIT_PROTECTED_BRANCH_MARKER,
  GIT_REFRESH,
  GIT_RETRY,
  GIT_SCREEN_TITLE,
  GIT_SIGN_OUT,
  GIT_TAB_CHANGES,
  GIT_TAB_PRS,
  GIT_TABS_LABEL,
  PR_LIST_EMPTY,
  PR_LIST_EMPTY_DETAIL,
  PR_LIST_HEADING,
  PR_LOADING,
  PR_OPEN_RECORD,
  ciStatusLabel,
  gitChangeCounts,
  gitConnectedLine,
  gitDiffSummaryLine,
  gitFileStatusLabel,
  gitGithubRepoLabel,
  gitOtherRemoteMessage,
  validateCommitMessage,
} from '../../domain/git';
import { Button } from '../../components/Button';
import { Callout, EmptyState, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';
import { AutoPlanPanel } from './AutoPlanPanel';
import { CommitApprovalDialog } from './CommitApprovalDialog';
import { GitHubConnectDialog } from './GitHubConnectDialog';
import { NewBranchDialog } from './NewBranchDialog';
import { PrApprovalDialog } from './PrApprovalDialog';
import { PushApprovalDialog } from './PushApprovalDialog';

type GitDialog =
  | { type: 'connect'; signOut?: boolean }
  | { type: 'branch' }
  | { type: 'commit' }
  | { type: 'push' }
  | { type: 'pr' }
  | null;

const SUGGESTED_BRANCH = 'duzeltme/cwe-502-siparis-json-ice-aktarma';

export function GitScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  const offline = useOffline();
  const workspaceId = shell.activeWorkspace?.id ?? null;
  const tab = searchParams.get('tab') === 'prs' ? 'prs' : 'changes';

  const statusQuery = useGitStatus(workspaceId);
  const authQuery = useGitAuthStatus();
  const prsQuery = useGitPrs(workspaceId);
  const status = statusQuery.data ?? null;
  const auth = authQuery.data ?? null;

  const [commitMessage, setCommitMessage] = useState('');
  const [messageError, setMessageError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<GitDialog>(null);
  const [togglingAutoSelect, setTogglingAutoSelect] = useState(false);
  const [lastCommittedFiles, setLastCommittedFiles] = useState<string[]>([]);

  // Follow the suggested commit message when the workspace git state changes.
  const suggestedMessage = status?.suggested_commit_message ?? '';
  const branchName = status?.branch ?? '';
  useEffect(() => {
    if (!status) return;
    setCommitMessage(status.suggested_commit_message ?? '');
    setMessageError(null);
  }, [suggestedMessage, branchName, status?.is_repo]);

  // E-39 [Yeni PR] navigates here with `{ openPr: true }`.
  useEffect(() => {
    const state = location.state as { openPr?: boolean } | null;
    if (state?.openPr) {
      setDialog({ type: 'pr' });
      navigate('/git', { replace: true, state: null });
    }
  }, [location.state, navigate]);

  const isRepo = status?.is_repo === true;
  const remoteKind = status?.remote.kind ?? 'none';
  const isGithubRemote = isRepo && remoteKind === 'github';
  const connected = status?.github_connected === true;
  const hasChanges = (status?.changes.length ?? 0) > 0;
  const autoSelectEnabled = status?.auto_select_enabled === true;
  const canCommit = isRepo && isGithubRemote && connected && !offline && hasChanges;
  const canNewBranch = isRepo && !offline && (status?.branch ?? '') !== '';

  const disabledNote = useMemo(() => {
    if (!isRepo) return null;
    if (offline) return GIT_OFFLINE_NOTE;
    if (remoteKind === 'other') return GIT_ONLY_GITHUB;
    if (remoteKind === 'none') return GIT_NO_REMOTE;
    if (!connected) return GIT_NOT_CONNECTED_NOTE;
    return null;
  }, [connected, isRepo, offline, remoteKind]);

  const refreshStatus = async (): Promise<void> => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['git-status'] }),
      queryClient.invalidateQueries({ queryKey: ['git-auth'] }),
      queryClient.invalidateQueries({ queryKey: ['git-prs'] }),
    ]);
  };

  async function handleToggleAutoSelect(next: boolean): Promise<void> {
    if (togglingAutoSelect) return;
    setTogglingAutoSelect(true);
    setActionError(null);
    setNotice(null);
    try {
      await client.request('settings.set', { key: 'auto_select_enabled', value: next });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['git-status'] }),
        queryClient.invalidateQueries({ queryKey: ['shell'] }),
        queryClient.invalidateQueries({ queryKey: ['auto-plan'] }),
      ]);
      setNotice(
        next
          ? '“Otomatik seçim” açıldı: plan yalnızca siz istediğinizde hazırlanır.'
          : '“Otomatik seçim” kapatıldı: plan görünmez ve yeni plan hazırlanmaz.',
      );
    } catch (error) {
      setActionError(gitErrorMessage(error));
    } finally {
      setTogglingAutoSelect(false);
    }
  }

  function handleOpenCommit(): void {
    const invalid = validateCommitMessage(commitMessage);
    if (invalid !== null) {
      setMessageError(invalid);
      return;
    }
    setMessageError(null);
    setNotice(null);
    setDialog({ type: 'commit' });
  }

  async function handleContextChanged(): Promise<void> {
    await refreshStatus();
    setNotice('Değişiklikler onaydan önce değişti; güncel liste yüklendi. Yeniden onaylayın.');
  }

  function handleBranchCreated(name: string): void {
    setDialog(null);
    setNotice(`Dal oluşturuldu: ${name}`);
  }

  function renderChanges() {
    if (!status) return null;
    if (!status.is_repo) {
      return (
        <EmptyState
          actions={
            <Button variant="secondary" onClick={() => void statusQuery.refetch()}>
              {GIT_REFRESH}
            </Button>
          }
        >
          <p className={styles.lead} data-testid="git-not-a-repo">
            {GIT_NOT_A_REPO}
          </p>
          <p>{GIT_NOT_A_REPO_DETAIL}</p>
        </EmptyState>
      );
    }

    const diffLine = gitDiffSummaryLine(
      status.diff_summary
        ? {
            files_changed: status.diff_summary.files_changed,
            added: status.diff_summary.added,
            removed: status.diff_summary.removed,
          }
        : null,
    );

    return (
      <div className={styles.stack}>
        {remoteKind === 'other' ? (
          <Callout tone="warning" label="GitHub dışı uzak depo">
            <p data-testid="git-other-remote-message">{gitOtherRemoteMessage(status.remote)}</p>
            <p>{GIT_ONLY_GITHUB}</p>
          </Callout>
        ) : null}
        {remoteKind === 'none' ? (
          <Callout tone="warning" label="Uzak depo yok">
            <p data-testid="git-no-remote-message">{GIT_NO_REMOTE}</p>
          </Callout>
        ) : null}

        {isGithubRemote ? (
          <section className={styles.card} aria-labelledby="git-connect-heading">
            <div className={styles.gitSectionHead}>
              <h2 id="git-connect-heading" className={styles.cardTitle}>
                GitHub bağlantısı
              </h2>
              <span className={styles.gitChip} data-testid="git-connect-state">
                {connected ? 'Bağlı' : 'Bağlı değil'}
              </span>
            </div>
            <p className={styles.small}>
              Uzak depo: <code className={styles.inlineCode}>{gitGithubRepoLabel(status.remote)}</code>
            </p>
            {connected ? (
              <>
                <p className={styles.summaryHeadline} data-testid="git-connected-line">
                  {gitConnectedLine(auth?.login)}
                </p>
                <div className={styles.consentActions}>
                  <Button
                    variant="secondary"
                    onClick={() => setDialog({ type: 'connect', signOut: true })}
                  >
                    {GIT_SIGN_OUT}
                  </Button>
                  <Button variant="link" small onClick={() => setDialog({ type: 'connect' })}>
                    Bağlantı ayrıntıları
                  </Button>
                </div>
              </>
            ) : (
              <>
                <p data-testid="git-not-connected-message">{GIT_NOT_CONNECTED}</p>
                <p className={styles.small}>{GIT_NOT_CONNECTED_NOTE}</p>
                <div className={styles.consentActions}>
                  <Button variant="primary" onClick={() => setDialog({ type: 'connect' })}>
                    {GIT_CONNECT}
                  </Button>
                </div>
              </>
            )}
          </section>
        ) : null}

        <section className={styles.card} aria-labelledby="git-changes-heading">
          <div className={styles.gitSectionHead}>
            <h2 id="git-changes-heading" className={styles.cardTitle}>
              {GIT_TAB_CHANGES}
            </h2>
            <Button variant="secondary" small onClick={() => void statusQuery.refetch()}>
              {GIT_REFRESH}
            </Button>
          </div>

          <div className={styles.gitBranchRow}>
            <span className={styles.small}>Geçerli dal:</span>{' '}
            <code className={styles.inlineCode} data-testid="git-branch">
              {status.branch ?? '—'}
            </code>
            {status.is_protected_branch ? (
              <span
                className={cx(styles.gitChip, styles.gitProtectedTag)}
                data-testid="git-protected-marker"
              >
                {GIT_PROTECTED_BRANCH_MARKER}
              </span>
            ) : null}
            {status.default_branch ? (
              <span className={styles.small}>(varsayılan dal: {status.default_branch})</span>
            ) : null}
          </div>

          {hasChanges ? (
            <div className={styles.stackSm}>
              {diffLine ? (
                <p className={styles.small} data-testid="git-diff-summary">
                  {diffLine}
                </p>
              ) : null}
              <ul
                className={styles.gitFileList}
                aria-label={GIT_CHANGES_HEADING}
                data-testid="git-changes-list"
              >
                {status.changes.map((change) => {
                  const counts = gitChangeCounts(change);
                  return (
                    <li key={change.path} className={styles.gitFileRow}>
                      <code className={styles.inlineCode}>{change.path}</code>
                      <span className={styles.gitTag}>{gitFileStatusLabel(change.status)}</span>
                      {counts ? <span className={styles.small}>{counts}</span> : null}
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : (
            <div className={styles.stackSm} data-testid="git-empty-changes">
              <p className={styles.summaryHeadline}>{GIT_EMPTY_CHANGES_HEADLINE}</p>
              <p className={styles.small}>{GIT_EMPTY_CHANGES_DETAIL}</p>
            </div>
          )}

          {hasChanges ? (
            <div className={comp.field}>
              <label htmlFor="git-commit-message" className={comp.fieldLabel}>
                {GIT_COMMIT_MESSAGE_LABEL}
              </label>
              <textarea
                id="git-commit-message"
                rows={3}
                className={cx(styles.codeTextarea, styles.gitTextarea)}
                value={commitMessage}
                disabled={!canCommit}
                aria-invalid={messageError ? true : undefined}
                aria-describedby={
                  messageError
                    ? 'git-commit-message-error git-commit-message-hint'
                    : 'git-commit-message-hint'
                }
                onChange={(event) => {
                  setCommitMessage(event.target.value);
                  if (messageError) setMessageError(null);
                }}
              />
              <p id="git-commit-message-hint" className={comp.fieldHint}>
                {GIT_COMMIT_MESSAGE_HINT}
              </p>
              {messageError ? (
                <p id="git-commit-message-error" role="alert" className={styles.fieldError}>
                  {messageError}
                </p>
              ) : null}
            </div>
          ) : null}

          {disabledNote ? (
            <p className={styles.small} data-testid="git-commit-disabled-note">
              {disabledNote}
            </p>
          ) : null}

          <div className={styles.consentActions}>
            <Button
              variant="primary"
              onClick={handleOpenCommit}
              disabled={!canCommit}
              aria-describedby={!canCommit && disabledNote ? 'git-commit-disabled-note' : undefined}
            >
              {GIT_GO_COMMIT}
            </Button>
            <Button
              variant="secondary"
              onClick={() => setDialog({ type: 'branch' })}
              disabled={!canNewBranch}
            >
              {GIT_NEW_BRANCH}
            </Button>
          </div>
        </section>

        {autoSelectEnabled ? (
          <AutoPlanPanel autoSelectEnabled={autoSelectEnabled} hasChanges={hasChanges} />
        ) : null}
      </div>
    );
  }

  function renderPrs() {
    if (prsQuery.isPending) {
      return <p role="status">{PR_LOADING}</p>;
    }
    if (prsQuery.isError) {
      return (
        <ErrorBox
          message={gitErrorMessage(prsQuery.error)}
          actionLabel={GIT_RETRY}
          onAction={() => void prsQuery.refetch()}
        />
      );
    }
    const prs = prsQuery.data ?? [];
    if (prs.length === 0) {
      return (
        <EmptyState>
          <p className={styles.lead}>{PR_LIST_EMPTY}</p>
          <p>{PR_LIST_EMPTY_DETAIL}</p>
        </EmptyState>
      );
    }
    return (
      <section className={styles.card} aria-labelledby="git-prs-heading">
        <h2 id="git-prs-heading" className={styles.cardTitle}>
          {PR_LIST_HEADING}
        </h2>
        <ul className={styles.gitPrList} aria-label={PR_LIST_HEADING}>
          {prs.map((pr) => (
            <li key={pr.id} className={styles.gitPrRow} data-testid={`git-pr-row-${pr.id}`}>
              <div className={styles.gitPrMain}>
                <span className={styles.gitStepTitle}>
                  #{pr.number} — {pr.title}
                </span>
                <span className={styles.small}>
                  <code className={styles.inlineCode}>{pr.headBranch}</code> →{' '}
                  <code className={styles.inlineCode}>{pr.baseBranch}</code>
                </span>
                <span className={styles.gitChip} data-testid={`git-pr-ci-${pr.id}`}>
                  {ciStatusLabel(pr.ciStatus)}
                </span>
              </div>
              <Button variant="secondary" onClick={() => navigate(`/git/prs/${pr.id}`)}>
                {PR_OPEN_RECORD}
              </Button>
            </li>
          ))}
        </ul>
      </section>
    );
  }

  return (
    <div className={styles.page}>
      <div className={styles.gitHeader}>
        <ScreenTitle>{GIT_SCREEN_TITLE}</ScreenTitle>
        {status && isRepo ? (
          <div className={styles.gitAutoSelect} data-testid="git-auto-select-box">
            <div className={styles.switchRow}>
              <input
                id="git-auto-select"
                type="checkbox"
                role="switch"
                className={styles.checkbox}
                checked={autoSelectEnabled}
                disabled={togglingAutoSelect}
                aria-describedby="git-auto-select-desc"
                onChange={(event) => void handleToggleAutoSelect(event.target.checked)}
              />
              <label htmlFor="git-auto-select" className={comp.fieldLabel}>
                {AUTO_SELECT_LABEL}
              </label>
              <span className={styles.gitChip} data-testid="git-auto-select-state">
                {autoSelectEnabled ? 'Açık' : 'Kapalı'}
              </span>
            </div>
            <p id="git-auto-select-desc" className={styles.small}>
              {AUTO_SELECT_SWITCH_DESCRIPTION}
            </p>
          </div>
        ) : null}
      </div>

      {notice ? (
        <p role="status" className={styles.noticeStatus} data-testid="git-notice">
          {notice}
        </p>
      ) : null}
      {actionError ? <ErrorBox message={actionError} /> : null}
      {offline ? (
        <Callout tone="warning">
          <p>{GIT_OFFLINE_NOTE}</p>
        </Callout>
      ) : null}

      {statusQuery.isPending || workspaceId === null ? (
        <p role="status">{GIT_LOADING}</p>
      ) : statusQuery.isError ? (
        <ErrorBox
          message={gitErrorMessage(statusQuery.error)}
          actionLabel={GIT_RETRY}
          onAction={() => void statusQuery.refetch()}
        />
      ) : (
        <Tabs
          selectedKey={tab}
          onSelectionChange={(key) => {
            if (key === 'prs') setSearchParams({ tab: 'prs' }, { replace: true });
            else setSearchParams({}, { replace: true });
          }}
          className={styles.stack}
        >
          <TabList aria-label={GIT_TABS_LABEL} className={styles.tabList}>
            <Tab id="changes" className={styles.tab}>
              {GIT_TAB_CHANGES}
            </Tab>
            <Tab id="prs" className={styles.tab}>
              {GIT_TAB_PRS}
            </Tab>
          </TabList>
          <TabPanel id="changes" className={styles.tabPanel}>
            {renderChanges()}
          </TabPanel>
          <TabPanel id="prs" className={styles.tabPanel}>
            {renderPrs()}
          </TabPanel>
        </Tabs>
      )}

      {dialog?.type === 'connect' ? (
        <GitHubConnectDialog
          auth={auth ?? { connected: false, app_configured: true }}
          startSignOut={dialog.signOut === true}
          onClose={() => setDialog(null)}
        />
      ) : null}

      {dialog?.type === 'branch' ? (
        <NewBranchDialog
          defaultName={SUGGESTED_BRANCH}
          onClose={() => setDialog(null)}
          onCreated={handleBranchCreated}
        />
      ) : null}

      {dialog?.type === 'commit' && status ? (
        <CommitApprovalDialog
          files={status.changes.map((change) => change.path)}
          message={commitMessage.trim()}
          onClose={() => setDialog(null)}
          onGoPush={() => setDialog({ type: 'push' })}
          onContextChanged={handleContextChanged}
          onCommitted={setLastCommittedFiles}
        />
      ) : null}

      {dialog?.type === 'push' && status ? (
        <PushApprovalDialog
          branch={status.branch ?? '—'}
          isProtected={status.is_protected_branch === true}
          onClose={() => setDialog(null)}
          onGoPr={() => setDialog({ type: 'pr' })}
          onNewBranch={() => setDialog({ type: 'branch' })}
        />
      ) : null}

      {dialog?.type === 'pr' && status ? (
        <PrApprovalDialog
          workspaceId={workspaceId ?? ''}
          head={status.branch ?? '—'}
          base={status.default_branch ?? 'main'}
          remote={status.remote}
          files={
            status.changes.length > 0
              ? status.changes.map((change) => change.path)
              : lastCommittedFiles
          }
          initialTitle={status.suggested_commit_message ?? commitMessage}
          onClose={() => setDialog(null)}
          onOpened={(prId) => {
            setDialog(null);
            navigate(`/git/prs/${prId}`);
          }}
        />
      ) : null}
    </div>
  );
}
