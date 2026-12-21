/**
 * E-15 — Pasif tarama çalışıyor.
 * Stepper (ol) with per-step text status, percent progressbar, polite live
 * region that announces step changes only (never percent ticks), and
 * [İptal et] -> "Tarama iptal edildi. Kısmi sonuç kaydedilmedi."
 *
 * BE runs scan.start synchronously and streams `evt.scan.updated` running +
 * progress frames (step 1..6 of 6) while the request is in flight; the store
 * adopts the scan id from the first event. A failed scan (event + rejected
 * scan.start) renders the error with [Yeniden tara].
 */
import { useEffect, useState } from 'react';
import { Navigate, useNavigate } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import { errorMessage } from '../../ipc/adapters';
import { userMessageForError } from '../../ipc/errors';
import { useIpc } from '../../app/ipcContext';
import { useStartScan } from '../../app/queries';
import { useOffline } from '../../app/useOffline';
import { deriveScanProgress } from '../../domain/scanProgress';
import { SCAN_CANCELLED_NOTICE, useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import { rulePackLine, rulePackViews } from '../../ipc/adapters';
import styles from '../screens.module.css';

export function ScanRunningScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const offline = useOffline();
  const activeScan = useAppStore((s) => s.activeScan);
  const setScanNotice = useAppStore((s) => s.setScanNotice);
  const markCancelling = useAppStore((s) => s.markCancelling);
  const { start } = useStartScan();
  const [cancelError, setCancelError] = useState<string | null>(null);

  const status = activeScan?.status ?? null;

  useEffect(() => {
    if (status === 'completed') {
      navigate('/security/summary', { replace: true });
    } else if (status === 'cancelled') {
      setScanNotice(SCAN_CANCELLED_NOTICE);
      navigate('/security', { replace: true });
    }
  }, [status, navigate, setScanNotice]);

  if (!activeScan) {
    return <Navigate to="/security" replace />;
  }

  if (activeScan.status === 'failed') {
    const mapped = userMessageForError({ code: activeScan.errorCode ?? 'INTERNAL_ERROR' });
    return (
      <div className={styles.page}>
        <ScreenTitle>Tarama tamamlanamadı</ScreenTitle>
        <ErrorBox
          message={`${mapped} Kısmi sonuç raporlanmadı.`}
          actionLabel="Yeniden tara"
          onAction={() => void start()}
        />
      </div>
    );
  }

  const view = deriveScanProgress({
    step: activeScan.step,
    current: activeScan.current,
    total: activeScan.total,
    status: activeScan.status,
  });
  const rulePacks = rulePackLine(rulePackViews(shell.kb));

  async function handleCancel() {
    const scan = useAppStore.getState().activeScan;
    if (!scan) return;
    setCancelError(null);
    markCancelling(true);
    try {
      if (scan.scanId) {
        await client.request('scan.cancel', { scan_id: scan.scanId });
      } else {
        // No scan id yet (start event not received): stop every running job in one call.
        await client.request('runtime.stopAll', {});
      }
    } catch (error) {
      markCancelling(false);
      setCancelError(errorMessage(error));
    }
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>Tarama sürüyor</ScreenTitle>

      <section className={styles.card} aria-labelledby="progress-title">
        <h2 id="progress-title" className={styles.cardTitle}>
          Pasif tarama
        </h2>
        <div className={styles.stackSm}>
          <div
            role="progressbar"
            aria-label="Tarama ilerlemesi"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={view.percent}
            aria-valuetext={`%${view.percent} — ${view.current}/${view.total}`}
            className={styles.progressTrack}
          >
            <div className={styles.progressFill} style={{ width: `${view.percent}%` }} />
          </div>
          <p className={styles.progressText}>
            %{view.percent} • {view.current}/{view.total}
          </p>
          <p role="status" className={styles.liveStep} data-testid="scan-step-announcement">
            {view.announcement}
          </p>
        </div>
      </section>

      <section className={styles.card} aria-labelledby="steps-title">
        <h2 id="steps-title" className={styles.cardTitle}>
          Adımlar
        </h2>
        <ol className={styles.steps} aria-label="Tarama adımları">
          {view.steps.map((step, index) => (
            <li
              key={step.key}
              aria-current={step.status === 'active' ? 'step' : undefined}
              className={cx(
                styles.stepItem,
                step.status === 'done' && styles.stepDone,
                step.status === 'active' && styles.stepActive,
                step.status === 'pending' && styles.stepPending,
              )}
            >
              <span className={styles.stepIndex} aria-hidden="true">
                {index + 1}
              </span>
              <span className={styles.stepTitle}>{step.title}</span>
              <span className={styles.stepStatus}>{step.statusLabel}</span>
            </li>
          ))}
        </ol>
      </section>

      <p className={styles.muted}>
        Bilgi tabanı {shell.kb.active_version} • {rulePacks}
      </p>
      {offline ? (
        <p className={styles.muted}>
          Çevrimdışı: son kayıtlı bilgi tabanı ({shell.kb.active_version}) kullanılıyor
        </p>
      ) : null}

      {cancelError ? (
        <ErrorBox
          message={cancelError}
          actionLabel="Yeniden dene"
          onAction={() => void handleCancel()}
        />
      ) : null}

      <div className={styles.consentActions}>
        <Button
          variant="danger"
          onClick={() => void handleCancel()}
          disabled={activeScan.cancelling}
        >
          {activeScan.cancelling ? 'İptal ediliyor…' : 'İptal et'}
        </Button>
      </div>
    </div>
  );
}
