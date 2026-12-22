/**
 * E-20 — correction approval (diff viewer, #08, B-01 approval pattern):
 *  - title "Bu düzeltme uygulansın mı?";
 *  - summary "1 dosya değişecek: <dosya> (+N −M).";
 *  - file list + line-by-line diff (+/− markers + screen-reader words);
 *  - test-expectation risk block with a mandatory checkbox when the proposal
 *    changes test expectations;
 *  - reversible + automatic rescan statements;
 *  - [Vazgeç] (fix.reject; no file changes) / [Onayla ve uygula] (approvals.decide).
 * When `contextChangedMessage` is set (APPROVAL_CONTEXT_CHANGED) the dialog
 * re-opens with the refreshed content and offers only [Vazgeç] / [Yeni öneri iste].
 */
import { useState } from 'react';
import type { FixProposalView } from '../../ipc/adapters';
import {
  FIX_APPROVAL_TITLE,
  FIX_APPROVE,
  FIX_AUTO_RESCAN_COPY,
  FIX_CONFIRMATION_HINT,
  FIX_NEW_PROPOSAL,
  FIX_REJECT,
  FIX_REVERSIBLE_COPY,
  FIX_TEST_EXPECTATION_CHECKBOX,
  FIX_TEST_EXPECTATION_WARNING,
  OWN_EDITOR_NO_PROPOSAL_NOTE,
  fixApplySummary,
  ownInstructionLine,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { DiffViewer } from './DiffViewer';
import styles from '../screens.module.css';

export interface FixApprovalDialogProps {
  fix: FixProposalView;
  /** Typed instruction of the "Kendi önerimi uygula" flow (#09); null for Çöz. */
  instruction?: string | null;
  /** False for user-edited fixes: a changed file cannot be re-proposed by AI. */
  canRequestNewProposal?: boolean;
  contextChangedMessage: string | null;
  busy: boolean;
  error: string | null;
  onApprove: (confirmations?: Record<string, boolean>) => void;
  onReject: () => void;
  onRequestNewProposal: () => void;
}

export function FixApprovalDialog({
  fix,
  instruction = null,
  canRequestNewProposal = true,
  contextChangedMessage,
  busy,
  error,
  onApprove,
  onReject,
  onRequestNewProposal,
}: FixApprovalDialogProps) {
  const [confirmed, setConfirmed] = useState(false);
  const needsConfirm = fix.testExpectationChange;
  const blockedByConfirm = needsConfirm && !confirmed;
  const summaryText = fixApplySummary(fix.files.length, fix.filesSummary);

  if (contextChangedMessage) {
    return (
      <ModalDialog
        title={FIX_APPROVAL_TITLE}
        eyebrow="Düzeltme onayı"
        onClose={onReject}
        footer={
          <>
            <Button variant="secondary" onClick={onReject} disabled={busy}>
              {FIX_REJECT}
            </Button>
            {canRequestNewProposal ? (
              <Button variant="primary" onClick={onRequestNewProposal} disabled={busy}>
                {FIX_NEW_PROPOSAL}
              </Button>
            ) : null}
          </>
        }
      >
        <div role="alert" className={styles.riskBlock}>
          <p className={styles.riskBlockTitle}>{contextChangedMessage}</p>
          <p>
            {canRequestNewProposal
              ? 'Güncel içerik aşağıda gösteriliyor; bu öneri artık uygulanamaz.'
              : OWN_EDITOR_NO_PROPOSAL_NOTE}
          </p>
        </div>
        <p>{summaryText}</p>
        <DiffViewer files={fix.files} />
      </ModalDialog>
    );
  }

  return (
    <ModalDialog
      title={FIX_APPROVAL_TITLE}
      eyebrow="Düzeltme onayı"
      onClose={() => {
        if (!busy) onReject();
      }}
      dismissable={!busy}
      footer={
        <>
          <Button variant="secondary" onClick={onReject} disabled={busy}>
            {FIX_REJECT}
          </Button>
          <Button
            variant="primary"
            onClick={() => onApprove(needsConfirm ? { test_expectation_change: true } : undefined)}
            disabled={busy || blockedByConfirm}
            aria-describedby={blockedByConfirm ? 'fix-confirm-hint' : undefined}
          >
            {busy ? 'Uygulanıyor…' : FIX_APPROVE}
          </Button>
        </>
      }
    >
      <p>{summaryText}</p>
      {instruction ? <p className={styles.small}>{ownInstructionLine(instruction)}</p> : null}
      <DiffViewer files={fix.files} />

      {needsConfirm ? (
        <div className={styles.riskBlock} role="alert">
          <p className={styles.riskBlockTitle}>Test beklentisi değişikliği</p>
          <p>{FIX_TEST_EXPECTATION_WARNING}</p>
          <div className={styles.switchRow}>
            <input
              id="fix-test-expectation-confirm"
              type="checkbox"
              className={styles.checkbox}
              checked={confirmed}
              onChange={(event) => setConfirmed(event.target.checked)}
              disabled={busy}
            />
            <label htmlFor="fix-test-expectation-confirm" className={styles.small}>
              {FIX_TEST_EXPECTATION_CHECKBOX}
            </label>
          </div>
        </div>
      ) : null}

      {blockedByConfirm ? (
        <p id="fix-confirm-hint" className={styles.small}>
          {FIX_CONFIRMATION_HINT}
        </p>
      ) : null}

      {error ? <ErrorBox message={error} /> : null}

      <div className={styles.flowResult}>
        <p>{FIX_REVERSIBLE_COPY}</p>
        <p>{FIX_AUTO_RESCAN_COPY}</p>
      </div>
    </ModalDialog>
  );
}
