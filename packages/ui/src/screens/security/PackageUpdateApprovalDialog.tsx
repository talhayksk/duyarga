/**
 * E-27 — package update approval (#19, UX F5 / §2.3 / §8.5).
 *
 * Modal approval dialog:
 *  - packages (name, old → new version, update type);
 *  - dependency files that will change (`files`);
 *  - prominent " Majör güncelleme — kırılma riski" block when `has_major`, with
 *    the required checkbox "Majör güncelleme riskini anladım" (confirmations
 *    `{major_ack: true}` are sent with the approval; the primary button stays
 *    disabled until it is checked);
 *  - the execution steps (Geri dönüş noktası → Bağımlılık dosyaları → Geri
 *    yükleme → Derleme → Mevcut testler → Sonuç) + reversibility note;
 *  - [Vazgeç] cancels the pending approval (no file changes);
 *    [Onayla ve güncelle] approves and starts the update.
 */
import { useState } from 'react';
import type { PackageUpdatePayloadView } from '../../ipc/adapters';
import {
  PKG_APPROVAL_EYEBROW,
  PKG_APPROVAL_FILES_HEADING,
  PKG_APPROVAL_INTRO,
  PKG_APPROVAL_PACKAGES_HEADING,
  PKG_APPROVAL_STEPS_HEADING,
  PKG_APPROVAL_TITLE,
  PKG_APPROVE,
  PKG_APPROVING,
  PKG_CANCEL,
  PKG_MAJOR_BODY,
  PKG_MAJOR_CHECKBOX,
  PKG_MAJOR_HINT,
  PKG_MAJOR_TITLE,
  PKG_REVERSIBLE_NOTE,
  approvalReversibility,
  approvalSteps,
} from '../../domain/packages';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';

export interface PackageUpdateApprovalDialogProps {
  payload: PackageUpdatePayloadView;
  busy: boolean;
  error: string | null;
  onApprove: (confirmations?: Record<string, boolean>) => void;
  onCancel: () => void;
}

export function PackageUpdateApprovalDialog({
  payload,
  busy,
  error,
  onApprove,
  onCancel,
}: PackageUpdateApprovalDialogProps) {
  const [majorAck, setMajorAck] = useState(false);
  const needsMajorAck = payload.hasMajor;
  const blockedByAck = needsMajorAck && !majorAck;
  const steps = approvalSteps(payload);
  const reversibility = approvalReversibility(payload);

  const footer = (
    <>
      <Button variant="secondary" onClick={onCancel} disabled={busy}>
        {PKG_CANCEL}
      </Button>
      <Button
        variant="primary"
        onClick={() => onApprove(needsMajorAck ? { major_ack: true } : undefined)}
        disabled={busy || blockedByAck}
        aria-describedby={blockedByAck ? 'pkg-major-hint' : undefined}
      >
        {busy ? PKG_APPROVING : PKG_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={PKG_APPROVAL_TITLE}
      eyebrow={PKG_APPROVAL_EYEBROW}
      onClose={() => {
        if (!busy) onCancel();
      }}
      dismissable={!busy}
      footer={footer}
    >
      <p>{PKG_APPROVAL_INTRO}</p>

      <section className={styles.testGenSection} aria-labelledby="pkg-approval-packages-heading">
        <h3 id="pkg-approval-packages-heading" className={styles.subTitle}>
          {PKG_APPROVAL_PACKAGES_HEADING}
        </h3>
        <ul className={styles.pkgApprovalList} data-testid="pkg-approval-packages">
          {payload.items.map((item) => (
            <li key={`${item.ecosystem}-${item.package}`} className={styles.pkgApprovalRow}>
              <span className={styles.pkgName}>{item.package}</span>{' '}
              <span className={styles.pkgVersion}>
                {item.fromVersion ?? '—'} → {item.toVersion}
              </span>{' '}
              <span
                className={cx(
                  styles.pkgTag,
                  item.updateType === 'major' ? styles.pkgMajor : undefined,
                )}
              >
                {item.updateTypeLabel}
              </span>
            </li>
          ))}
        </ul>
      </section>

      <section className={styles.testGenSection} aria-labelledby="pkg-approval-files-heading">
        <h3 id="pkg-approval-files-heading" className={styles.subTitle}>
          {PKG_APPROVAL_FILES_HEADING}
        </h3>
        <ul className={styles.pkgApprovalList} data-testid="pkg-approval-files">
          {payload.files.map((file) => (
            <li key={file.path} className={styles.pkgApprovalRow}>
              <code className={styles.inlineCode}>{file.path}</code>{' '}
              <span className={styles.small}>{file.changeLabel}</span>
            </li>
          ))}
        </ul>
      </section>

      {needsMajorAck ? (
        <div className={styles.riskBlock} role="alert" data-testid="pkg-major-block">
          <p className={styles.riskBlockTitle}>{PKG_MAJOR_TITLE}</p>
          <p>{PKG_MAJOR_BODY}</p>
          <div className={styles.switchRow}>
            <input
              id="pkg-major-ack"
              type="checkbox"
              className={styles.checkbox}
              checked={majorAck}
              onChange={(event) => setMajorAck(event.target.checked)}
              disabled={busy}
            />
            <label htmlFor="pkg-major-ack" className={styles.small}>
              {PKG_MAJOR_CHECKBOX}
            </label>
          </div>
        </div>
      ) : null}

      {blockedByAck ? (
        <p id="pkg-major-hint" className={styles.small} data-testid="pkg-major-hint">
          {PKG_MAJOR_HINT}
        </p>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="pkg-approval-steps-heading">
        <h3 id="pkg-approval-steps-heading" className={styles.subTitle}>
          {PKG_APPROVAL_STEPS_HEADING}
        </h3>
        <ol className={styles.flowSteps} data-testid="pkg-approval-steps">
          {steps.map((step) => (
            <li key={step} className={styles.flowStep}>
              {step}
            </li>
          ))}
        </ol>
      </section>

      {payload.statements.length > 0 ? (
        <ul className={styles.pkgApprovalList} data-testid="pkg-approval-statements">
          {payload.statements.map((statement) => (
            <li key={statement} className={styles.small}>
              {statement}
            </li>
          ))}
        </ul>
      ) : null}

      <p className={styles.small} data-testid="pkg-approval-reversibility">
        {reversibility || PKG_REVERSIBLE_NOTE}
      </p>

      {error ? <ErrorBox message={error} /> : null}
    </ModalDialog>
  );
}
