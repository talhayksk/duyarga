/**
 * E-17 — İnteraktif bulgu raporu (read-only in #02).
 *
 * Data: all findings of the session are fetched once via `fetchAllFindings`
 * (BE `findings.list`, server sort `severity_rank:desc`, 200-row cursor pages)
 * plus session-wide `findings.counts`. Because BE only supports the server
 * filter {severity, origin, status, file(file_path only)} and the default sort,
 * the free-text search, the alternate sorts (severity asc / file A–Z) and the
 * file-or-package filter are applied client-side with domain/findings.ts.
 *
 * UI: status counter chips, search + severity/origin/file/sort controls,
 * findings grouped by severity, empty / filter-empty / error states, and the
 * E-18 read-only drawer on selection. No decision buttons exist in this pass.
 */
import { useMemo, useState } from 'react';
import { Navigate } from 'react-router-dom';
import type {
  FindingOrigin,
  FindingStatus,
  Severity,
} from '../../ipc/contract';
import {
  countOf,
  formatZeroFindings,
  toScanSummaryView,
  type ShellData,
} from '../../ipc/adapters';
import {
  useFindingsCounts,
  useScanSummary,
  useSessionFindings,
} from '../../app/queries';
import {
  FINDING_STATUS_LABELS,
  FINDING_STATUS_ORDER,
  ORIGIN_LABELS,
  ORIGIN_ORDER,
  SEVERITY_LABELS,
  SEVERITY_ORDER,
  capitalizeFirst,
} from '../../domain/labels';
import {
  fileFilterOptions,
  filterFindings,
  groupFindingsBySeverity,
  sortFindings,
  type FindingQueryFilter,
  type FindingSort,
} from '../../domain/findings';
import { formatDateTime } from '../../domain/format';
import { useAppStore, type ReportTarget } from '../../state/appStore';
import { AiKeyLink } from '../../components/AiKeyLink';
import { Button } from '../../components/Button';
import { Callout, EmptyState, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import { FindingCard } from './FindingCard';
import { FindingDetailDrawer } from './FindingDetailDrawer';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

export function FindingReportScreen({ shell }: { shell: ShellData }) {
  const activeScan = useAppStore((s) => s.activeScan);
  const reportTarget = useAppStore((s) => s.reportTarget);

  const target: ReportTarget | null =
    reportTarget ??
    (shell.lastScan
      ? { scanId: shell.lastScan.scan_id, sessionId: shell.lastScan.session_id }
      : null) ??
    (activeScan?.scanId && activeScan.sessionId
      ? { scanId: activeScan.scanId, sessionId: activeScan.sessionId }
      : null);

  const [search, setSearch] = useState('');
  const [severity, setSeverity] = useState<Severity | ''>('');
  const [origin, setOrigin] = useState<FindingOrigin | ''>('');
  const [file, setFile] = useState('');
  const [statuses, setStatuses] = useState<FindingStatus[]>([]);
  const [sort, setSort] = useState<FindingSort>('severity_rank:desc');
  const [selectedFindingId, setSelectedFindingId] = useState<string | null>(null);

  const sessionId = target?.sessionId ?? null;
  const scanId = target?.scanId ?? null;

  const filter = useMemo<FindingQueryFilter>(() => {
    const next: FindingQueryFilter = {};
    if (statuses.length > 0) next.status = statuses;
    if (severity !== '') next.severity = [severity];
    if (origin !== '') next.origin = [origin];
    if (file !== '') next.file = file;
    if (search.trim() !== '') next.search = search.trim();
    return next;
  }, [statuses, severity, origin, file, search]);

  const filterActive =
    statuses.length > 0 ||
    severity !== '' ||
    origin !== '' ||
    file !== '' ||
    search.trim() !== '';

  const findingsQuery = useSessionFindings(sessionId);
  const countsQuery = useFindingsCounts(sessionId);
  const summaryQuery = useScanSummary(scanId);

  const items = useMemo(() => findingsQuery.data?.items ?? [], [findingsQuery.data]);
  const fileOptions = useMemo(() => fileFilterOptions(items), [items]);
  const filtered = useMemo(() => filterFindings(items, filter), [items, filter]);
  // Default order is the BE server order (severity desc + tie-breaks); only alternate sorts re-sort client-side.
  const ordered = useMemo(
    () => (sort === 'severity_rank:desc' ? filtered : sortFindings(filtered, sort)),
    [filtered, sort],
  );

  if (!target) {
    return <Navigate to="/security" replace />;
  }

  function toggleStatus(status: FindingStatus) {
    setStatuses((prev) =>
      prev.includes(status) ? prev.filter((s) => s !== status) : [...prev, status],
    );
  }

  function clearFilters() {
    setSearch('');
    setSeverity('');
    setOrigin('');
    setFile('');
    setStatuses([]);
    setSort('severity_rank:desc');
  }

  function retryLoad() {
    void findingsQuery.refetch();
    void countsQuery.refetch();
  }

  const zeroView = summaryQuery.data
    ? toScanSummaryView(summaryQuery.data, { kb: shell.kb, workspace: shell.activeWorkspace })
    : null;
  const noFindingsAtAll =
    findingsQuery.isSuccess && findingsQuery.data.total === 0 && !filterActive;

  return (
    <div className={styles.page}>
      <div className={styles.stackSm}>
        <ScreenTitle>İnteraktif bulgu raporu</ScreenTitle>
        {zeroView ? (
          <p className={styles.muted}>
            {formatDateTime(zeroView.startedAt)} • {zeroView.filesScanned} dosya tarandı •{' '}
            {zeroView.findingsTotal} bulgu
          </p>
        ) : null}
      </div>

      <Callout>
        <p>
          Bu sürümde rapor salt okunurdur; bulgu kararları (Çöz, Dokunma vb.) henüz etkin değil.
        </p>
      </Callout>

      {!shell.ai.connected ? (
        <Callout>
          <p>
            AI anahtarı bağlı değil. Tespit, tarama, mevcut testleri çalıştırma ve envanter AI
            olmadan çalışır.
          </p>
          <div className={styles.consentActions}>
            <AiKeyLink />
          </div>
        </Callout>
      ) : null}

      {countsQuery.data ? (
        <section aria-label="Durum sayıları" className={styles.chipRow}>
          {FINDING_STATUS_ORDER.map((status) => {
            const active = statuses.includes(status);
            return (
              <button
                key={status}
                type="button"
                className={cx(styles.chip, active && styles.chipActive)}
                aria-pressed={active}
                onClick={() => toggleStatus(status)}
              >
                <span>{capitalizeFirst(FINDING_STATUS_LABELS[status])}</span>{' '}
                <span className={styles.chipCount}>{countOf(countsQuery.data.by_status, status)}</span>
              </button>
            );
          })}
        </section>
      ) : null}

      <section className={styles.filterBar} aria-label="Filtreler">
        <div className={comp.field}>
          <label htmlFor="finding-search" className={comp.fieldLabel}>
            Bulgu ara
          </label>
          <input
            id="finding-search"
            type="search"
            className={comp.input}
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            autoComplete="off"
          />
        </div>

        <div className={comp.field}>
          <label htmlFor="filter-severity" className={comp.fieldLabel}>
            Önem
          </label>
          <select
            id="filter-severity"
            className={comp.select}
            value={severity}
            onChange={(event) => setSeverity(event.target.value as Severity | '')}
          >
            <option value="">Tümü</option>
            {SEVERITY_ORDER.map((s) => (
              <option key={s} value={s}>
                {SEVERITY_LABELS[s]}
              </option>
            ))}
          </select>
        </div>

        <div className={comp.field}>
          <label htmlFor="filter-origin" className={comp.fieldLabel}>
            Sınıf
          </label>
          <select
            id="filter-origin"
            className={comp.select}
            value={origin}
            onChange={(event) => setOrigin(event.target.value as FindingOrigin | '')}
          >
            <option value="">Tümü</option>
            {ORIGIN_ORDER.map((o) => (
              <option key={o} value={o}>
                {ORIGIN_LABELS[o]}
              </option>
            ))}
          </select>
        </div>

        <div className={comp.field}>
          <label htmlFor="filter-file" className={comp.fieldLabel}>
            Dosya
          </label>
          <select
            id="filter-file"
            className={comp.select}
            value={file}
            onChange={(event) => setFile(event.target.value)}
          >
            <option value="">Tümü</option>
            {fileOptions.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>

        <div className={comp.field}>
          <label htmlFor="filter-sort" className={comp.fieldLabel}>
            Sırala
          </label>
          <select
            id="filter-sort"
            className={comp.select}
            value={sort}
            onChange={(event) => setSort(event.target.value as FindingSort)}
          >
            <option value="severity_rank:desc">Önem (yüksekten düşüğe)</option>
            <option value="severity_rank:asc">Önem (düşükten yükseğe)</option>
            <option value="file:asc">Dosya (A–Z)</option>
          </select>
        </div>

        {filterActive ? (
          <div className={styles.filterActions}>
            <Button variant="secondary" onClick={clearFilters}>
              Filtreleri temizle
            </Button>
          </div>
        ) : null}
      </section>

      {findingsQuery.isPending ? (
        <p role="status">Bulgu listesi yükleniyor…</p>
      ) : findingsQuery.isError || countsQuery.isError ? (
        <ErrorBox
          message="Tarama oturumu yüklenemedi."
          actionLabel="Yeniden dene"
          onAction={retryLoad}
        />
      ) : noFindingsAtAll ? (
        <EmptyState>
          <p className={styles.lead}>
            {zeroView ? formatZeroFindings(zeroView) : 'Bulgu bulunamadı.'}
          </p>
        </EmptyState>
      ) : ordered.length === 0 ? (
        <EmptyState
          actions={
            <Button variant="primary" onClick={clearFilters}>
              Filtreleri temizle
            </Button>
          }
        >
          <p className={styles.lead}>Filtreye uyan bulgu yok.</p>
        </EmptyState>
      ) : sort === 'file:asc' ? (
        <section aria-labelledby="group-file">
          <h2 id="group-file" className={styles.groupTitle}>
            Dosyaya göre sıralı ({ordered.length})
          </h2>
          <ul className={styles.findingList}>
            {ordered.map((finding) => (
              <li key={finding.finding_id}>
                <FindingCard finding={finding} onOpen={setSelectedFindingId} />
              </li>
            ))}
          </ul>
        </section>
      ) : (
        <div className={styles.groups}>
          {groupFindingsBySeverity(ordered).map((group) => (
            <section key={group.severity} aria-labelledby={`group-${group.severity}`}>
              <h2 id={`group-${group.severity}`} className={styles.groupTitle}>
                {group.label} ({group.items.length})
              </h2>
              <ul className={styles.findingList}>
                {group.items.map((finding) => (
                  <li key={finding.finding_id}>
                    <FindingCard finding={finding} onOpen={setSelectedFindingId} />
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}

      {selectedFindingId ? (
        <FindingDetailDrawer
          findingId={selectedFindingId}
          onClose={() => setSelectedFindingId(null)}
        />
      ) : null}
    </div>
  );
}
