/**
 * E-37 — push approval dialog (#21; UX F7 / §2.3 / §8.5):
 *  - protected branch (local heuristic from `git.status.is_protected_branch` or
 *    `GITHUB_PROTECTED_BRANCH` from the decision): blocked screen with the
 *    exact copy "`<dal>` korumalı dal; doğrudan push yapılmaz — yeni dal
 *    oluşturup PR açın." and only [Yeni dal oluştur] / [Vazgeç] — no push;
 *  - otherwise `git.preparePush` → payload (branch, remote, commit sha) shown →
 *    [Onayla ve push'la] → `approvals.decide approve` → result + [PR onayına geç].
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import {
  errorCode,
  gitErrorMessage,
  toGitPrepareView,
  type GitPushPayloadView,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import {
  GIT_APPROVAL_PREPARING,
  GIT_CANCEL,
  GIT_CLOSE,
  GIT_GO_PR,
  GIT_NEW_BRANCH,
  GIT_PUSH_APPROVE,
  GIT_PUSH_BUSY,
  GIT_PUSH_DIALOG_EYEBROW,
  GIT_PUSH_DIALOG_INTRO,
  GIT_PUSH_DIALOG_TITLE,
  GIT_PUSH_RESULT_PREFIX,
  gitProtectedBranchMessage,
  gitRemoteSelector,
} from '../../domain/git';
import type { GitRemote } from '../../ipc/contract';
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

const NON_RETRYABLE_PUSH_ERRORS = new Set([
  'GIT_PUSH_FAILED',
  'GITHUB_NOT_CONNECTED',
  'APPROVAL_ALREADY_DECIDED',
  'APPROVAL_NOT_FOUND',
  'NOT_A_GIT_REPO',
]);

export interface PushApprovalDialogProps {
  branch: string;
  isProtected: boolean;
  onClose: () => void;
  onGoPr: () => void;
  onNewBranch: () => void;
}

export function PushApprovalDialog({
  branch,
  isProtected,
  onClose,
  onGoPr,
  onNewBranch,
}: PushApprovalDialogProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [protectedBlocked, setProtectedBlocked] = useState(isProtected);
  const [payload, setPayload] = useState<GitPushPayloadView | null>(null);
  const [approvalId, setApprovalId] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(!isProtected);
  const [deciding, setDeciding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [result, setResult] = useState<{ branch: string; remote: GitRemote } | null>(null);
  const startedRef = useRef(false);
  const busy = preparing || deciding;

  const prepare = useCallback(async () => {
    setPreparing(true);
    setError(null);
    try {
      const prepared = await client.request('git.preparePush', {});
      const view = toGitPrepareView(prepared);
      if (!view || view.payload?.kind !== 'git_push') {
        setError('Onay içeriği hazırlanamadı. Yeniden deneyin.');
        setFailed(true);
        return;
      }
      setApprovalId(view.approvalId);
      setPayload(view.payload.push);
    } catch (caught) {
      const code = errorCode(caught);
      if (code === 'GITHUB_PROTECTED_BRANCH') {
        setProtectedBlocked(true);
        return;
      }
      setError(gitErrorMessage(caught));
      if (NON_RETRYABLE_PUSH_ERRORS.has(code) || code === 'OFFLINE') setFailed(true);
    } finally {
      setPreparing(false);
    }
  }, [client]);

  useEffect(() => {
    if (protectedBlocked) return;
    if (startedRef.current) return;
    startedRef.current = true;
    void prepare();
  }, [prepare, protectedBlocked]);

  async function handleApprove(): Promise<void> {
    if (!approvalId || !payload || deciding || failed) return;
    setDeciding(true);
    setError(null);
    try {
      await client.request('approvals.decide', {
        approval_id: approvalId,
        decision: 'approve',
        client_request_id: `git-push-${approvalId}`,
      });
      await invalidateGitQueries(queryClient);
      setResult({ branch: payload.branch, remote: payload.remote });
    } catch (caught) {
      const code = errorCode(caught);
      await invalidateGitQueries(queryClient);
      if (code === 'GITHUB_PROTECTED_BRANCH') {
        setProtectedBlocked(true);
        setPayload(null);
        setApprovalId(null);
        return;
      }
      setError(await gitFailureMessageWithOutput(client, approvalId, caught));
      if (NON_RETRYABLE_PUSH_ERRORS.has(code)) setFailed(true);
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

  if (protectedBlocked) {
    const blockedBranch = payload?.branch ?? branch;
    return (
      <ModalDialog
        title={GIT_PUSH_DIALOG_TITLE}
        eyebrow={GIT_PUSH_DIALOG_EYEBROW}
        onClose={onClose}
        footer={
          <>
            <Button variant="secondary" onClick={onClose}>
              {GIT_CANCEL}
            </Button>
            <Button variant="primary" onClick={onNewBranch}>
              {GIT_NEW_BRANCH}
            </Button>
          </>
        }
      >
        <div className={styles.stackSm} data-testid="git-protected-block">
          <div className={styles.riskBlock} role="group" aria-label="Korumalı dal engeli">
            <p className={styles.riskBlockTitle}>Korumalı dal — doğrudan push yapılmaz</p>
            <p>{gitProtectedBranchMessage(blockedBranch)}</p>
          </div>
          <p className={styles.small}>Push yapılmaz; uzak depo ve yerel dal değişmez.</p>
        </div>
      </ModalDialog>
    );
  }

  const footer = result ? (
    <>
      <Button variant="secondary" onClick={onClose}>
        {GIT_CLOSE}
      </Button>
      <Button variant="primary" onClick={onGoPr}>
        {GIT_GO_PR}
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
      <Button variant="primary" onClick={() => void handleApprove()} disabled={busy || payload === null}>
        {deciding ? GIT_PUSH_BUSY : GIT_PUSH_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={GIT_PUSH_DIALOG_TITLE}
      eyebrow={GIT_PUSH_DIALOG_EYEBROW}
      onClose={() => {
        if (!busy) void handleCancel();
      }}
      dismissable={!busy}
      footer={footer}
    >
      <div className={styles.stackSm}>
        {result ? (
          <p role="status" className={styles.noticeStatus} data-testid="git-push-result">
            {GIT_PUSH_RESULT_PREFIX} <code className={styles.inlineCode}>{result.branch}</code> →{' '}
            {gitRemoteSelector(result.remote)}
          </p>
        ) : (
          <>
            <p>{GIT_PUSH_DIALOG_INTRO}</p>
            {preparing ? (
              <p role="status">{GIT_APPROVAL_PREPARING}</p>
            ) : payload ? (
              <GitPayloadDetails payload={{ kind: 'git_push', push: payload }} />
            ) : null}
          </>
        )}
        {error ? <ErrorBox message={error} /> : null}
      </div>
    </ModalDialog>
  );
}
