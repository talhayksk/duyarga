/**
 * E-36 — commit approval dialog (#21; UX F7 / §2.3 / §8.5):
 * `git.prepareCommit` (on open) → hashed payload shown (files, branch, message,
 * remote, statements + fixed "Yapılmayacaklar" line) → [Onayla ve commit'le] →
 * `approvals.decide approve` → "Commit oluşturuldu: `<sha>` (`<dal>`)" +
 * [Push onayına geç]. [Vazgeç] cancels the prepared approval: nothing runs.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import {
  errorCode,
  gitErrorMessage,
  toGitDecisionView,
  toGitPrepareView,
  type GitCommitPayloadView,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import {
  GIT_APPROVAL_PREPARING,
  GIT_CANCEL,
  GIT_CLOSE,
  GIT_COMMIT_APPROVE,
  GIT_COMMIT_BUSY,
  GIT_COMMIT_DIALOG_EYEBROW,
  GIT_COMMIT_DIALOG_INTRO,
  GIT_COMMIT_DIALOG_TITLE,
  GIT_COMMIT_RESULT_PREFIX,
  GIT_GO_PUSH,
  gitShortSha,
} from '../../domain/git';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';
import { GitPayloadDetails } from './GitPayloadDetails';
import {
  cancelPreparedApproval,
  gitFailureMessageWithOutput,
  invalidateGitQueries,
} from './gitFlow';

const NON_RETRYABLE_COMMIT_ERRORS = new Set([
  'GIT_COMMIT_FAILED',
  'GIT_NOTHING_TO_COMMIT',
  'APPROVAL_ALREADY_DECIDED',
  'APPROVAL_NOT_FOUND',
  'NOT_A_GIT_REPO',
]);

export interface CommitApprovalDialogProps {
  files: string[];
  message: string;
  onClose: () => void;
  onGoPush: () => void;
  onContextChanged: () => Promise<void> | void;
  /** Files that were actually committed (kept for the PR dialog file list). */
  onCommitted?: (files: string[]) => void;
}

export function CommitApprovalDialog({
  files,
  message,
  onClose,
  onGoPush,
  onContextChanged,
  onCommitted,
}: CommitApprovalDialogProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [payload, setPayload] = useState<GitCommitPayloadView | null>(null);
  const [approvalId, setApprovalId] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(true);
  const [deciding, setDeciding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [result, setResult] = useState<{ sha: string; branch: string } | null>(null);
  const startedRef = useRef(false);
  const busy = preparing || deciding;

  const prepare = useCallback(async () => {
    setPreparing(true);
    setError(null);
    try {
      const prepared = await client.request('git.prepareCommit', { files, message });
      const view = toGitPrepareView(prepared);
      if (!view || view.payload?.kind !== 'git_commit') {
        setError('Onay içeriği hazırlanamadı. Yeniden deneyin.');
        setFailed(true);
        return;
      }
      setApprovalId(view.approvalId);
      setPayload(view.payload.commit);
    } catch (caught) {
      const code = errorCode(caught);
      if (code === 'APPROVAL_CONTEXT_CHANGED') {
        await onContextChanged();
        onClose();
        return;
      }
      setError(gitErrorMessage(caught));
      if (code === 'GIT_NOTHING_TO_COMMIT' || code === 'NOT_A_GIT_REPO') setFailed(true);
    } finally {
      setPreparing(false);
    }
  }, [client, files, message, onClose, onContextChanged]);

  useEffect(() => {
    if (startedRef.current) return;
    startedRef.current = true;
    void prepare();
  }, [prepare]);

  async function handleApprove(): Promise<void> {
    if (!approvalId || !payload || deciding || failed) return;
    setDeciding(true);
    setError(null);
    try {
      const decided = await client.request('approvals.decide', {
        approval_id: approvalId,
        decision: 'approve',
        client_request_id: `git-commit-${approvalId}`,
      });
      const decision = toGitDecisionView(decided);
      const sha = decision?.commitSha ?? '';
      await invalidateGitQueries(queryClient);
      onCommitted?.(payload.files);
      setResult({ sha, branch: payload.branch });
    } catch (caught) {
      const code = errorCode(caught);
      await invalidateGitQueries(queryClient);
      if (code === 'APPROVAL_CONTEXT_CHANGED') {
        await onContextChanged();
        onClose();
        return;
      }
      setError(await gitFailureMessageWithOutput(client, approvalId, caught));
      if (NON_RETRYABLE_COMMIT_ERRORS.has(code)) setFailed(true);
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

  const footer = result ? (
    <>
      <Button variant="secondary" onClick={onClose}>
        {GIT_CLOSE}
      </Button>
      <Button variant="primary" onClick={onGoPush}>
        {GIT_GO_PUSH}
      </Button>
    </>
  ) : failed ? (
    <Button variant="secondary" onClick={() => void handleCancel()} disabled={busy}>
      {GIT_CLOSE}
    </Button>
  ) : (
    <>
      <Button variant="secondary" onClick={() => void handleCancel()} disabled={busy}>
        {GIT_CANCEL}
      </Button>
      <Button
        variant="primary"
        onClick={() => void handleApprove()}
        disabled={busy || payload === null}
      >
        {deciding ? GIT_COMMIT_BUSY : GIT_COMMIT_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={GIT_COMMIT_DIALOG_TITLE}
      eyebrow={GIT_COMMIT_DIALOG_EYEBROW}
      onClose={() => {
        if (!busy) void handleCancel();
      }}
      dismissable={!busy}
      footer={footer}
    >
      <div className={styles.stackSm}>
        {result ? (
          <p role="status" className={styles.noticeStatus} data-testid="git-commit-result">
            {GIT_COMMIT_RESULT_PREFIX} <code className={styles.inlineCode}>{gitShortSha(result.sha)}</code> (
            <code className={styles.inlineCode}>{result.branch}</code>)
          </p>
        ) : (
          <>
            <p>{GIT_COMMIT_DIALOG_INTRO}</p>
            {preparing ? (
              <p role="status">{GIT_APPROVAL_PREPARING}</p>
            ) : payload ? (
              <GitPayloadDetails payload={{ kind: 'git_commit', commit: payload }} />
            ) : null}
          </>
        )}
        {error ? <ErrorBox message={error} /> : null}
      </div>
    </ModalDialog>
  );
}
