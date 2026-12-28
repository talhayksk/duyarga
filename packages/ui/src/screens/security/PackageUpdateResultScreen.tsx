/**
 * E-28 — package update result (#19, UX F5 / G8), deep-linkable at
 * `/security/packages/updates/:updateId`.
 *
 *  - Steps are live: `packages.update.get` polls every ~800 ms while the update
 *    is running (plus `evt.packages.updated` invalidation); every step shows an
 *    icon + status text in an accessible ordered list with a progress bar.
 *  - Result variants: "Doğrulandı" (build ok + tests; "(yalnız derleme)" when
 *    there are no tests), "Güncelleme doğrulanmadı" (build failure / failed
 *    tests / skipped tests — skipped tests are never counted as passed and the
 *    update is never called verified), failed/cancelled (honest copy),
 *    reverted, and the post-update AI fix outcomes (E-29).
 *  - "Güncelleme doğrulanmadı" shows the reason, the error details (expandable),
 *    deterministic guidance, the single primary [Geri dön (güncelleme öncesine)]
 *    (packages.update.revert — no approval dialog) and either [AI ile hatayı
 *    çöz] (AI connected → E-29) or the "AI anahtarı bağla" invite.
 *  - Also renders the diff (B-02 viewer), file hashes, package table and test
 *    counters; [Rapora dön] opens the evidence report (E-12).
 */
import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate, useParams } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import { errorCode, errorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { usePackageUpdate, usePackageUpdateFix } from '../../app/queries';
import { formatDateTime } from '../../domain/format';
import {
  PKG_AI_FIX,
  PKG_AI_INVITE_NOTE,
  PKG_BACK_TO_INVENTORY,
  PKG_BUILD_FAILED,
  PKG_BUILD_OK,
  PKG_CANCELLED_HEADLINE,
  PKG_DIFF_HEADING,
  PKG_ERROR_DETAILS,
  PKG_FAILED_HEADLINE,
  PKG_FILES_HEADING,
  PKG_FIX_PREPARING,
  PKG_FIX_REVERTING_FIX,
  PKG_FIX_REVERTING_UPDATE,
  PKG_FIX_REVERTED_FIX,
  PKG_FIX_REVERT_FIX,
  PKG_FIX_REVERT_UPDATE,
  PKG_GUIDANCE_HEADING,
  PKG_HASH_AFTER,
  PKG_HASH_BEFORE,
  PKG_OPEN_REPORT,
  PKG_PROGRESS_LABEL,
  PKG_PROGRESS_TEXT,
  PKG_RETRY_UPDATE,
  PKG_REVERTING,
  PKG_REVERT_CONFLICT,
  PKG_REVERT_PRIMARY,
  PKG_SKIPPED_NOTE,
  PKG_STEPS_LABEL,
  PKG_TESTS_HEADING,
  PKG_UPDATE_LOADING,
  PKG_UPDATE_NOT_FOUND,
  PKG_UPDATE_TITLE,
  PKG_UPDATED_PACKAGES_HEADING,
  formatTestSummary,
  isTerminalResultKind,
  isUnverifiedKind,
  packageFixOutcome,
  packageResultCopy,
  packageResultKind,
  packageStepStatusIcon,
  updateHasSnapshot,
} from '../../domain/packages';
import { startPackageFix, usePackageFixStore } from '../../state/packageUpdateStore';
import { AiKeyLink } from '../../components/AiKeyLink';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import { DiffViewer } from './DiffViewer';
import { PackageUpdateFixFlow, usePackageFixFlow } from './PackageUpdateFixFlow';
import styles from '../screens.module.css';

export function PackageUpdateResultScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { updateId: updateIdParam } = useParams();
  const updateId = updateIdParam ?? '';
  usePackageFixFlow();

  const updateQuery = usePackageUpdate(updateId === '' ? null : updateId);
  const update = updateQuery.data ?? null;
  const fixId = update?.fixId ?? null;
  const fixQuery = usePackageUpdateFix(fixId, true);
  const fix = fixQuery.data ?? null;
  const fixStep = usePackageFixStore((s) => s.step);
  const aiConnected = shell.ai.connected;

  const [reverting, setReverting] = useState(false);
  const [revertError, setRevertError] = useState<string | null>(null);
  const [revertingFix, setRevertingFix] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const resultHeadingRef = useRef<HTMLHeadingElement>(null);
  const lastKindRef = useRef<string | null>(null);

  const kindKey = update ? packageResultKind(update, fix).toString() : null;
  useEffect(() => {
    if (!update) return;
    if (update.fixId !== null && fix === null) return;
    const kind = packageResultKind(update, fix);
    if (isTerminalResultKind(kind) && lastKindRef.current !== kind) {
      lastKindRef.current = kind;
      const dialogOpen =
        typeof document !== 'undefined' && document.querySelector('[role="dialog"]') !== null;
      if (!dialogOpen && resultHeadingRef.current) {
        resultHeadingRef.current.focus({ preventScroll: true });
      }
    }
  }, [update, fix, kindKey]);

  async function revertUpdate(): Promise<void> {
    if (!update || reverting) return;
    setReverting(true);
    setRevertError(null);
    try {
      await client.request('packages.update.revert', { update_id: update.id });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['package-update'] }),
        queryClient.invalidateQueries({ queryKey: ['package-update-fix'] }),
        queryClient.invalidateQueries({ queryKey: ['package-inventory'] }),
      ]);
    } catch (caught) {
      const code = errorCode(caught);
      setRevertError(code === 'UPDATE_REVERT_CONFLICT' ? PKG_REVERT_CONFLICT : errorMessage(caught));
    } finally {
      setReverting(false);
    }
  }

  async function revertFixOnly(): Promise<void> {
    if (!fix || revertingFix) return;
    setRevertingFix(true);
    setActionError(null);
    try {
      await client.request('fix.revert', { fix_id: fix.fixId });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['package-update'] }),
        queryClient.invalidateQueries({ queryKey: ['package-update-fix'] }),
      ]);
    } catch (caught) {
      setActionError(errorMessage(caught));
    } finally {
      setRevertingFix(false);
    }
  }

  function startFix(): void {
    if (!update) return;
    if (
      fixStep === 'preparing_ai' ||
      fixStep === 'preparing_fix' ||
      fixStep === 'context' ||
      fixStep === 'approval' ||
      fixStep === 'applying'
    ) {
      return;
    }
    void startPackageFix(client, queryClient, update.id);
  }

  if (updateId === '') {
    return (
      <div className={styles.page}>
        <ScreenTitle>{PKG_UPDATE_TITLE}</ScreenTitle>
        <ErrorBox
          message={PKG_UPDATE_NOT_FOUND}
          actionLabel={PKG_BACK_TO_INVENTORY}
          onAction={() => navigate('/security?tab=packages')}
        />
      </div>
    );
  }

  if (updateQuery.isPending) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{PKG_UPDATE_TITLE}</ScreenTitle>
        <p role="status" data-testid="pkg-update-loading">
          {PKG_UPDATE_LOADING}
        </p>
      </div>
    );
  }

  if (updateQuery.isError || !update) {
    const notFound = errorCode(updateQuery.error) === 'UPDATE_NOT_FOUND';
    return (
      <div className={styles.page}>
        <ScreenTitle>{PKG_UPDATE_TITLE}</ScreenTitle>
        <ErrorBox
          message={errorMessage(updateQuery.error)}
          actionLabel={notFound ? PKG_BACK_TO_INVENTORY : 'Yeniden dene'}
          onAction={() => {
            if (notFound) navigate('/security?tab=packages');
            else void updateQuery.refetch();
          }}
        />
      </div>
    );
  }

  const kind = packageResultKind(update, fix);
  const copy = packageResultCopy(update, fix);
  const fixOutcome = packageFixOutcome(fix);
  const running = kind === 'starting' || kind === 'running' || kind === 'verifying';
  const unverified = isUnverifiedKind(kind);
  const verified = kind === 'verified' || kind === 'verified_build_only' || kind === 'fix_verified';
  const reverted = kind === 'reverted';
  const failed = kind === 'failed';
  const cancelled = kind === 'cancelled';
  const activeFix =
    update.fixId !== null && fix !== null && fix.state === 'applied' && fixOutcome !== null;
  const fixRevertedNote = update.fixId !== null && fix?.state === 'reverted';
  const totalSteps = update.steps.length;
  const finishedSteps = update.steps.filter(
    (step) => step.status === 'done' || step.status === 'failed' || step.status === 'skipped',
  ).length;
  const progressPercent = totalSteps > 0 ? Math.round((finishedSteps / totalSteps) * 100) : 0;
  const fixPreparing = fixStep === 'preparing_ai' || fixStep === 'preparing_fix';
  const fixBusy =
    fixPreparing ||
    fixStep === 'context' ||
    fixStep === 'approval' ||
    fixStep === 'applying';

  return (
    <div className={styles.page}>
      <ScreenTitle>{PKG_UPDATE_TITLE}</ScreenTitle>
      <p className={styles.muted}>
        Güncelleme {update.id} • {formatDateTime(update.createdAt)}
      </p>

      <section
        className={cx(styles.card, copy.unverified ? styles.pkgUnverifiedCard : undefined)}
        aria-labelledby="pkg-result-heading"
        data-testid="pkg-result"
      >
        {copy.unverified ? (
          <div role="alert" className={styles.riskBlock} data-testid="pkg-unverified-banner">
            <p className={styles.riskBlockTitle}>{copy.headline}</p>
            <p data-testid="pkg-unverified-message">{copy.message}</p>
            {copy.skippedNote ? <p className={styles.small}>{PKG_SKIPPED_NOTE}</p> : null}
          </div>
        ) : null}

        <h2
          id="pkg-result-heading"
          ref={resultHeadingRef}
          tabIndex={-1}
          className={styles.cardTitle}
          data-testid="pkg-result-heading"
        >
          {copy.headline}
        </h2>

        {running ? (
          <p role="status" data-testid="pkg-running-line">
            {copy.message}
          </p>
        ) : (
          <p className={styles.summaryHeadline} data-testid="pkg-result-message">
            {copy.message}
          </p>
        )}

        {fixRevertedNote ? (
          <p role="status" data-testid="pkg-fix-reverted-note">
            {PKG_FIX_REVERTED_FIX}
          </p>
        ) : null}

        {update.state === 'failed' || update.state === 'cancelled' ? (
          <p className={styles.small} data-testid="pkg-state-note">
            {update.state === 'failed' ? PKG_FAILED_HEADLINE : PKG_CANCELLED_HEADLINE}
          </p>
        ) : null}

        <p className={styles.small} data-testid="pkg-build-status">
          Derleme:{' '}
          {update.buildOk === true
            ? PKG_BUILD_OK
            : update.buildOk === false
              ? PKG_BUILD_FAILED
              : '—'}
        </p>

        {revertError ? (
          <div data-testid="pkg-revert-error">
            <ErrorBox message={revertError} />
          </div>
        ) : null}
        {actionError ? (
          <div data-testid="pkg-action-error">
            <ErrorBox message={actionError} />
          </div>
        ) : null}

        {update.errorMessage && (copy.unverified || failed) ? (
          <details className={styles.pkgErrorDetails} data-testid="pkg-error-details">
            <summary>{PKG_ERROR_DETAILS}</summary>
            <pre className={styles.codeBlock}>
              <code>{update.errorMessage}</code>
            </pre>
          </details>
        ) : null}

        {update.guidance && (copy.unverified || failed) ? (
          <section
            className={styles.guidancePanel}
            aria-labelledby="pkg-guidance-heading"
            data-testid="pkg-guidance"
          >
            <h3 id="pkg-guidance-heading" className={styles.detailSubLabel}>
              {PKG_GUIDANCE_HEADING}
            </h3>
            <p>{update.guidance}</p>
          </section>
        ) : null}

        <div className={styles.consentActions} data-testid="pkg-actions">
          {unverified ? (
            <>
              <Button variant="primary" onClick={() => void revertUpdate()} disabled={reverting}>
                {reverting ? PKG_REVERTING : PKG_REVERT_PRIMARY}
              </Button>
              <Button variant="secondary" onClick={() => navigate('/reports')}>
                {PKG_OPEN_REPORT}
              </Button>
            </>
          ) : verified ? (
            <>
              <Button variant="primary" onClick={() => navigate('/reports')}>
                {PKG_OPEN_REPORT}
              </Button>
              <Button variant="secondary" onClick={() => void revertUpdate()} disabled={reverting}>
                {reverting ? PKG_REVERTING : PKG_REVERT_PRIMARY}
              </Button>
            </>
          ) : reverted ? (
            <>
              <Button variant="primary" onClick={() => navigate('/security?tab=packages')}>
                {PKG_BACK_TO_INVENTORY}
              </Button>
              <Button variant="secondary" onClick={() => navigate('/reports')}>
                {PKG_OPEN_REPORT}
              </Button>
            </>
          ) : failed ? (
            <>
              {updateHasSnapshot(update) ? (
                <Button variant="primary" onClick={() => void revertUpdate()} disabled={reverting}>
                  {reverting ? PKG_REVERTING : PKG_REVERT_PRIMARY}
                </Button>
              ) : null}
              <Button
                variant={updateHasSnapshot(update) ? 'secondary' : 'primary'}
                onClick={() => navigate('/security?tab=packages')}
              >
                {PKG_RETRY_UPDATE}
              </Button>
            </>
          ) : cancelled ? (
            <Button variant="primary" onClick={() => navigate('/security?tab=packages')}>
              {PKG_RETRY_UPDATE}
            </Button>
          ) : (
            <Button variant="secondary" onClick={() => navigate('/security?tab=packages')}>
              {PKG_BACK_TO_INVENTORY}
            </Button>
          )}
        </div>

        {unverified ? (
          aiConnected ? (
            <div className={styles.consentActions} data-testid="pkg-ai-fix">
              <Button variant="secondary" onClick={startFix} disabled={fixBusy}>
                {fixPreparing ? PKG_FIX_PREPARING : PKG_AI_FIX}
              </Button>
              {fixPreparing ? (
                <p role="status" className={styles.statusNote} data-testid="pkg-fix-preparing">
                  {PKG_FIX_PREPARING}
                </p>
              ) : null}
            </div>
          ) : (
            <div className={styles.guidancePanel} data-testid="pkg-ai-invite">
              <p className={styles.small}>{PKG_AI_INVITE_NOTE}</p>
              <AiKeyLink />
            </div>
          )
        ) : null}

        {activeFix ? (
          <div className={styles.consentActions} data-testid="pkg-fix-actions">
            <Button
              variant="secondary"
              onClick={() => void revertFixOnly()}
              disabled={revertingFix || reverting}
            >
              {revertingFix ? PKG_FIX_REVERTING_FIX : PKG_FIX_REVERT_FIX}
            </Button>
            <Button variant="secondary" onClick={() => void revertUpdate()} disabled={revertingFix || reverting}>
              {reverting ? PKG_FIX_REVERTING_UPDATE : PKG_FIX_REVERT_UPDATE}
            </Button>
          </div>
        ) : null}
      </section>

      <section className={styles.card} aria-labelledby="pkg-steps-heading">
        <h2 id="pkg-steps-heading" className={styles.cardTitle}>
          {PKG_STEPS_LABEL}
        </h2>
        <ol className={styles.pkgStepList} aria-label={PKG_STEPS_LABEL} data-testid="pkg-steps">
          {update.steps.map((step, index) => (
            <li
              key={`${step.step}-${index}`}
              className={step.status === 'running' ? styles.flowStepCurrent : styles.pkgStep}
              aria-current={step.status === 'running' ? 'step' : undefined}
              data-status={step.status}
              data-testid="pkg-step"
            >
              <span aria-hidden="true">{packageStepStatusIcon(step.status)}</span>{' '}
              {step.label} — {step.statusLabel}
              {step.message ? <span className={styles.small}> • {step.message}</span> : null}
            </li>
          ))}
        </ol>
        <div
          role="progressbar"
          aria-label={PKG_PROGRESS_LABEL}
          aria-valuemin={0}
          aria-valuemax={totalSteps}
          aria-valuenow={finishedSteps}
          aria-valuetext={PKG_PROGRESS_TEXT(finishedSteps, totalSteps)}
          className={styles.progressTrack}
          data-testid="pkg-progress"
        >
          <div className={styles.progressFill} style={{ width: `${progressPercent}%` }} />
        </div>
        <p className={styles.small} data-testid="pkg-progress-text">
          {PKG_PROGRESS_TEXT(finishedSteps, totalSteps)}
        </p>
      </section>

      {update.items.length > 0 ? (
        <section className={styles.card} aria-labelledby="pkg-update-items-heading">
          <h2 id="pkg-update-items-heading" className={styles.cardTitle}>
            {PKG_UPDATED_PACKAGES_HEADING}
          </h2>
          <ul
            className={styles.pkgApprovalList}
            aria-label={PKG_UPDATED_PACKAGES_HEADING}
            data-testid="pkg-update-items"
          >
            {update.items.map((item) => (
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
      ) : null}

      {update.files.length > 0 ? (
        <section className={styles.card} aria-labelledby="pkg-files-heading">
          <h2 id="pkg-files-heading" className={styles.cardTitle}>
            {PKG_FILES_HEADING}
          </h2>
          <ul
            className={styles.pkgApprovalList}
            aria-label={PKG_FILES_HEADING}
            data-testid="pkg-files"
          >
            {update.files.map((file) => (
              <li key={file.path} className={styles.pkgApprovalRow}>
                <code className={styles.inlineCode}>{file.path}</code>{' '}
                <span className={styles.small}>{file.changeLabel}</span>
                {file.beforeShaShort || file.afterShaShort ? (
                  <span className={styles.small}>
                    {' '}
                    • {PKG_HASH_BEFORE}: <code>{file.beforeShaShort ?? '—'}</code> •{' '}
                    {PKG_HASH_AFTER}: <code>{file.afterShaShort ?? '—'}</code>
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {update.testSummary ? (
        <section className={styles.card} aria-labelledby="pkg-tests-heading">
          <h2 id="pkg-tests-heading" className={styles.cardTitle}>
            {PKG_TESTS_HEADING}
          </h2>
          <p className={styles.testSummaryLine} data-testid="pkg-test-summary">
            {formatTestSummary(update.testSummary)}
          </p>
          {update.testSummary.skipped > 0 ? (
            <p className={styles.testSummaryNote} data-testid="pkg-test-skipped-note">
              {PKG_SKIPPED_NOTE}
            </p>
          ) : null}
        </section>
      ) : null}

      {update.diffFiles.length > 0 ? (
        <section className={styles.card} aria-labelledby="pkg-diff-heading">
          <h2 id="pkg-diff-heading" className={styles.cardTitle}>
            {PKG_DIFF_HEADING}
          </h2>
          <div data-testid="pkg-diff">
            <DiffViewer files={update.diffFiles} />
          </div>
        </section>
      ) : null}

      <PackageUpdateFixFlow updateId={update.id} />
    </div>
  );
}
