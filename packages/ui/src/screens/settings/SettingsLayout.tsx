/**
 * Settings area layout (UX §2.2 "X — Ayarlar"): eyebrow + section tabs
 * (Gizlilik · Bilgi tabanı · AI enabled; Genel ve veriler visibly disabled
 * until a later ticket) + the active screen via <Outlet />.
 */
import { NavLink, Outlet } from 'react-router-dom';
import { cx } from '../../components/cx';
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
      <p className={styles.eyebrow}>Ayarlar</p>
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
