/**
 * E-35 [Yeni dal oluştur] — branch creation approval (#21):
 * name validation → `git.prepareBranch` → payload shown → `approvals.decide`.
 */
import { useCallback, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { errorCode, gitErrorMessage, toGitPrepareView, type GitBranchPayloadView } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import {
  GIT_APPROVAL_PREPARING,
  GIT_APPROVAL_VERIFYING,
  GIT_BRANCH_CREATED_PREFIX,
  GIT_BRANCH_NAME_LABEL,
  GIT_CANCEL,
  GIT_CLOSE,
  GIT_NEW_BRANCH_APPROVE,
  GIT_NEW_BRANCH_BUSY,
  GIT_NEW_BRANCH_INTRO,
  GIT_NEW_BRANCH_TITLE,
  GIT_STATEMENTS_LINE,
  validateBranchName,
} from '../../domain/git';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { cx } from '../../components/cx';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';
import { GitPayloadDetails } from './GitPayloadDetails';
import { cancelPreparedApproval, invalidateGitQueries } from './gitFlow';

export interface NewBranchDialogProps {
  defaultName: string;
  onClose: () => void;
  onCreated: (branchName: string) => void;
}

export function NewBranchDialog({ defaultName, onClose, onCreated }: NewBranchDialogProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [name, setName] = useState(defaultName);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [payload, setPayload] = useState<GitBranchPayloadView | null>(null);
  const [approvalId, setApprovalId] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [deciding, setDeciding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<string | null>(null);
  const busy = preparing || deciding;

  const handlePrepare = useCallback(async () => {
    const invalid = validateBranchName(name);
    if (invalid !== null) {
      setFieldError(invalid);
      return;
    }
    setFieldError(null);
    setError(null);
    setPreparing(true);
    try {
      const result = await client.request('git.prepareBranch', { name: name.trim() });
      const view = toGitPrepareView(result);
      if (!view || view.payload?.kind !== 'git_branch_create') {
        setError('Onay içeriği hazırlanamadı. Yeniden deneyin.');
        return;
      }
      setApprovalId(view.approvalId);
      setPayload(view.payload.branch);
    } catch (caught) {
      if (errorCode(caught) === 'GIT_BRANCH_INVALID') setFieldError(gitErrorMessage(caught));
      else setError(gitErrorMessage(caught));
    } finally {
      setPreparing(false);
    }
  }, [client, name]);

  async function handleDecide(): Promise<void> {
    if (!approvalId || !payload || deciding) return;
    setDeciding(true);
    setError(null);
    try {
      await client.request('approvals.decide', {
        approval_id: approvalId,
        decision: 'approve',
        client_request_id: `git-branch-${approvalId}`,
      });
      await invalidateGitQueries(queryClient);
      setCreated(payload.name);
      onCreated(payload.name);
    } catch (caught) {
      const code = errorCode(caught);
      if (code === 'APPROVAL_CONTEXT_CHANGED') {
        await invalidateGitQueries(queryClient);
        onClose();
        return;
      }
      setError(gitErrorMessage(caught));
      await invalidateGitQueries(queryClient);
    } finally {
      setDeciding(false);
    }
  }

  async function handleCancel(): Promise<void> {
    if (busy) return;
    await cancelPreparedApproval(client, approvalId);
    onClose();
  }

  return (
    <ModalDialog
      title={GIT_NEW_BRANCH_TITLE}
      eyebrow="Dal oluşturma onayı · E-35"
      onClose={() => {
        if (!busy) void handleCancel();
      }}
      dismissable={!busy}
      footer={
        created ? (
          <Button variant="primary" onClick={onClose}>
            {GIT_CLOSE}
          </Button>
        ) : payload ? (
          <>
            <Button variant="secondary" onClick={() => void handleCancel()} disabled={busy}>
              {GIT_CANCEL}
            </Button>
            <Button variant="primary" onClick={() => void handleDecide()} disabled={busy}>
              {deciding ? GIT_NEW_BRANCH_BUSY : GIT_NEW_BRANCH_APPROVE}
            </Button>
          </>
        ) : (
          <>
            <Button variant="secondary" onClick={() => void handleCancel()} disabled={busy}>
              {GIT_CANCEL}
            </Button>
            <Button variant="primary" onClick={() => void handlePrepare()} disabled={busy}>
              {preparing ? GIT_APPROVAL_PREPARING : GIT_NEW_BRANCH_APPROVE}
            </Button>
          </>
        )
      }
    >
      <div className={styles.stackSm}>
        {created ? (
          <p role="status" className={styles.noticeStatus} data-testid="git-branch-created">
            {GIT_BRANCH_CREATED_PREFIX} <code className={styles.inlineCode}>{created}</code>
          </p>
        ) : payload ? (
          <>
            <p className={styles.small}>{GIT_APPROVAL_VERIFYING}</p>
            <GitPayloadDetails payload={{ kind: 'git_branch_create', branch: payload }} />
          </>
        ) : (
          <>
            <p>{GIT_NEW_BRANCH_INTRO}</p>
            <div className={comp.field}>
              <label htmlFor="git-new-branch-name" className={comp.fieldLabel}>
                {GIT_BRANCH_NAME_LABEL}
              </label>
              <input
                id="git-new-branch-name"
                type="text"
                className={cx(comp.input, styles.gitMonoInput)}
                value={name}
                autoComplete="off"
                spellCheck={false}
                disabled={busy}
                aria-invalid={fieldError ? true : undefined}
                aria-describedby={fieldError ? 'git-new-branch-name-error' : undefined}
                onChange={(event) => {
                  setName(event.target.value);
                  if (fieldError) setFieldError(null);
                }}
              />
              {fieldError ? (
                <p id="git-new-branch-name-error" role="alert" className={styles.fieldError}>
                  {fieldError}
                </p>
              ) : null}
            </div>
            <p className={styles.small} data-testid="git-branch-statements">
              {GIT_STATEMENTS_LINE}
            </p>
          </>
        )}
        {error ? <ErrorBox message={error} /> : null}
      </div>
    </ModalDialog>
  );
}
