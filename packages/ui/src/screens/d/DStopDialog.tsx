/**
 * E-47 - stop confirmation and the stored-records decision (UX F8 / G11).
 *
 * Step 1 (`confirm-stop`): while D is enabled `[Durdur]` opens a short
 * confirmation; `[Durdur]` calls `d.stop()`. The monitoring period closes and
 * stops recording before the records question is asked.
 * Step 2 (`records-choice`): the closed period (`pending_stop_period`) asks
 * "Saklanan N olay kaydı ne yapılsın?" - `Koru` (default) or `Sil`.
 * `Sil` needs the second confirmation ("... kalıcı olarak silinecek; bu işlem
 * geri alınamaz.") before `d.resolveStopChoice({period_id, action})`.
 * `[Sonra sor]` closes the dialog; the screen keeps a pending-decision banner.
 *
 * Errors: `D_STOP_NOT_PENDING`, `D_SERVICE_UNAVAILABLE`, `D_NOT_ACTIVATED`.
 */
import { useEffect, useState } from 'react';
import type {
  DMonitoringPeriod,
  DResolveStopChoiceResult,
  DStopChoiceAction,
  DStopResult,
  Transport,
} from '../../ipc/contract';
import { createDApi, dErrorCode, dErrorMessage } from './dApi';
import {
  D_CANCEL,
  D_CLOSE,
  D_REFRESH_STATUS,
  D_STOP_APPLY,
  D_STOP_APPLY_BUSY,
  D_STOP_BUSY,
  D_STOP_CHOICE_ERROR_TITLE,
  D_STOP_CHOICE_TITLE,
  D_STOP_CONFIRM_BODY,
  D_STOP_DELETE,
  D_STOP_DELETE_CONFIRM_TITLE,
  D_STOP_DELETE_DESC,
  D_STOP_DIALOG_EYEBROW,
  D_STOP_ERROR_TITLE,
  D_STOP_KEEP,
  D_STOP_KEEP_DESC,
  D_STOP_LATER,
  D_STOP_TITLE,
  D_STOPPED_HEADLINE,
  D_STOP_BUTTON,
  dStopChoiceQuestion,
  dStopDeleteConfirm,
} from './dCopy';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from './d.module.css';

export interface DStopDialogProps {
  transport: Transport;
  initialMode: 'confirm-stop' | 'records-choice';
  /** Closed period awaiting a keep/delete decision (`initialMode='records-choice'`). */
  pendingPeriod?: DMonitoringPeriod | null;
  /** Refetch `d.status` after the stop / the decision. */
  onStatusChanged: () => void;
  /** Called with the `d.stop` result (period id and event count) before the records question. */
  onStopped?: (result: DStopResult) => void;
  onResolved?: (result: DResolveStopChoiceResult) => void;
  onClose: () => void;
}

interface StopError {
  title: string;
  message: string;
  code: string;
}

export function DStopDialog({
  transport,
  initialMode,
  pendingPeriod = null,
  onStatusChanged,
  onStopped,
  onResolved,
  onClose,
}: DStopDialogProps) {
  const [api] = useState(() => createDApi(transport));
  const [mode, setMode] = useState<'confirm-stop' | 'records-choice'>(initialMode);
  const [period, setPeriod] = useState<{ id: string; eventCount: number } | null>(() =>
    initialMode === 'records-choice' && pendingPeriod
      ? { id: pendingPeriod.id, eventCount: pendingPeriod.event_count }
      : null,
  );
  const [choice, setChoice] = useState<DStopChoiceAction>('keep');
  const [stopping, setStopping] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<StopError | null>(null);
  const busy = stopping || applying;
  const count = period?.eventCount ?? pendingPeriod?.event_count ?? 0;

  useEffect(() => {
    if (mode === 'records-choice' && !period && pendingPeriod) {
      setPeriod({ id: pendingPeriod.id, eventCount: pendingPeriod.event_count });
    }
  }, [mode, period, pendingPeriod]);

  async function handleStop() {
    if (stopping) return;
    setStopping(true);
    setError(null);
    try {
      const result = await api.stop();
      onStopped?.(result);
      onStatusChanged();
      if (result.records_action === 'pending') {
        setPeriod({ id: result.period_id, eventCount: result.event_count });
        setChoice('keep');
        setMode('records-choice');
      } else {
        onClose();
      }
    } catch (caught) {
      setError({
        title: D_STOP_ERROR_TITLE,
        message: dErrorMessage(caught),
        code: dErrorCode(caught),
      });
    } finally {
      setStopping(false);
    }
  }

  async function handleResolve() {
    if (applying) return;
    if (!period) {
      setError({
        title: D_STOP_CHOICE_ERROR_TITLE,
        message: dErrorMessage('D_STOP_NOT_PENDING'),
        code: 'D_STOP_NOT_PENDING',
      });
      return;
    }
    setApplying(true);
    setError(null);
    try {
      const result = await api.resolveStopChoice({ period_id: period.id, action: choice });
      onStatusChanged();
      onResolved?.(result);
      onClose();
    } catch (caught) {
      setError({
        title: D_STOP_CHOICE_ERROR_TITLE,
        message: dErrorMessage(caught),
        code: dErrorCode(caught),
      });
      setApplying(false);
    }
  }

  function handleDismiss() {
    if (busy) return;
    onClose();
  }

  if (mode === 'confirm-stop') {
    const notActivated = error?.code === 'D_NOT_ACTIVATED';
    return (
      <ModalDialog
        title={D_STOP_TITLE}
        eyebrow={D_STOP_DIALOG_EYEBROW}
        onClose={handleDismiss}
        dismissable={!busy}
        footer={
          <>
            <Button variant="secondary" onClick={onClose} disabled={busy}>
              {error ? D_CLOSE : D_CANCEL}
            </Button>
            <Button
              variant="primary"
              onClick={() => void handleStop()}
              disabled={busy || notActivated}
            >
              {stopping ? D_STOP_BUSY : D_STOP_BUTTON}
            </Button>
          </>
        }
      >
        <div className={styles.dStackSm}>
          <p>{D_STOP_CONFIRM_BODY}</p>
          {error ? (
            <ErrorBox
              title={error.title}
              message={error.message}
              actionLabel={notActivated ? D_REFRESH_STATUS : undefined}
              onAction={
                notActivated
                  ? () => {
                      onStatusChanged();
                      onClose();
                    }
                  : undefined
              }
            />
          ) : null}
        </div>
      </ModalDialog>
    );
  }

  const deleting = choice === 'delete';
  return (
    <ModalDialog
      title={D_STOP_CHOICE_TITLE}
      eyebrow={D_STOP_DIALOG_EYEBROW}
      onClose={handleDismiss}
      dismissable={!busy}
      footer={
        deleting ? (
          <>
            <Button
              variant="secondary"
              onClick={() => {
                setChoice('keep');
                setError(null);
              }}
              disabled={busy}
            >
              {D_CANCEL}
            </Button>
            <Button variant="danger" onClick={() => void handleResolve()} disabled={busy}>
              {applying ? D_STOP_APPLY_BUSY : D_STOP_DELETE}
            </Button>
          </>
        ) : (
          <>
            <Button variant="secondary" onClick={onClose} disabled={busy}>
              {D_STOP_LATER}
            </Button>
            <Button
              variant="primary"
              onClick={() => void handleResolve()}
              disabled={busy || period === null}
            >
              {applying ? D_STOP_APPLY_BUSY : D_STOP_APPLY}
            </Button>
          </>
        )
      }
    >
      <div className={styles.dStackSm}>
        <p role="status">{D_STOPPED_HEADLINE}</p>
        <p className={styles.dStopQuestion}>{dStopChoiceQuestion(count)}</p>
        <fieldset className={styles.dFieldset}>
          <legend className={styles.dLegend}>Kayıtlar</legend>
          <label className={styles.dCheck} htmlFor="d-stop-choice-keep">
            <input
              id="d-stop-choice-keep"
              type="radio"
              name="d-stop-choice"
              value="keep"
              checked={choice === 'keep'}
              onChange={() => {
                setChoice('keep');
                setError(null);
              }}
              disabled={busy}
            />
            <span>
              <strong>{D_STOP_KEEP}</strong> - {D_STOP_KEEP_DESC}
            </span>
          </label>
          <label className={styles.dCheck} htmlFor="d-stop-choice-delete">
            <input
              id="d-stop-choice-delete"
              type="radio"
              name="d-stop-choice"
              value="delete"
              checked={deleting}
              onChange={() => {
                setChoice('delete');
                setError(null);
              }}
              disabled={busy}
            />
            <span>
              <strong>{D_STOP_DELETE}</strong> - {D_STOP_DELETE_DESC}
            </span>
          </label>
        </fieldset>

        {deleting ? (
          <div role="alert" className={styles.dDangerNote}>
            <p className={styles.dDangerTitle}>{D_STOP_DELETE_CONFIRM_TITLE}</p>
            <p>{dStopDeleteConfirm(count)}</p>
          </div>
        ) : null}

        {error ? <ErrorBox title={error.title} message={error.message} /> : null}
      </div>
    </ModalDialog>
  );
}
