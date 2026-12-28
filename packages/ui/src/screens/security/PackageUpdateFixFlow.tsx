/**
 * E-29 — post-update AI error analysis and fix (#20, UX F5 step 4).
 *
 * Mounted by E-28; drives the shared `packageUpdateStore`:
 *  - E-13 context approval (`AiContextDialog`, waiting copy "Hata analiz
 *    ediliyor…" + [İptal]);
 *  - E-34-like fix approval: root-cause paragraph, B-02 diff, guard block
 *    (test removal/skip → fixed copy + only [Vazgeç]), separate expectation
 *    confirmation checkbox (`confirmations.test_expectation_change`);
 *  - after [Onayla ve düzelt]: build + tests re-run live, then the settled
 *    outcome ("Düzeltildi ve doğrulandı" / "Hâlâ başarısız" / "Yeniden
 *    çalıştırma tamamlanamadı") with two separate revert actions:
 *    [Düzeltmeyi geri al] (fix.revert; keeps the update) and [Güncellemeyi geri
 *    al] (packages.update.revert; back to before the update).
 */
import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useIpc } from '../../app/ipcContext';
import { PACKAGE_UPDATE_POLL_MS } from '../../app/queries';
import { EVENTS, PACKAGES_PROGRESS_EVENT, PACKAGES_UPDATED_EVENT } from '../../ipc/contract';
import type { FixProposalView } from '../../ipc/adapters';
import {
  PKG_FIX_AI_WAITING,
  PKG_FIX_APPLYING,
  PKG_FIX_APPROVE,
  PKG_FIX_APPROVING,
  PKG_FIX_CLOSE,
  PKG_FIX_CONFIRMATION_HINT,
  PKG_FIX_DIFF_HEADING,
  PKG_FIX_ERROR_TITLE,
  PKG_FIX_EXPECTATION_CHECKBOX,
  PKG_FIX_EXPECTATION_TITLE,
  PKG_FIX_EXPECTATION_WARNING,
  PKG_FIX_EYEBROW,
  PKG_FIX_GUARD_BLOCKED,
  PKG_FIX_GUARD_TITLE,
  PKG_FIX_NEW_PROPOSAL,
  PKG_FIX_REJECT,
  PKG_FIX_RESULT_HEADING,
  PKG_FIX_REVERTED_FIX,
  PKG_FIX_REVERTING_FIX,
  PKG_FIX_REVERTING_UPDATE,
  PKG_FIX_REVERT_FIX,
  PKG_FIX_REVERT_NOTE,
  PKG_FIX_REVERT_UPDATE,
  PKG_FIX_REVERSIBLE_NOTE,
  PKG_FIX_ROOT_CAUSE_HEADING,
  PKG_FIX_STEPS_LABEL,
  PKG_FIX_STEP_APPLY,
  PKG_FIX_STEP_REBUILD,
  PKG_FIX_STEP_RESULT,
  PKG_FIX_TITLE,
  PKG_FIX_UPDATE_REVERTED,
  packageFixOutcomeHeadline,
  packageFixOutcomeMessage,
  type PackageFixOutcome,
} from '../../domain/packages';
import {
  approvePackageFix,
  approvePackageFixContext,
  closePackageFix,
  closePackageFixError,
  denyPackageFixContext,
  handlePackageFixAiUpdated,
  handlePackageFixFixUpdated,
  handlePackageFixPackagesUpdated,
  rejectPackageFix,
  revertPackageFix,
  revertPackageUpdateFromFix,
  startPackageFix,
  syncPackageFixOutcome,
  usePackageFixStore,
  type PackageFixState,
} from '../../state/packageUpdateStore';
import { AiContextDialog } from './AiContextDialog';
import { DiffViewer } from './DiffViewer';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';

/** Wires the #20 flow store to core events (mounted on E-28). */
export function usePackageFixFlow(): void {
  const { client } = useIpc();
  const queryClient = useQueryClient();

  useEffect(() => {
    const offAi = client.on(EVENTS.aiUpdated, (payload) => {
      void handlePackageFixAiUpdated(client, queryClient, payload);
    });
    const offFix = client.on(EVENTS.fixUpdated, (payload) => {
      void handlePackageFixFixUpdated(client, queryClient, payload);
    });
    const offPackages = client.on(PACKAGES_UPDATED_EVENT, (payload) => {
      void handlePackageFixPackagesUpdated(client, queryClient, payload);
    });
    const offProgress = client.on(PACKAGES_PROGRESS_EVENT, (payload) => {
      void handlePackageFixPackagesUpdated(client, queryClient, payload);
    });
    return () => {
      offAi();
      offFix();
      offPackages();
      offProgress();
    };
  }, [client, queryClient]);
}

/** E-34-like fix approval dialog of the update-fix flow. */
function PackageFixApprovalDialog({
  fix,
  contextChangedMessage,
  busy,
  error,
  onApprove,
  onReject,
  onRequestNew,
}: {
  fix: FixProposalView;
  contextChangedMessage: string | null;
  busy: boolean;
  error: string | null;
  onApprove: (confirmations?: Record<string, boolean>) => void;
  onReject: () => void;
  onRequestNew: () => void;
}) {
  const [confirmed, setConfirmed] = useState(false);
  const blocked =
    fix.guardBlocked || (fix.guardResult !== null && fix.guardResult.startsWith('blocked'));
  const needsConfirm = !blocked && fix.testExpectationChange;
  const blockedByConfirm = needsConfirm && !confirmed;
  const rootCause = fix.rootCause ?? fix.summary ?? '—';
  const showContextOnly = blocked || contextChangedMessage !== null;

  const footer = showContextOnly ? (
    <>
      <Button variant="secondary" onClick={onReject} disabled={busy}>
        {PKG_FIX_REJECT}
      </Button>
      {contextChangedMessage !== null && !blocked ? (
        <Button variant="primary" onClick={onRequestNew} disabled={busy}>
          {PKG_FIX_NEW_PROPOSAL}
        </Button>
      ) : null}
    </>
  ) : (
    <>
      <Button variant="secondary" onClick={onReject} disabled={busy}>
        {PKG_FIX_REJECT}
      </Button>
      <Button
        variant="primary"
        onClick={() => onApprove(needsConfirm ? { test_expectation_change: true } : undefined)}
        disabled={busy || blockedByConfirm}
        aria-describedby={blockedByConfirm ? 'pkg-fix-confirm-hint' : undefined}
      >
        {busy ? PKG_FIX_APPROVING : PKG_FIX_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={PKG_FIX_TITLE}
      eyebrow={PKG_FIX_EYEBROW}
      onClose={() => {
        if (!busy) onReject();
      }}
      dismissable={!busy}
      footer={footer}
    >
      {contextChangedMessage !== null ? (
        <div role="alert" className={styles.riskBlock} data-testid="pkg-fix-context-changed">
          <p className={styles.riskBlockTitle}>{contextChangedMessage}</p>
        </div>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="pkg-fix-root-cause-heading">
        <h3 id="pkg-fix-root-cause-heading" className={styles.subTitle}>
          {PKG_FIX_ROOT_CAUSE_HEADING}
        </h3>
        <p data-testid="pkg-fix-root-cause">{rootCause}</p>
      </section>

      {blocked ? (
        <div role="alert" className={styles.riskBlock} data-testid="pkg-fix-guard-blocked">
          <p className={styles.riskBlockTitle}>{PKG_FIX_GUARD_TITLE}</p>
          <p>{PKG_FIX_GUARD_BLOCKED}</p>
        </div>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="pkg-fix-diff-heading">
        <h3 id="pkg-fix-diff-heading" className={styles.subTitle}>
          {PKG_FIX_DIFF_HEADING}
        </h3>
        <p className={styles.small}>{fix.filesSummary}</p>
        <DiffViewer files={fix.files} />
      </section>

      {needsConfirm ? (
        <div className={styles.riskBlock} role="alert" data-testid="pkg-fix-expectation">
          <p className={styles.riskBlockTitle}>{PKG_FIX_EXPECTATION_TITLE}</p>
          <p>{PKG_FIX_EXPECTATION_WARNING}</p>
          <div className={styles.switchRow}>
            <input
              id="pkg-fix-expectation-confirm"
              type="checkbox"
              className={styles.checkbox}
              checked={confirmed}
              onChange={(event) => setConfirmed(event.target.checked)}
              disabled={busy}
            />
            <label htmlFor="pkg-fix-expectation-confirm" className={styles.small}>
              {PKG_FIX_EXPECTATION_CHECKBOX}
            </label>
          </div>
        </div>
      ) : null}

      {blockedByConfirm ? (
        <p id="pkg-fix-confirm-hint" className={styles.small}>
          {PKG_FIX_CONFIRMATION_HINT}
        </p>
      ) : null}

      {error ? <ErrorBox message={error} /> : null}

      {!blocked ? (
        <div className={styles.flowResult}>
          <p className={styles.small}>{PKG_FIX_REVERSIBLE_NOTE}</p>
        </div>
      ) : null}
    </ModalDialog>
  );
}

type StepState = 'pending' | 'current' | 'done' | 'stopped';

function stepStatusLabel(state: StepState): string {
  if (state === 'done') return 'tamamlandı';
  if (state === 'current') return 'sürüyor';
  if (state === 'stopped') return 'tamamlanamadı';
  return 'bekliyor';
}

function PackageFixOutcomeDialog({ state }: { state: PackageFixState }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const resultHeadingRef = useRef<HTMLHeadingElement>(null);
  const isResult = state.step === 'result';
  const outcome: PackageFixOutcome | null = state.outcome;
  const reverted = state.fixReverted || state.updateReverted;

  useEffect(() => {
    if (isResult && resultHeadingRef.current && !reverted) resultHeadingRef.current.focus();
  }, [isResult, reverted]);

  const applyState: StepState = 'done';
  const unverifiedOutcome = isResult && outcome === 'unverified' && !reverted;
  const rerunState: StepState = isResult ? (unverifiedOutcome ? 'stopped' : 'done') : 'current';
  // BUG-R8-01: once the outcome is shown the final step has settled — it must
  // never keep the in-progress "sürüyor" label.
  const resultState: StepState = isResult ? (unverifiedOutcome ? 'stopped' : 'done') : 'pending';

  const steps: Array<{ label: string; state: StepState }> = [
    { label: PKG_FIX_STEP_APPLY, state: applyState },
    { label: PKG_FIX_STEP_REBUILD, state: rerunState },
    { label: PKG_FIX_STEP_RESULT, state: resultState },
  ];

  let title = 'Düzeltme uygulanıyor';
  if (isResult) {
    if (reverted) title = 'Geri alındı';
    else title = outcome ? packageFixOutcomeHeadline(outcome) : PKG_FIX_RESULT_HEADING;
  }

  const footer = isResult ? (
    reverted ? (
      <Button variant="primary" onClick={closePackageFix}>
        {PKG_FIX_CLOSE}
      </Button>
    ) : (
      <>
        <Button
          variant="secondary"
          onClick={() => void revertPackageFix(client, queryClient)}
          disabled={state.revertingFix || state.revertingUpdate}
        >
          {state.revertingFix ? PKG_FIX_REVERTING_FIX : PKG_FIX_REVERT_FIX}
        </Button>
        <Button
          variant="secondary"
          onClick={() => void revertPackageUpdateFromFix(client, queryClient)}
          disabled={state.revertingFix || state.revertingUpdate}
        >
          {state.revertingUpdate ? PKG_FIX_REVERTING_UPDATE : PKG_FIX_REVERT_UPDATE}
        </Button>
        <Button
          variant="primary"
          onClick={closePackageFix}
          disabled={state.revertingFix || state.revertingUpdate}
        >
          {PKG_FIX_CLOSE}
        </Button>
      </>
    )
  ) : undefined;

  return (
    <ModalDialog
      title={title}
      eyebrow={PKG_FIX_EYEBROW}
      onClose={() => {
        if (isResult && !state.revertingFix && !state.revertingUpdate) closePackageFix();
      }}
      dismissable={isResult && !state.revertingFix && !state.revertingUpdate}
      footer={footer}
    >
      <ol className={styles.flowSteps} aria-label={PKG_FIX_STEPS_LABEL} data-testid="pkg-fix-steps">
        {steps.map((item) => (
          <li
            key={item.label}
            className={item.state === 'current' ? styles.flowStepCurrent : undefined}
            aria-current={item.state === 'current' ? 'step' : undefined}
            data-status={item.state}
          >
            {item.label} — {stepStatusLabel(item.state)}
          </li>
        ))}
      </ol>

      {state.step === 'applying' ? (
        <>
          <p role="status" className={styles.guidanceTitle} data-testid="pkg-fix-applying">
            {PKG_FIX_APPLYING}
          </p>
          <p className={styles.flowNotice}>
            Düzeltme uygulanıyor; ardından derleme ve testler yeniden çalıştırılacak. Sonuç gerçek
            derleme ve test sonucuyla gösterilir.
          </p>
        </>
      ) : null}

      {isResult ? (
        <div className={styles.flowResult} data-testid="pkg-fix-result">
          {state.updateReverted ? (
            <p role="status" className={styles.guidanceTitle} data-testid="pkg-fix-update-reverted">
              {PKG_FIX_UPDATE_REVERTED}
            </p>
          ) : state.fixReverted ? (
            <p role="status" className={styles.guidanceTitle} data-testid="pkg-fix-reverted">
              {PKG_FIX_REVERTED_FIX}
            </p>
          ) : (
            <>
              <h3
                ref={resultHeadingRef}
                tabIndex={-1}
                className={styles.flowResultTitle}
                data-testid="pkg-fix-result-headline"
              >
                {outcome ? packageFixOutcomeHeadline(outcome) : PKG_FIX_RESULT_HEADING}
              </h3>
              {outcome ? (
                <p data-testid="pkg-fix-result-message">{packageFixOutcomeMessage(outcome)}</p>
              ) : null}
              <p className={styles.small}>{PKG_FIX_REVERT_NOTE}</p>
            </>
          )}

          {state.actionError ? <ErrorBox message={state.actionError} /> : null}
        </div>
      ) : null}
    </ModalDialog>
  );
}

export interface PackageUpdateFixFlowProps {
  updateId: string;
}

/** Renders the E-29 flow dialogs for the E-28 screen (depends on the flow store). */
export function PackageUpdateFixFlow({ updateId }: PackageUpdateFixFlowProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const state = usePackageFixStore();
  const applying = state.step === 'applying';

  useEffect(() => {
    if (!applying) return;
    const timer = setInterval(() => {
      void syncPackageFixOutcome(client, queryClient);
    }, PACKAGE_UPDATE_POLL_MS);
    return () => clearInterval(timer);
  }, [applying, client, queryClient]);

  if (state.step === 'idle' || state.step === 'preparing_ai' || state.step === 'preparing_fix') {
    return null;
  }

  if (state.step === 'context' && state.aiCall) {
    return (
      <AiContextDialog
        call={state.aiCall}
        phase={state.contextPhase}
        busy={state.contextBusy}
        error={state.contextError}
        waitingLabel={PKG_FIX_AI_WAITING}
        onApprove={() => void approvePackageFixContext(client, queryClient)}
        onDeny={() => void denyPackageFixContext(client, queryClient)}
        onCloseError={closePackageFixError}
      />
    );
  }

  if (state.step === 'approval' && state.fix) {
    return (
      <PackageFixApprovalDialog
        key={`${state.fix.fixId}-${state.approvalId ?? 'none'}`}
        fix={state.fix}
        contextChangedMessage={state.contextChangedMessage}
        busy={state.applying}
        error={state.diffError}
        onApprove={(confirmations) => void approvePackageFix(client, queryClient, confirmations)}
        onReject={() => void rejectPackageFix(client, queryClient)}
        onRequestNew={() => void startPackageFix(client, queryClient, updateId)}
      />
    );
  }

  if (state.step === 'applying' || state.step === 'result') {
    return <PackageFixOutcomeDialog state={state} />;
  }

  if (state.step === 'error') {
    return (
      <ModalDialog
        title={PKG_FIX_ERROR_TITLE}
        eyebrow={PKG_FIX_EYEBROW}
        onClose={closePackageFixError}
        footer={
          <Button variant="secondary" onClick={closePackageFixError}>
            {PKG_FIX_CLOSE}
          </Button>
        }
      >
        <ErrorBox message={state.error ?? 'Beklenmeyen bir hata oluştu. Yeniden deneyin.'} />
      </ModalDialog>
    );
  }

  return null;
}
