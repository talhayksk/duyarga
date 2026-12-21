/**
 * E-05 — Panel (dashboard).
 * Empty state invites the first passive scan; after a scan it summarises the
 * last completed scan and module status. Anything not produced by #01/#02 is
 * shown as "Henüz çalıştırılmadı" / "Kapalı" — never invented numbers.
 */
import { useNavigate } from 'react-router-dom';
import { formatDate } from '../../domain/format';
import {
  formatLastScanLine,
  formatSecurityCounts,
  type ShellData,
} from '../../ipc/adapters';
import { useFindingsCounts, useStartScan } from '../../app/queries';
import { useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

export function DashboardScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const setReportTarget = useAppStore((s) => s.setReportTarget);
  const { start } = useStartScan();
  const lastScan = shell.lastScan;
  const counts = useFindingsCounts(lastScan?.session_id ?? null);

  let securityStatus: string;
  if (!lastScan) {
    securityStatus = 'Henüz çalıştırılmadı';
  } else if (counts.data) {
    securityStatus = formatSecurityCounts(counts.data);
  } else if (counts.isError) {
    securityStatus = 'Son oturum bilgileri yüklenemedi.';
  } else {
    securityStatus = 'Yükleniyor…';
  }

  function openReport() {
    if (!lastScan) return;
    setReportTarget({ scanId: lastScan.scan_id, sessionId: lastScan.session_id });
    navigate('/security/report');
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>Panel</ScreenTitle>

      {lastScan ? (
        <section className={styles.card} aria-labelledby="last-scan-title">
          <h2 id="last-scan-title" className={styles.cardTitle}>
            Son tarama
          </h2>
          <p className={styles.summaryHeadline}>{formatLastScanLine(lastScan)}</p>
          <div className={styles.consentActions}>
            <Button variant="primary" onClick={openReport}>
              İnteraktif raporu aç
            </Button>
            <Button variant="secondary" onClick={() => navigate('/security')}>
              Güvenliğe git
            </Button>
          </div>
        </section>
      ) : (
        <EmptyState
          actions={
            <Button variant="primary" onClick={() => void start()}>
              Taramayı başlat
            </Button>
          }
        >
          <p className={styles.lead}>
            Hoş geldiniz. İlk güvenlik taramanızı başlatın — AI anahtarı gerekmez, internet
            gerekmez.
          </p>
        </EmptyState>
      )}

      {counts.isError && lastScan ? (
        <ErrorBox
          message="Son oturum bilgileri yüklenemedi."
          actionLabel="Yeniden dene"
          onAction={() => void counts.refetch()}
        />
      ) : null}

      <section className={styles.stack} aria-labelledby="module-summary-title">
        <h2 id="module-summary-title" className={styles.sectionTitle}>
          Modül durumu
        </h2>
        <ul className={styles.moduleList} aria-label="Modül durumu">
          <li className={styles.moduleCard}>
            <div className={styles.moduleHeader}>
              <span className={styles.moduleTag} aria-hidden="true">
                A
              </span>
              <h3 className={styles.moduleName}>Güvenlik</h3>
            </div>
            <p className={styles.moduleStatus}>{securityStatus}</p>
          </li>
          <li className={styles.moduleCard}>
            <div className={styles.moduleHeader}>
              <span className={styles.moduleTag} aria-hidden="true">
                B
              </span>
              <h3 className={styles.moduleName}>Testler</h3>
            </div>
            <p className={styles.moduleStatus}>Henüz çalıştırılmadı</p>
          </li>
          <li className={styles.moduleCard}>
            <div className={styles.moduleHeader}>
              <span className={styles.moduleTag} aria-hidden="true">
                C
              </span>
              <h3 className={styles.moduleName}>Git/CI</h3>
            </div>
            <p className={styles.moduleStatus}>Henüz çalıştırılmadı</p>
          </li>
          <li className={styles.moduleCard}>
            <div className={styles.moduleHeader}>
              <span className={styles.moduleTag} aria-hidden="true">
                D
              </span>
              <h3 className={styles.moduleName}>İzleme</h3>
            </div>
            <p className={styles.moduleStatus}>Kapalı</p>
          </li>
          <li className={styles.moduleCard}>
            <div className={styles.moduleHeader}>
              <span className={styles.moduleTag} aria-hidden="true">
                KB
              </span>
              <h3 className={styles.moduleName}>Bilgi tabanı</h3>
            </div>
            <p className={styles.moduleStatus}>
              {shell.kb.active_version} • {formatDate(shell.kb.built_at)}
            </p>
          </li>
        </ul>
      </section>
    </div>
  );
}
