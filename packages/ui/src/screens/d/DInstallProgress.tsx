/**
 * E-44 - D activation install progress (UX F8 / G11).
 *
 * Four OS install steps in fixed order (`elevation`, `register`, `start`,
 * `verify`) with `pending | ok | failed | denied` states. The `DScreen`
 * subscribes to `evt.d.install_progress`, buffers the steps and passes them
 * here; `approvals.decide` is synchronous, so starting the step subscription
 * before the call guarantees no step event is missed.
 *
 * Failure codes show their Turkish message plus the platform guide
 * (B-17): `D_ELEVATION_DENIED`, `D_PERMISSION_REQUIRED` (macOS system
 * extension), `D_INSTALL_FAILED`, `UNSUPPORTED_KERNEL` (Linux kBTF/kernel).
 */
import { useEffect, useRef } from 'react';
import type {
  DInstallStep,
  DInstallStepStatus,
  DPlatform,
} from '../../ipc/contract';
import {
  D_INSTALL_ELEVATION_LINE,
  D_INSTALL_FAILURE_TITLE,
  D_INSTALL_HEADING,
  D_INSTALL_RETRY,
  D_INSTALL_RUNNING_LINE,
  D_INSTALL_STEP_LABELS,
  D_INSTALL_STEP_ORDER,
  D_CANCEL,
  dInstallErrorGuide,
  dInstallStepStatusLabel,
} from './dCopy';
import { dErrorMessage } from './dApi';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { cx } from '../../components/cx';
import styles from './d.module.css';

export interface InstallStepState {
  status: DInstallStepStatus;
  errorCode?: string;
}
export type InstallStepMap = Record<DInstallStep, InstallStepState>;

export function emptyInstallSteps(): InstallStepMap {
  return {
    elevation: { status: 'pending' },
    register: { status: 'pending' },
    start: { status: 'pending' },
    verify: { status: 'pending' },
  };
}

export interface DInstallProgressProps {
  platform: DPlatform;
  steps: InstallStepMap;
  /** True while `approvals.decide` is still in flight. */
  busy: boolean;
  /** Code from the decide outcome (`d_status.last_error_code` or a thrown D error). */
  errorCode?: string | null;
  /** Message for a thrown error that has no D error code. */
  errorMessage?: string | null;
  onRetry: () => void;
  onCancel: () => void;
}

export function DInstallProgress({
  platform,
  steps,
  busy,
  errorCode = null,
  errorMessage = null,
  onRetry,
  onCancel,
}: DInstallProgressProps) {
  const headingRef = useRef<HTMLHeadingElement>(null);
  const errorRef = useRef<HTMLDivElement>(null);

  const failedStep = D_INSTALL_STEP_ORDER.map((step) => steps[step]).find(
    (state) => state.status === 'failed' || state.status === 'denied',
  );
  const resolvedCode =
    errorCode ??
    failedStep?.errorCode ??
    (failedStep
      ? failedStep.status === 'denied'
        ? 'D_ELEVATION_DENIED'
        : 'D_INSTALL_FAILED'
      : null);
  const failed = !busy && (resolvedCode !== null || errorMessage !== null);

  useEffect(() => {
    headingRef.current?.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    if (failed) errorRef.current?.focus();
  }, [failed]);

  const elevationPending = steps.elevation.status === 'pending';
  const statusLine = elevationPending ? D_INSTALL_ELEVATION_LINE : D_INSTALL_RUNNING_LINE;
  const message = errorMessage ?? (resolvedCode ? dErrorMessage(resolvedCode) : null);
  const guide = resolvedCode ? dInstallErrorGuide(resolvedCode, platform) : null;
  const unsupported = resolvedCode === 'UNSUPPORTED_KERNEL';

  return (
    <section className={styles.dPanel} aria-labelledby="d-install-heading">
      <h2
        id="d-install-heading"
        ref={headingRef}
        tabIndex={-1}
        className={styles.dHeading}
      >
        {failed ? D_INSTALL_FAILURE_TITLE : D_INSTALL_HEADING}
      </h2>

      {!failed ? (
        <p role="status" aria-live="polite" className={styles.dStatusLine}>
          {statusLine}
        </p>
      ) : null}

      <ol className={styles.dStepList} aria-label="Kurulum adımları">
        {D_INSTALL_STEP_ORDER.map((step) => {
          const state = steps[step];
          const status = state.status;
          return (
            <li
              key={step}
              className={cx(
                styles.dStep,
                status === 'ok' && styles.dStepOk,
                (status === 'failed' || status === 'denied') && styles.dStepFailed,
              )}
              data-step={step}
              data-status={status}
            >
              <span className={styles.dStepName}>{D_INSTALL_STEP_LABELS[step]}</span>
              <span className={styles.dStepStatus}>{dInstallStepStatusLabel(step, status)}</span>
            </li>
          );
        })}
      </ol>

      {failed && message ? (
        <ErrorBox title={D_INSTALL_FAILURE_TITLE} message={message} focusRef={errorRef}>
          {guide ? <p className={styles.dGuide}>{guide}</p> : null}
        </ErrorBox>
      ) : null}

      {failed ? (
        <div className={styles.dBtnRow}>
          {!unsupported ? (
            <Button variant="primary" onClick={onRetry}>
              {D_INSTALL_RETRY}
            </Button>
          ) : null}
          <Button variant="secondary" onClick={onCancel}>
            {D_CANCEL}
          </Button>
        </div>
      ) : null}
    </section>
  );
}
