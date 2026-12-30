/**
 * E-08 — Ayarlar → Bilgi tabanı ve kural paketleri (ticket #05).
 *
 * Shows the current KB snapshot (version, source, last successful update),
 * rule pack versions with rule counts, the `auto_update_kb` toggle
 * (`settings.get`/`settings.set`), [Şimdi güncelle] (`kb.updateNow`, staged
 * "updating" state + success notice + persistent error with retry),
 * [Denetle] (`kb.checkNow`), the update history (`kb.history`) and the
 * single-direction / verified-source notes.
 *
 * Offline (UI-side `navigator.onLine`): "Çevrimdışısınız; güncelleme denenmedi."
 * and the update actions are disabled with that visible reason.
 */
import { useState } from 'react';
import { useIpc } from '../../app/ipcContext';
import { useOffline } from '../../app/useOffline';
import {
  useKbHistory,
  useKbStatus,
  useKbUpdateNow,
  useSetAutoUpdateKb,
} from '../../app/queries';
import { formatDate, formatDateTime } from '../../domain/format';
import {
  KB_OFFLINE_UPDATE_MESSAGE,
  KB_RULEPACK_VERIFY_NOTE,
  KB_SINGLE_DIRECTION_NOTE,
  buildKbCardModel,
  errorMessage,
  kbLastGoodLine,
  kbLastSuccessLine,
  kbRulePackListLine,
  kbRunVersionLabel,
  kbUpdateRunKindLabel,
  kbUpdateRunStatusLabel,
  toKbCheckOutcome,
  type KbCardState,
  type KbUpdateRunView,
  type ShellData,
} from '../../ipc/adapters';
import { userMessageForError } from '../../ipc/errors';
import { useKbStore } from '../../state/kbStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

/** #38 UX-21: short top status line; the detailed version facts live once in the definition list. */
function kbStatusShortLabel(state: KbCardState): string {
  switch (state) {
    case 'ok':
      return 'Güncel';
    case 'bundled_seed':
      return 'Gömülü başlangıç sürümü';
    case 'updating':
      return 'Güncelleniyor…';
    case 'error':
      return 'Güncelleme başarısız';
    case 'offline':
      return 'Çevrimdışı';
  }
}

function historyLine(run: KbUpdateRunView): string {
  return `${formatDateTime(run.finishedAt ?? run.startedAt)} • ${kbUpdateRunKindLabel(run.kind)} • ${kbRunVersionLabel(
    run.kind,
    run.fromVersion,
  )} → ${kbRunVersionLabel(run.kind, run.toVersion)} • ${kbUpdateRunStatusLabel(run.status)}`;
}

export function SettingsKbScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const offline = useOffline();
  const kbStatusQuery = useKbStatus();
  const historyQuery = useKbHistory(10);
  const { run: runUpdate } = useKbUpdateNow();
  const setAutoUpdate = useSetAutoUpdateKb();

  const phase = useKbStore((s) => s.phase);
  const runtimeErrorCode = useKbStore((s) => s.errorCode);

  const kb = kbStatusQuery.data ?? shell.kb;
  const history = historyQuery.data ?? [];

  const [notice, setNotice] = useState<string | null>(null);
  const [checkBusy, setCheckBusy] = useState(false);
  const [checkState, setCheckState] = useState<{ kind: 'info' | 'error'; message: string } | null>(
    null,
  );
  const [togglePending, setTogglePending] = useState(false);
  const [toggleNotice, setToggleNotice] = useState<string | null>(null);
  const [toggleError, setToggleError] = useState<string | null>(null);

  const updating = phase === 'updating';
  const failureCode = phase === 'failed' || phase === 'offline' ? runtimeErrorCode : null;
  const showOfflineNotice = offline || failureCode === 'OFFLINE' || (phase === 'offline' && failureCode === null);
  const updateErrorCode =
    failureCode !== null && failureCode !== 'OFFLINE' ? failureCode : null;
  const updateErrorMessage = updateErrorCode ? userMessageForError({ code: updateErrorCode }) : null;

  const card = buildKbCardModel(kb, { phase, errorCode: runtimeErrorCode }, offline);
  const lastSuccess = kbLastSuccessLine(kb);
  const autoUpdate = shell.settings.auto_update_kb !== false;

  async function handleToggle(next: boolean) {
    setToggleError(null);
    setToggleNotice(null);
    setTogglePending(true);
    try {
      await setAutoUpdate.mutateAsync(next);
      setToggleNotice(next ? 'Otomatik güncelleme açık.' : 'Otomatik güncelleme kapalı.');
    } catch (error) {
      setToggleError(errorMessage(error));
    } finally {
      setTogglePending(false);
    }
  }

  async function handleUpdate() {
    if (offline) return;
    setNotice(null);
    setCheckState(null);
    const outcome = await runUpdate();
    if (!outcome) return;
    if (outcome.status === 'succeeded') {
      setNotice(`Bilgi tabanı güncellendi: ${outcome.activeVersion ?? kb.active_version}`);
    } else if (outcome.status === 'no_update') {
      setNotice(`Bilgi tabanı güncel: ${outcome.activeVersion ?? kb.active_version}`);
    }
  }

  async function handleCheck() {
    if (offline) return;
    setCheckState(null);
    setCheckBusy(true);
    try {
      const result = await client.request('kb.checkNow', {});
      const outcome = toKbCheckOutcome(result, kb.active_version);
      if (outcome.errorCode) {
        setCheckState({ kind: 'error', message: userMessageForError({ code: outcome.errorCode }) });
        return;
      }
      if (outcome.updateAvailable && outcome.latestVersion) {
        setCheckState({ kind: 'info', message: `Güncelleme var: ${outcome.latestVersion}` });
      } else if (outcome.updateAvailable) {
        setCheckState({ kind: 'info', message: 'Kural paketi güncellemesi var.' });
      } else {
        setCheckState({ kind: 'info', message: `Bilgi tabanı güncel: ${outcome.activeVersion}` });
      }
    } catch (error) {
      setCheckState({ kind: 'error', message: errorMessage(error) });
    } finally {
      setCheckBusy(false);
    }
  }

  const actionsDisabled = updating || offline || checkBusy;

  return (
    <div className={styles.page}>
      <ScreenTitle level={2}>Bilgi tabanı ve kural paketleri</ScreenTitle>

      {kbStatusQuery.isError && !kbStatusQuery.data ? (
        <ErrorBox
          message={errorMessage(kbStatusQuery.error)}
          actionLabel="Yeniden dene"
          onAction={() => void kbStatusQuery.refetch()}
        />
      ) : null}

      <section className={styles.card} aria-labelledby="kb-status-title">
        <h2 id="kb-status-title" className={styles.cardTitle}>
          Bilgi tabanı durumu
        </h2>
        <p className={styles.kbHeadline} data-kb-state={card.state} data-testid="kb-status-headline">
          {kbStatusShortLabel(card.state)}
        </p>
        {card.headline !== 'Güncel' ? <p className={styles.muted}>{card.headline}</p> : null}
        <dl className={styles.kbDetails}>
          <div className={styles.reportFieldRow}>
            <dt>Bilgi tabanı sürümü</dt>
            <dd>{card.version}</dd>
          </div>
          <div className={styles.reportFieldRow}>
            <dt>Bilgi tabanı tarihi</dt>
            <dd>{formatDate(card.builtAt)}</dd>
          </div>
          <div className={styles.reportFieldRow}>
            <dt>Kaynağı</dt>
            <dd>{card.sourceLabel}</dd>
          </div>
          <div className={styles.reportFieldRow}>
            <dt>Kural paketleri</dt>
            <dd>
              <ul className={styles.kbRuleList} aria-label="Kural paketleri">
                {card.rulePackList.map((pack) => (
                  <li key={pack.packId}>{kbRulePackListLine(pack)}</li>
                ))}
              </ul>
            </dd>
          </div>
          <div className={styles.reportFieldRow}>
            <dt>Son başarılı güncelleme</dt>
            <dd>
              {`${lastSuccess.time} (${lastSuccess.origin === 'bundled' ? 'gömülü başlangıç' : 'indirilen anlık görüntü'})`}
            </dd>
          </div>
        </dl>
        {card.state === 'error' && card.errorMessage ? (
          <p className={styles.kbErrorDetail}>{card.errorMessage}</p>
        ) : null}
      </section>

      {showOfflineNotice ? (
        <p role="status" id="kb-offline-reason" className={styles.noticeStatus}>
          {KB_OFFLINE_UPDATE_MESSAGE}
        </p>
      ) : null}

      {updateErrorCode && updateErrorMessage ? (
        <ErrorBox
          message={updateErrorMessage}
          actionLabel="Yeniden dene"
          onAction={() => void handleUpdate()}
        >
          <p>{kbLastGoodLine(kb.active_version)}</p>
        </ErrorBox>
      ) : null}

      {notice ? (
        <p role="status" className={styles.noticeStatus}>
          {notice}
        </p>
      ) : null}

      <section className={styles.card} aria-labelledby="kb-update-title">
        <h2 id="kb-update-title" className={styles.cardTitle}>
          Güncelleme
        </h2>

        <div className={comp.field}>
          <div className={styles.switchRow}>
            <input
              id="auto-update-kb"
              type="checkbox"
              className={styles.checkbox}
              checked={autoUpdate}
              onChange={(event) => void handleToggle(event.target.checked)}
              disabled={togglePending}
              aria-describedby="auto-update-kb-desc"
            />
            <label htmlFor="auto-update-kb" className={comp.fieldLabel}>
              Otomatik güncelleme
            </label>
          </div>
          <p id="auto-update-kb-desc" className={comp.fieldHint}>
            Açıkken bilgi tabanı ve kural paketleri günde bir otomatik güncellenir. Kapalıyken
            yalnızca 'Şimdi güncelle' ile güncellenir.
          </p>
        </div>
        {toggleNotice ? (
          <p role="status" className={styles.small}>
            {toggleNotice}
          </p>
        ) : null}
        {toggleError ? (
          <ErrorBox message={`Ayar kaydedilemedi. ${toggleError}`} />
        ) : null}

        <div className={styles.consentActions}>
          <Button
            variant="primary"
            onClick={() => void handleUpdate()}
            disabled={updating || offline}
            aria-describedby={offline ? 'kb-offline-reason' : undefined}
          >
            {updating ? 'Güncelleniyor…' : 'Şimdi güncelle'}
          </Button>
          <Button
            variant="secondary"
            onClick={() => void handleCheck()}
            disabled={actionsDisabled}
            aria-describedby={offline ? 'kb-offline-reason' : undefined}
          >
            {checkBusy ? 'Denetleniyor…' : 'Denetle'}
          </Button>
        </div>

        {checkState ? (
          checkState.kind === 'error' ? (
            <ErrorBox message={checkState.message} />
          ) : (
            <p role="status" className={styles.small}>
              {checkState.message}
            </p>
          )
        ) : null}
      </section>

      <section className={styles.card} aria-labelledby="kb-history-title">
        <h2 id="kb-history-title" className={styles.cardTitle}>
          Güncelleme geçmişi
        </h2>
        {historyQuery.isPending ? (
          <p role="status">Geçmiş yükleniyor…</p>
        ) : historyQuery.isError ? (
          <ErrorBox
            message="Güncelleme geçmişi yüklenemedi."
            actionLabel="Yeniden dene"
            onAction={() => void historyQuery.refetch()}
          />
        ) : history.length === 0 ? (
          <p className={styles.muted}>Henüz güncelleme kaydı yok.</p>
        ) : (
          <ul className={styles.stackSm} aria-label="Güncelleme geçmişi">
            {history.map((run) => (
              <li key={run.id}>{historyLine(run)}</li>
            ))}
          </ul>
        )}
      </section>

      <section className={styles.card} aria-labelledby="kb-notes-title">
        <h2 id="kb-notes-title" className={styles.cardTitle}>
          Bilgi tabanı hakkında
        </h2>
        <p>{KB_SINGLE_DIRECTION_NOTE}</p>
        <p className={styles.muted}>{KB_RULEPACK_VERIFY_NOTE}</p>
        <p className={styles.muted}>
          {`Kayıtlar: ${kb.counts.advisories} danışma kaydı, ${kb.counts.kev} CISA KEV, ${kb.counts.epss} EPSS kaydı.`}
        </p>
      </section>
    </div>
  );
}
