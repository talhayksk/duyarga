/**
 * Settings area layout (UX §2.2 "X - Ayarlar"): h1 "Ayarlar" → section tabs
 * (Gizlilik · Bilgi tabanı · AI enabled; Genel ve veriler visibly disabled
 * until a later ticket) → the active screen as an h2 via <Outlet />.
 * #38 UX-15: heading order is h1 → tabs → screen h2; no eyebrow above the tabs.
 */
import { NavLink, Outlet } from 'react-router-dom';
import { cx } from '../../components/cx';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

const SETTINGS_TABS = [
  { to: '/settings/privacy', label: 'Gizlilik', enabled: true },
  { to: '/settings/kb', label: 'Bilgi tabanı', enabled: true },
  { to: '/settings/ai', label: 'AI', enabled: true },
  { to: '/settings/general', label: 'Genel ve veriler', enabled: false },
] as const;

export function SettingsLayout() {
  return (
    <div className={styles.page}>
      <ScreenTitle focus={false}>Ayarlar</ScreenTitle>
      <nav aria-label="Ayarlar bölümleri">
        <ul className={styles.settingsTabs}>
          {SETTINGS_TABS.map((tab) =>
            tab.enabled ? (
              <li key={tab.label}>
                <NavLink
                  to={tab.to}
                  className={({ isActive }) =>
                    cx(styles.settingsTab, isActive && styles.settingsTabActive)
                  }
                >
                  {tab.label}
                </NavLink>
              </li>
            ) : (
              <li key={tab.label}>
                <span
                  className={cx(styles.settingsTab, styles.settingsTabDisabled)}
                  aria-disabled="true"
                >
                  {tab.label} <span className={styles.soonTag}>yakında</span>
                </span>
              </li>
            ),
          )}
        </ul>
      </nav>
      <Outlet />
    </div>
  );
}
