/**
 * E-24 — Aktif test çalışıyor (UX F4).
 *
 * Live counters come from `evt.active.progress` / `evt.active.updated` via
 * activeStore; the run detail is fetched with `run.get` so a reload recovers
 * the state. Shows targets, "Gönderilen istek: N / M", rate note, elapsed
 * time, findings count, last request summary, a big [Durdur] (single action,
 * no approval -> `run.stop`) and the keyboard hint. On stop the fixed message
 * "Durduruldu — N istek gönderildi; sonrasında yeni istek gönderilmedi." is
 * carried to E-25; budget exhaustion completes the run and moves to E-25 too.
 */
import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import type { ActiveRunDetail } from '../../ipc/contract';
import { errorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useActiveRunDetail } from '../../app/queries';
import {
  ACTIVE_RESULT_BACK,
  ACTIVE_RUNNING_ELAPSED_LABEL,
  ACTIVE_RUNNING_FINDINGS_LABEL,
  ACTIVE_RUNNING_KEYBOARD_HINT,
  ACTIVE_RUNNING_LAST_REQUEST_LABEL,
  ACTIVE_RUNNING_LOADING,
  ACTIVE_RUNNING_NO_REQUEST_YET,
  ACTIVE_RUNNING_RECOVERING,
  ACTIVE_RUNNING_REQUESTS_LABEL,
  ACTIVE_RUNNING_STOP,
  ACTIVE_RUNNING_STOPPING,
  ACTIVE_RUNNING_TARGETS_LABEL,
  ACTIVE_RUNNING_TITLE,
  activeRateWithinLine,
  activeRequestsLine,
  activeRunElapsedLabel,
  activeStoppedMessage,
  isActiveRunTerminal,
} from '../../domain/activeTest';
import { useActiveStore } from '../../state/activeStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

export function ActiveRunRunningScreen() {
  const { client } = useIpc();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { runId: runIdParam } = useParams();
  const runId = runIdParam ?? '';
  const detailQuery = useActiveRunDetail(runId === '' ? null : runId);
  const storedRun = useActiveStore((s) => s.run);
  const lastRequestSummary = useActiveStore((s) => s.lastRequestSummary);
  const adoptRun = useActiveStore((s) => s.adoptRun);
  const markStopped = useActiveStore((s) => s.markStopped);
  const [stopping, setStopping] = useState(false);
  const [stopError, setStopError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const detail: ActiveRunDetail | undefined = detailQuery.data;
  const run = storedRun && storedRun.id === runId ? storedRun : detail?.run ?? null;

  // Hydrate from `run.get` (page reload recovery) without losing live counters.
  useEffect(() => {
    if (detail) adoptRun(detail.run);
  }, [detail, adoptRun]);

  // Live elapsed clock (only while the run is not terminal).
  const terminal = run ? isActiveRunTerminal(run.status) : false;
  useEffect(() => {
    if (terminal) return;
    const timer = setInterval(() => setNowMs(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [terminal]);

  // Terminal run -> E-25 (the stop notice is kept in the store for E-25).
  useEffect(() => {
    if (!run || !isActiveRunTerminal(run.status)) return;
    navigate(`/security/active/result/${run.id}`, { replace: true });
  }, [run, navigate]);

  async function handleStop() {
    if (stopping || !run || isActiveRunTerminal(run.status)) return;
    setStopping(true);
    setStopError(null);
    // Set the notice before the call so the terminal event cannot race it.
    markStopped(null, activeStoppedMessage(run.requests_sent));
    try {
      const result = await client.request('run.stop', { run_id: run.id });
      if (result.run) {
        adoptRun(result.run);
        if (isActiveRunTerminal(result.run.status)) {
          markStopped(result.run, activeStoppedMessage(result.run.requests_sent));
        } else {
          setStopping(false);
        }
      } else {
        setStopping(false);
      }
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['active-run', run.id] }),
        queryClient.invalidateQueries({ queryKey: ['active-runs'] }),
      ]);
    } catch (error) {
      markStopped(null, null);
      setStopError(errorMessage(error));
      setStopping(false);
    }
  }

  if (!runId) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_RUNNING_TITLE}</ScreenTitle>
        <ErrorBox
          message={errorMessage({ code: 'ACTIVE_RUN_NOT_FOUND' })}
          actionLabel={ACTIVE_RESULT_BACK}
          onAction={() => navigate('/security?tab=active')}
        />
      </div>
    );
  }

  if (!run) {
    if (detailQuery.isError) {
      const notFound =
        typeof detailQuery.error === 'object' &&
        detailQuery.error !== null &&
        (detailQuery.error as { code?: unknown }).code === 'ACTIVE_RUN_NOT_FOUND';
      return (
        <div className={styles.page}>
          <ScreenTitle>{ACTIVE_RUNNING_TITLE}</ScreenTitle>
          <ErrorBox
            message={errorMessage(detailQuery.error)}
            actionLabel={notFound ? ACTIVE_RESULT_BACK : 'Yeniden dene'}
            onAction={() => {
              if (notFound) navigate('/security?tab=active');
              else void detailQuery.refetch();
            }}
          />
        </div>
      );
    }
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_RUNNING_TITLE}</ScreenTitle>
        <p role="status">{detailQuery.isPending ? ACTIVE_RUNNING_LOADING : ACTIVE_RUNNING_RECOVERING}</p>
      </div>
    );
  }

  const sent = run.requests_sent;
  const budget = run.budget_requests;
  const percent = budget > 0 ? Math.min(100, Math.round((sent / budget) * 100)) : 0;
  const targets = detail?.authorization.targets ?? [];
  const lastSummary =
    lastRequestSummary ?? detail?.run.last_request_summary ?? run.last_request_summary ?? null;

  return (
    <div className={styles.page}>
      <ScreenTitle>{ACTIVE_RUNNING_TITLE}</ScreenTitle>

      <section className={styles.card} aria-labelledby="active-running-live-title">
        <h2 id="active-running-live-title" className={styles.cardTitle}>
          Canlı durum
        </h2>

        <div className={styles.stackSm}>
          <h3 className={styles.subTitle}>{ACTIVE_RUNNING_TARGETS_LABEL}</h3>
          <ul className={styles.activeTargetViewList} aria-label={ACTIVE_RUNNING_TARGETS_LABEL}>
            {targets.map((target) => (
              <li key={`${target.origin}${target.path_prefix}`} className={styles.activeTargetViewRow}>
                <code className={styles.inlineCode}>{target.origin}</code>
                <span className={styles.small}>yol öneki: {target.path_prefix || '/'}</span>
              </li>
            ))}
          </ul>
        </div>

        <div
          role="progressbar"
          aria-label="Aktif test istek ilerlemesi"
          aria-valuemin={0}
          aria-valuemax={budget}
          aria-valuenow={sent}
          aria-valuetext={activeRequestsLine(sent, budget)}
          className={styles.progressTrack}
        >
          <div className={styles.progressFill} style={{ width: `${percent}%` }} aria-hidden="true" />
        </div>

        <p role="status" className={styles.activeCounter} data-testid="active-requests-line">
          {ACTIVE_RUNNING_REQUESTS_LABEL}: {sent} / {budget}
        </p>
        <p className={styles.small}>{activeRateWithinLine(run.rate_limit_per_sec)}</p>
        <p className={styles.small}>
          {ACTIVE_RUNNING_ELAPSED_LABEL}: {activeRunElapsedLabel(run, nowMs)}
        </p>
        <p className={styles.small}>
          {ACTIVE_RUNNING_FINDINGS_LABEL}: {run.findings_count}
        </p>

        <div className={styles.stackSm}>
          <p className={styles.detailSubLabel}>{ACTIVE_RUNNING_LAST_REQUEST_LABEL}</p>
          <p className={styles.activeLastRequest}>
            {lastSummary ?? ACTIVE_RUNNING_NO_REQUEST_YET}
          </p>
        </div>
      </section>

      {stopError ? <ErrorBox message={stopError} /> : null}

      <div className={styles.activeStopArea}>
        <Button
          variant="danger"
          className={styles.activeStopButton}
          onClick={() => void handleStop()}
          disabled={stopping}
          aria-keyshortcuts="Control+Shift+X Meta+Shift+X"
          data-testid="active-stop-button"
        >
          {stopping ? ACTIVE_RUNNING_STOPPING : ACTIVE_RUNNING_STOP}
        </Button>
        <p className={styles.small}>{ACTIVE_RUNNING_KEYBOARD_HINT}</p>
      </div>
    </div>
  );
}
