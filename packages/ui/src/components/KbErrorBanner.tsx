/**
 * B-12 global warning banner for knowledge base update failures.
 * Shown under the top status bar on every shell screen while the last KB
 * update failed; `role="status"` (polite, never steals focus), closable — the
 * top status bar keeps the error summary afterwards. A new failure re-shows it.
 */
import { useNavigate } from 'react-router-dom';
import { useKbUpdateNow } from '../app/queries';
import { kbErrorHeadline } from '../ipc/adapters';
import { isKbBannerVisible, useKbStore } from '../state/kbStore';
import { Button } from './Button';
import styles from './components.module.css';

export function KbErrorBanner({ version }: { version: string }) {
  const navigate = useNavigate();
  const visible = useKbStore(isKbBannerVisible);
  const dismissBanner = useKbStore((s) => s.dismissBanner);
  const { run } = useKbUpdateNow();

  if (!visible) return null;

  return (
    <div role="status" className={styles.kbBanner} data-testid="kb-banner">
      <p className={styles.kbBannerText}>{kbErrorHeadline(version)}</p>
      <div className={styles.kbBannerActions}>
        <Button variant="secondary" small onClick={() => navigate('/settings/kb')}>
          Bilgi tabanına git
        </Button>
        <Button variant="secondary" small onClick={() => void run()}>
          Yeniden dene
        </Button>
        <Button variant="link" small onClick={dismissBanner}>
          Kapat
        </Button>
      </div>
    </div>
  );
}
