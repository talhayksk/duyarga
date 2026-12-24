/**
 * E-34 — failed-test explanation and fix approval (#16, UX F6d):
 *  - root-cause paragraph, diff (B-02 viewer with +/− markers + spoken words);
 *  - guard block: "Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız
 *    olmadan silemez veya atlayamaz — öneri uygulanamaz." — only [Vazgeç];
 *  - expectation change: warning "Testin beklenen değeri değişiyor — onaylarsan
 *    raporda ayrı kalem olarak gösterilir" + required checkbox; the
 *    confirmation is passed with the approval;
 *  - [Vazgeç] rejects the fix (no file change); [Onayla ve düzelt] applies and
 *    re-runs only the related failed test.
 */
import { useState } from 'react';
import type { FixProposalView } from '../../ipc/adapters';
import {
  TEST_FIX_APPROVE,
  TEST_FIX_APPROVING,
  TEST_FIX_CONFIRMATION_HINT,
  TEST_FIX_DIFF_HEADING,
  TEST_FIX_EXPECTATION_CHECKBOX,
  TEST_FIX_EXPECTATION_REPORT_NOTE,
  TEST_FIX_EXPECTATION_WARNING,
  TEST_FIX_EYEBROW,
  TEST_FIX_GUARD_BLOCKED,
  TEST_FIX_NEW_PROPOSAL,
  TEST_FIX_REJECT,
  TEST_FIX_RERUN_COPY,
  TEST_FIX_REVERSIBLE_COPY,
  TEST_FIX_ROOT_CAUSE_HEADING,
  TEST_FIX_TITLE,
  testFixExpectationRequired,
  testFixGuardBlocked,
  testFixSummaryLine,
} from '../../domain/testAi';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { DiffViewer } from '../security/DiffViewer';
import styles from '../screens.module.css';

export interface TestFixDialogProps {
  fix: FixProposalView;
  testName: string;
  contextChangedMessage: string | null;
  busy: boolean;
  error: string | null;
  onApprove: (confirmations?: Record<string, boolean>) => void;
  onReject: () => void;
  onRequestNew: () => void;
}

export function TestFixDialog({
  fix,
  testName,
  contextChangedMessage,
  busy,
  error,
  onApprove,
  onReject,
  onRequestNew,
}: TestFixDialogProps) {
  const [confirmed, setConfirmed] = useState(false);
  const blocked = testFixGuardBlocked(fix);
  const needsConfirm = !blocked && testFixExpectationRequired(fix);
  const blockedByConfirm = needsConfirm && !confirmed;
  const rootCause = fix.rootCause ?? fix.summary;
  const summaryLine = testFixSummaryLine(fix);
  const showContextOnly = blocked || contextChangedMessage !== null;

  const footer = showContextOnly ? (
    <>
      <Button variant="secondary" onClick={onReject} disabled={busy}>
        {TEST_FIX_REJECT}
      </Button>
      {contextChangedMessage !== null && !blocked ? (
        <Button variant="primary" onClick={onRequestNew} disabled={busy}>
          {TEST_FIX_NEW_PROPOSAL}
        </Button>
      ) : null}
    </>
  ) : (
    <>
      <Button variant="secondary" onClick={onReject} disabled={busy}>
        {TEST_FIX_REJECT}
      </Button>
      <Button
        variant="primary"
        onClick={() => onApprove(needsConfirm ? { test_expectation_change: true } : undefined)}
        disabled={busy || blockedByConfirm}
        aria-describedby={blockedByConfirm ? 'test-fix-confirm-hint' : undefined}
      >
        {busy ? TEST_FIX_APPROVING : TEST_FIX_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={TEST_FIX_TITLE}
      eyebrow={TEST_FIX_EYEBROW}
      onClose={() => {
        if (!busy) onReject();
      }}
      dismissable={!busy}
      footer={footer}
    >
      <p className={styles.small}>
        Test: <strong>{testName}</strong>
      </p>

      {contextChangedMessage !== null ? (
        <div role="alert" className={styles.riskBlock} data-testid="test-fix-context-changed">
          <p className={styles.riskBlockTitle}>{contextChangedMessage}</p>
        </div>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="test-fix-root-cause-heading">
        <h3 id="test-fix-root-cause-heading" className={styles.subTitle}>
          {TEST_FIX_ROOT_CAUSE_HEADING}
        </h3>
        <p data-testid="test-fix-root-cause">{rootCause ?? '—'}</p>
      </section>

      {blocked ? (
        <div role="alert" className={styles.riskBlock} data-testid="test-fix-guard-blocked">
          <p className={styles.riskBlockTitle}>Test silme/atlama engeli</p>
          <p>{TEST_FIX_GUARD_BLOCKED}</p>
        </div>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="test-fix-diff-heading">
        <h3 id="test-fix-diff-heading" className={styles.subTitle}>
          {TEST_FIX_DIFF_HEADING}
        </h3>
        <p className={styles.small}>{summaryLine}</p>
        <DiffViewer files={fix.files} />
      </section>

      {needsConfirm ? (
        <div className={styles.riskBlock} role="alert" data-testid="test-fix-expectation">
          <p className={styles.riskBlockTitle}>Test beklentisi değişikliği</p>
          <p>{TEST_FIX_EXPECTATION_WARNING}</p>
          <div className={styles.switchRow}>
            <input
              id="test-fix-expectation-confirm"
              type="checkbox"
              className={styles.checkbox}
              checked={confirmed}
              onChange={(event) => setConfirmed(event.target.checked)}
              disabled={busy}
            />
            <label htmlFor="test-fix-expectation-confirm" className={styles.small}>
              {TEST_FIX_EXPECTATION_CHECKBOX}
            </label>
          </div>
          <p className={styles.small}>{TEST_FIX_EXPECTATION_REPORT_NOTE}</p>
        </div>
      ) : null}

      {blockedByConfirm ? (
        <p id="test-fix-confirm-hint" className={styles.small}>
          {TEST_FIX_CONFIRMATION_HINT}
        </p>
      ) : null}

      {error ? <ErrorBox message={error} /> : null}

      {!blocked ? (
        <div className={styles.flowResult}>
          <p>{TEST_FIX_REVERSIBLE_COPY}</p>
          <p>{TEST_FIX_RERUN_COPY}</p>
        </div>
      ) : null}
    </ModalDialog>
  );
}
