/**
 * E-41..E-48 - D module (veri çıkışı izleme) main screen.
 *
 * State machine driven by `d.status` (§13.2):
 *  - `disabled`  -> E-41 (closed notice, "ne görür / ne görmez" summary, owner
 *                   note) + [Etkinleştirme bilgilendirmesini aç] -> DActivation;
 *                   retained records stay visible read-only.
 *  - `enabling`  -> E-44 DInstallProgress (4 steps from `evt.d.install_progress`).
 *  - `enabled`   -> E-45 live alert card, filters (app / host / ip / time range
 *                   / period), live event table (B-21), "Web gönderimi
 *                   (tarayıcı eklentisi)" rows, selection + delete, retention
 *                   line, [Durdur] -> DStopDialog (E-47), E-46 detail drawer.
 *  - `stopping`  -> honest status line.
 *  - `error`     -> stream-lost error with the platform guide when applicable.
 *
 * Events: `evt.d.status` and `evt.d.extension_status` refetch `d.status`;
 * `evt.d.install_progress` buffers the install steps; `evt.d.events` feeds the
 * live list (batches <= 200, `dropped` warning, pause only pauses the visual
 * stream/announcements, recording continues).
 *
 * The transport is injected (S5b wires it from `useIpc()`); every call goes
 * through `dApi.ts` so nothing outside `screens/d/**` is touched in S5a.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import type {
  DEventItem,
  DEventsFilter,
  DMonitoringPeriod,
  DPlatform,
  DStatus,
  DExtensionMatch,
  Transport,
} from '../../ipc/contract';
import {
  createDApi,
  dErrorCode,
  dErrorMessage,
  dMessageForCode,
  onDEvents,
  onDExtensionStatus,
  onDInstallProgress,
  onDStatus,
  D_EVENTS_PAGE_LIMIT,
} from './dApi';
import {
  D_APPROVAL_EYEBROW,
  D_BROWSER_LABELS,
  D_CANCEL,
  D_COL_APP,
  D_COL_BYTES,
  D_COL_CONTENT,
  D_COL_DEST,
  D_COL_DIRECTION,
  D_COL_TIME,
  D_CONTENT_NOT_VISIBLE,
  D_CONTENT_VISIBILITY_LABELS,
  D_CAPTURE_BACKEND_LABELS,
  D_BYTES_QUALITY_LABELS,
  D_DELETE_ALL,
  D_DELETE_ALL_CONFIRM,
  D_DELETE_BUSY,
  D_DELETE_CONFIRM_BUTTON,
  D_DELETE_CONFIRM_TITLE,
  D_DELETE_ERROR_TITLE,
  D_DELETE_SELECTED,
  D_DETAIL_CLOSE,
  D_DETAIL_CONTENT_NOTE,
  D_DETAIL_CONTENT_TITLE,
  D_DETAIL_DELETE,
  D_DETAIL_EYEBROW,
  D_DETAIL_EXTENSION_HEADING,
  D_DETAIL_EXTENSION_NOTE,
  D_DETAIL_LABELS,
  D_DETAIL_NO_INTERCEPT_NOTE,
  D_DETAIL_NO_INTERCEPT_TITLE,
  D_DETAIL_TITLE,
  D_DETAIL_VISIBILITY_NOTE,
  D_DIRECTION_LABELS,
  D_DISABLED_HEADLINE,
  D_DISABLED_LAST_ERROR_TITLE,
  D_DISABLED_NOT_SEES,
  D_DISABLED_NO_ALERTS,
  D_DISABLED_OPEN_ACTIVATION,
  D_DISABLED_OWNER_NOTE,
  D_DISABLED_RETAINED_HEADING,
  D_DISABLED_RETAINED_NOTE,
  D_DISABLED_SEES,
  D_DISABLED_SUMMARY_LABEL,
  D_DISABLED_UNSUPPORTED_REASON,
  D_ENABLED_LABEL,
  D_ERROR_HEADING,
  D_EVENTS_EMPTY,
  D_EVENTS_EMPTY_NOTE,
  D_EVENTS_FILTER_EMPTY,
  D_EVENTS_LOAD_ERROR_TITLE,
  D_EVENTS_LOAD_MORE,
  D_EVENTS_LOADING,
  D_EVENTS_LOADING_MORE,
  D_EXTENSION_KIND_LABELS,
  D_EXT_BROWSER_LABEL,
  D_EXT_FIELD_TYPES_LABEL,
  D_EXT_FILES_LABEL,
  D_EXT_KIND_LABEL,
  D_EXT_NO_CONTENT_NOTE,
  D_EXT_OBSERVED_LABEL,
  D_EXT_SECTION_TITLE,
  D_FIELD_TYPE_LABELS,
  D_FILTER_APPLY,
  D_FILTER_APP,
  D_FILTER_CLEAR,
  D_FILTER_FROM,
  D_FILTER_HOST,
  D_FILTER_INVALID_RANGE,
  D_FILTER_IP,
  D_FILTER_PERIOD,
  D_FILTER_RANGE,
  D_FILTER_RANGE_15M,
  D_FILTER_RANGE_1H,
  D_FILTER_RANGE_24H,
  D_FILTER_RANGE_ALL,
  D_FILTER_RANGE_CUSTOM,
  D_FILTER_TO,
  D_FILTERS_HEADING,
  D_HOST_SOURCE_LABELS,
  D_LIVE_ALERT_LABEL,
  D_PAUSE_STREAM,
  D_PENDING_STOP_DECIDE,
  D_PROTOCOL_LABELS,
  D_RETRY,
  D_RETAINED_EMPTY,
  D_RESUME_STREAM,
  D_SCREEN_TITLE,
  D_SELECT_ALL,
  D_STATE_LABELS,
  D_STATUS_ERROR_TITLE,
  D_STATUS_LOADING,
  D_STOPPING_LINE,
  D_STOP_BUTTON,
  D_STOP_DIALOG_EYEBROW,
  D_STREAM_PAUSED,
  D_TAB_EVENTS,
  D_TAB_EXTENSION,
  D_TABS_LABEL,
  D_TABLE_LABEL,
  dBytesCellLabel,
  dDeleteSelectedConfirm,
  dDeletedMessage,
  dEventDestLabel,
  dEventsDroppedWarning,
  dExtensionMatchLine,
  dInstallErrorGuide,
  dLiveAlertBatch,
  dPendingStopBanner,
  dRetentionLine,
  dSelectEventLabel,
  dSelectedCount,
  dStopOutcomeMessage,
  dStreamLostLine,
  dStreamPausedPending,
  formatBytesWithExact,
  formatCount,
  formatExtensionFiles,
  formatFieldTypes,
} from './dCopy';
import { formatClock, formatDateTime } from '../../domain/format';
import { DInstallProgress, emptyInstallSteps, type InstallStepMap } from './DInstallProgress';
import { DActivation } from './DActivation';
import { DStopDialog } from './DStopDialog';
import { DExtensionPanel } from './DExtensionPanel';
import { Button } from '../../components/Button';
import { Callout, EmptyState, ErrorBox } from '../../components/Feedback';
import { Drawer } from '../../components/Drawer';
import { ModalDialog } from '../../components/ModalDialog';
import { ScreenTitle } from '../../components/ScreenTitle';
import dStyles from './d.module.css';
import styles from '../screens.module.css';

const RANGE_MS: Record<'15m' | '1h' | '24h', number> = {
  '15m': 15 * 60 * 1000,
  '1h': 60 * 60 * 1000,
  '24h': 24 * 60 * 60 * 1000,
};

type RangeKey = 'all' | '15m' | '1h' | '24h' | 'custom';

function parseUtcInput(value: string): string | null {
  const trimmed = value.trim();
  if (trimmed === '') return null;
  const date = new Date(trimmed);
  if (Number.isNaN(date.getTime())) return null;
  return date.toISOString();
}

function matchesFilter(item: DEventItem, filter: DEventsFilter): boolean {
  const event = item.event;
  if (filter.app_name !== undefined && event.app.name !== filter.app_name) return false;
  if (filter.dest_host !== undefined && event.dest.host !== filter.dest_host) return false;
  if (filter.dest_ip !== undefined && event.dest.ip !== filter.dest_ip) return false;
  if (filter.from_utc !== undefined && event.ts_utc < filter.from_utc) return false;
  if (filter.to_utc !== undefined && event.ts_utc > filter.to_utc) return false;
  if (filter.period_id !== undefined && item.period_id !== filter.period_id) return false;
  return true;
}

function prependUnique(prev: DEventItem[], incoming: DEventItem[]): DEventItem[] {
  const seen = new Set(prev.map((item) => item.event.event_uuid));
  const fresh: DEventItem[] = [];
  for (const item of incoming) {
    const uuid = item.event.event_uuid;
    if (seen.has(uuid)) continue;
    seen.add(uuid);
    fresh.push(item);
  }
  return [...fresh, ...prev].slice(0, D_EVENTS_PAGE_LIMIT);
}

function mergeExtensionItems(prev: DExtensionMatch[], incoming: DExtensionMatch[]): DExtensionMatch[] {
  const seen = new Set(prev.map((m) => `${m.event_id}|${m.site_host}|${m.observed_at}`));
  const out = [...prev];
  for (const match of incoming) {
    const key = `${match.event_id}|${match.site_host}|${match.observed_at}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(match);
  }
  return out;
}

type DeleteRequest = { type: 'selected' } | { type: 'all' } | { type: 'single'; uuid: string };

export interface DScreenProps {
  transport: Transport;
}

export function DScreen({ transport }: DScreenProps) {
  const api = useMemo(() => createDApi(transport), [transport]);
  const [status, setStatus] = useState<DStatus | null>(null);
  const [statusLoading, setStatusLoading] = useState(true);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [view, setView] = useState<'main' | 'activation' | 'enabling'>('main');
  const [tab, setTab] = useState<'events' | 'extension'>('events');
  const [activationStage, setActivationStage] = useState<'info' | 'consents'>('info');
  const [installSteps, setInstallSteps] = useState<InstallStepMap>(() => emptyInstallSteps());
  const [installEventError, setInstallEventError] = useState<string | null>(null);
  const [installOutcome, setInstallOutcome] = useState<{
    errorCode: string | null;
    errorMessage: string | null;
  } | null>(null);
  const [stopDialog, setStopDialog] = useState<'confirm-stop' | 'records-choice' | null>(null);
  const [stopCount, setStopCount] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  const [liveDelta, setLiveDelta] = useState(0);
  const [explorerVersion, setExplorerVersion] = useState(0);

  const reloadStatus = useCallback(async (): Promise<DStatus | null> => {
    try {
      const next = await api.status();
      setStatus(next);
      setStatusError(null);
      return next;
    } catch (caught) {
      setStatusError(dErrorMessage(caught));
      return null;
    } finally {
      setStatusLoading(false);
    }
  }, [api]);

  useEffect(() => {
    void reloadStatus();
  }, [reloadStatus]);

  // `evt.d.status` / `evt.d.extension_status` are invalidations: refetch d.status.
  useEffect(
    () =>
      onDStatus(transport, () => {
        setExplorerVersion((prev) => prev + 1);
        void reloadStatus();
      }),
    [transport, reloadStatus],
  );
  useEffect(
    () =>
      onDExtensionStatus(transport, () => {
        void reloadStatus();
      }),
    [transport, reloadStatus],
  );

  // `evt.d.install_progress`: buffered here (E-44) because `approvals.decide`
  // is synchronous and the events arrive before the decide promise settles.
  useEffect(
    () =>
      onDInstallProgress(transport, (event) => {
        setInstallSteps((prev) => ({
          ...prev,
          [event.step]: {
            status: event.status,
            ...(event.error_code !== undefined ? { errorCode: event.error_code } : {}),
          },
        }));
        if (event.error_code) setInstallEventError(event.error_code);
      }),
    [transport],
  );

  const activePeriodId = status?.active_period?.id ?? null;
  useEffect(() => {
    setLiveDelta(0);
  }, [activePeriodId, status?.state]);

  const handleLiveEvents = useCallback((count: number) => {
    setLiveDelta((prev) => prev + count);
  }, []);

  const handleDataChanged = useCallback(() => {
    void reloadStatus();
  }, [reloadStatus]);

  function openActivation() {
    setActivationStage('info');
    setInstallOutcome(null);
    setInstallSteps(emptyInstallSteps());
    setInstallEventError(null);
    setNotice(null);
    setView('activation');
  }

  function handleStartDeciding() {
    setInstallSteps(emptyInstallSteps());
    setInstallEventError(null);
    setInstallOutcome(null);
    setView('enabling');
  }

  function handleDecided(outcome: {
    decided?: { d_status?: DStatus };
    error?: unknown;
  }) {
    if (outcome.error !== undefined) {
      const code = dErrorCode(outcome.error);
      const isDCode = dMessageForCode(code) !== null;
      setInstallOutcome({
        errorCode: isDCode ? code : null,
        errorMessage: isDCode ? null : dErrorMessage(outcome.error),
      });
      setView('enabling');
      void reloadStatus();
      return;
    }
    const nextStatus = outcome.decided?.d_status ?? null;
    if (nextStatus) setStatus(nextStatus);
    if (nextStatus && nextStatus.state === 'enabled') {
      setStatusError(null);
      setView('main');
      setTab('events');
      setNotice(null);
      return;
    }
    setInstallOutcome({
      errorCode: nextStatus?.last_error_code ?? installEventError ?? 'D_INSTALL_FAILED',
      errorMessage: null,
    });
    setView('enabling');
  }

  function handleInstallRetry() {
    setActivationStage('consents');
    setInstallOutcome(null);
    setInstallSteps(emptyInstallSteps());
    setInstallEventError(null);
    setView('activation');
  }

  function handleInstallCancel() {
    setInstallOutcome(null);
    setView('main');
    void reloadStatus();
  }

  function openConfirmStop() {
    if (!status) return;
    setStopCount(status.active_period?.event_count ?? 0);
    setNotice(null);
    setStopDialog('confirm-stop');
  }

  function openRecordsChoice(period: DMonitoringPeriod) {
    setStopCount(period.event_count);
    setNotice(null);
    setStopDialog('records-choice');
  }

  const eventCount = (status?.active_period?.event_count ?? 0) + liveDelta;

  if (!status) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{D_SCREEN_TITLE}</ScreenTitle>
        {statusLoading ? (
          <p role="status" className={dStyles.dStatusLine}>
            {D_STATUS_LOADING}
          </p>
        ) : null}
        {statusError && !statusLoading ? (
          <ErrorBox
            title={D_STATUS_ERROR_TITLE}
            message={statusError}
            actionLabel={D_RETRY}
            onAction={() => {
              setStatusLoading(true);
              void reloadStatus();
            }}
          />
        ) : null}
      </div>
    );
  }

  const platform: DPlatform = status.platform;
  const unsupported =
    !status.supported ||
    status.unsupported_reason_code === 'UNSUPPORTED_KERNEL' ||
    status.last_error_code === 'UNSUPPORTED_KERNEL';

  return (
    <div className={styles.page}>
      <ScreenTitle>{D_SCREEN_TITLE}</ScreenTitle>

      {statusError ? (
        <ErrorBox
          title={D_STATUS_ERROR_TITLE}
          message={statusError}
          actionLabel={D_RETRY}
          onAction={() => void reloadStatus()}
        />
      ) : null}

      {view === 'activation' && status.state === 'disabled' ? (
        <DActivation
          transport={transport}
          platform={platform}
          initialStage={activationStage}
          onStartDeciding={handleStartDeciding}
          onDecided={handleDecided}
          onCancel={() => {
            setNotice(null);
            setView('main');
            void reloadStatus();
          }}
          onRefresh={() => {
            setView('main');
            void reloadStatus();
          }}
        />
      ) : null}

      {view === 'enabling' ? (
        <DInstallProgress
          platform={platform}
          steps={installSteps}
          busy={installOutcome === null}
          errorCode={installOutcome?.errorCode ?? installEventError}
          errorMessage={installOutcome?.errorMessage ?? null}
          onRetry={handleInstallRetry}
          onCancel={handleInstallCancel}
        />
      ) : null}

      {view === 'main' ? (
        <div className={dStyles.dStack}>
          {notice ? (
            <p role="status" className={dStyles.dNotice}>
              {notice}
            </p>
          ) : null}

          {status.pending_stop_period ? (
            <Callout tone="warning" label={D_STOP_DIALOG_EYEBROW}>
              <p>{dPendingStopBanner(status.pending_stop_period.event_count)}</p>
              <div className={dStyles.dBtnRow}>
                <Button
                  variant="secondary"
                  onClick={() => openRecordsChoice(status.pending_stop_period as DMonitoringPeriod)}
                >
                  {D_PENDING_STOP_DECIDE}
                </Button>
              </div>
            </Callout>
          ) : null}

          {status.state === 'enabled' ? (
            <div className={dStyles.dLiveBar}>
              <p role="status" aria-live="polite" className={dStyles.dLiveStatus}>
                <strong>{D_ENABLED_LABEL}</strong> - {formatCount(eventCount)} olay
              </p>
              <Button variant="secondary" onClick={openConfirmStop}>
                {D_STOP_BUTTON}
              </Button>
            </div>
          ) : null}

          {status.state === 'stopping' ? (
            <p role="status" className={dStyles.dStatusLine}>
              {D_STOPPING_LINE}
            </p>
          ) : null}

          <Tabs
            selectedKey={tab}
            onSelectionChange={(key) => setTab(key === 'extension' ? 'extension' : 'events')}
            className={dStyles.dStack}
          >
            <TabList aria-label={D_TABS_LABEL} className={styles.tabList}>
              <Tab id="events" className={styles.tab}>
                {D_TAB_EVENTS}
              </Tab>
              <Tab id="extension" className={styles.tab}>
                {D_TAB_EXTENSION}
              </Tab>
            </TabList>

            <TabPanel id="events" className={styles.tabPanel}>
              <div className={dStyles.dStack}>
                {status.state === 'disabled' ? (
                  <>
                    <section
                      className={dStyles.dPanel}
                      aria-labelledby="d-disabled-heading"
                    >
                      <h2 id="d-disabled-heading" className={dStyles.dHeading}>
                        {D_DISABLED_HEADLINE}
                      </h2>
                      <div className={dStyles.dSummaryGrid}>
                        <div>
                          <h3 className={dStyles.dSubHeading}>{D_DISABLED_SUMMARY_LABEL}</h3>
                          <p>{D_DISABLED_SEES}</p>
                        </div>
                        <p>{D_DISABLED_NOT_SEES}</p>
                      </div>
                      <p className={dStyles.dHint}>{D_DISABLED_OWNER_NOTE}</p>
                      <p className={dStyles.dHint}>{D_DISABLED_NO_ALERTS}</p>

                      {unsupported ? (
                        <div id="d-disabled-unsupported-reason">
                          <Callout tone="warning" label={D_DISABLED_UNSUPPORTED_REASON}>
                            <p>
                              {dErrorMessage(
                                status.unsupported_reason_code ?? 'UNSUPPORTED_KERNEL',
                              )}
                            </p>
                            <p className={dStyles.dGuide}>
                              {dInstallErrorGuide('UNSUPPORTED_KERNEL', platform)}
                            </p>
                          </Callout>
                        </div>
                      ) : null}

                      {status.last_error_code &&
                      status.last_error_code !== 'UNSUPPORTED_KERNEL' ? (
                        <ErrorBox
                          title={D_DISABLED_LAST_ERROR_TITLE}
                          message={dErrorMessage(status.last_error_code)}
                        >
                          {dInstallErrorGuide(status.last_error_code, platform) ? (
                            <p className={dStyles.dGuide}>
                              {dInstallErrorGuide(status.last_error_code, platform)}
                            </p>
                          ) : null}
                        </ErrorBox>
                      ) : null}

                      <div className={dStyles.dBtnRow}>
                        <Button
                          variant="primary"
                          onClick={openActivation}
                          disabled={unsupported}
                          aria-describedby={
                            unsupported ? 'd-disabled-unsupported-reason' : undefined
                          }
                        >
                          {D_DISABLED_OPEN_ACTIVATION}
                        </Button>
                      </div>
                    </section>

                    <section aria-labelledby="d-retained-heading" className={dStyles.dStack}>
                      <h2 id="d-retained-heading" className={dStyles.dSubHeading}>
                        {D_DISABLED_RETAINED_HEADING}
                      </h2>
                      <p className={dStyles.dHint}>{D_DISABLED_RETAINED_NOTE}</p>
                    </section>
                  </>
                ) : null}

                {status.state === 'error' ? (
                  <section className={dStyles.dPanel} aria-labelledby="d-error-heading">
                    <h2 id="d-error-heading" className={dStyles.dHeading}>
                      {D_ERROR_HEADING}
                    </h2>
                    <ErrorBox
                      title={D_STATE_LABELS.error}
                      message={dStreamLostLine(status.last_event_at)}
                      actionLabel={D_RETRY}
                      onAction={() => void reloadStatus()}
                    >
                      {status.last_error_code ? (
                        <p>{dErrorMessage(status.last_error_code)}</p>
                      ) : null}
                      {status.last_error_code &&
                      dInstallErrorGuide(status.last_error_code, platform) ? (
                        <p className={dStyles.dGuide}>
                          {dInstallErrorGuide(status.last_error_code, platform)}
                        </p>
                      ) : null}
                    </ErrorBox>
                  </section>
                ) : null}

                {status.state === 'enabled' ||
                status.state === 'disabled' ||
                status.state === 'error' ? (
                  <DEventExplorer
                    transport={transport}
                    liveEnabled={status.state === 'enabled'}
                    retentionDays={status.retention_days}
                    retentionMaxEvents={status.retention_max_events}
                    refreshToken={explorerVersion}
                    onLiveEvents={handleLiveEvents}
                    onDataChanged={handleDataChanged}
                  />
                ) : null}
              </div>
            </TabPanel>

            <TabPanel id="extension" className={styles.tabPanel}>
              <DExtensionPanel transport={transport} dEnabled={status.state === 'enabled'} />
            </TabPanel>
          </Tabs>
        </div>
      ) : null}

      {stopDialog === 'confirm-stop' ? (
        <DStopDialog
          transport={transport}
          initialMode="confirm-stop"
          onStatusChanged={() => {
            setExplorerVersion((prev) => prev + 1);
            void reloadStatus();
          }}
          onStopped={(result) => setStopCount(result.event_count)}
          onResolved={(result) => {
            setNotice(dStopOutcomeMessage(result.records_action, stopCount));
          }}
          onClose={() => setStopDialog(null)}
        />
      ) : null}

      {stopDialog === 'records-choice' ? (
        <DStopDialog
          transport={transport}
          initialMode="records-choice"
          pendingPeriod={status.pending_stop_period}
          onStatusChanged={() => {
            setExplorerVersion((prev) => prev + 1);
            void reloadStatus();
          }}
          onResolved={(result) => {
            setNotice(dStopOutcomeMessage(result.records_action, stopCount));
          }}
          onClose={() => setStopDialog(null)}
        />
      ) : null}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* E-45 event explorer + E-46 detail drawer                            */
/* ------------------------------------------------------------------ */

interface DEventExplorerProps {
  transport: Transport;
  liveEnabled: boolean;
  retentionDays: number;
  retentionMaxEvents: number;
  /** Bumped by the screen on stop / status invalidations to refetch the page. */
  refreshToken: number;
  onLiveEvents: (count: number) => void;
  onDataChanged: () => void;
}

function DEventExplorer({
  transport,
  liveEnabled,
  retentionDays,
  retentionMaxEvents,
  refreshToken,
  onLiveEvents,
  onDataChanged,
}: DEventExplorerProps) {
  const api = useMemo(() => createDApi(transport), [transport]);
  const [items, setItems] = useState<DEventItem[]>([]);
  const [extensionItems, setExtensionItems] = useState<DExtensionMatch[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [appliedFilter, setAppliedFilter] = useState<DEventsFilter>({});
  const [filterActive, setFilterActive] = useState(false);

  const [appName, setAppName] = useState('');
  const [destHost, setDestHost] = useState('');
  const [destIp, setDestIp] = useState('');
  const [range, setRange] = useState<RangeKey>('all');
  const [fromLocal, setFromLocal] = useState('');
  const [toLocal, setToLocal] = useState('');
  const [periodId, setPeriodId] = useState('');
  const [filterErrors, setFilterErrors] = useState<{ from?: string; to?: string }>({});

  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [detail, setDetail] = useState<DEventItem | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [deleteRequest, setDeleteRequest] = useState<DeleteRequest | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [paused, setPaused] = useState(false);
  const [pendingCount, setPendingCount] = useState(0);
  const [droppedWarning, setDroppedWarning] = useState(0);
  const [liveAlert, setLiveAlert] = useState<
    { kind: 'single'; item: DEventItem } | { kind: 'batch'; count: number } | null
  >(null);
  const pausedBufferRef = useRef<{ events: DEventItem[]; dropped: number }>({
    events: [],
    dropped: 0,
  });
  const selectAllRef = useRef<HTMLInputElement>(null);

  const reload = useCallback(
    async (filter: DEventsFilter) => {
      setLoading(true);
      setLoadError(null);
      try {
        const result = await api.events.list({ filter, limit: D_EVENTS_PAGE_LIMIT });
        setItems(result.items);
        setExtensionItems(result.extension_items);
        setNextCursor(result.next_cursor ?? null);
        setSelected(new Set());
      } catch (caught) {
        setLoadError(dErrorMessage(caught));
      } finally {
        setLoading(false);
      }
    },
    [api],
  );

  useEffect(() => {
    void reload(appliedFilter);
  }, [reload, appliedFilter, refreshToken]);

  // Live batch stream: only while monitoring is enabled. Pausing stops the
  // visual stream and announcements only; outgoing batches are buffered.
  useEffect(() => {
    if (!liveEnabled) return undefined;
    return onDEvents(transport, (batch) => {
      onLiveEvents(batch.events.length);
      if (paused) {
        pausedBufferRef.current.events.push(...batch.events);
        pausedBufferRef.current.dropped += batch.dropped;
        setPendingCount((prev) => prev + batch.events.length);
        if (batch.dropped > 0) setDroppedWarning((prev) => prev + batch.dropped);
        return;
      }
      if (batch.events.length > 0) {
        const first = batch.events[0];
        if (batch.events.length === 1 && first) {
          setLiveAlert({ kind: 'single', item: first });
        } else {
          setLiveAlert({ kind: 'batch', count: batch.events.length });
        }
        const accepted = batch.events.filter((item) => matchesFilter(item, appliedFilter));
        if (accepted.length > 0) {
          setItems((prev) => prependUnique(prev, accepted));
        }
      }
      if (batch.dropped > 0) setDroppedWarning((prev) => prev + batch.dropped);
    });
  }, [transport, liveEnabled, paused, appliedFilter, onLiveEvents]);

  function handlePause() {
    setPaused(true);
  }

  function handleResume() {
    const buffer = pausedBufferRef.current;
    pausedBufferRef.current = { events: [], dropped: 0 };
    setPaused(false);
    setPendingCount(0);
    if (buffer.events.length === 0) return;
    const first = buffer.events[0];
    if (buffer.events.length === 1 && first) {
      setLiveAlert({ kind: 'single', item: first });
    } else {
      setLiveAlert({ kind: 'batch', count: buffer.events.length });
    }
    const accepted = buffer.events.filter((item) => matchesFilter(item, appliedFilter));
    if (accepted.length > 0) {
      setItems((prev) => prependUnique(prev, accepted));
    }
  }

  function handleApplyFilters(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const errors: { from?: string; to?: string } = {};
    const filter: DEventsFilter = {};
    if (appName.trim() !== '') filter.app_name = appName.trim();
    if (destHost.trim() !== '') filter.dest_host = destHost.trim();
    if (destIp.trim() !== '') filter.dest_ip = destIp.trim();
    if (periodId.trim() !== '') filter.period_id = periodId.trim();

    if (range === '15m' || range === '1h' || range === '24h') {
      filter.from_utc = new Date(Date.now() - RANGE_MS[range]).toISOString();
    } else if (range === 'custom') {
      if (fromLocal.trim() !== '') {
        const fromIso = parseUtcInput(fromLocal);
        if (fromIso === null) errors.from = D_FILTER_INVALID_RANGE;
        else filter.from_utc = fromIso;
      }
      if (toLocal.trim() !== '') {
        const toIso = parseUtcInput(toLocal);
        if (toIso === null) errors.to = D_FILTER_INVALID_RANGE;
        else filter.to_utc = toIso;
      }
    }

    setFilterErrors(errors);
    if (errors.from || errors.to) return;
    setNotice(null);
    setFilterActive(Object.keys(filter).length > 0);
    setAppliedFilter({ ...filter });
  }

  function handleClearFilters() {
    setAppName('');
    setDestHost('');
    setDestIp('');
    setRange('all');
    setFromLocal('');
    setToLocal('');
    setPeriodId('');
    setFilterErrors({});
    setFilterActive(false);
    setNotice(null);
    setAppliedFilter({});
  }

  async function handleLoadMore() {
    if (!nextCursor || loadingMore) return;
    setLoadingMore(true);
    setLoadError(null);
    try {
      const result = await api.events.list({
        filter: appliedFilter,
        cursor: nextCursor,
        limit: D_EVENTS_PAGE_LIMIT,
      });
      setItems((prev) => {
        const seen = new Set(prev.map((item) => item.event.event_uuid));
        const appended = [...prev];
        for (const item of result.items) {
          const uuid = item.event.event_uuid;
          if (seen.has(uuid)) continue;
          seen.add(uuid);
          appended.push(item);
        }
        return appended;
      });
      setExtensionItems((prev) => mergeExtensionItems(prev, result.extension_items));
      setNextCursor(result.next_cursor ?? null);
    } catch (caught) {
      setLoadError(dErrorMessage(caught));
    } finally {
      setLoadingMore(false);
    }
  }

  function openDetail(item: DEventItem) {
    const uuid = item.event.event_uuid;
    setDetail(item);
    setDetailError(null);
    void api.events
      .get({ event_uuid: uuid })
      .then((fetched) => {
        setDetail((prev) =>
          prev && prev.event.event_uuid === uuid ? fetched : prev,
        );
      })
      .catch((caught) => {
        setDetailError(dErrorMessage(caught));
      });
  }

  async function handleConfirmDelete() {
    if (!deleteRequest || deleting) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      let deleted = 0;
      if (deleteRequest.type === 'all') {
        const result = await api.events.deleteAll();
        deleted = result.deleted_events;
      } else {
        const uuids =
          deleteRequest.type === 'single' ? [deleteRequest.uuid] : [...selected];
        const result = await api.events.delete({ event_uuids: uuids });
        deleted = result.deleted_events;
      }
      setDeleteRequest(null);
      setDetail(null);
      setNotice(dDeletedMessage(deleted));
      onDataChanged();
      await reload(appliedFilter);
    } catch (caught) {
      setDeleteError(dErrorMessage(caught));
    } finally {
      setDeleting(false);
    }
  }

  function toggleSelectAll() {
    if (items.length === 0) return;
    const allSelected = items.every((item) => selected.has(item.event.event_uuid));
    if (allSelected) {
      setSelected(new Set());
    } else {
      setSelected(new Set(items.map((item) => item.event.event_uuid)));
    }
  }

  function toggleSelect(uuid: string, checked: boolean) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (checked) next.add(uuid);
      else next.delete(uuid);
      return next;
    });
  }

  const allSelected =
    items.length > 0 && items.every((item) => selected.has(item.event.event_uuid));
  const someSelected = selected.size > 0 && !allSelected;
  useEffect(() => {
    if (selectAllRef.current) selectAllRef.current.indeterminate = someSelected;
  }, [someSelected]);

  const loadingInitial = loading && items.length === 0 && extensionItems.length === 0;
  const empty =
    !loading && !loadError && items.length === 0 && extensionItems.length === 0;

  return (
    <div className={dStyles.dStack}>
      {liveEnabled ? (
        <div className={dStyles.dAlertRow}>
          <div
            className={dStyles.dAlertCard}
            role="status"
            aria-live="polite"
            data-testid="d-live-alert"
          >
            {paused ? (
              <p>
                {D_STREAM_PAUSED}{' '}
                {pendingCount > 0 ? dStreamPausedPending(pendingCount) : ''}
              </p>
            ) : liveAlert ? (
              liveAlert.kind === 'single' ? (
                <p>
                  <strong>{D_LIVE_ALERT_LABEL}</strong> - {liveAlert.item.event.app.name} →{' '}
                  {dEventDestLabel(liveAlert.item.event)}{' '}
                  {formatClock(liveAlert.item.event.ts_utc)}{' '}
                  {formatBytesWithExact(
                    liveAlert.item.event.bytes_out,
                    liveAlert.item.event.bytes_quality,
                  )}{' '}
                  {D_DIRECTION_LABELS[liveAlert.item.event.direction]}
                </p>
              ) : (
                <p>
                  <strong>{D_LIVE_ALERT_LABEL}</strong> - {dLiveAlertBatch(liveAlert.count)}
                </p>
              )
            ) : null}
          </div>
          <Button
            variant="secondary"
            small
            onClick={paused ? handleResume : handlePause}
          >
            {paused ? D_RESUME_STREAM : D_PAUSE_STREAM}
          </Button>
        </div>
      ) : null}

      {droppedWarning > 0 ? (
        <div role="alert" className={dStyles.dDangerNote}>
          <p>{dEventsDroppedWarning(droppedWarning)}</p>
        </div>
      ) : null}

      {notice ? (
        <p role="status" className={dStyles.dNotice}>
          {notice}
        </p>
      ) : null}

      <p className={dStyles.dHint}>{dRetentionLine(retentionDays, retentionMaxEvents)}</p>

      <form
        className={dStyles.dFilterBar}
        onSubmit={handleApplyFilters}
        noValidate
        aria-labelledby="d-filters-heading"
      >
        <h3 id="d-filters-heading" className={dStyles.dSubHeading}>
          {D_FILTERS_HEADING}
        </h3>
        <div className={dStyles.dFilterGrid}>
          <div className={dStyles.dField}>
            <label htmlFor="d-filter-app" className={dStyles.dLabel}>
              {D_FILTER_APP}
            </label>
            <input
              id="d-filter-app"
              className={dStyles.dInput}
              type="text"
              value={appName}
              onChange={(event) => setAppName(event.target.value)}
            />
          </div>
          <div className={dStyles.dField}>
            <label htmlFor="d-filter-host" className={dStyles.dLabel}>
              {D_FILTER_HOST}
            </label>
            <input
              id="d-filter-host"
              className={dStyles.dInput}
              type="text"
              value={destHost}
              onChange={(event) => setDestHost(event.target.value)}
            />
          </div>
          <div className={dStyles.dField}>
            <label htmlFor="d-filter-ip" className={dStyles.dLabel}>
              {D_FILTER_IP}
            </label>
            <input
              id="d-filter-ip"
              className={dStyles.dInput}
              type="text"
              value={destIp}
              onChange={(event) => setDestIp(event.target.value)}
            />
          </div>
          <div className={dStyles.dField}>
            <label htmlFor="d-filter-range" className={dStyles.dLabel}>
              {D_FILTER_RANGE}
            </label>
            <select
              id="d-filter-range"
              className={dStyles.dInput}
              value={range}
              onChange={(event) => setRange(event.target.value as RangeKey)}
            >
              <option value="all">{D_FILTER_RANGE_ALL}</option>
              <option value="15m">{D_FILTER_RANGE_15M}</option>
              <option value="1h">{D_FILTER_RANGE_1H}</option>
              <option value="24h">{D_FILTER_RANGE_24H}</option>
              <option value="custom">{D_FILTER_RANGE_CUSTOM}</option>
            </select>
          </div>
          {range === 'custom' ? (
            <>
              <div className={dStyles.dField}>
                <label htmlFor="d-filter-from" className={dStyles.dLabel}>
                  {D_FILTER_FROM}
                </label>
                <input
                  id="d-filter-from"
                  className={dStyles.dInput}
                  type="datetime-local"
                  value={fromLocal}
                  aria-invalid={filterErrors.from ? 'true' : undefined}
                  aria-describedby={filterErrors.from ? 'd-filter-from-error' : undefined}
                  onChange={(event) => {
                    setFromLocal(event.target.value);
                    setFilterErrors((prev) => ({ ...prev, from: undefined }));
                  }}
                />
                {filterErrors.from ? (
                  <p id="d-filter-from-error" role="alert" className={dStyles.dErrorText}>
                    {filterErrors.from}
                  </p>
                ) : null}
              </div>
              <div className={dStyles.dField}>
                <label htmlFor="d-filter-to" className={dStyles.dLabel}>
                  {D_FILTER_TO}
                </label>
                <input
                  id="d-filter-to"
                  className={dStyles.dInput}
                  type="datetime-local"
                  value={toLocal}
                  aria-invalid={filterErrors.to ? 'true' : undefined}
                  aria-describedby={filterErrors.to ? 'd-filter-to-error' : undefined}
                  onChange={(event) => {
                    setToLocal(event.target.value);
                    setFilterErrors((prev) => ({ ...prev, to: undefined }));
                  }}
                />
                {filterErrors.to ? (
                  <p id="d-filter-to-error" role="alert" className={dStyles.dErrorText}>
                    {filterErrors.to}
                  </p>
                ) : null}
              </div>
            </>
          ) : null}
          <div className={dStyles.dField}>
            <label htmlFor="d-filter-period" className={dStyles.dLabel}>
              {D_FILTER_PERIOD}
            </label>
            <input
              id="d-filter-period"
              className={dStyles.dInput}
              type="text"
              value={periodId}
              onChange={(event) => setPeriodId(event.target.value)}
            />
          </div>
        </div>
        <div className={dStyles.dBtnRow}>
          <Button variant="primary" type="submit" small>
            {D_FILTER_APPLY}
          </Button>
          <Button variant="secondary" small type="button" onClick={handleClearFilters}>
            {D_FILTER_CLEAR}
          </Button>
        </div>
      </form>

      {loadingInitial ? (
        <p role="status" className={dStyles.dStatusLine}>
          {D_EVENTS_LOADING}
        </p>
      ) : null}

      {loadError ? (
        <ErrorBox
          title={D_EVENTS_LOAD_ERROR_TITLE}
          message={loadError}
          actionLabel={D_RETRY}
          onAction={() => void reload(appliedFilter)}
        />
      ) : null}

      {empty && !filterActive ? (
        <EmptyState>
          <p>{liveEnabled ? D_EVENTS_EMPTY : D_RETAINED_EMPTY}</p>
          {liveEnabled ? <p className={dStyles.dHint}>{D_EVENTS_EMPTY_NOTE}</p> : null}
        </EmptyState>
      ) : null}

      {empty && filterActive ? (
        <EmptyState
          actions={
            <Button variant="secondary" onClick={handleClearFilters}>
              {D_FILTER_CLEAR}
            </Button>
          }
        >
          <p>{D_EVENTS_FILTER_EMPTY}</p>
        </EmptyState>
      ) : null}

      {items.length > 0 ? (
        <div className={dStyles.dToolbar}>
          <p className={dStyles.dSelectedCount}>{dSelectedCount(selected.size)}</p>
          <div className={dStyles.dBtnRow}>
            <Button
              variant="danger"
              small
              disabled={selected.size === 0}
              onClick={() => {
                setDeleteError(null);
                setDeleteRequest({ type: 'selected' });
              }}
            >
              {D_DELETE_SELECTED}
            </Button>
            <Button
              variant="secondary"
              small
              onClick={() => {
                setDeleteError(null);
                setDeleteRequest({ type: 'all' });
              }}
            >
              {D_DELETE_ALL}
            </Button>
          </div>
        </div>
      ) : null}

      {items.length > 0 ? (
        <div className={dStyles.dTableWrap}>
          <table className={dStyles.dEventTable} aria-label={D_TABLE_LABEL}>
            <thead>
              <tr>
                <th scope="col">
                  <input
                    ref={selectAllRef}
                    type="checkbox"
                    aria-label={D_SELECT_ALL}
                    checked={allSelected}
                    onChange={toggleSelectAll}
                  />
                </th>
                <th scope="col">{D_COL_TIME}</th>
                <th scope="col">{D_COL_APP}</th>
                <th scope="col">{D_COL_DEST}</th>
                <th scope="col">{D_COL_BYTES}</th>
                <th scope="col">{D_COL_DIRECTION}</th>
                <th scope="col">{D_COL_CONTENT}</th>
              </tr>
            </thead>
            <tbody>
              {items.map((item) => {
                const uuid = item.event.event_uuid;
                const event = item.event;
                const dest = dEventDestLabel(event);
                const isSelected = selected.has(uuid);
                return (
                  <tr key={uuid} data-event-uuid={uuid} className={dStyles.dEventRow}>
                    <td data-label="Seç">
                      <input
                        type="checkbox"
                        aria-label={dSelectEventLabel(event.app.name, dest)}
                        checked={isSelected}
                        onChange={(changeEvent) =>
                          toggleSelect(uuid, changeEvent.target.checked)
                        }
                      />
                    </td>
                    <td data-label={D_COL_TIME}>
                      <button
                        type="button"
                        className={dStyles.dRowButton}
                        onClick={() => openDetail(item)}
                      >
                        {formatClock(event.ts_utc)}
                      </button>
                    </td>
                    <td data-label={D_COL_APP}>{event.app.name}</td>
                    <td data-label={D_COL_DEST}>{dest}</td>
                    <td data-label={D_COL_BYTES}>
                      {dBytesCellLabel(event.bytes_out, event.bytes_quality)}
                    </td>
                    <td data-label={D_COL_DIRECTION}>
                      {D_DIRECTION_LABELS[event.direction]}
                    </td>
                    <td data-label={D_COL_CONTENT}>
                      <span>{D_CONTENT_NOT_VISIBLE}</span>
                      {item.extension_match ? (
                        <span className={dStyles.dExtBadge}>
                          {dExtensionMatchLine(item.extension_match)}
                        </span>
                      ) : null}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : null}

      {nextCursor ? (
        <div className={dStyles.dBtnRow}>
          <Button
            variant="secondary"
            onClick={() => void handleLoadMore()}
            disabled={loadingMore}
          >
            {loadingMore ? D_EVENTS_LOADING_MORE : D_EVENTS_LOAD_MORE}
          </Button>
        </div>
      ) : null}

      {extensionItems.length > 0 ? (
        <section className={dStyles.dExtSection} aria-labelledby="d-ext-items-heading">
          <h3 id="d-ext-items-heading" className={dStyles.dSubHeading}>
            {D_EXT_SECTION_TITLE}
          </h3>
          <p className={dStyles.dHint}>{D_EXT_NO_CONTENT_NOTE}</p>
          <ul className={dStyles.dExtItemsList}>
            {extensionItems.map((match) => (
              <li
                key={`${match.event_id}-${match.site_host}-${match.observed_at}`}
                className={dStyles.dExtItem}
              >
                <p className={dStyles.dExtTitle}>
                  <strong>{D_EXT_SECTION_TITLE}</strong> - {match.site_host}
                </p>
                <p>
                  {D_EXT_BROWSER_LABEL}: {D_BROWSER_LABELS[match.browser]} •{' '}
                  {D_EXT_KIND_LABEL}: {D_EXTENSION_KIND_LABELS[match.kind]} •{' '}
                  {D_EXT_OBSERVED_LABEL}: {formatDateTime(match.observed_at)}
                </p>
                <p>
                  {D_EXT_FIELD_TYPES_LABEL}: {formatFieldTypes(match.field_types)} •{' '}
                  {D_EXT_FILES_LABEL}: {formatExtensionFiles(match.files)}
                </p>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {detail ? (
        <DEventDetailDrawer
          item={detail}
          error={detailError}
          onClose={() => {
            setDetail(null);
            setDetailError(null);
          }}
          onDelete={() => {
            const uuid = detail.event.event_uuid;
            setDeleteError(null);
            setDetail(null);
            setDetailError(null);
            setDeleteRequest({ type: 'single', uuid });
          }}
        />
      ) : null}

      {deleteRequest ? (
        <ModalDialog
          title={D_DELETE_CONFIRM_TITLE}
          eyebrow={D_APPROVAL_EYEBROW}
          onClose={() => {
            if (!deleting) {
              setDeleteRequest(null);
              setDeleteError(null);
            }
          }}
          dismissable={!deleting}
          footer={
            <>
              <Button
                variant="secondary"
                onClick={() => {
                  setDeleteRequest(null);
                  setDeleteError(null);
                }}
                disabled={deleting}
              >
                {D_CANCEL}
              </Button>
              <Button
                variant="danger"
                onClick={() => void handleConfirmDelete()}
                disabled={deleting}
              >
                {deleting ? D_DELETE_BUSY : D_DELETE_CONFIRM_BUTTON}
              </Button>
            </>
          }
        >
          <div className={dStyles.dStackSm}>
            <p>
              {deleteRequest.type === 'all'
                ? D_DELETE_ALL_CONFIRM
                : dDeleteSelectedConfirm(
                    deleteRequest.type === 'single' ? 1 : selected.size,
                  )}
            </p>
            {deleteError ? (
              <ErrorBox title={D_DELETE_ERROR_TITLE} message={deleteError} />
            ) : null}
          </div>
        </ModalDialog>
      ) : null}
    </div>
  );
}

function DEventDetailDrawer({
  item,
  error,
  onClose,
  onDelete,
}: {
  item: DEventItem;
  error: string | null;
  onClose: () => void;
  onDelete: () => void;
}) {
  const event = item.event;
  const dest = event.dest;
  const destLabel = dEventDestLabel(event);
  const match = item.extension_match;

  return (
    <Drawer title={D_DETAIL_TITLE} eyebrow={D_DETAIL_EYEBROW} onClose={onClose}>
      <div className={dStyles.dStackSm}>
        {error ? <ErrorBox title={D_DETAIL_TITLE} message={error} /> : null}

        <section aria-labelledby="d-detail-app-heading">
          <h3 id="d-detail-app-heading" className={dStyles.dSubHeading}>
            {D_DETAIL_LABELS.app}
          </h3>
          <dl className={dStyles.dMetaList}>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.app}</dt>
              <dd>{event.app.name}</dd>
            </div>
            {event.app.path ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.appPath}</dt>
                <dd className={dStyles.dBreak}>{event.app.path}</dd>
              </div>
            ) : null}
            {event.app.signer ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.signer}</dt>
                <dd>{event.app.signer}</dd>
              </div>
            ) : null}
            {event.app.bundle_id ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.bundleId}</dt>
                <dd>{event.app.bundle_id}</dd>
              </div>
            ) : null}
            {event.pid !== undefined ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.pid}</dt>
                <dd>{event.pid}</dd>
              </div>
            ) : null}
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.agentVersion}</dt>
              <dd>{event.agent_version}</dd>
            </div>
          </dl>
        </section>

        <section aria-labelledby="d-detail-dest-heading">
          <h3 id="d-detail-dest-heading" className={dStyles.dSubHeading}>
            {D_DETAIL_LABELS.dest}
          </h3>
          <dl className={dStyles.dMetaList}>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.dest}</dt>
              <dd>{destLabel}</dd>
            </div>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.hostSource}</dt>
              <dd>{D_HOST_SOURCE_LABELS[dest.host_source]}</dd>
            </div>
            {dest.sni ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.sni}</dt>
                <dd>{dest.sni}</dd>
              </div>
            ) : null}
            {dest.ip ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.ip}</dt>
                <dd>{dest.ip}</dd>
              </div>
            ) : null}
            {dest.port !== undefined ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.port}</dt>
                <dd>{dest.port}</dd>
              </div>
            ) : null}
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.protocol}</dt>
              <dd>{D_PROTOCOL_LABELS[dest.protocol]}</dd>
            </div>
          </dl>
        </section>

        <section aria-labelledby="d-detail-event-heading">
          <h3 id="d-detail-event-heading" className={dStyles.dSubHeading}>
            {D_DETAIL_LABELS.time}
          </h3>
          <dl className={dStyles.dMetaList}>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.time}</dt>
              <dd>{formatDateTime(event.ts_utc)}</dd>
            </div>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.direction}</dt>
              <dd>{D_DIRECTION_LABELS[event.direction]}</dd>
            </div>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.bytes}</dt>
              <dd>
                {formatBytesWithExact(event.bytes_out, event.bytes_quality)}
              </dd>
            </div>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.bytesQuality}</dt>
              <dd>{D_BYTES_QUALITY_LABELS[event.bytes_quality]}</dd>
            </div>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.captureBackend}</dt>
              <dd>{D_CAPTURE_BACKEND_LABELS[event.capture_backend]}</dd>
            </div>
            <div className={dStyles.dMetaRow}>
              <dt>{D_DETAIL_LABELS.visibility}</dt>
              <dd>{D_CONTENT_VISIBILITY_LABELS[event.content_visibility]}</dd>
            </div>
            {item.period_id ? (
              <div className={dStyles.dMetaRow}>
                <dt>{D_DETAIL_LABELS.period}</dt>
                <dd className={dStyles.dBreak}>{item.period_id}</dd>
              </div>
            ) : null}
          </dl>
        </section>

        <Callout tone="warning" label={D_DETAIL_CONTENT_TITLE}>
          <p>{D_DETAIL_CONTENT_NOTE}</p>
          <p className={dStyles.dHint}>{D_DETAIL_VISIBILITY_NOTE}</p>
        </Callout>

        <Callout tone="info" label={D_DETAIL_NO_INTERCEPT_TITLE}>
          <p>{D_DETAIL_NO_INTERCEPT_NOTE}</p>
        </Callout>

        {match ? (
          <section aria-labelledby="d-detail-ext-heading">
            <h3 id="d-detail-ext-heading" className={dStyles.dSubHeading}>
              {D_DETAIL_EXTENSION_HEADING}
            </h3>
            <dl className={dStyles.dMetaList}>
              <div className={dStyles.dMetaRow}>
                <dt>{D_EXT_BROWSER_LABEL}</dt>
                <dd>{D_BROWSER_LABELS[match.browser]}</dd>
              </div>
              <div className={dStyles.dMetaRow}>
                <dt>{D_EXT_KIND_LABEL}</dt>
                <dd>{D_EXTENSION_KIND_LABELS[match.kind]}</dd>
              </div>
              <div className={dStyles.dMetaRow}>
                <dt>{D_EXT_FIELD_TYPES_LABEL}</dt>
                <dd>
                  {match.field_types.length > 0
                    ? match.field_types.map((type) => D_FIELD_TYPE_LABELS[type]).join(', ')
                    : 'belirtilmedi'}
                </dd>
              </div>
              <div className={dStyles.dMetaRow}>
                <dt>{D_EXT_FILES_LABEL}</dt>
                <dd>{formatExtensionFiles(match.files)}</dd>
              </div>
            </dl>
            <p className={dStyles.dHint}>{D_DETAIL_EXTENSION_NOTE}</p>
          </section>
        ) : null}

        <div className={dStyles.dBtnRow}>
          <Button variant="danger" onClick={onDelete}>
            {D_DETAIL_DELETE}
          </Button>
          <Button variant="secondary" onClick={onClose}>
            {D_DETAIL_CLOSE}
          </Button>
        </div>
      </div>
    </Drawer>
  );
}
