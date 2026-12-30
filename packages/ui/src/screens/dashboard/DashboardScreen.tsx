/**
 * E-05 — Panel (dashboard).
 * Empty state invites the first passive scan; after a scan it summarises the
 * last completed scan and module status. The B (Testler) card reads the last
 * `tests.history` record; D (İzleme) reads `d.status` (gated so the first-run
 * request set stays minimal) and links to /monitoring; C stays honest
 * ("Henüz çalıştırılmadı"). The E-10 update banner sits at the top of the
 * Panel. An unsupported workspace never offers "Taramayı başlat" (UX-07): it
 * shows the same message as E-14 and offers [Başka klasör seç].
 */
import { useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { Link } from 'react-router-dom';
import type { ReactNode } from 'react';
import { formatDate, formatDateTime } from '../../domain/format';
import { UNSUPPORTED_SCAN_MESSAGE } from '../../domain/modules';
import {
  formatLastScanLine,
  formatSecurityCounts,
  type ShellData,
} from '../../ipc/adapters';
import { userMessageForError } from '../../ipc/errors';
import {
  TEST_HISTORY_LIMIT,
  useDStatus,
  useFindingsCounts,
  useStartScan,
  useTestsHistory,
} from '../../app/queries';
import { useUpdateActions } from '../../app/useAppUpdate';
import { useAppStore } from '../../state/appStore';
import { useUpdateStore } from '../../state/updateStore';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { UpdateBanner } from '../../components/UpdateBanner';
import { cx } from '../../components/cx';
import { formatCount } from '../d/dCopy';
import styles from '../screens.module.css';

function ModuleCard({
  tag,
  name,
  status,
  note,
  to,
}: {
  tag: string;
  name: string;
  status: ReactNode;
  note?: ReactNode;
  to?: string;
}) {
  const body = (
    <>
      <div className={styles.moduleHeader}>
        <span className={styles.moduleTag} aria-hidden="true">
          {tag}
        </span>
        <h3 className={styles.moduleName}>{name}</h3>
      </div>
      <p className={styles.moduleStatus}>{status}</p>
      {note ? <p className={styles.moduleReason}>{note}</p> : null}
    </>
  );
  return (
    <li className={cx(styles.moduleCard, to && styles.moduleCardLinked)}>
      {to ? (
        <Link to={to} className={styles.moduleCardLink}>
          {body}
        </Link>
      ) : (
        <div className={styles.moduleCardStatic} aria-disabled="true">
          {body}
        </div>
      )}
    </li>
  );
}

export function DashboardScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const setReportTarget = useAppStore((s) => s.setReportTarget);
  const { start } = useStartScan();
  const lastScan = shell.lastScan;
  const counts = useFindingsCounts(lastScan?.session_id ?? null);
  const unsupported = shell.activeWorkspace?.kind === 'unsupported';

  // B (Testler) card: the most recent test run from `tests.history` (#13/#15).
  // Loaded once the workspace has a scan session (dashboard summary state) so
  // the first-run flow keeps its minimal request set (the #01+#02 cross-layer
  // fixture declares no tests.* shapes).
  const historyEnabled = !unsupported && lastScan !== null;
  const testHistory = useTestsHistory(null, {
    limit: TEST_HISTORY_LIMIT,
    enabled: historyEnabled,
  });
  const lastTestRun = testHistory.data?.[0] ?? null;

  // S5b: D (İzleme) card. `d.status` is gated on the bootstrap D summary or a
  // completed scan, so the first-run request set (the #01+#02 cross-layer
  // fixture) declares no d.* shapes; a disabled D still reads honestly from
  // the bootstrap summary ("Kapalı" + "Ayarlar'dan etkinleştirilir").
  const dSummary = shell.d;
  const dStatusQuery = useDStatus(dSummary.state !== 'disabled' || lastScan !== null);
  const dStatus = dStatusQuery.data ?? null;
  const dEnabled =
    dStatus?.state === 'enabled' || (dStatus === null && dSummary.state === 'enabled');
  let dStatusText = 'Kapalı';
  let dNote: ReactNode = "Ayarlar'dan etkinleştirilir";
  if (dStatus) {
    if (dStatus.state === 'enabled') {
      dStatusText = `Etkin - ${formatCount(dStatus.active_period?.event_count ?? 0)} olay`;
      dNote = 'Kayıtlar İzleme ekranında.';
    } else if (dStatus.state === 'error') {
      dStatusText = 'Hata';
      dNote = dStatus.last_error_code
        ? userMessageForError({ code: dStatus.last_error_code })
        : 'İzleme servisine ulaşılamıyor.';
    } else if (dStatus.state === 'enabling') {
      dStatusText = 'Etkinleştiriliyor…';
      dNote = undefined;
    } else if (dStatus.state === 'stopping') {
      dStatusText = 'Durduruluyor…';
      dNote = undefined;
    }
  } else if (dSummary.state === 'enabled') {
    dStatusText = 'Etkin';
    dNote = 'Kayıtlar İzleme ekranında.';
  } else if (dSummary.state === 'error') {
    dStatusText = 'Hata';
    dNote = 'İzleme servisine ulaşılamıyor.';
  } else if (dSummary.state === 'enabling') {
    dStatusText = 'Etkinleştiriliyor…';
    dNote = undefined;
  } else if (dSummary.state === 'stopping') {
    dStatusText = 'Durduruluyor…';
    dNote = undefined;
  }

  // E-10: the Panel performs the session's automatic `appUpdate.check` once
  // past first run (same request-set rule as the B/D cards). Settings →
  // Gizlilik offers the manual check at any time.
  const updateCheckAttempted = useUpdateStore((s) => s.autoCheckAttempted);
  const { check: checkUpdate } = useUpdateActions();
  useEffect(() => {
    if (updateCheckAttempted || lastScan === null) return;
    useUpdateStore.getState().markAutoCheck();
    void checkUpdate();
  }, [updateCheckAttempted, lastScan, checkUpdate]);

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

  let testsStatus: string;
  let testsNote: ReactNode = undefined;
  if (!historyEnabled) {
    testsStatus = 'Henüz çalıştırılmadı';
  } else if (testHistory.isError) {
    testsStatus = 'Son çalışma bilgisi yüklenemedi.';
    testsNote = (
      <ErrorBox
        message="Son çalışma bilgisi yüklenemedi."
        actionLabel="Yeniden dene"
        onAction={() => void testHistory.refetch()}
      />
    );
  } else if (testHistory.isPending) {
    testsStatus = 'Yükleniyor';
  } else if (lastTestRun) {
    const when = formatDateTime(lastTestRun.finishedAt ?? lastTestRun.startedAt);
    testsStatus = `Son çalıştırma: ${lastTestRun.failed} kaldı, ${lastTestRun.skipped} atlandı - ${when}`;
  } else {
    testsStatus = 'Henüz çalıştırılmadı';
  }

  function openReport() {
    if (!lastScan) return;
    setReportTarget({ scanId: lastScan.scan_id, sessionId: lastScan.session_id });
    navigate('/security/report');
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>Panel</ScreenTitle>

      <UpdateBanner dEnabled={dEnabled} />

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

      {counts.isError && lastScan && !unsupported ? (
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
          <ModuleCard
            tag="A"
            name="Güvenlik"
            status={securityStatus}
            to={unsupported ? undefined : '/security'}
            note={unsupported ? 'Bu projede kullanılamıyor.' : undefined}
          />
          <ModuleCard
            tag="B"
            name="Testler"
            status={testsStatus}
            note={testsNote}
            to={unsupported ? undefined : '/tests'}
          />
          <ModuleCard
            tag="C"
            name="Git/CI"
            status="Henüz çalıştırılmadı"
            to={unsupported ? undefined : '/git'}
          />
          <ModuleCard
            tag="D"
            name="İzleme"
            status={dStatusText}
            note={dNote}
            to="/monitoring"
          />
          <ModuleCard
            tag="KB"
            name="Bilgi tabanı"
            status={`${shell.kb.active_version} • ${formatDate(shell.kb.built_at)}`}
            to="/settings/kb"
          />
        </ul>
      </section>
    </div>
  );
}
