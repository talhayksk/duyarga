/**
 * E-04 — Ana pencere kabuğu: persistent navigation, top status bar with the
 * single-action [Durdur] (also Ctrl+Shift+X / Cmd+Shift+X → runtime.stopAll),
 * AI status, KB status and offline note. Onboarding screens render outside it.
 */
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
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
import {
  TEST_HISTORY_LIMIT,
  useActiveRuns,
  useDStatus,
  useTestsHistory,
} from '../../app/queries';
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
import { BrandMark } from '../../components/Brand';
import { Button } from '../../components/Button';
import { KbErrorBanner } from '../../components/KbErrorBanner';
import { cx } from '../../components/cx';
import { formatCount } from '../d/dCopy';
import styles from '../screens.module.css';

type NavIconName = 'panel' | 'security' | 'tests' | 'git' | 'monitoring' | 'report' | 'settings';

const NAV_ITEMS = [
  { to: '/', label: 'Panel', icon: 'panel', end: true, enabled: true },
  { to: '/security', label: 'Güvenlik', icon: 'security', end: false, enabled: true },
  { to: '/tests', label: 'Testler', icon: 'tests', end: false, enabled: true },
  { to: '/git', label: 'Git/CI', icon: 'git', end: false, enabled: true },
  // S5b: "İzleme" is live (/monitoring -> DScreen); every module route is enabled.
  { to: '/monitoring', label: 'İzleme', icon: 'monitoring', end: false, enabled: true },
  { to: '/reports', label: 'Kanıt raporu', icon: 'report', end: false, enabled: true },
  // `/settings` matches every settings tab (privacy, kb, ai, ...) via NavLink prefix matching.
  { to: '/settings', label: 'Ayarlar', icon: 'settings', end: false, enabled: true },
] as const satisfies readonly {
  to: string;
  label: string;
  icon: NavIconName;
  end: boolean;
  enabled: boolean;
}[];

/**
 * Nav link with an accessible tooltip (rail mode, hover and keyboard focus).
 * The tooltip is portalled to <body> with role="tooltip" and wired through
 * aria-describedby so it is never clipped by the scrolling 64 px sidebar;
 * NavLink keeps React Router's aria-current / active handling.
 */
function NavTooltipLink({
  to,
  end,
  label,
  icon,
}: {
  to: string;
  end: boolean;
  label: string;
  icon: NavIconName;
}) {
  const triggerRef = useRef<HTMLAnchorElement>(null);
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null);
  const tooltipId = `nav-tooltip-${icon}`;

  function show() {
    const rect = triggerRef.current?.getBoundingClientRect();
    setPosition(rect ? { top: rect.top + rect.height / 2, left: rect.right + 8 } : null);
  }

  function hide() {
    setPosition(null);
  }

  return (
    <>
      <NavLink
        ref={triggerRef}
        to={to}
        end={end}
        aria-label={label}
        aria-describedby={position ? tooltipId : undefined}
        title={label}
        className={({ isActive }) => cx(styles.navLink, isActive && styles.navLinkActive)}
        onPointerEnter={show}
        onPointerLeave={hide}
        onFocus={show}
        onBlur={hide}
        onKeyDown={(event) => {
          if (event.key === 'Escape') hide();
        }}
      >
        <NavIcon name={icon} />
        <span className={styles.navLabel}>{label}</span>
      </NavLink>
      {position
        ? createPortal(
            <div
              id={tooltipId}
              role="tooltip"
              className={styles.navTooltip}
              style={{ top: position.top, left: position.left }}
            >
              {label}
            </div>,
            document.body,
          )
        : null}
    </>
  );
}

/** 20 px inline line icons for the shell navigation (1.6 stroke, same language as badges). */
function NavIcon({ name }: { name: NavIconName }) {
  const shapes: Record<NavIconName, ReactNode> = {
    panel: (
      <>
        <rect x="3" y="3" width="6.5" height="6.5" rx="1" />
        <rect x="10.5" y="3" width="6.5" height="6.5" rx="1" />
        <rect x="3" y="10.5" width="6.5" height="6.5" rx="1" />
        <rect x="10.5" y="10.5" width="6.5" height="6.5" rx="1" />
      </>
    ),
    security: (
      <>
        <path d="M10 2.5 16 4.8v4.6c0 3.7-2.4 6.6-6 8.1-3.6-1.5-6-4.4-6-8.1V4.8L10 2.5Z" />
        <path d="m7 10 2.2 2.2L13.2 8" />
      </>
    ),
    tests: (
      <>
        <path d="M6.5 3h7" />
        <path d="M8 3v4.2L4.4 14a2 2 0 0 0 1.8 3h7.6a2 2 0 0 0 1.8-3L12 7.2V3" />
        <path d="M6.4 12h7.2" />
      </>
    ),
    git: (
      <>
        <circle cx="6" cy="5" r="1.8" />
        <circle cx="6" cy="15" r="1.8" />
        <circle cx="14.5" cy="7.5" r="1.8" />
        <path d="M6 6.8v6.4" />
        <path d="M14.5 9.3c0 2.6-2 3.7-4.4 4.1-1.6 .3-3 .6-3.6 1.2" />
      </>
    ),
    monitoring: (
      <>
        <path d="M2.5 10.5h3.2l2-5 3.1 9 2.2-6 1.4 2h3.1" />
      </>
    ),
    report: (
      <>
        <path d="M5 2.5h7l3 3v12H5z" />
        <path d="M12 2.5v3h3" />
        <path d="M7.5 10h5M7.5 13h5" />
      </>
    ),
    settings: (
      <>
        <path d="M3 6h14M3 10h14M3 14h14" />
        <circle cx="7" cy="6" r="1.6" />
        <circle cx="13" cy="10" r="1.6" />
        <circle cx="8.5" cy="14" r="1.6" />
      </>
    ),
  };
  return (
    <span className={styles.navIcon} aria-hidden="true">
      <svg
        viewBox="0 0 20 20"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinecap="round"
        strokeLinejoin="round"
        focusable="false"
        aria-hidden="true"
      >
        {shapes[name]}
      </svg>
    </span>
  );
}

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
  const menuButtonRef = useRef<HTMLButtonElement>(null);
  const sidebarRef = useRef<HTMLElement>(null);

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

  // S5b: D monitoring indicator. The bootstrap D summary gates the `d.status`
  // query so a disabled D issues no request on boot (same pattern as
  // `ai.keyStatus`); `evt.d.status` invalidates `shell` + `d-status`.
  const dSummaryState = shell.d.state;
  const dSummaryLive =
    dSummaryState === 'enabled' ||
    dSummaryState === 'enabling' ||
    dSummaryState === 'stopping' ||
    dSummaryState === 'error';
  const dStatusQuery = useDStatus(dSummaryLive);
  const dState = dStatusQuery.data?.state ?? dSummaryState;
  const dEnabled = dState === 'enabled';
  const dEventCount = dStatusQuery.data?.active_period?.event_count ?? null;

  // Single-action stop for D (`runtime.stopAll` also stops D, D6).
  const stopD = useCallback(async () => {
    try {
      await client.request('runtime.stopAll', {});
    } catch (error) {
      setAnnouncement(errorMessage(error));
    }
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['d-status'] }),
      queryClient.invalidateQueries({ queryKey: ['shell'] }),
    ]);
  }, [client, queryClient, setAnnouncement]);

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

  // Global single-action stop shortcut (UX §6.1): Ctrl+Shift+X / Cmd+Shift+X
  // stops every running piece of work (passive scan, active test, test run).
  // One helper owns the listener; Esc only closes dialogs and the mobile menu.
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      const modifier = event.ctrlKey || event.metaKey;
      if (!(modifier && event.shiftKey && event.key.toLowerCase() === 'x')) return;
      const targets: Array<() => void> = [];
      if (running) targets.push(() => void stopRunning());
      if (activeRun) targets.push(() => void stopActiveRun(activeRun.id));
      if (activeTestRun) targets.push(() => void stopTestRun(activeTestRun.id));
      // D monitoring is stopped by the same shortcut (`runtime.stopAll`, D6).
      if (dEnabled) targets.push(() => void stopD());
      if (targets.length === 0) return;
      event.preventDefault();
      for (const stop of targets) stop();
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [running, stopRunning, activeRun, stopActiveRun, activeTestRun, stopTestRun, dEnabled, stopD]);

  // Close the narrow-window menu on navigation.
  useEffect(() => {
    setMenuOpen(false);
  }, [location.pathname]);

  const closeMenu = useCallback(
    (returnFocus: boolean) => {
      setMenuOpen(false);
      if (returnFocus) menuButtonRef.current?.focus();
    },
    [],
  );

  // Narrow-window drawer (UX-05): focus moves into the menu, Tab cycles inside
  // it, Esc / backdrop / close button close it and return focus to "Menü",
  // and the page behind the scrim does not scroll.
  useEffect(() => {
    if (!menuOpen) return;
    const aside = sidebarRef.current;
    if (!aside) return;
    const focusables = () =>
      Array.from(
        aside.querySelectorAll<HTMLElement>(
          'a[href], button:not([disabled]):not([aria-disabled="true"]), [tabindex]:not([tabindex="-1"])',
        ),
      );
    (aside.querySelector<HTMLElement>('nav a[href]') ?? focusables()[0])?.focus();

    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';

    function onKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeMenu(true);
        return;
      }
      if (event.key !== 'Tab') return;
      const items = focusables();
      if (items.length === 0) return;
      const first = items[0]!;
      const last = items[items.length - 1]!;
      const active = document.activeElement;
      if (event.shiftKey) {
        if (active === first || !aside!.contains(active)) {
          event.preventDefault();
          last.focus();
        }
      } else if (active === last || !aside!.contains(active)) {
        event.preventDefault();
        first.focus();
      }
    }

    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.body.style.overflow = previousOverflow;
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [menuOpen, closeMenu]);

  function skipToContent(event: React.MouseEvent<HTMLAnchorElement>) {
    event.preventDefault();
    document.getElementById('main')?.focus();
  }

  // OBS-12-01: clicking the active link of the current route does not change
  // `location.pathname`, so the route effect alone leaves the mobile drawer
  // open. Close it on every nav link click; for a same-route click (no screen
  // change) return focus to the "Menüyü aç" button.
  function handleNavClick(event: React.MouseEvent<HTMLElement>) {
    if (!menuOpen) return;
    const anchor = (event.target as Element | null)?.closest('a[href]');
    if (!anchor) return;
    const href = anchor.getAttribute('href') ?? '';
    const target = (href.startsWith('#') ? href.slice(1) : href).split('?')[0] ?? '';
    closeMenu(target === location.pathname);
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

      {menuOpen ? (
        <div
          className={styles.navScrim}
          data-testid="nav-scrim"
          aria-hidden="true"
          onClick={() => closeMenu(true)}
        />
      ) : null}

      <aside
        ref={sidebarRef}
        id="app-nav"
        className={cx(styles.sidebar, menuOpen && styles.sidebarOpen)}
        role={menuOpen ? 'dialog' : undefined}
        aria-modal={menuOpen ? true : undefined}
        aria-label={menuOpen ? 'Ana menü' : undefined}
      >
        <div className={styles.sidebarBrand}>
          <BrandMark size={24} tone="dark" className={styles.sidebarBrandMark} />
          {menuOpen ? (
            <Button
              variant="link"
              small
              className={styles.menuClose}
              onClick={() => closeMenu(true)}
            >
              Menüyü kapat
            </Button>
          ) : null}
        </div>

        <nav aria-label="Ana gezinme" className={styles.sidebarNav}>
          <ul className={styles.navList} onClick={handleNavClick}>
            {NAV_ITEMS.map((item) =>
              item.enabled ? (
                <li key={item.label}>
                  <NavTooltipLink
                    to={item.to}
                    end={item.end}
                    label={item.label}
                    icon={item.icon}
                  />
                </li>
              ) : (
                <li key={item.label}>
                  <span
                    className={styles.navDisabled}
                    aria-disabled="true"
                    title={item.label}
                    aria-label={item.label}
                  >
                    <NavIcon name={item.icon} />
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
          <span className={styles.topbarBrand}>
            <BrandMark size={24} className={styles.topbarBrandMark} />
          </span>

          <Button
            ref={menuButtonRef}
            className={styles.menuButton}
            variant="secondary"
            small
            aria-label="Menüyü aç"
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

            {dEnabled ? (
              <div className={styles.runningBox} data-testid="d-indicator">
                <span role="status" className={styles.runningLabel}>
                  {dEventCount !== null
                    ? `İzleme etkin - ${formatCount(dEventCount)} olay`
                    : 'İzleme etkin'}
                </span>
                <Button
                  variant="danger"
                  small
                  onClick={() => void stopD()}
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
