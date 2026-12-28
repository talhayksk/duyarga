/**
 * E-38 — PR approval dialog (#22; UX F7 / §2.3 / §8.5):
 * editable title + description + "PR'a eklenecek kanıt raporu" checkbox →
 * `git.preparePr({title, body, include_evidence})` → hashed payload shown
 * (title, body, head → base, remote, files, evidence summary, statements) →
 * `approvals.decide approve` → E-39 (parent navigates to the PR result).
 * `GITHUB_PR_EXISTS` shows the existing PR (#42) with a link.
 */
import { useCallback, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import {
  errorCode,
  gitErrorMessage,
  gitPrExistsInfo,
  toGitDecisionView,
  toGitPrepareView,
  type GitPrPayloadView,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import {
  GIT_APPROVAL_PREPARING,
  GIT_APPROVAL_VERIFYING,
  GIT_CANCEL,
  GIT_CLOSE,
  GIT_PR_APPROVE,
  GIT_PR_BODY_HINT,
  GIT_PR_BODY_LABEL,
  GIT_PR_BUSY,
  GIT_PR_DIALOG_EYEBROW,
  GIT_PR_DIALOG_INTRO,
  GIT_PR_DIALOG_TITLE,
  GIT_PR_EVIDENCE_LABEL,
  GIT_PR_EVIDENCE_NOTE,
  GIT_PR_EXISTS_TITLE,
  GIT_PR_OPEN_EXISTING,
  GIT_PR_TITLE_LABEL,
  GIT_PR_TITLE_REQUIRED,
  GIT_STATEMENTS_LINE,
  gitPrEvidenceSummary,
  gitPrExistsMessage,
  gitRemoteSelector,
} from '../../domain/git';
import type { GitRemote } from '../../ipc/contract';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { cx } from '../../components/cx';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';
import { GitPayloadDetails } from './GitPayloadDetails';
import {
  cancelPreparedApproval,
  findOpenPrForBranch,
  invalidateGitQueries,
} from './gitFlow';

export interface PrApprovalDialogProps {
  workspaceId: string;
  head: string;
  base: string;
  remote: GitRemote;
  files: string[];
  initialTitle: string;
  onClose: () => void;
  onOpened: (prId: string) => void;
}

interface ExistingPr {
  prId: string | null;
  prNumber: number | null;
  prUrl: string | null;
}

export function PrApprovalDialog({
  workspaceId,
  head,
  base,
  remote,
  files,
  initialTitle,
  onClose,
  onOpened,
}: PrApprovalDialogProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [title, setTitle] = useState(initialTitle);
  const [body, setBody] = useState('');
  const [includeEvidence, setIncludeEvidence] = useState(true);
  const [titleError, setTitleError] = useState<string | null>(null);
  const [payload, setPayload] = useState<GitPrPayloadView | null>(null);
  const [approvalId, setApprovalId] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [deciding, setDeciding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [existing, setExisting] = useState<ExistingPr | null>(null);
  const busy = preparing || deciding;

  const handlePrExists = useCallback(
    async (caught: unknown) => {
      const info = gitPrExistsInfo(caught);
      let next: ExistingPr = info;
      if (!next.prNumber || !next.prUrl) {
        const found = await findOpenPrForBranch(client, workspaceId, payload?.head ?? head);
        if (found) next = { prId: found.id, prNumber: found.number, prUrl: found.url };
      }
      setExisting(next);
      setPayload(null);
      setApprovalId(null);
      await invalidateGitQueries(queryClient);
    },
    [client, head, payload?.head, queryClient, workspaceId],
  );

  async function handlePrepare(): Promise<void> {
    if (preparing || deciding) return;
    const trimmed = title.trim();
    if (trimmed === '') {
      setTitleError(GIT_PR_TITLE_REQUIRED);
      return;
    }
    setTitleError(null);
    setError(null);
    setPreparing(true);
    try {
      const prepared = await client.request('git.preparePr', {
        title: trimmed,
        body,
        include_evidence: includeEvidence,
      });
      const view = toGitPrepareView(prepared);
      if (!view || view.payload?.kind !== 'git_pr_create') {
        setError('Onay içeriği hazırlanamadı. Yeniden deneyin.');
        return;
      }
      setApprovalId(view.approvalId);
      setPayload(view.payload.pr);
    } catch (caught) {
      if (errorCode(caught) === 'GITHUB_PR_EXISTS') {
        await handlePrExists(caught);
        return;
      }
      setError(gitErrorMessage(caught));
    } finally {
      setPreparing(false);
    }
  }

  async function handleDecide(): Promise<void> {
    if (!approvalId || !payload || deciding) return;
    setDeciding(true);
    setError(null);
    try {
      const decided = await client.request('approvals.decide', {
        approval_id: approvalId,
        decision: 'approve',
        client_request_id: `git-pr-${approvalId}`,
      });
      const decision = toGitDecisionView(decided);
      await invalidateGitQueries(queryClient);
      if (decision?.prId) onOpened(decision.prId);
      else onClose();
    } catch (caught) {
      if (errorCode(caught) === 'GITHUB_PR_EXISTS') {
        await handlePrExists(caught);
        return;
      }
      setError(gitErrorMessage(caught));
    } finally {
      setDeciding(false);
    }
  }

  async function handleCancel(): Promise<void> {
    if (busy) return;
    await cancelPreparedApproval(client, approvalId);
    await invalidateGitQueries(queryClient);
    onClose();
  }

  if (existing) {
    return (
      <ModalDialog
        title={GIT_PR_DIALOG_TITLE}
        eyebrow={GIT_PR_DIALOG_EYEBROW}
        onClose={onClose}
        footer={
          <>
            <Button variant="secondary" onClick={onClose}>
              {GIT_CLOSE}
            </Button>
            {existing.prId ? (
              <Button variant="primary" onClick={() => onOpened(existing.prId as string)}>
                {GIT_PR_OPEN_EXISTING}
              </Button>
            ) : null}
          </>
        }
      >
        <div className={styles.stackSm} data-testid="git-pr-exists">
          <p className={styles.riskBlockTitle}>{GIT_PR_EXISTS_TITLE}</p>
          <p role="status">{gitPrExistsMessage(existing.prNumber)}</p>
          {existing.prUrl ? (
            <p>
              <a
                href={existing.prUrl}
                target="_blank"
                rel="noreferrer"
                className={styles.gitExternalLink}
                data-testid="git-pr-exists-link"
              >
                {existing.prUrl.replace(/^https?:\/\//, '')}
              </a>
            </p>
          ) : null}
        </div>
      </ModalDialog>
    );
  }

  const footer = payload ? (
    <>
      <Button variant="secondary" onClick={() => void handleCancel()} disabled={busy}>
        {GIT_CANCEL}
      </Button>
      <Button variant="primary" onClick={() => void handleDecide()} disabled={busy}>
        {deciding ? GIT_PR_BUSY : GIT_PR_APPROVE}
      </Button>
    </>
  ) : (
    <>
      <Button variant="secondary" onClick={() => void handleCancel()} disabled={busy}>
        {GIT_CANCEL}
      </Button>
      <Button variant="primary" onClick={() => void handlePrepare()} disabled={busy}>
        {preparing ? GIT_APPROVAL_PREPARING : GIT_PR_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={GIT_PR_DIALOG_TITLE}
      eyebrow={GIT_PR_DIALOG_EYEBROW}
      onClose={() => {
        if (!busy) void handleCancel();
      }}
      dismissable={!busy}
      footer={footer}
    >
      <div className={styles.stackSm}>
        {payload ? (
          <>
            <p className={styles.small}>{GIT_APPROVAL_VERIFYING}</p>
            <GitPayloadDetails payload={{ kind: 'git_pr_create', pr: payload }} />
          </>
        ) : (
          <>
            <p>{GIT_PR_DIALOG_INTRO}</p>
            <div className={comp.field}>
              <label htmlFor="git-pr-title" className={comp.fieldLabel}>
                {GIT_PR_TITLE_LABEL}
              </label>
              <input
                id="git-pr-title"
                type="text"
                className={comp.input}
                value={title}
                disabled={busy}
                aria-invalid={titleError ? true : undefined}
                aria-describedby={titleError ? 'git-pr-title-error' : undefined}
                onChange={(event) => {
                  setTitle(event.target.value);
                  if (titleError) setTitleError(null);
                }}
              />
              {titleError ? (
                <p id="git-pr-title-error" role="alert" className={styles.fieldError}>
                  {titleError}
                </p>
              ) : null}
            </div>
            <div className={comp.field}>
              <label htmlFor="git-pr-body" className={comp.fieldLabel}>
                {GIT_PR_BODY_LABEL}
              </label>
              <textarea
                id="git-pr-body"
                rows={3}
                className={cx(styles.codeTextarea, styles.gitTextarea)}
                value={body}
                disabled={busy}
                aria-describedby="git-pr-body-hint"
                onChange={(event) => setBody(event.target.value)}
              />
              <p id="git-pr-body-hint" className={comp.fieldHint}>
                {GIT_PR_BODY_HINT}
              </p>
            </div>
            <dl className={styles.gitParamList}>
              <div className={styles.gitParamRow}>
                <dt>Kaynak dal → hedef dal</dt>
                <dd>
                  <code className={styles.inlineCode}>{head}</code> →{' '}
                  <code className={styles.inlineCode}>{base}</code>
                </dd>
              </div>
              <div className={styles.gitParamRow}>
                <dt>Uzak depo</dt>
                <dd>{gitRemoteSelector(remote)}</dd>
              </div>
              <div className={styles.gitParamRow}>
                <dt>Dosyalar ({files.length})</dt>
                <dd>
                  <ul className={styles.gitFileList} aria-label="PR dosyaları">
                    {files.map((path) => (
                      <li key={path} className={styles.gitFileRow}>
                        <code className={styles.inlineCode}>{path}</code>
                      </li>
                    ))}
                  </ul>
                </dd>
              </div>
            </dl>
            <div className={styles.stackSm}>
              <div className={styles.switchRow}>
                <input
                  id="git-pr-evidence"
                  type="checkbox"
                  className={styles.checkbox}
                  checked={includeEvidence}
                  disabled={busy}
                  aria-describedby="git-pr-evidence-summary git-pr-evidence-note"
                  onChange={(event) => setIncludeEvidence(event.target.checked)}
                />
                <label htmlFor="git-pr-evidence" className={comp.fieldLabel}>
                  {GIT_PR_EVIDENCE_LABEL}
                </label>
              </div>
              <p id="git-pr-evidence-summary" className={styles.small}>
                {gitPrEvidenceSummary(null)}
              </p>
              <p id="git-pr-evidence-note" className={styles.small}>
                {GIT_PR_EVIDENCE_NOTE}
              </p>
            </div>
            <p className={styles.small} data-testid="git-pr-statements">
              {GIT_STATEMENTS_LINE}
            </p>
          </>
        )}
        {error ? <ErrorBox message={error} /> : null}
      </div>
    </ModalDialog>
  );
}
