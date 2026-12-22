/**
 * E-21 — applying + automatic rescan + evidence-backed result (#08).
 *
 * Steps: "Uygulanıyor → Geri dönüş noktası oluşturuldu → Yeniden taranıyor
 * (N/M) → Sonuç", driven by `evt.fix.updated`, `evt.scan.progress/updated`.
 * Result variants (UX G6):
 *  - verified: "Doğrulandı — yeniden tarama bulguyu artık üretmedi (tarih)."
 *  - still_open: "Hâlâ açık — yeniden taramada bulgu yine üretildi." + "Yeni öneri hazır."
 *  - unverified: "Düzeltme uygulandı; yeniden tarama tamamlanamadı…" (never "doğrulandı")
 * "Geri al" stays permanently on the result card (B-10, K5); focus moves to
 * the result heading when the outcome arrives (UX G6).
 */
import { useEffect, useRef } from 'react';
import type { FixProposalView } from '../../ipc/adapters';
import type { RescanOutcome } from '../../ipc/contract';
import {
  DECISION_LABELS,
  E21_APPLYING,
  E21_BACK_TO_REPORT,
  E21_CANCEL_RESCAN,
  E21_INSPECT_NEW,
  E21_NEW_PROPOSAL_READY,
  E21_RESCAN_AGAIN,
  E21_RESCANNING,
  E21_RESULT,
  E21_REVERT,
  E21_REVERTED_MESSAGE,
  E21_REVERTING,
  E21_SNAPSHOT,
  E21_STILL_OPEN_HEADLINE,
  E21_UNVERIFIED_MESSAGE,
  e21RescanStepLabel,
  e21VerifiedMessage,
  ownInstructionLine,
} from '../../domain/decisions';
import { formatDateTime } from '../../domain/format';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';

export interface FixOutcomeDialogProps {
  step: 'apply' | 'rescan' | 'result';
  fix: FixProposalView;
  /** Typed instruction of the "Kendi önerimi uygula" flow (#09); null for Çöz. */
  instruction?: string | null;
  snapshotId: string | null;
  rescanScanId: string | null;
  rescanProgress: { current: number; total: number } | null;
  outcome: RescanOutcome | null;
  reverting: boolean;
  reverted: boolean;
  resultError: string | null;
  onCancelRescan: () => void;
  onRevert: () => void;
  onClose: () => void;
  onInspectNew: () => void;
  /** E-21 "hâlâ açık" → [Kendi önerimi uygula] opens E-19 (#09). */
  onApplyOwn: () => void;
  onRescanAgain: () => void;
}

type StepState = 'pending' | 'current' | 'done' | 'stopped';

function stepStatusLabel(state: StepState): string {
  if (state === 'done') return 'tamamlandı';
  if (state === 'current') return 'sürüyor';
  if (state === 'stopped') return 'tamamlanamadı';
  return 'bekliyor';
}

export function FixOutcomeDialog({
  step,
  fix,
  instruction = null,
  snapshotId,
  rescanScanId,
  rescanProgress,
  outcome,
  reverting,
  reverted,
  resultError,
  onCancelRescan,
  onRevert,
  onClose,
  onInspectNew,
  onApplyOwn,
  onRescanAgain,
}: FixOutcomeDialogProps) {
  const resultHeadingRef = useRef<HTMLHeadingElement>(null);
  const isResult = step === 'result';

  useEffect(() => {
    if (isResult) resultHeadingRef.current?.focus();
  }, [isResult]);

  const applyingState: StepState = step === 'apply' ? 'current' : step === 'result' ? 'done' : 'done';
  const snapshotState: StepState =
    snapshotId !== null || step === 'rescan' || step === 'result' ? 'done' : 'pending';
  const rescanState: StepState =
    step === 'apply'
      ? 'pending'
      : step === 'rescan'
        ? 'current'
        : outcome === 'unverified'
          ? 'stopped'
          : 'done';
  const resultState: StepState = step === 'result' ? 'current' : 'pending';
  const rescanLabel = rescanProgress
    ? e21RescanStepLabel(rescanProgress.current, rescanProgress.total)
    : E21_RESCANNING;

  const steps: Array<{ label: string; state: StepState }> = [
    { label: E21_APPLYING, state: applyingState },
    { label: E21_SNAPSHOT, state: snapshotState },
    { label: rescanLabel, state: rescanState },
    { label: E21_RESULT, state: resultState },
  ];

  let title = step === 'result' ? E21_RESULT : 'Düzeltme uygulanıyor';
  if (step === 'result') {
    if (reverted) title = 'Geri alındı';
    else if (outcome === 'verified') title = 'Doğrulandı';
    else if (outcome === 'still_open') title = 'Hâlâ açık';
    else if (outcome === 'unverified') title = 'Düzeltildi (doğrulanmadı)';
  }

  const footer = isResult ? (
    reverted ? (
      <Button variant="primary" onClick={onClose}>
        {E21_BACK_TO_REPORT}
      </Button>
    ) : outcome === 'verified' ? (
      <>
        <Button variant="secondary" onClick={onRevert} disabled={reverting}>
          {reverting ? E21_REVERTING : E21_REVERT}
        </Button>
        <Button variant="primary" onClick={onClose}>
          {E21_BACK_TO_REPORT}
        </Button>
      </>
    ) : outcome === 'still_open' ? (
      <>
        <Button variant="secondary" onClick={onRevert} disabled={reverting}>
          {reverting ? E21_REVERTING : E21_REVERT}
        </Button>
        <Button variant="secondary" onClick={onClose}>
          {E21_BACK_TO_REPORT}
        </Button>
        <Button variant="primary" onClick={onInspectNew}>
          {E21_INSPECT_NEW}
        </Button>
      </>
    ) : (
      <>
        <Button variant="secondary" onClick={onRevert} disabled={reverting}>
          {reverting ? E21_REVERTING : E21_REVERT}
        </Button>
        <Button variant="secondary" onClick={onClose}>
          {E21_BACK_TO_REPORT}
        </Button>
        <Button variant="primary" onClick={onRescanAgain}>
          {E21_RESCAN_AGAIN}
        </Button>
      </>
    )
  ) : (
    <Button variant="secondary" onClick={onCancelRescan} disabled={!rescanScanId}>
      {E21_CANCEL_RESCAN}
    </Button>
  );

  const fixLabel = fix.files.length === 1 ? fix.files[0]!.path : `${fix.files.length} dosya`;

  return (
    <ModalDialog
      title={title}
      eyebrow="Düzeltme ve doğrulama"
      onClose={() => {
        if (isResult && !reverting) onClose();
      }}
      dismissable={isResult && !reverting}
      footer={footer}
    >
      <p className={styles.small}>
        {fixLabel} • +{fix.added} −{fix.removed}
      </p>
      {instruction ? <p className={styles.small}>{ownInstructionLine(instruction)}</p> : null}

      <ol className={styles.flowSteps} aria-label="Uygulama adımları">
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

      {rescanErrorNote(rescanState, outcome)}

      {isResult ? (
        <div className={styles.flowResult}>
          {reverted ? (
            <p role="status" className={styles.guidanceTitle}>
              {E21_REVERTED_MESSAGE}
            </p>
          ) : outcome === 'verified' ? (
            <h3 ref={resultHeadingRef} tabIndex={-1} className={styles.flowResultTitle}>
              {e21VerifiedMessage(
                formatDateTime(fix.rescanFinishedAt ?? fix.appliedAt ?? ''),
              )}
            </h3>
          ) : outcome === 'still_open' ? (
            <>
              <h3 ref={resultHeadingRef} tabIndex={-1} className={styles.flowResultTitle}>
                {E21_STILL_OPEN_HEADLINE}
              </h3>
              <p>
                {fix.rescanNote
                  ? `Gerekçe: ${fix.rescanNote}${/[.!?]$/.test(fix.rescanNote) ? '' : '.'}`
                  : 'Gerekçe: yeniden tarama bulguyu yine üretti.'}
              </p>
              <p>{E21_NEW_PROPOSAL_READY}</p>
              <div className={styles.decisionButtons}>
                <Button variant="secondary" small onClick={onApplyOwn}>
                  {DECISION_LABELS.applyOwn}
                </Button>
              </div>
            </>
          ) : (
            <h3 ref={resultHeadingRef} tabIndex={-1} className={styles.flowResultTitle}>
              {E21_UNVERIFIED_MESSAGE}
            </h3>
          )}

          {resultError ? <ErrorBox message={resultError} /> : null}
        </div>
      ) : (
        <p className={styles.flowNotice}>
          Düzeltme uygulanıyor; geri dönüş noktası oluşturulup tarama otomatik yeniden
          çalıştırılacak. Sonuç kanıtla gösterilir.
        </p>
      )}
    </ModalDialog>
  );
}

function rescanErrorNote(state: StepState, outcome: RescanOutcome | null): string | null {
  if (state === 'stopped' && outcome === 'unverified') {
    return 'Yeniden tarama tamamlanamadı; bulgu "düzeltildi (doğrulanmadı)" olarak kalır.';
  }
  return null;
}
