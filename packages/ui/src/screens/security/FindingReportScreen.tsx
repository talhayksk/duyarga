/**
 * E-17 — İnteraktif bulgu raporu (#02 + #06 + #07/#08).
 *
 * Data: all findings of the session via `fetchAllFindings` (BE `findings.list`,
 * server sort `severity_rank:desc`, 200-row cursor pages) plus session-wide
 * `findings.counts`. Search, alternate sorts and the file/package filter are
 * client-side (domain/findings.ts).
 *
 * #06: per-card decision actions (B-07), bulk selection bar ("N seçildi"),
 * "risk kabul edildi" confirmation dialog, [Kararı geri al], per-card pending
 * state and mapped errors. Decisions that do not change files are stored via
 * `findings.decide` / `findings.clearDecision`; counts/status chips refresh
 * through `evt.findings.updated` + query invalidation.
 *
 * #07/#08: [Çöz] without an AI key opens the deterministic guidance panel (no
 * file changes). With an AI key it starts the approved AI fix flow: E-13
 * context approval → E-20 diff approval → E-21 applying/rescan result (driven
 * by `evt.ai.updated`, `evt.fix.updated`, `evt.scan.progress/updated`) → revert.
 */
import { useEffect, useMemo, useState } from 'react';
import { Navigate } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import type {
  FindingDecisionOption,
  FindingOrigin,
  FindingStatus,
  FindingsDecideParams,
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
  useStartScan,
} from '../../app/queries';
import { useIpc } from '../../app/ipcContext';
import { errorMessage } from '../../ipc/adapters';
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
  DEFAULT_FINDING_SORT,
  FINDING_SORT_OPTIONS,
  GROUPS_COLLAPSE_ALL,
  GROUPS_EXPAND_ALL,
  GROUPS_HINT,
  autoOpenGroupKeys,
  fileFilterOptions,
  filterActiveSummary,
  filterFindings,
  findingGroupFamily,
  groupFindingsByFamily,
  groupSortOf,
  sortFindings,
  type FindingQueryFilter,
  type FindingSortOption,
} from '../../domain/findings';
import { formatDateTime } from '../../domain/format';
import {
  AI_INVITE_COPY,
  BULK_DECISIONS_SOON,
  DECISION_LABELS,
  DECISION_SAVE_ERROR_PREFIX,
  FIX_ERROR_TITLE,
  OWN_PROPOSAL_CANCEL,
  OWN_PROPOSAL_PREPARING,
  OWN_PROPOSAL_PREPARING_TITLE,
} from '../../domain/decisions';
import { useAppStore, type ReportTarget } from '../../state/appStore';
import { useFixFlowStore } from '../../state/fixFlowStore';
import { AiKeyLink } from '../../components/AiKeyLink';
import { Button } from '../../components/Button';
import { Callout, EmptyState, ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import { FindingCard } from './FindingCard';
import { FindingGroupSection } from './FindingGroupSection';
import { FindingDetailDrawer } from './FindingDetailDrawer';
import { RiskAcceptDialog } from './RiskAcceptDialog';
import { AiContextDialog } from './AiContextDialog';
import { FixApprovalDialog } from './FixApprovalDialog';
import { FixOutcomeDialog } from './FixOutcomeDialog';
import { OwnProposalDialog } from './OwnProposalDialog';
import { OwnDiffEditor } from './OwnDiffEditor';
import { useFixFlow } from './useFixFlow';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

/**
 * #38 UX-30: below 1200 px the filter bar collapses behind a
 * `[Filtreler (N)]` toggle (aria-expanded/aria-controls). jsdom has no
 * matchMedia, so tests stay on the expanded desktop layout unless they stub it.
 */
function useNarrowFilterBar(): boolean {
  const query = '(max-width: 1199px)';
  const [narrow, setNarrow] = useState<boolean>(() =>
    typeof window !== 'undefined' && typeof window.matchMedia === 'function'
      ? window.matchMedia(query).matches
      : false,
  );
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return;
    const mql = window.matchMedia(query);
    const onChange = () => setNarrow(mql.matches);
    onChange();
    mql.addEventListener?.('change', onChange);
    return () => mql.removeEventListener?.('change', onChange);
  }, []);
  return narrow;
}

export function FindingReportScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const { start: startScan } = useStartScan();
  const flow = useFixFlow();
  const flowState = useFixFlowStore();
  const activeScan = useAppStore((s) => s.activeScan);
  const reportTarget = useAppStore((s) => s.reportTarget);
  const aiConnected = shell.ai.connected;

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
  const [sort, setSort] = useState<FindingSortOption>(DEFAULT_FINDING_SORT);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const narrowFilters = useNarrowFilterBar();
  const [expandedOverride, setExpandedOverride] = useState<Set<string> | null>(null);
  const [focusGroupKey, setFocusGroupKey] = useState<string | null>(null);
  const [selectedFindingId, setSelectedFindingId] = useState<string | null>(null);

  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [pendingIds, setPendingIds] = useState<Set<string>>(() => new Set());
  const [decisionError, setDecisionError] = useState<string | null>(null);
  const [riskTargets, setRiskTargets] = useState<string[] | null>(null);
  // #09 "Kendi önerimi uygula": E-19 instruction dialog and B-03 diff editor.
  const [ownTarget, setOwnTarget] = useState<{ findingId: string } | null>(null);
  const [ownEditor, setOwnEditor] = useState<{ findingId: string; instruction: string | null } | null>(
    null,
  );

  const sessionId = target?.sessionId ?? null;
  const scanId = target?.scanId && target.scanId !== '' ? target.scanId : null;

  // Close an in-flight flow when leaving the report screen.
  useEffect(
    () => () => {
      if (useFixFlowStore.getState().step !== 'idle') flow.close();
    },
    [flow],
  );

  // The user diff editor hands over to the shared E-20/E-21 flow as soon as
  // `fix.prepareUserDiff` succeeds (store step leaves 'idle'); guard errors keep
  // the store idle so the editor stays open with the inline error.
  useEffect(() => {
    if (ownEditor && flowState.step !== 'idle' && flowState.step !== 'error') {
      setOwnEditor(null);
    }
  }, [ownEditor, flowState.step]);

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
  const activeFilterCount =
    (severity !== '' ? 1 : 0) +
    (origin !== '' ? 1 : 0) +
    (file !== '' ? 1 : 0) +
    (search.trim() !== '' ? 1 : 0) +
    statuses.length;

  const findingsQuery = useSessionFindings(sessionId);
  const countsQuery = useFindingsCounts(sessionId);
  const summaryQuery = useScanSummary(scanId);

  const items = useMemo(() => findingsQuery.data?.items ?? [], [findingsQuery.data]);
  const fileOptions = useMemo(() => fileFilterOptions(items), [items]);
  const filtered = useMemo(() => filterFindings(items, filter), [items, filter]);
  const groupSort = groupSortOf(sort);
  const groups = useMemo(
    () => (groupSort ? groupFindingsByFamily(filtered, groupSort) : []),
    [filtered, groupSort],
  );
  const defaultExpanded = useMemo(
    () => new Set(autoOpenGroupKeys(groups, filterActive)),
    [groups, filterActive],
  );
  const expandedKeys = expandedOverride ?? defaultExpanded;
  // Non-grouped options keep the old flat list (BE order / file A–Z / severity asc).
  const ordered = useMemo(
    () =>
      sort === 'file:asc' || sort === 'severity_rank:asc' ? sortFindings(filtered, sort) : filtered,
    [filtered, sort],
  );

  const filterSignature = `${statuses.join(',')}|${severity}|${origin}|${file}|${search.trim()}`;
  useEffect(() => {
    setExpandedOverride(null);
    setFocusGroupKey(null);
  }, [filterSignature]);

  useEffect(() => {
    if (focusGroupKey === null) return;
    const el = document.getElementById(`finding-group-heading-${focusGroupKey}`);
    el?.focus();
    setFocusGroupKey(null);
  }, [focusGroupKey]);

  if (!target) {
    return <Navigate to="/security" replace />;
  }

  async function refreshFindingQueries() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['findings'] }),
      queryClient.invalidateQueries({ queryKey: ['finding-counts'] }),
      queryClient.invalidateQueries({ queryKey: ['finding'] }),
    ]);
  }

  async function runDecide(
    ids: string[],
    option: FindingDecisionOption,
    note?: string,
  ): Promise<boolean> {
    if (ids.length === 0) return false;
    setDecisionError(null);
    setPendingIds((prev) => new Set([...prev, ...ids]));
    try {
      const params: FindingsDecideParams = {
        finding_ids: ids,
        option,
        ...(note && note.length > 0 ? { note } : {}),
      };
      await client.request('findings.decide', params);
      await refreshFindingQueries();
      setSelectedIds((prev) => {
        const next = new Set(prev);
        for (const id of ids) next.delete(id);
        return next;
      });
      return true;
    } catch (error) {
      setDecisionError(errorMessage(error));
      return false;
    } finally {
      setPendingIds((prev) => {
        const next = new Set(prev);
        for (const id of ids) next.delete(id);
        return next;
      });
    }
  }

  async function runClearDecision(findingId: string): Promise<void> {
    setDecisionError(null);
    setPendingIds((prev) => new Set([...prev, findingId]));
    try {
      await client.request('findings.clearDecision', { finding_id: findingId });
      await refreshFindingQueries();
    } catch (error) {
      setDecisionError(errorMessage(error));
    } finally {
      setPendingIds((prev) => {
        const next = new Set(prev);
        next.delete(findingId);
        return next;
      });
    }
  }

  async function confirmRiskAccept(note: string): Promise<void> {
    if (!riskTargets) return;
    const ok = await runDecide(riskTargets, 'accept_risk', note);
    if (ok) setRiskTargets(null);
  }

  function toggleSelect(findingId: string, checked: boolean) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (checked) next.add(findingId);
      else next.delete(findingId);
      return next;
    });
  }

  function handleSolve(findingId: string) {
    if (!aiConnected) return;
    setSelectedFindingId(null);
    flow.startSolve(findingId);
  }

  // #09: card, drawer and guidance panel open E-19 for the finding.
  function handleApplyOwn(findingId: string) {
    setSelectedFindingId(null);
    setOwnTarget({ findingId });
  }

  function cardDecision(findingId: string) {
    return {
      aiConnected,
      pending: pendingIds.has(findingId),
      selected: selectedIds.has(findingId),
      onSelect: toggleSelect,
      onSolve: handleSolve,
      onLeave: (id: string) => {
        void runDecide([id], 'leave');
      },
      onAcceptRisk: (id: string) => setRiskTargets([id]),
      onApplyOwn: handleApplyOwn,
      onUndo: (id: string) => {
        void runClearDecision(id);
      },
    };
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
    setSort(DEFAULT_FINDING_SORT);
  }

  function toggleGroupExpanded(key: string) {
    setExpandedOverride(() => {
      const next = new Set(expandedKeys);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }

  function toggleGroupSelection(ids: string[], checked: boolean) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      for (const id of ids) {
        if (checked) next.add(id);
        else next.delete(id);
      }
      return next;
    });
  }

  function showFamilyGroup(findingId: string) {
    const finding = items.find((item) => item.finding_id === findingId);
    if (!finding) return;
    const key = findingGroupFamily(finding).key;
    setSelectedFindingId(null);
    if (groupSortOf(sort) === null) {
      setSort('groups:severity');
      const nextGroups = groupFindingsByFamily(filtered, 'severity');
      setExpandedOverride(new Set([...autoOpenGroupKeys(nextGroups, filterActive), key]));
    } else {
      setExpandedOverride(new Set([...expandedKeys, key]));
    }
    setFocusGroupKey(key);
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

  const bulkIds = [...selectedIds];
  const bulkBusy = bulkIds.some((id) => pendingIds.has(id));
  const riskBusy = riskTargets?.some((id) => pendingIds.has(id)) ?? false;
  const outcomeStep =
    flowState.step === 'apply' || flowState.step === 'rescan' || flowState.step === 'result'
      ? flowState.step
      : null;

  const selectedFinding = selectedFindingId
    ? (items.find((finding) => finding.finding_id === selectedFindingId) ?? null)
    : null;
  const selectedFamilyKey = selectedFinding ? findingGroupFamily(selectedFinding).key : null;
  const selectedFamilyMembers =
    selectedFamilyKey === null
      ? []
      : filtered.filter((finding) => findingGroupFamily(finding).key === selectedFamilyKey);
  const selectedFamilyGroup =
    selectedFamilyMembers.length > 0 ? (groupFindingsByFamily(selectedFamilyMembers)[0] ?? null) : null;

  const renderCard = (finding: (typeof ordered)[number]) => (
    <FindingCard finding={finding} onOpen={setSelectedFindingId} decision={cardDecision(finding.finding_id)} />
  );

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

      {!aiConnected ? (
        <Callout>
          <p>{AI_INVITE_COPY}</p>
          <div className={styles.consentActions}>
            <AiKeyLink />
          </div>
        </Callout>
      ) : null}

      {decisionError ? (
        <ErrorBox message={decisionError}>
          <p>{DECISION_SAVE_ERROR_PREFIX}</p>
        </ErrorBox>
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

      {selectedIds.size > 0 ? (
        <section className={styles.bulkBar} aria-label="Toplu seçim" data-testid="bulk-bar">
          <span className={styles.bulkCount}>{selectedIds.size} seçildi</span>
          <Button
            variant="secondary"
            small
            disabled={bulkBusy}
            onClick={() => void runDecide(bulkIds, 'leave')}
          >
            {DECISION_LABELS.leave}
          </Button>
          <Button
            variant="secondary"
            small
            disabled={bulkBusy}
            onClick={() => setRiskTargets(bulkIds)}
          >
            {DECISION_LABELS.acceptRisk}
          </Button>
          <Button variant="secondary" small disabled aria-describedby="bulk-solve-soon">
            {DECISION_LABELS.solve} <span className={styles.soonTag}>yakında</span>
          </Button>
          <Button variant="link" small onClick={() => setSelectedIds(new Set())}>
            Seçimi temizle
          </Button>
          <p id="bulk-solve-soon" className={styles.small}>
            {BULK_DECISIONS_SOON}
          </p>
        </section>
      ) : null}

      {narrowFilters ? (
        <button
          type="button"
          className={styles.filterToggle}
          aria-expanded={filtersOpen}
          aria-controls="finding-filters"
          onClick={() => setFiltersOpen((open) => !open)}
        >
          Filtreler ({activeFilterCount})
        </button>
      ) : null}

      <section
        id="finding-filters"
        className={cx(
          styles.filterBar,
          narrowFilters && filtersOpen ? styles.filterBarCompact : null,
        )}
        aria-label="Filtreler"
        hidden={narrowFilters && !filtersOpen}
      >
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
            onChange={(event) => setSort(event.target.value as FindingSortOption)}
          >
            {FINDING_SORT_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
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
      ) : filtered.length === 0 ? (
        <EmptyState
          actions={
            <Button variant="primary" onClick={clearFilters}>
              Filtreleri temizle
            </Button>
          }
        >
          <p className={styles.lead}>Filtreye uyan bulgu yok.</p>
        </EmptyState>
      ) : (
        <>
          {filterActive ? (
            <p className={styles.filterSummary} data-testid="filter-summary">
              {filterActiveSummary(filtered.length, items.length)}
            </p>
          ) : null}
          {groupSort ? (
            <>
              {groups.filter((group) => group.count > 1).length >= 2 ? (
                <div className={styles.groupToolbar}>
                  <div className={styles.groupToolbarActions}>
                    <Button
                      variant="secondary"
                      small
                      onClick={() => setExpandedOverride(new Set(groups.map((group) => group.key)))}
                    >
                      {GROUPS_EXPAND_ALL}
                    </Button>
                    <Button variant="secondary" small onClick={() => setExpandedOverride(new Set())}>
                      {GROUPS_COLLAPSE_ALL}
                    </Button>
                  </div>
                  <p className={styles.small}>{GROUPS_HINT}</p>
                </div>
              ) : null}
              <div className={styles.groups}>
                {groups.map((group) => {
                  const groupIds = group.items.map((finding) => finding.finding_id);
                  const selectedCount = groupIds.filter((id) => selectedIds.has(id)).length;
                  const collapsible = group.count > 1;
                  const expanded = collapsible ? expandedKeys.has(group.key) : true;
                  return (
                    <FindingGroupSection
                      key={group.key}
                      idPrefix="finding-group"
                      group={group}
                      expanded={expanded}
                      onToggle={collapsible ? () => toggleGroupExpanded(group.key) : undefined}
                      selectable={
                        collapsible
                          ? {
                              selectedCount,
                              onToggle: (checked) => toggleGroupSelection(groupIds, checked),
                            }
                          : undefined
                      }
                    >
                      <ul className={styles.findingList}>
                        {group.items.map((finding) => (
                          <li key={finding.finding_id}>{renderCard(finding)}</li>
                        ))}
                      </ul>
                    </FindingGroupSection>
                  );
                })}
              </div>
            </>
          ) : (
            <section aria-labelledby="group-flat">
              <h2 id="group-flat" className={styles.groupTitle}>
                {sort === 'file:asc'
                  ? `Dosyaya göre sıralı (${ordered.length})`
                  : `Önem (düşükten yükseğe) (${ordered.length})`}
              </h2>
              <ul className={styles.findingList}>
                {ordered.map((finding) => (
                  <li key={finding.finding_id}>{renderCard(finding)}</li>
                ))}
              </ul>
            </section>
          )}
        </>
      )}

      {selectedFindingId ? (
        <FindingDetailDrawer
          findingId={selectedFindingId}
          onClose={() => setSelectedFindingId(null)}
          family={
            selectedFamilyGroup
              ? {
                  count: selectedFamilyGroup.count,
                  highestSeverity: selectedFamilyGroup.highestSeverity,
                }
              : null
          }
          onShowGroup={showFamilyGroup}
          decision={{
            aiConnected,
            pending: pendingIds.has(selectedFindingId),
            onSolve: handleSolve,
            onLeave: (id) => {
              void runDecide([id], 'leave');
            },
            onAcceptRisk: (id) => setRiskTargets([id]),
            onApplyOwn: handleApplyOwn,
            onUndo: (id) => {
              void runClearDecision(id);
            },
          }}
        />
      ) : null}

      {riskTargets ? (
        <RiskAcceptDialog
          count={riskTargets.length}
          pending={riskBusy}
          onCancel={() => {
            if (!riskBusy) setRiskTargets(null);
          }}
          onConfirm={(note) => void confirmRiskAccept(note)}
        />
      ) : null}

      {flowState.step === 'preparing_ai' ? (
        <ModalDialog
          title={
            flowState.mode === 'own_proposal' ? OWN_PROPOSAL_PREPARING_TITLE : 'AI çağrısı hazırlanıyor'
          }
          eyebrow="Bağlam onayı"
          onClose={flow.close}
          footer={
            <Button variant="secondary" onClick={flow.close}>
              {flowState.mode === 'own_proposal' ? OWN_PROPOSAL_CANCEL : 'Vazgeç'}
            </Button>
          }
        >
          <p role="status">
            {flowState.mode === 'own_proposal'
              ? OWN_PROPOSAL_PREPARING
              : 'AI çağrısı hazırlanıyor…'}
          </p>
        </ModalDialog>
      ) : null}

      {flowState.step === 'preparing_fix' ? (
        <ModalDialog
          title="Düzeltme hazırlanıyor"
          eyebrow="Düzeltme onayı"
          onClose={flow.close}
          footer={
            <Button variant="secondary" onClick={flow.close}>
              Vazgeç
            </Button>
          }
        >
          <p role="status">Düzeltme önerisi alındı; onay ekranı hazırlanıyor…</p>
        </ModalDialog>
      ) : null}

      {flowState.step === 'context' && flowState.aiCall ? (
        <AiContextDialog
          call={flowState.aiCall}
          phase={flowState.contextPhase}
          busy={flowState.contextBusy}
          error={flowState.contextError}
          onApprove={flow.approveContext}
          onDeny={flow.denyContext}
          onCloseError={flow.closeError}
        />
      ) : null}

      {flowState.step === 'diff' && flowState.fix ? (
        <FixApprovalDialog
          fix={flowState.fix}
          instruction={flowState.fix.ownProposalText ?? flowState.ownProposalText}
          canRequestNewProposal={
            flowState.mode !== 'user_diff' && flowState.fix.origin !== 'user_edited'
          }
          contextChangedMessage={flowState.contextChangedMessage}
          busy={flowState.applying}
          error={flowState.diffError}
          onApprove={flow.approveFix}
          onReject={flow.rejectFix}
          onRequestNewProposal={flow.requestNewProposal}
        />
      ) : null}

      {outcomeStep && flowState.fix ? (
        <FixOutcomeDialog
          step={outcomeStep}
          fix={flowState.fix}
          instruction={flowState.fix.ownProposalText ?? flowState.ownProposalText}
          snapshotId={flowState.snapshotId}
          rescanScanId={flowState.rescanScanId}
          rescanProgress={flowState.rescanProgress}
          outcome={flowState.outcome}
          reverting={flowState.reverting}
          reverted={flowState.reverted}
          resultError={flowState.resultError}
          onCancelRescan={flow.cancelRescan}
          onRevert={flow.revertFix}
          onClose={flow.close}
          onInspectNew={flow.requestNewProposal}
          onApplyOwn={() => {
            const findingId = flowState.fix?.findingId ?? null;
            flow.close();
            if (findingId) setOwnTarget({ findingId });
          }}
          onRescanAgain={() => {
            flow.close();
            void startScan();
          }}
        />
      ) : null}

      {flowState.step === 'error' ? (
        <ModalDialog
          title={flowState.errorTitle ?? FIX_ERROR_TITLE}
          eyebrow="Düzeltme"
          onClose={flow.closeError}
          footer={
            <Button variant="secondary" onClick={flow.closeError}>
              Kapat
            </Button>
          }
        >
          <ErrorBox message={flowState.error ?? 'Beklenmeyen bir hata oluştu. Yeniden deneyin.'} />
        </ModalDialog>
      ) : null}

      {ownTarget ? (
        <OwnProposalDialog
          findingId={ownTarget.findingId}
          aiConnected={aiConnected}
          onCancel={() => setOwnTarget(null)}
          onSubmitAi={(instruction) => {
            const findingId = ownTarget.findingId;
            setOwnTarget(null);
            flow.startOwnProposal(findingId, instruction);
          }}
          onOpenEditor={(instruction) => {
            const findingId = ownTarget.findingId;
            setOwnTarget(null);
            setOwnEditor({ findingId, instruction });
          }}
        />
      ) : null}

      {ownEditor && flowState.step === 'idle' ? (
        <OwnDiffEditor
          findingId={ownEditor.findingId}
          instruction={ownEditor.instruction}
          onCancel={() => setOwnEditor(null)}
          onSave={(path, contentAfter) =>
            flow.startUserDiff(
              ownEditor.findingId,
              { path, content_after: contentAfter },
              ownEditor.instruction,
            )
          }
        />
      ) : null}
    </div>
  );
}
