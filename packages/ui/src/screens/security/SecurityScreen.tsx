/**
 * E-14 — Güvenlik ana ekranı (#02/#11/#12/#18).
 * Three live tabs: "Pasif tarama" (empty state, last-scan card, KB status card,
 * offline note), "Yetkili aktif test" (E-22…E-25) and "Sürüm ve paketler"
 * (E-26…E-29; `?tab=packages&eco=dotnet|npm`).
 */
import { Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useNavigate, useSearchParams } from 'react-router-dom';
import type { ScanSummary } from '../../ipc/contract';
import {
  buildKbCardModel,
  formatLastScanLine,
  type ShellData,
} from '../../ipc/adapters';
import { useStartScan } from '../../app/queries';
import { useOffline } from '../../app/useOffline';
import { UNSUPPORTED_SCAN_MESSAGE } from '../../domain/modules';
import { useAppStore } from '../../state/appStore';
import { useKbStore } from '../../state/kbStore';
import { Button } from '../../components/Button';
import { EmptyState } from '../../components/Feedback';
import { KbCardContent } from '../../components/KbCardContent';
import { ScreenTitle } from '../../components/ScreenTitle';
import { ActiveTestPanel } from './ActiveTestPanel';
import { PackagesPanel } from './PackagesPanel';
import styles from '../screens.module.css';

export function SecurityScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const offline = useOffline();
  const setReportTarget = useAppStore((s) => s.setReportTarget);
  const scanNotice = useAppStore((s) => s.scanNotice);
  const kbPhase = useKbStore((s) => s.phase);
  const kbErrorCode = useKbStore((s) => s.errorCode);
  const { start } = useStartScan();

  const tabParam = searchParams.get('tab');
  const selectedTab = tabParam === 'active' ? 'active' : tabParam === 'packages' ? 'packages' : 'passive';

  const unsupported = shell.activeWorkspace?.kind === 'unsupported';
  const lastScan: ScanSummary | null = shell.lastScan;
  const kb = shell.kb;
  const kbCard = buildKbCardModel(kb, { phase: kbPhase, errorCode: kbErrorCode }, offline);

  function openReport(scan: ScanSummary) {
    setReportTarget({ scanId: scan.scan_id, sessionId: scan.session_id });
    navigate('/security/report');
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>Güvenlik</ScreenTitle>

      <Tabs
        selectedKey={selectedTab}
        onSelectionChange={(key) => {
          if (key === 'active') setSearchParams({ tab: 'active' }, { replace: true });
          else if (key === 'packages') setSearchParams({ tab: 'packages' }, { replace: true });
          else setSearchParams({}, { replace: true });
        }}
        className={styles.stack}
      >
        <TabList aria-label="Güvenlik sekmeleri" className={styles.tabList}>
          <Tab id="passive" className={styles.tab}>
            Pasif tarama
          </Tab>
          <Tab id="active" className={styles.tab}>
            Yetkili aktif test
          </Tab>
          <Tab id="packages" className={styles.tab}>
            Sürüm ve paketler
          </Tab>
        </TabList>

        <TabPanel id="passive" className={styles.tabPanel}>
          <div className={styles.stack}>
            {scanNotice ? (
              <p role="status" className={styles.noticeStatus}>
                {scanNotice}
              </p>
            ) : null}

            {unsupported ? (
              <EmptyState
                actions={
                  <Button variant="primary" onClick={() => navigate('/onboarding/workspace')}>
                    Başka klasör seç
                  </Button>
                }
              >
                <p className={styles.lead}>{UNSUPPORTED_SCAN_MESSAGE}</p>
              </EmptyState>
            ) : lastScan ? (
              <section className={styles.card} aria-labelledby="last-scan-card-title">
                <h2 id="last-scan-card-title" className={styles.cardTitle}>
                  Son tarama
                </h2>
                <p className={styles.summaryHeadline}>{formatLastScanLine(lastScan)}</p>
                <div className={styles.consentActions}>
                  <Button variant="primary" onClick={() => openReport(lastScan)}>
                    İnteraktif raporu aç
                  </Button>
                  <Button variant="secondary" onClick={() => void start()}>
                    Yeniden tara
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
                  Bu proje için henüz tarama yapılmadı. Pasif tarama kodu inceler, hiçbir ağ
                  isteği göndermez; AI anahtarı olmadan çalışır.
                </p>
              </EmptyState>
            )}

            <section className={styles.card} aria-labelledby="kb-card-title">
              <h2 id="kb-card-title" className={styles.cardTitle}>
                Bilgi tabanı
              </h2>
              <KbCardContent model={kbCard} />
              <p className={styles.muted}>
                Pasif tarama hiçbir ağ isteği göndermez; AI anahtarı olmadan çalışır.
              </p>
              <div className={styles.consentActions}>
                <Button variant="link" small onClick={() => navigate('/settings/kb')}>
                  Bilgi tabanını yönet
                </Button>
              </div>
            </section>
          </div>
        </TabPanel>

        <TabPanel id="active" className={styles.tabPanel}>
          <ActiveTestPanel shell={shell} />
        </TabPanel>
        <TabPanel id="packages" className={styles.tabPanel}>
          <PackagesPanel shell={shell} />
        </TabPanel>
      </Tabs>
    </div>
  );
}
