/**
 * E-40 step approval dialog (#23): shows the hashed payload returned by
 * `autoPlan.prepareStep` (same fields as the E-36/E-37/E-38 approval screens:
 * files, branch, remote, PR title/evidence) before `approvals.decide approve`.
 */
import type { GitApprovalPayloadView } from '../../ipc/adapters';
import {
  AUTO_PLAN_APPROVAL_PREPARING,
  AUTO_PLAN_CONFIRM_APPROVE,
  GIT_CANCEL,
  GIT_CLOSE,
} from '../../domain/git';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';
import { GitPayloadDetails } from './GitPayloadDetails';

export interface AutoPlanApprovalDialogProps {
  title: string;
  eyebrow: string;
  payload: GitApprovalPayloadView | null;
  busy: boolean;
  error: string | null;
  failed: boolean;
  onApprove: () => void;
  onCancel: () => void;
}

export function AutoPlanApprovalDialog({
  title,
  eyebrow,
  payload,
  busy,
  error,
  failed,
  onApprove,
  onCancel,
}: AutoPlanApprovalDialogProps) {
  return (
    <ModalDialog
      title={title}
      eyebrow={eyebrow}
      onClose={() => {
        if (!busy) onCancel();
      }}
      dismissable={!busy}
      footer={
        failed ? (
          <Button variant="secondary" onClick={onCancel} disabled={busy}>
            {GIT_CLOSE}
          </Button>
        ) : (
          <>
            <Button variant="secondary" onClick={onCancel} disabled={busy}>
              {GIT_CANCEL}
            </Button>
            <Button variant="primary" onClick={onApprove} disabled={busy || payload === null}>
              {AUTO_PLAN_CONFIRM_APPROVE}
            </Button>
          </>
        )
      }
    >
      <div className={styles.stackSm} data-testid="auto-plan-approval">
        {payload ? (
          <GitPayloadDetails payload={payload} />
        ) : (
          <p role="status">{AUTO_PLAN_APPROVAL_PREPARING}</p>
        )}
        {error ? <ErrorBox message={error} /> : null}
      </div>
    </ModalDialog>
  );
}
