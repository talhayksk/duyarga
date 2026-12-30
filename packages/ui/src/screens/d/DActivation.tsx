/**
 * E-42 / E-43 - D activation: written information, two consents, platform
 * permission guide and the activation approval dialog (B-01 / B-16 / B-17).
 *
 * Flow: E-42 information (six blocks, written and read-only) -> E-43 two
 * checkboxes ("device belongs to the organisation" + "I read the notice and
 * approve the background service and event recording"; submit stays disabled
 * with a visible reason until both are ticked) -> grants the two consents
 * (`d_activation`, `d_institution_statement`) -> `d.prepareActivate` ->
 * approval dialog (what will happen, nothing hidden) -> `approvals.decide`
 * (delegated to `DScreen`, which shows E-44 while the synchronous decide call
 * emits `evt.d.install_progress`). `[Vazgeç]` in the dialog cancels the
 * prepared approval (`approvals.cancel`); nothing changes.
 *
 * `D_ALREADY_ENABLED` from `d.prepareActivate` shows an honest state card with
 * `[Durumu yenile]` instead of a generic error.
 */
import { useEffect, useRef, useState } from 'react';
import type {
  ApprovalsDecideResult,
  DPlatform,
  DPrepareActivateResult,
  Transport,
} from '../../ipc/contract';
import { PRIVACY_SUBJECT_LABEL } from '../../ipc/adapters';
import { createDApi, dErrorCode, dErrorMessage } from './dApi';
import {
  D_ACTIVATION_BLOCKS,
  D_ACTIVATION_CANCEL,
  D_ACTIVATION_CONSENTS_HEADING,
  D_ACTIVATION_GRANT_ERROR_TITLE,
  D_ACTIVATION_HEADING,
  D_ACTIVATION_PREPARE_ERROR_TITLE,
  D_ACTIVATION_READ,
  D_ACTIVATION_REQUIRED_NOTE,
  D_ACTIVATION_SUBMIT,
  D_ACTIVATION_SUBMIT_BUSY,
  D_ACTIVATION_TEXT_ID,
  D_ACTIVATION_TEXT_SHA256,
  D_ACTIVATION_TEXT_VERSION,
  D_ALREADY_ENABLED_BODY,
  D_ALREADY_ENABLED_TITLE,
  D_APPROVAL_CANCELLED_NOTICE,
  D_APPROVAL_EYEBROW,
  D_APPROVAL_INTRO,
  D_APPROVAL_STATEMENTS,
  D_APPROVAL_SUBMIT,
  D_APPROVAL_SUBMIT_BUSY,
  D_APPROVAL_TITLE,
  D_CANCEL,
  D_CONSENT_DEVICE,
  D_CONSENT_SERVICE,
  D_INSTITUTION_TEXT_ID,
  D_INSTITUTION_TEXT_SHA256,
  D_INSTITUTION_TEXT_VERSION,
  D_PLATFORM_GUIDE_TITLE,
  D_PLATFORM_GUIDES,
  D_REFRESH_STATUS,
} from './dCopy';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from './d.module.css';

type ActivationStage = 'info' | 'consents' | 'approval' | 'already-enabled';

export interface DActivationProps {
  transport: Transport;
  platform: DPlatform;
  /** Retry after a failed install starts on the consent stage (information was read). */
  initialStage?: 'info' | 'consents';
  /** Called right before `approvals.decide` so the screen shows E-44 first. */
  onStartDeciding: () => void;
  onDecided: (outcome: { decided?: ApprovalsDecideResult; error?: unknown }) => void;
  onCancel: () => void;
  onRefresh: () => void;
}

interface ActivationError {
  title: string;
  message: string;
}

export function DActivation({
  transport,
  platform,
  initialStage = 'info',
  onStartDeciding,
  onDecided,
  onCancel,
  onRefresh,
}: DActivationProps) {
  const [api] = useState(() => createDApi(transport));
  const [stage, setStage] = useState<ActivationStage>(
    initialStage === 'consents' ? 'consents' : 'info',
  );
  const [deviceChecked, setDeviceChecked] = useState(false);
  const [serviceChecked, setServiceChecked] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [deciding, setDeciding] = useState(false);
  const [error, setError] = useState<ActivationError | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [prepared, setPrepared] = useState<DPrepareActivateResult | null>(null);
  const preparedIdRef = useRef<string | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);

  const guide = D_PLATFORM_GUIDES[platform];
  const bothChecked = deviceChecked && serviceChecked;
  const busy = submitting || deciding;

  useEffect(() => {
    headingRef.current?.focus({ preventScroll: true });
  }, [stage]);

  // Leaving while an approval is still pending cancels it; nothing runs.
  useEffect(
    () => () => {
      const pending = preparedIdRef.current;
      if (!pending) return;
      preparedIdRef.current = null;
      void api.approvals.cancel({ approval_id: pending }).catch(() => {
        /* already decided/cancelled */
      });
    },
    [api],
  );

  async function handleSubmit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!bothChecked || busy) return;
    setError(null);
    setNotice(null);
    setSubmitting(true);
    let grantPhase = true;
    try {
      const statement = await api.consents.grant({
        kind: 'd_institution_statement',
        text_id: D_INSTITUTION_TEXT_ID,
        text_version: D_INSTITUTION_TEXT_VERSION,
        text_sha256: D_INSTITUTION_TEXT_SHA256,
        subject_label: PRIVACY_SUBJECT_LABEL,
      });
      const activation = await api.consents.grant({
        kind: 'd_activation',
        text_id: D_ACTIVATION_TEXT_ID,
        text_version: D_ACTIVATION_TEXT_VERSION,
        text_sha256: D_ACTIVATION_TEXT_SHA256,
        subject_label: PRIVACY_SUBJECT_LABEL,
      });
      grantPhase = false;
      const result = await api.prepareActivate({
        consent_ids: [activation.id, statement.id],
      });
      preparedIdRef.current = result.approval_id;
      setPrepared(result);
      setStage('approval');
    } catch (caught) {
      if (dErrorCode(caught) === 'D_ALREADY_ENABLED') {
        setStage('already-enabled');
        return;
      }
      setError({
        title: grantPhase ? D_ACTIVATION_GRANT_ERROR_TITLE : D_ACTIVATION_PREPARE_ERROR_TITLE,
        message: dErrorMessage(caught),
      });
    } finally {
      setSubmitting(false);
    }
  }

  async function handleApprovalCancel() {
    if (busy) return;
    const approvalId = preparedIdRef.current;
    preparedIdRef.current = null;
    setPrepared(null);
    setError(null);
    setStage('consents');
    setNotice(D_APPROVAL_CANCELLED_NOTICE);
    if (approvalId) {
      try {
        await api.approvals.cancel({ approval_id: approvalId });
      } catch {
        /* already decided/cancelled: nothing was started */
      }
    }
  }

  async function handleApprove() {
    if (!prepared || deciding) return;
    const approvalId = prepared.approval_id;
    preparedIdRef.current = null;
    setDeciding(true);
    setError(null);
    onStartDeciding();
    try {
      const decided = await api.approvals.decide({
        approval_id: approvalId,
        decision: 'approve',
      });
      onDecided({ decided });
    } catch (caught) {
      onDecided({ error: caught });
    }
  }

  return (
    <div className={styles.dPanel}>
      {stage === 'info' ? (
        <section aria-labelledby="d-activation-heading" className={styles.dStack}>
          <h2
            id="d-activation-heading"
            ref={headingRef}
            tabIndex={-1}
            className={styles.dHeading}
          >
            {D_ACTIVATION_HEADING}
          </h2>
          <ol className={styles.dActivationList}>
            {D_ACTIVATION_BLOCKS.map((block) => (
              <li key={block.id} className={styles.dActivationBlock}>
                <h3 className={styles.dSubHeading}>{block.title}</h3>
                <p>{block.body}</p>
              </li>
            ))}
          </ol>
          <div className={styles.dBtnRow}>
            <Button variant="primary" onClick={() => setStage('consents')}>
              {D_ACTIVATION_READ}
            </Button>
            <Button variant="secondary" onClick={onCancel}>
              {D_ACTIVATION_CANCEL}
            </Button>
          </div>
        </section>
      ) : null}

      {stage === 'consents' ? (
        <form
          className={styles.dStack}
          onSubmit={(event) => void handleSubmit(event)}
          noValidate
          aria-labelledby="d-activation-heading"
        >
          <h2
            id="d-activation-heading"
            ref={headingRef}
            tabIndex={-1}
            className={styles.dHeading}
          >
            {D_ACTIVATION_CONSENTS_HEADING}
          </h2>
          {notice ? (
            <p role="status" className={styles.dNotice}>
              {notice}
            </p>
          ) : null}

          <section className={styles.dGuideCard} aria-labelledby="d-platform-guide-title">
            <h3 id="d-platform-guide-title" className={styles.dSubHeading}>
              {D_PLATFORM_GUIDE_TITLE} - {guide.name}
            </h3>
            <p className={styles.dGuidePermission}>{guide.permission}</p>
            <p>{guide.reason}</p>
          </section>

          <fieldset className={styles.dFieldset}>
            <legend className={styles.dLegend}>Onaylar</legend>
            <label className={styles.dCheck} htmlFor="d-consent-device">
              <input
                id="d-consent-device"
                type="checkbox"
                checked={deviceChecked}
                onChange={(event) => {
                  setDeviceChecked(event.target.checked);
                  setError(null);
                }}
              />
              <span>{D_CONSENT_DEVICE}</span>
            </label>
            <label className={styles.dCheck} htmlFor="d-consent-service">
              <input
                id="d-consent-service"
                type="checkbox"
                checked={serviceChecked}
                onChange={(event) => {
                  setServiceChecked(event.target.checked);
                  setError(null);
                }}
              />
              <span>{D_CONSENT_SERVICE}</span>
            </label>
            {!bothChecked ? (
              <p id="d-activation-required" className={styles.dHint}>
                {D_ACTIVATION_REQUIRED_NOTE}
              </p>
            ) : null}
          </fieldset>

          {error ? (
            <ErrorBox title={error.title} message={error.message} />
          ) : null}

          <div className={styles.dBtnRow}>
            <Button
              variant="primary"
              type="submit"
              disabled={!bothChecked || busy}
              aria-describedby={!bothChecked ? 'd-activation-required' : undefined}
            >
              {submitting ? D_ACTIVATION_SUBMIT_BUSY : D_ACTIVATION_SUBMIT}
            </Button>
            <Button variant="secondary" onClick={onCancel} disabled={busy}>
              {D_ACTIVATION_CANCEL}
            </Button>
          </div>
        </form>
      ) : null}

      {stage === 'already-enabled' ? (
        <div className={styles.dStack}>
          <ErrorBox
            title={D_ALREADY_ENABLED_TITLE}
            message={D_ALREADY_ENABLED_BODY}
            actionLabel={D_REFRESH_STATUS}
            onAction={onRefresh}
          />
          <div className={styles.dBtnRow}>
            <Button variant="secondary" onClick={onCancel}>
              {D_CANCEL}
            </Button>
          </div>
        </div>
      ) : null}

      {stage === 'approval' && prepared ? (
        <ModalDialog
          title={D_APPROVAL_TITLE}
          eyebrow={D_APPROVAL_EYEBROW}
          onClose={() => {
            if (!busy) void handleApprovalCancel();
          }}
          dismissable={!busy}
          footer={
            <>
              <Button
                variant="secondary"
                onClick={() => void handleApprovalCancel()}
                disabled={busy}
              >
                {D_CANCEL}
              </Button>
              <Button
                variant="primary"
                onClick={() => void handleApprove()}
                disabled={busy}
              >
                {deciding ? D_APPROVAL_SUBMIT_BUSY : D_APPROVAL_SUBMIT}
              </Button>
            </>
          }
        >
          <div className={styles.dStackSm}>
            <p>{D_APPROVAL_INTRO}</p>
            <section className={styles.dGuideCard} aria-labelledby="d-approval-platform">
              <h3 id="d-approval-platform" className={styles.dSubHeading}>
                {D_PLATFORM_GUIDE_TITLE} - {guide.name}
              </h3>
              <p className={styles.dGuidePermission}>{guide.permission}</p>
              <p>{guide.reason}</p>
            </section>
            <ul className={styles.dBulletList}>
              {D_APPROVAL_STATEMENTS.map((statement) => (
                <li key={statement}>{statement}</li>
              ))}
            </ul>
            {error ? <ErrorBox title={error.title} message={error.message} /> : null}
          </div>
        </ModalDialog>
      ) : null}
    </div>
  );
}
