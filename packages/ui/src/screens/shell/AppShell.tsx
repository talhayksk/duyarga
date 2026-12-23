/**
 * E-04 — Ana pencere kabuğu: persistent navigation, top status bar with the
 * single-action [Durdur] (also Ctrl+Shift+X / Cmd+Shift+X → runtime.stopAll),
 * AI status, KB status and offline note. Onboarding screens render outside it.
 */
import { useCallback, useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { NavLink, Outlet, useLocation, useNavigate } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import {
  aiStatusBarLabel,
  errorMessage,
  kbErrorHeadline,
  toAiKeyStatusView,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useOffline } from '../../app/useOffline';
import { deriveScanProgress } from '../../domain/scanProgress';
import { useAppStore } from '../../state/appStore';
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
  { to: '/tests', label: 'Testler', end: false, enabled: false },
  { to: '/git', label: 'Git/CI', end: false, enabled: false },
  { to: '/monitoring', label: 'İzleme', end: false, enabled: false },
  { to: '/reports', label: 'Kanıt Raporu', end: false, enabled: true },
  { to: '/settings/privacy', label: 'Ayarlar', end: false, enabled: true },
] as const;

export function AppShell({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const location = useLocation();
  const offline = useOffline();
  const activeScan = useAppStore((s) => s.activeScan);
  const setAnnouncement = useAppStore((s) => s.setAnnouncement);
  const kbPhase = useKbStore((s) => s.phase);
  const kbErrorCode = useKbStore((s) => s.errorCode);
  const kbActiveVersion = useKbStore((s) => s.activeVersion);
  const hydrateKbStatus = useKbStore((s) => s.hydrateFromStatus);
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
