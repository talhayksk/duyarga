/**
 * E-34 — applying, single-test rerun and outcome (#16, UX F6d):
 *  - steps: "Uygulanıyor → Test yeniden çalıştırılıyor → Sonuç";
 *  - outcome variants: "Düzeltildi ve doğrulandı" (rerun passed), "Hâlâ
 *    başarısız" (failed / skipped with "Atlanan test doğrulanmış sayılmaz"),
 *    "Yeniden çalıştırma tamamlanamadı" (honest `unverified`);
 *  - persistent [Geri al] (fix.revert, restores the file content),
 *    [Yeni öneri iste], [Testlere dön] and [Raporda aç].
 */
import { useEffect, useRef } from 'react';
import type { FixProposalView } from '../../ipc/adapters';
import {
  TEST_FIX_APPLYING,
  TEST_FIX_APPLY_STEP,
  TEST_FIX_BACK_TO_TESTS,
  TEST_FIX_EYEBROW,
  TEST_FIX_NEW_PROPOSAL,
  TEST_FIX_OPEN_REPORT,
  TEST_FIX_RESULT_STEP,
  TEST_FIX_RESULT_UNVERIFIED,
  TEST_FIX_RERUNNING,
  TEST_FIX_RERUN_LOCATION_LABEL,
  TEST_FIX_RERUN_RESULT_LABEL,
  TEST_FIX_RERUN_STATUS_LABEL,
  TEST_FIX_RERUN_STEP,
  TEST_FIX_RERUN_TEST_LABEL,
  TEST_FIX_REVERT,
  TEST_FIX_REVERTED,
  TEST_FIX_REVERTING,
  TEST_FIX_SKIPPED_NOTE,
  TEST_FIX_STEPS_LABEL,
  testFixOutcomeHeadline,
  testFixOutcomeMessage,
  type TestFixOutcome,
} from '../../domain/testAi';
import {
  formatTestLocation,
  testOutcomeLabel,
  type TestResultView,
  type TestRunView,
} from '../../domain/tests';
import { formatDateTime } from '../../domain/format';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';

export type TestFixOutcomeStep = 'applying' | 'rerun' | 'result';

export interface TestFixOutcomeDialogProps {
  step: TestFixOutcomeStep;
  fix: FixProposalView | null;
  testName: string;
  outcome: TestFixOutcome | null;
  rerunResult: TestResultView | null;
  rerunRun: TestRunView | null;
  reverting: boolean;
  reverted: boolean;
  resultError: string | null;
  onRevert: () => void;
  onBackToTests: () => void;
  onOpenReport: () => void;
  onNewProposal: () => void;
}

type StepState = 'pending' | 'current' | 'done' | 'stopped';

function stepStatusLabel(state: StepState): string {
  if (state === 'done') return 'tamamlandı';
  if (state === 'current') return 'sürüyor';
  if (state === 'stopped') return 'tamamlanamadı';
  return 'bekliyor';
}

export function TestFixOutcomeDialog({
  step,
  fix,
  testName,
  outcome,
  rerunResult,
  rerunRun,
  reverting,
  reverted,
  resultError,
  onRevert,
  onBackToTests,
  onOpenReport,
  onNewProposal,
}: TestFixOutcomeDialogProps) {
  const resultHeadingRef = useRef<HTMLHeadingElement>(null);
  const isResult = step === 'result';

  useEffect(() => {
    if (isResult && resultHeadingRef.current) resultHeadingRef.current.focus();
  }, [isResult]);

  const effectiveOutcome: TestFixOutcome = outcome ?? 'unverified';
  const applyState: StepState = step === 'applying' ? 'current' : 'done';
  const rerunState: StepState =
    step === 'applying'
      ? 'pending'
      : step === 'rerun'
        ? 'current'
        : effectiveOutcome === 'unverified'
          ? 'stopped'
          : 'done';
  // BUG-R8-01: once the outcome is shown the final step has settled - it must
  // not keep the in-progress "sürüyor" label ("tamamlandı", or "tamamlanamadı"
  // when the rerun could not complete and nothing was verified).
  const resultState: StepState = isResult
    ? reverted || effectiveOutcome !== 'unverified'
      ? 'done'
      : 'stopped'
    : 'pending';

  const steps: Array<{ label: string; state: StepState }> = [
    { label: TEST_FIX_APPLY_STEP, state: applyState },
    { label: TEST_FIX_RERUN_STEP, state: rerunState },
    { label: TEST_FIX_RESULT_STEP, state: resultState },
  ];

  let title = 'Düzeltme uygulanıyor';
  if (step === 'rerun') title = 'Test yeniden çalıştırılıyor';
  if (step === 'result') {
    title = reverted ? 'Geri alındı' : testFixOutcomeHeadline(effectiveOutcome);
  }

  const dateText = formatDateTime(
    rerunRun?.finishedAt ?? rerunRun?.startedAt ?? fix?.appliedAt ?? new Date().toISOString(),
  );
  const rerunLocation = rerunResult
    ? formatTestLocation(rerunResult.locationFile, rerunResult.locationLine)
    : null;

  const footer = isResult ? (
    reverted ? (
      <>
        <Button variant="secondary" onClick={onOpenReport}>
          {TEST_FIX_OPEN_REPORT}
        </Button>
        <Button variant="primary" onClick={onBackToTests}>
          {TEST_FIX_BACK_TO_TESTS}
        </Button>
      </>
    ) : (
      <>
        <Button variant="secondary" onClick={onRevert} disabled={reverting}>
          {reverting ? TEST_FIX_REVERTING : TEST_FIX_REVERT}
        </Button>
        {effectiveOutcome !== 'verified' && effectiveOutcome !== 'unverified' ? (
          <Button variant="secondary" onClick={onNewProposal} disabled={reverting}>
            {TEST_FIX_NEW_PROPOSAL}
          </Button>
        ) : null}
        <Button variant="secondary" onClick={onOpenReport} disabled={reverting}>
          {TEST_FIX_OPEN_REPORT}
        </Button>
        <Button variant="primary" onClick={onBackToTests} disabled={reverting}>
          {TEST_FIX_BACK_TO_TESTS}
        </Button>
      </>
    )
  ) : undefined;

  return (
    <ModalDialog
      title={title}
      eyebrow={TEST_FIX_EYEBROW}
      onClose={() => {
        if (isResult && !reverting) onBackToTests();
      }}
      dismissable={isResult && !reverting}
      footer={footer}
    >
      <p className={styles.small}>
        Test: <strong>{testName}</strong>
      </p>

      <ol className={styles.flowSteps} aria-label={TEST_FIX_STEPS_LABEL}>
        {steps.map((item) => (
          <li
            key={item.label}
            className={item.state === 'current' ? styles.flowStepCurrent : undefined}
            aria-current={item.state === 'current' ? 'step' : undefined}
          >
            {item.label} — {stepStatusLabel(item.state)}
          </li>
        ))}
      </ol>

      {step === 'applying' ? (
        <>
          <p role="status" className={styles.guidanceTitle}>
            {TEST_FIX_APPLYING}
          </p>
          <p className={styles.flowNotice}>
            Düzeltme uygulanıyor; ardından yalnız ilgili başarısız test yeniden çalıştırılacak.
            Sonuç testin gerçek sonucuyla gösterilir.
          </p>
        </>
      ) : null}

      {step === 'rerun' ? (
        <p role="status" className={styles.guidanceTitle} data-testid="test-fix-rerun-running">
          {TEST_FIX_RERUNNING}
        </p>
      ) : null}

      {isResult ? (
        <div className={styles.flowResult}>
          {reverted ? (
            <p role="status" className={styles.guidanceTitle} data-testid="test-fix-reverted">
              {TEST_FIX_REVERTED}
            </p>
          ) : (
            <>
              <h3
                ref={resultHeadingRef}
                tabIndex={-1}
                className={styles.flowResultTitle}
                data-testid="test-fix-result-headline"
              >
                {testFixOutcomeHeadline(effectiveOutcome)}
              </h3>
              <p data-testid="test-fix-result-message">
                {testFixOutcomeMessage(effectiveOutcome, testName, dateText)}
              </p>
              {effectiveOutcome === 'skipped' ? (
                <p className={styles.small} data-testid="test-fix-skipped-note">
                  {TEST_FIX_SKIPPED_NOTE}
                </p>
              ) : null}
            </>
          )}

          {rerunResult ? (
            <section
              className={styles.testDetailBlock}
              aria-label={TEST_FIX_RERUN_RESULT_LABEL}
              data-testid="test-fix-rerun-result"
            >
              <h4 className={styles.subTitle}>{TEST_FIX_RERUN_RESULT_LABEL}</h4>
              <dl className={styles.testFixRerunList}>
                <div>
                  <dt>{TEST_FIX_RERUN_TEST_LABEL}</dt>
                  <dd>{rerunResult.name}</dd>
                </div>
                <div>
                  <dt>{TEST_FIX_RERUN_STATUS_LABEL}</dt>
                  <dd data-testid="test-fix-rerun-status">{testOutcomeLabel(rerunResult.outcome)}</dd>
                </div>
                {rerunLocation ? (
                  <div>
                    <dt>{TEST_FIX_RERUN_LOCATION_LABEL}</dt>
                    <dd>
                      <code className={styles.inlineCode}>{rerunLocation}</code>
                    </dd>
                  </div>
                ) : null}
              </dl>
            </section>
          ) : !reverted ? (
            <p className={styles.small} data-testid="test-fix-no-rerun-result">
              {effectiveOutcome === 'unverified' ? TEST_FIX_RESULT_UNVERIFIED : '—'}
            </p>
          ) : null}

          {resultError ? <ErrorBox message={resultError} /> : null}
        </div>
      ) : null}
    </ModalDialog>
  );
}
