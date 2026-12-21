/**
 * E-16 — Tarama özeti.
 * Files scanned, duration, per-class counts, severity distribution, scope and
 * skipped files, KB and rule-pack versions — all read through the adapter view
 * model built from the BE ScanSummary. Actions: [İnteraktif raporu aç],
 * [Yeniden tara], [Kanıt raporu] (disabled, #10 is a later ticket).
 */
import { Navigate, useNavigate } from 'react-router-dom';
import type { ShellData, ScanSummaryView } from '../../ipc/adapters';
import {
  formatClassCounts,
  formatScanHeadline,
  formatScopeLine,
  formatZeroFindings,
  rulePackLine,
  toScanSummaryView,
} from '../../ipc/adapters';
import { useScanSummary, useStartScan } from '../../app/queries';
import { formatDate } from '../../domain/format';
import { SEVERITY_LABELS, SEVERITY_ORDER } from '../../domain/labels';
import { useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

export function ScanSummaryScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const activeScan = useAppStore((s) => s.activeScan);
  const reportTarget = useAppStore((s) => s.reportTarget);
  const setReportTarget = useAppStore((s) => s.setReportTarget);
  const { start } = useStartScan();

  const scanId = activeScan?.scanId ?? shell.lastScan?.scan_id ?? reportTarget?.scanId ?? null;
  const summaryQuery = useScanSummary(scanId);

  if (scanId === null) {
    return <Navigate to="/security" replace />;
  }

  if (summaryQuery.isPending) {
    return (
      <div className={styles.page}>
        <ScreenTitle>Tarama özeti</ScreenTitle>
        <p role="status">Tarama özeti yükleniyor…</p>
      </div>
    );
  }

  if (summaryQuery.isError) {
    return (
      <div className={styles.page}>
        <ScreenTitle>Tarama özeti</ScreenTitle>
        <ErrorBox
          message="Tarama özeti yüklenemedi."
          actionLabel="Yeniden dene"
          onAction={() => void summaryQuery.refetch()}
        />
      </div>
    );
  }

  const summary = summaryQuery.data;
  const view: ScanSummaryView = toScanSummaryView(summary, {
    kb: shell.kb,
    workspace: shell.activeWorkspace,
  });
  const zero = view.findingsTotal === 0;
  const classLines = formatClassCounts(view.byClass);
  const severityLines = SEVERITY_ORDER.filter((s) => view.bySeverity[s] > 0).map(
    (s) => `${SEVERITY_LABELS[s]} ${view.bySeverity[s]}`,
  );

  function openReport() {
    setReportTarget({ scanId: summary.scan_id, sessionId: summary.session_id });
    navigate('/security/report');
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>Tarama özeti</ScreenTitle>

      <section className={styles.card} aria-labelledby="summary-headline-title">
        <h2 id="summary-headline-title" className={styles.cardTitle}>
          Sonuç
        </h2>
        {zero ? (
          <p className={styles.summaryHeadline}>{formatZeroFindings(view)}</p>
        ) : (
          <p className={styles.summaryHeadline}>{formatScanHeadline(view)}</p>
        )}

        {!zero ? (
          <div className={styles.stackSm}>
            <h3 className={styles.subTitle}>Sınıf bazında bulgular</h3>
            <ul className={styles.countList} aria-label="Sınıf bazında bulgular">
              {classLines.map((line) => (
                <li key={line} className={styles.countItem}>
                  {line}
                </li>
              ))}
            </ul>
            <h3 className={styles.subTitle}>Önem dağılımı</h3>
            <ul className={styles.countList} aria-label="Önem dağılımı">
              {severityLines.map((line) => (
                <li key={line} className={styles.countItem}>
                  {line}
                </li>
              ))}
            </ul>
          </div>
        ) : null}
      </section>

      <section className={styles.card} aria-labelledby="summary-scope-title">
        <h2 id="summary-scope-title" className={styles.cardTitle}>
          Kapsam
        </h2>
        <p>{formatScopeLine(view)}</p>
        {view.filesSkipped.length > 0 ? (
          <ul className={styles.stackSm} aria-label="Taranmayan dosyalar">
            {view.filesSkipped.map((file) => (
              <li key={file.path}>
                <code className={styles.inlineCode}>{file.path}</code> — {file.reasonLabel}
              </li>
            ))}
          </ul>
        ) : null}
      </section>

      <section className={styles.card} aria-labelledby="summary-versions-title">
        <h2 id="summary-versions-title" className={styles.cardTitle}>
          Sürümler
        </h2>
        <p>
          {`Bilgi tabanı ${view.kbVersion} (${
            view.kbBuiltAt ? formatDate(view.kbBuiltAt) : 'tarih bilinmiyor'
          }) • ${rulePackLine(view.rulePacks)}`}
        </p>
        <p className={styles.muted}>{`Kaynak: ${view.kbSourceLabel ?? 'bilinmiyor'}`}</p>
      </section>

      <div className={styles.consentActions}>
        <Button variant="primary" onClick={openReport}>
          İnteraktif raporu aç
        </Button>
        <Button variant="secondary" onClick={() => void start()}>
          Yeniden tara
        </Button>
        <Button variant="secondary" disabled aria-describedby="evidence-report-reason">
          Kanıt raporu
        </Button>
      </div>
      <p id="evidence-report-reason" className={styles.muted}>
        Kanıt raporu bu sürümde henüz hazır değil (yakında).
      </p>
    </div>
  );
}
