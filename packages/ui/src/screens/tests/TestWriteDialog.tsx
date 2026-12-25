/**
 * E-32 — generated test files approval (#14, UX F6b/F6c):
 *  - summary "N yeni dosya yazılacak; onaylarsan testler çalıştırılacak.";
 *  - test project / test environment address (when present);
 *  - file list (path, Yeni / Değişecek, short content SHA-256) + full
 *    content/diff through the shared B-02 viewer (+/− markers + spoken words;
 *    new files show their content as added lines);
 *  - expectation change: warning + required checkbox (confirmation is passed
 *    with the approval and reported separately);
 *  - [Vazgeç] cancels the pending approval (no file written);
 *    [Onayla, yaz ve çalıştır] writes the files and starts the generated run;
 *  - TARGET_FILE_CHANGED offers only [Vazgeç] / [Yeni öneri iste];
 *    APPROVAL_CONTEXT_CHANGED re-prepares and shows the refreshed content.
 */
import { useState } from 'react';
import type { TestWritePayloadView } from '../../ipc/adapters';
import { testWriteFilesToFixFiles } from '../../ipc/adapters';
import {
  TEST_FIX_EXPECTATION_WARNING,
  TEST_WRITE_APPROVE,
  TEST_WRITE_APPROVING,
  TEST_WRITE_CANCEL,
  TEST_WRITE_CONFIRMATION_HINT,
  TEST_WRITE_DIFF_HEADING,
  TEST_WRITE_E2E_BASE_URL_LABEL,
  TEST_WRITE_E2E_PROJECT_LABEL,
  TEST_WRITE_ENV_URL_LABEL,
  TEST_WRITE_EYEBROW,
  TEST_WRITE_EXPECTATION_CHECKBOX,
  TEST_WRITE_EXPECTATION_FILES_LABEL,
  TEST_WRITE_FILES_HEADING,
  TEST_WRITE_KEEP_NOTE,
  TEST_WRITE_NEW_PROPOSAL,
  TEST_WRITE_REVERSIBILITY_FALLBACK,
  TEST_WRITE_SHA_LABEL,
  TEST_WRITE_TEST_PROJECT_LABEL,
  TEST_WRITE_TITLE,
  shortSha,
  testWriteCounts,
  testWriteExpectationRequired,
  testWriteFileTag,
  testWriteGuardNote,
  testWriteSummary,
} from '../../domain/testAi';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { DiffViewer } from '../security/DiffViewer';
import styles from '../screens.module.css';

export interface TestWriteDialogProps {
  payload: TestWritePayloadView;
  contextChangedMessage: string | null;
  targetChangedMessage: string | null;
  busy: boolean;
  error: string | null;
  onApprove: (confirmations?: Record<string, boolean>) => void;
  onCancel: () => void;
  onRequestNew: () => void;
}

export function TestWriteDialog({
  payload,
  contextChangedMessage,
  targetChangedMessage,
  busy,
  error,
  onApprove,
  onCancel,
  onRequestNew,
}: TestWriteDialogProps) {
  const [confirmed, setConfirmed] = useState(false);
  const { newCount, modifyCount } = testWriteCounts(payload.files);
  const summary = testWriteSummary(newCount, modifyCount, payload.runAfterApproval);
  const needsConfirm = testWriteExpectationRequired(payload);
  const blockedByConfirm = needsConfirm && !confirmed;
  const guardNote = needsConfirm ? null : testWriteGuardNote(payload);
  const diffFiles = testWriteFilesToFixFiles(payload.files);
  const e2e = payload.target === 'angular_e2e';
  const expectationFiles =
    payload.expectationChangeFiles.length > 0
      ? payload.expectationChangeFiles
      : payload.files.filter((file) => file.expectationChanged).map((file) => file.path);

  const footer = targetChangedMessage ? (
    <>
      <Button variant="secondary" onClick={onCancel} disabled={busy}>
        {TEST_WRITE_CANCEL}
      </Button>
      <Button variant="primary" onClick={onRequestNew} disabled={busy}>
        {TEST_WRITE_NEW_PROPOSAL}
      </Button>
    </>
  ) : (
    <>
      <Button variant="secondary" onClick={onCancel} disabled={busy}>
        {TEST_WRITE_CANCEL}
      </Button>
      <Button
        variant="primary"
        onClick={() => onApprove(needsConfirm ? { test_expectation_change: true } : undefined)}
        disabled={busy || blockedByConfirm}
        aria-describedby={blockedByConfirm ? 'test-write-confirm-hint' : undefined}
      >
        {busy ? TEST_WRITE_APPROVING : TEST_WRITE_APPROVE}
      </Button>
    </>
  );

  return (
    <ModalDialog
      title={TEST_WRITE_TITLE}
      eyebrow={TEST_WRITE_EYEBROW}
      onClose={() => {
        if (!busy) onCancel();
      }}
      dismissable={!busy}
      footer={footer}
    >
      <p data-testid="test-write-summary">{summary}</p>

      {payload.testProject ? (
        <p className={styles.small} data-testid="test-write-project">
          {e2e ? TEST_WRITE_E2E_PROJECT_LABEL : TEST_WRITE_TEST_PROJECT_LABEL}:{' '}
          <code className={styles.inlineCode}>{payload.testProject}</code>
        </p>
      ) : null}
      {payload.testEnvUrl ? (
        <p className={styles.small} data-testid="test-write-env-url">
          {e2e ? TEST_WRITE_E2E_BASE_URL_LABEL : TEST_WRITE_ENV_URL_LABEL}:{' '}
          <code className={styles.inlineCode}>{payload.testEnvUrl}</code>
        </p>
      ) : null}

      {targetChangedMessage ? (
        <div role="alert" className={styles.riskBlock} data-testid="test-write-target-changed">
          <p className={styles.riskBlockTitle}>{targetChangedMessage}</p>
          <p>{TEST_WRITE_KEEP_NOTE}</p>
        </div>
      ) : null}

      {contextChangedMessage ? (
        <div role="alert" className={styles.riskBlock} data-testid="test-write-context-changed">
          <p className={styles.riskBlockTitle}>{contextChangedMessage}</p>
        </div>
      ) : null}

      {guardNote ? (
        <p className={styles.small} data-testid="test-write-guard-note">
          {guardNote}
        </p>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="test-write-files-heading">
        <h3 id="test-write-files-heading" className={styles.subTitle}>
          {TEST_WRITE_FILES_HEADING}
        </h3>
        <ul className={styles.testWriteFileList} data-testid="test-write-files">
          {payload.files.map((file) => (
            <li key={file.path} className={styles.testWriteFileRow} data-testid="test-write-file">
              <code className={styles.inlineCode}>{file.path}</code>{' '}
              <span className={styles.testWriteTag}>{testWriteFileTag(file)}</span>{' '}
              <span className={styles.small}>
                {TEST_WRITE_SHA_LABEL}: <code data-testid="test-write-sha">{shortSha(file.contentSha256)}</code>
              </span>
            </li>
          ))}
        </ul>
      </section>

      {needsConfirm ? (
        <div className={styles.riskBlock} role="alert" data-testid="test-write-expectation">
          <p className={styles.riskBlockTitle}>Test beklentisi değişikliği</p>
          <p>{TEST_FIX_EXPECTATION_WARNING}</p>
          {expectationFiles.length > 0 ? (
            <p className={styles.small}>
              {TEST_WRITE_EXPECTATION_FILES_LABEL}:{' '}
              {expectationFiles.map((path, index) => (
                <span key={path}>
                  {index > 0 ? ', ' : ''}
                  <code className={styles.inlineCode}>{path}</code>
                </span>
              ))}
            </p>
          ) : null}
          <div className={styles.switchRow}>
            <input
              id="test-write-expectation-confirm"
              type="checkbox"
              className={styles.checkbox}
              checked={confirmed}
              onChange={(event) => setConfirmed(event.target.checked)}
              disabled={busy}
            />
            <label htmlFor="test-write-expectation-confirm" className={styles.small}>
              {TEST_WRITE_EXPECTATION_CHECKBOX}
            </label>
          </div>
        </div>
      ) : null}

      {blockedByConfirm ? (
        <p id="test-write-confirm-hint" className={styles.small}>
          {TEST_WRITE_CONFIRMATION_HINT}
        </p>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="test-write-diff-heading">
        <h3 id="test-write-diff-heading" className={styles.subTitle}>
          {TEST_WRITE_DIFF_HEADING}
        </h3>
        <DiffViewer files={diffFiles} />
      </section>

      {error ? <ErrorBox message={error} /> : null}

      <p className={styles.small}>{TEST_WRITE_KEEP_NOTE}</p>
      <p className={styles.small}>
        {payload.reversibility || TEST_WRITE_REVERSIBILITY_FALLBACK}
      </p>
    </ModalDialog>
  );
}
