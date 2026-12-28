/**
 * E-39 — PR result and CI status (#22; UX F7-5 / G10), deep-linkable at
 * `/git/prs/:prId`. The record comes from `git.prs.list` (`PullRequestRecord`
 * with the last known CI status).
 *
 * CI polling: `git.pr.refreshCi({pr_id})` runs every 15 s while the PR screen
 * is visible, 30 s after 2 minutes and 60 s after 5 minutes; it stops on a
 * terminal status (`passed` / `failed`), while the document is hidden
 * (visibilitychange) and on unmount (timer cleaned). `evt.ci.updated` and
 * `evt.git.updated` invalidate the shared PR list query.
 *
 * When CI cannot be fetched (`last_ci_summary.overall === 'unknown'` or the
 * refresh call fails) the last known status stays visible and an explicit
 * error line is shown: "CI durumu alınamadı: <neden>; son bilinen durum korunuyor."
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate, useParams } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import { gitErrorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useGitPrs } from '../../app/queries';
import {
  PR_BACK_TO_GIT,
  PR_CHECKS_HEADING,
  PR_FAILED_STEP_BUTTON,
  PR_LAST_CHECKED_PREFIX,
  PR_LOADING,
  PR_NEW_PR,
  PR_NOT_FOUND,
  PR_OPEN_GITHUB,
  PR_REFRESHING_CI,
  PR_REFRESH_CI,
  PR_STATE_EYEBROW,
  ciCheckConclusionLabel,
  ciFailedStepLine,
  ciPollIntervalMs,
  ciStatusAnnouncement,
  ciStatusLabel,
  ciUnknownErrorLine,
  isCiTerminal,
} from '../../domain/git';
import { formatClock } from '../../domain/format';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';

export function PrResultScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { prId = '' } = useParams();
  const workspaceId = shell.activeWorkspace?.id ?? null;
  const prsQuery = useGitPrs(workspaceId);
  const pr = prsQuery.data?.find((item) => item.id === prId) ?? null;
  const hasPr = pr !== null;
  const ciStatus = pr?.ciStatus ?? null;
  const terminal = ciStatus !== null && isCiTerminal(ciStatus);

  const [refreshing, setRefreshing] = useState(false);
  const [refreshError, setRefreshError] = useState<string | null>(null);
  const [showFailedDetails, setShowFailedDetails] = useState(false);
  const [announcement, setAnnouncement] = useState<string | null>(null);
  const watchStartRef = useRef<number | null>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const prevStatusRef = useRef<string | null>(null);

  const refreshCi = useCallback(
    async (manual: boolean): Promise<void> => {
      if (prId === '' || workspaceId === null) return;
      if (manual) setRefreshing(true);
      try {
        await client.request('git.pr.refreshCi', { pr_id: prId });
        setRefreshError(null);
        await queryClient.invalidateQueries({ queryKey: ['git-prs', workspaceId] });
      } catch (error) {
        // Keep the last known status: only the error line changes.
        setRefreshError(gitErrorMessage(error));
      } finally {
        if (manual) setRefreshing(false);
      }
    },
    [client, prId, queryClient, workspaceId],
  );

  // Watch window start is per PR id; unmount clears any pending timer.
  useEffect(() => {
    watchStartRef.current = Date.now();
    prevStatusRef.current = null;
    setRefreshError(null);
    setShowFailedDetails(false);
    setAnnouncement(null);
    return () => {
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, [prId]);

  // Scheduled CI polling while the PR is visible and CI is not terminal.
  useEffect(() => {
    if (prId === '' || !hasPr || terminal) return;
    let cancelled = false;
    watchStartRef.current = watchStartRef.current ?? Date.now();
    const scheduleNext = (): void => {
      if (cancelled) return;
      const elapsed = Date.now() - (watchStartRef.current ?? Date.now());
      const delay = ciPollIntervalMs(elapsed);
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        if (cancelled) return;
        if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
          scheduleNext();
          return;
        }
        void (async () => {
          await refreshCi(false);
          if (!cancelled) scheduleNext();
        })();
      }, delay);
    };
    const onVisibility = (): void => {
      if (cancelled) return;
      if (document.visibilityState === 'hidden') {
        if (timerRef.current !== null) {
          clearTimeout(timerRef.current);
          timerRef.current = null;
        }
      } else if (timerRef.current === null) {
        scheduleNext();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    if (typeof document === 'undefined' || document.visibilityState !== 'hidden') scheduleNext();
    return () => {
      cancelled = true;
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [hasPr, prId, refreshCi, terminal]);

  // Polite live-region announcement on CI status changes (UX G10).
  useEffect(() => {
    if (!pr) return;
    const previous = prevStatusRef.current;
    if (previous !== null && previous !== pr.ciStatus) {
      setAnnouncement(ciStatusAnnouncement(pr.ciStatus));
    }
    prevStatusRef.current = pr.ciStatus;
  }, [pr?.ciStatus, hasPr]);

  const failedLine = pr ? ciFailedStepLine(pr.ciSummary) : null;
  // The latest refresh error wins over a previously stored unknown summary.
  const errorText = refreshError ?? pr?.ciError ?? null;
  const checks = pr?.ciSummary?.checks ?? [];
  const passedLine =
    pr && pr.ciStatus === 'passed' && checks.length > 0
      ? `CI geçti — ${checks.length}/${checks.length} adım`
      : null;

  return (
    <div className={styles.page}>
      <ScreenTitle>{pr ? `PR #${pr.number}` : 'PR'}</ScreenTitle>
      <p className={styles.eyebrow}>{PR_STATE_EYEBROW}</p>

      <p role="status" aria-live="polite" className="sr-only" data-testid="ci-announcer">
        {announcement ?? ''}
      </p>

      {prsQuery.isPending ? (
        <p role="status">{PR_LOADING}</p>
      ) : prsQuery.isError ? (
        <div className={styles.stackSm}>
          <ErrorBox message={gitErrorMessage(prsQuery.error)} />
          <div className={styles.consentActions}>
            <Button variant="secondary" onClick={() => void prsQuery.refetch()}>
              Yeniden dene
            </Button>
            <Button variant="link" onClick={() => navigate('/git')}>
              {PR_BACK_TO_GIT}
            </Button>
          </div>
        </div>
      ) : !pr ? (
        <div className={styles.stackSm}>
          <ErrorBox message={PR_NOT_FOUND} />
          <div className={styles.consentActions}>
            <Button variant="primary" onClick={() => navigate('/git')}>
              {PR_BACK_TO_GIT}
            </Button>
          </div>
        </div>
      ) : (
        <div className={styles.stack}>
          <section className={styles.card} aria-labelledby="pr-summary-heading">
            <h2 id="pr-summary-heading" className={styles.cardTitle}>
              {pr.title}
            </h2>
            <dl className={styles.gitParamList}>
              <div className={styles.gitParamRow}>
                <dt>PR</dt>
                <dd>
                  <code className={styles.inlineCode}>#{pr.number}</code> — {pr.url.replace(/^https?:\/\//, '')}
                </dd>
              </div>
              <div className={styles.gitParamRow}>
                <dt>Kaynak dal → hedef dal</dt>
                <dd>
                  <code className={styles.inlineCode}>{pr.headBranch}</code> →{' '}
                  <code className={styles.inlineCode}>{pr.baseBranch}</code>
                </dd>
              </div>
              <div className={styles.gitParamRow}>
                <dt>Durum</dt>
                <dd>{pr.state === 'open' ? 'Açık' : pr.state === 'merged' ? 'Birleştirildi' : 'Kapatıldı'}</dd>
              </div>
            </dl>
            <div className={styles.consentActions}>
              <a
                href={pr.url}
                target="_blank"
                rel="noreferrer"
                className={styles.gitExternalLink}
                data-testid="pr-open-github"
              >
                {PR_OPEN_GITHUB}
              </a>
            </div>
          </section>

          <section className={styles.card} aria-labelledby="pr-ci-heading">
            <div className={styles.gitSectionHead}>
              <h2 id="pr-ci-heading" className={styles.cardTitle}>
                CI durumu
              </h2>
              <span
                className={cx(
                  styles.gitChip,
                  pr.ciStatus === 'failed' ? styles.gitChipWarn : undefined,
                )}
                data-testid="ci-status-chip"
              >
                {ciStatusLabel(pr.ciStatus)}
              </span>
            </div>
            {pr.ciCheckedAt ? (
              <p className={styles.small} data-testid="ci-last-checked">
                {PR_LAST_CHECKED_PREFIX} {formatClock(pr.ciCheckedAt)}
              </p>
            ) : null}

            {failedLine ? (
              <div className={styles.stackSm}>
                <p className={styles.summaryHeadline} data-testid="ci-failed-line">
                  {failedLine}
                </p>
                {pr.ciFailedStepUrl ? (
                  <p>
                    <a
                      href={pr.ciFailedStepUrl}
                      target="_blank"
                      rel="noreferrer"
                      className={styles.gitExternalLink}
                      data-testid="ci-failed-link"
                    >
                      Başarısız adım bağlantısı
                    </a>
                  </p>
                ) : null}
              </div>
            ) : null}

            {passedLine ? (
              <p className={styles.summaryHeadline} data-testid="ci-passed-line">
                {passedLine}
              </p>
            ) : null}

            {errorText ? (
              <p className={styles.gitErrorText} role="status" data-testid="ci-error-line">
                {ciUnknownErrorLine(errorText)}
              </p>
            ) : null}

            <div className={styles.consentActions}>
              <Button
                variant="secondary"
                onClick={() => void refreshCi(true)}
                disabled={refreshing}
              >
                {refreshing ? PR_REFRESHING_CI : PR_REFRESH_CI}
              </Button>
              {pr.ciStatus === 'failed' ? (
                <Button
                  variant="secondary"
                  aria-expanded={showFailedDetails}
                  aria-controls="ci-failed-details"
                  onClick={() => setShowFailedDetails((value) => !value)}
                >
                  {showFailedDetails ? PR_CHECKS_HEADING : PR_FAILED_STEP_BUTTON}
                </Button>
              ) : null}
            </div>

            {pr.ciStatus === 'failed' && showFailedDetails ? (
              <section
                id="ci-failed-details"
                className={styles.gitCiDetails}
                aria-labelledby="ci-checks-heading"
              >
                <h3 id="ci-checks-heading" className={styles.subTitle}>
                  {PR_CHECKS_HEADING}
                </h3>
                {failedLine ? <p className={styles.small}>{failedLine}</p> : null}
                <ul className={styles.gitCheckList} data-testid="ci-checks">
                  {checks.map((check) => (
                    <li key={check.name} className={styles.gitCheckRow}>
                      <span>{check.name}</span>
                      <span className={styles.small}>{ciCheckConclusionLabel(check.conclusion)}</span>
                      {check.url ? (
                        <a
                          href={check.url}
                          target="_blank"
                          rel="noreferrer"
                          className={styles.gitExternalLink}
                        >
                          Bağlantı
                        </a>
                      ) : null}
                    </li>
                  ))}
                </ul>
              </section>
            ) : null}
          </section>

          <div className={styles.consentActions}>
            <Button variant="secondary" onClick={() => navigate('/git', { state: { openPr: true } })}>
              {PR_NEW_PR}
            </Button>
            <Button variant="link" onClick={() => navigate('/git')}>
              {PR_BACK_TO_GIT}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
