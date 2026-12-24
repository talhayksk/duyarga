/**
 * E-04 — Ana pencere kabuğu: persistent navigation, top status bar with the
 * single-action [Durdur] (also Ctrl+Shift+X / Cmd+Shift+X → runtime.stopAll),
 * AI status, KB status and offline note. Onboarding screens render outside it.
 */
import { useCallback, useEffect, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { NavLink, Outlet, useLocation, useNavigate } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import type { TestRun } from '../../ipc/contract';
import {
  aiStatusBarLabel,
  errorMessage,
  kbErrorHeadline,
  toAiKeyStatusView,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { TEST_HISTORY_LIMIT, useActiveRuns, useTestsHistory } from '../../app/queries';
import { useOffline } from '../../app/useOffline';
import { deriveScanProgress } from '../../domain/scanProgress';
import {
  activeStoppedMessage,
  activeTopbarLabel,
  isActiveRunRunning,
} from '../../domain/activeTest';
import { isTestRunRunning, testRunViewToWire, testTopbarLabel } from '../../domain/tests';
import { useAppStore } from '../../state/appStore';
import { useActiveStore } from '../../state/activeStore';
import { recallActiveRunSession } from '../../state/activeRunHint';
import { useTestsStore } from '../../state/testsStore';
import { recallTestRunStarted } from '../../state/testRunHint';
import { useKbStore } from '../../state/kbStore';
import { AiKeyLink } from '../../components/AiKeyLink';
import { BrandLockup } from '../../components/Brand';
import { Button } from '../../components/Button';
import { KbErrorBanner } from '../../components/KbErrorBanner';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';

const NAV_ITEMS = [
  { to: '/', label: 'Panel', end: true, enabled: true },
  { to: '/security', label: 'Güvenlik', end: false, enabled: true },
  { to: '/tests', label: 'Testler', end: false, enabled: true },
  { to: '/git', label: 'Git/CI', end: false, enabled: false },
  { to: '/monitoring', label: 'İzleme', end: false, enabled: false },
  { to: '/reports', label: 'Kanıt Raporu', end: false, enabled: true },
  { to: '/settings/privacy', label: 'Ayarlar', end: false, enabled: true },
] as const;

export function AppShell({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const offline = useOffline();
  const activeScan = useAppStore((s) => s.activeScan);
  const setAnnouncement = useAppStore((s) => s.setAnnouncement);
  const trackedActiveRun = useActiveStore((s) => s.run);
  const trackedSessionId = trackedActiveRun?.session_id ?? null;
  // `run.list` is scoped to one session: prefer the tracked/known session, else
  // the newest session from `scan.list` (shell scans are newest first), else a
  // session remembered when an active run existed before the reload. The query
  // only runs when an active run is possible (reload recovery), so apps that
  // never ran an active test do not call `run.list`.
  const latestScanSessionId = shell.scans[0]?.session_id ?? null;
  const rememberedSessionId = recallActiveRunSession();
  const activeRunsSessionId = trackedSessionId ?? rememberedSessionId ?? latestScanSessionId;
  const activeRunsEnabled =
    rememberedSessionId !== null ||
    (trackedActiveRun !== null && isActiveRunRunning(trackedActiveRun.status));
  const kbPhase = useKbStore((s) => s.phase);
  const kbErrorCode = useKbStore((s) => s.errorCode);
  const kbActiveVersion = useKbStore((s) => s.activeVersion);
  const hydrateKbStatus = useKbStore((s) => s.hydrateFromStatus);
  const activeRunsQuery = useActiveRuns(activeRunsEnabled ? activeRunsSessionId : null);
  const trackedTestRun = useTestsStore((s) => s.run);
  // Round 7 (#13/#15): `tests.history` recovers a running test run after a
  // reload; queried only when a test run was started in this session and
  // nothing is tracked yet, so other flows issue no extra request.
  const testRunHistoryEnabled = recallTestRunStarted() && trackedTestRun === null;
  const testsHistoryQuery = useTestsHistory(null, {
    enabled: testRunHistoryEnabled,
    limit: TEST_HISTORY_LIMIT,
  });
  const [menuOpen, setMenuOpen] = useState(false);

  // #33: BYOK/CLI/local status label comes from `ai.keyStatus` (connection_kind
  // + provider_label). Only fetched while the bootstrap reports a connection,
  // so a disconnected app issues no extra request; `evt.ai.updated` and the
  // E-07 connect/disconnect handlers invalidate this shared query.
  const keyStatusQuery = useQuery({
    queryKey: ['ai-key-status'],
    enabled: shell.ai.connected,
    queryFn: async () => toAiKeyStatusView(await client.request('ai.keyStatus', {})),
  });
  const aiText = aiStatusBarLabel(
    shell.ai.connected,
    keyStatusQuery.data,
    shell.ai.provider,
  );

  // Seed the KB runtime (banner, status bar, B-31 cards) from the persisted
  // `kb.status` runtime fields on boot; live events take over afterwards.
  useEffect(() => {
    hydrateKbStatus(shell.kb);
  }, [hydrateKbStatus, shell.kb]);

  const running =
    activeScan !== null && (activeScan.status === 'starting' || activeScan.status === 'running');
  const view =
    activeScan !== null
      ? deriveScanProgress({
          step: activeScan.step,
          current: activeScan.current,
          total: activeScan.total,
          status: activeScan.status,
        })
      : null;

  const stopRunning = useCallback(async () => {
    if (!running) return;
    try {
      await client.request('runtime.stopAll', {});
    } catch (error) {
      setAnnouncement(errorMessage(error));
    }
  }, [client, running, setAnnouncement]);

  // Round 6 (#11/#12): active-test run indicator. `run.list` recovers a run
  // after a reload; live counters arrive through `evt.active.progress` into
  // activeStore. [Durdur] is a single action without approval (`run.stop`).
  const listedActiveRun =
    activeRunsQuery.data?.runs.find((item) => isActiveRunRunning(item.status)) ?? null;
  const activeRun =
    trackedActiveRun && isActiveRunRunning(trackedActiveRun.status) ? trackedActiveRun : listedActiveRun;

  useEffect(() => {
    if (!listedActiveRun) return;
    const stored = useActiveStore.getState().run;
    if (!stored || stored.id !== listedActiveRun.id) {
      useActiveStore.getState().adoptRun(listedActiveRun);
    }
  }, [listedActiveRun]);

  const stopActiveRun = useCallback(
    async (runId: string) => {
      try {
        const result = await client.request('run.stop', { run_id: runId });
        if (result.run) {
          if (isActiveRunRunning(result.run.status)) {
            useActiveStore.getState().adoptRun(result.run);
          } else {
            useActiveStore
              .getState()
              .markStopped(
                result.run,
                result.run.status === 'stopped' ? activeStoppedMessage(result.run.requests_sent) : null,
              );
          }
        }
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: ['active-runs'] }),
          queryClient.invalidateQueries({ queryKey: ['active-run', runId] }),
          queryClient.invalidateQueries({ queryKey: ['active-run'] }),
        ]);
      } catch (error) {
        setAnnouncement(errorMessage(error));
      }
    },
    [client, queryClient, setAnnouncement],
  );

  // Ctrl+Shift+X / Cmd+Shift+X stops a running active test (onaysız).
  useEffect(() => {
    if (!activeRun || running) return;
    const runId = activeRun.id;
    function onKeyDown(event: KeyboardEvent) {
      const modifier = event.ctrlKey || event.metaKey;
      if (modifier && event.shiftKey && event.key.toLowerCase() === 'x') {
        event.preventDefault();
        void stopActiveRun(runId);
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [activeRun, running, stopActiveRun]);

  // Round 7 (#13/#15): test-run indicator. Live counters come from
  // `evt.tests.progress` into testsStore; `tests.history` recovers a running
  // run after a reload; [Durdur] is a single action (`tests.cancel`).
  const listedTestRun = testRunHistoryEnabled
    ? (testsHistoryQuery.data?.find((item) => isTestRunRunning(item.status)) ?? null)
    : null;
  const activeTestRun: TestRun | null =
    trackedTestRun && isTestRunRunning(trackedTestRun.status)
      ? trackedTestRun
      : listedTestRun
        ? testRunViewToWire(listedTestRun)
        : null;

  useEffect(() => {
    if (!listedTestRun) return;
    const stored = useTestsStore.getState().run;
    if (!stored || stored.id !== listedTestRun.id) {
      useTestsStore.getState().adoptRun(testRunViewToWire(listedTestRun));
    }
  }, [listedTestRun]);

  const stopTestRun = useCallback(
    async (runId: string) => {
      try {
        const result = await client.request('tests.cancel', { run_id: runId });
        const current = useTestsStore.getState().run;
        if (current && current.id === runId) {
          useTestsStore.getState().adoptRun({
            ...current,
            status: result.status,
            finished_at: current.finished_at ?? new Date().toISOString(),
          });
        }
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: ['tests-history'] }),
          queryClient.invalidateQueries({ queryKey: ['test-run', runId] }),
          queryClient.invalidateQueries({ queryKey: ['test-run'] }),
        ]);
      } catch (error) {
        setAnnouncement(errorMessage(error));
      }
    },
    [client, queryClient, setAnnouncement],
  );

  // Ctrl+Shift+X / Cmd+Shift+X also cancels a running test run (onaysız).
  useEffect(() => {
    if (!activeTestRun) return;
    const runId = activeTestRun.id;
    function onKeyDown(event: KeyboardEvent) {
      const modifier = event.ctrlKey || event.metaKey;
      if (modifier && event.shiftKey && event.key.toLowerCase() === 'x') {
        event.preventDefault();
        void stopTestRun(runId);
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [activeTestRun, stopTestRun]);

  // Global single-action stop shortcut (UX §6.1). Esc only closes dialogs.
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (!running) return;
      const modifier = event.ctrlKey || event.metaKey;
      if (modifier && event.shiftKey && event.key.toLowerCase() === 'x') {
        event.preventDefault();
        void stopRunning();
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [running, stopRunning]);

  // Close the narrow-window menu on navigation and on Escape.
  useEffect(() => {
    setMenuOpen(false);
  }, [location.pathname]);

  useEffect(() => {
    if (!menuOpen) return;
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape') setMenuOpen(false);
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [menuOpen]);

  function skipToContent(event: React.MouseEvent<HTMLAnchorElement>) {
    event.preventDefault();
    document.getElementById('main')?.focus();
  }

  const kbVersion = kbActiveVersion ?? shell.kb.active_version;
  const kbFailed = (kbPhase === 'failed' || kbPhase === 'offline') && kbErrorCode !== null;
  const kbText = kbFailed
    ? kbErrorHeadline(kbVersion)
    : kbPhase === 'updating'
      ? 'Bilgi tabanı güncelleniyor…'
      : `Bilgi tabanı ${kbVersion}`;

  return (
    <div className={styles.shell}>
      <a href="#main" className="skipLink" onClick={skipToContent}>
        İçeriğe geç
      </a>

      <aside id="app-nav" className={cx(styles.sidebar, menuOpen && styles.sidebarOpen)}>
        <div className={styles.sidebarBrand}>
          <BrandLockup height={22} />
          {menuOpen ? (
            <Button variant="link" small onClick={() => setMenuOpen(false)}>
              Menüyü kapat
            </Button>
          ) : null}
        </div>

        <nav aria-label="Ana gezinme" className={styles.sidebarNav}>
          <ul className={styles.navList}>
            {NAV_ITEMS.map((item) =>
              item.enabled ? (
                <li key={item.label}>
                  <NavLink
                    to={item.to}
                    end={item.end}
                    className={({ isActive }) => cx(styles.navLink, isActive && styles.navLinkActive)}
                  >
                    <span className={styles.navLabel}>{item.label}</span>
                  </NavLink>
                </li>
              ) : (
                <li key={item.label}>
                  <span className={styles.navDisabled} aria-disabled="true">
                    <span className={styles.navLabel}>{item.label}</span>
                    <span className={styles.soonTag}>yakında</span>
                  </span>
                </li>
              ),
            )}
          </ul>
        </nav>

        <div className={styles.sidebarFooter}>
          {shell.activeWorkspace ? (
            <>
              <p className={styles.workspaceName}>{shell.activeWorkspace.name}</p>
              <button
                type="button"
                className={styles.changeLink}
                onClick={() => navigate('/onboarding/workspace')}
              >
                Değiştir
              </button>
            </>
          ) : null}
          <p className={styles.versionLine}>
            {shell.app.version} • {shell.app.channelLabel}
          </p>
        </div>
      </aside>

      <div className={styles.shellBody}>
        <header className={styles.topbar}>
          <Button
            className={styles.menuButton}
            variant="secondary"
            small
            aria-expanded={menuOpen}
            aria-controls="app-nav"
            onClick={() => setMenuOpen(true)}
          >
            Menü
          </Button>

          <div className={styles.topbarStatus}>
            {running && view ? (
              <div className={styles.runningBox} data-testid="running-indicator">
                <span role="status" className={styles.runningLabel}>
                  Tarama sürüyor
                </span>
                <span className={styles.runningPct}>• %{view.percent}</span>
                <Button
                  variant="danger"
                  small
                  onClick={() => void stopRunning()}
                  aria-keyshortcuts="Control+Shift+X Meta+Shift+X"
                  title="Durdur (Ctrl+Shift+X / ⌘⇧X)"
                >
                  Durdur
                </Button>
              </div>
            ) : null}

            {activeRun ? (
              <div
                className={cx(styles.runningBox, styles.activeRunBox)}
                data-testid="active-run-indicator"
              >
                <span role="status" className={styles.activeRunLabel}>
                  {activeTopbarLabel(activeRun.requests_sent, activeRun.budget_requests)}
                </span>
                <Button
                  variant="danger"
                  small
                  onClick={() => void stopActiveRun(activeRun.id)}
                  aria-keyshortcuts="Control+Shift+X Meta+Shift+X"
                  title="Durdur (Ctrl+Shift+X / ⌘⇧X)"
                >
                  Durdur
                </Button>
              </div>
            ) : null}

            {activeTestRun ? (
              <div
                className={cx(styles.runningBox, styles.testRunBox)}
                data-testid="test-run-indicator"
              >
                <span role="status" className={styles.testRunLabel}>
                  {testTopbarLabel({
                    completed:
                      activeTestRun.totals_passed +
                      activeTestRun.totals_failed +
                      activeTestRun.totals_skipped,
                    total: Math.max(
                      activeTestRun.totals_total,
                      activeTestRun.totals_passed +
                        activeTestRun.totals_failed +
                        activeTestRun.totals_skipped,
                    ),
                  })}
                </span>
                <Button
                  variant="danger"
                  small
                  onClick={() => void stopTestRun(activeTestRun.id)}
                  aria-keyshortcuts="Control+Shift+X Meta+Shift+X"
                  title="Durdur (Ctrl+Shift+X / ⌘⇧X)"
                >
                  Durdur
                </Button>
              </div>
            ) : null}

            <span className={styles.statusItem}>
              {aiText}
              {!shell.ai.connected ? <AiKeyLink /> : null}
            </span>

            <span className={styles.statusItem} data-testid="kb-status">
              {kbText}
            </span>

            {offline ? (
              <span className={styles.statusItem}>
                Çevrimdışı — tarama ve testler son kayıtlı bilgiyle çalışır
              </span>
            ) : null}
          </div>
        </header>

        <KbErrorBanner version={kbVersion} />

        <main id="main" tabIndex={-1} className={styles.content}>
          <Outlet />
        </main>
      </div>
    </div>
  );
}
