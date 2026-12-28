/**
 * E-26 — "Sürüm ve paketler" sekmesi (#18, UX F5).
 *
 *  - On open reads `packages.inventory.latest`; when none exists it shows the
 *    empty state with [Envanteri çıkar]; [Yenile] runs
 *    `packages.inventory.refresh` (read-only, works offline without AI).
 *  - Tabs `.NET` / `Angular` (`?tab=packages&eco=dotnet|npm`); SDK/runtime
 *    compatibility box (D14: never installs or updates machine-level SDK);
 *    package rows with advisories (CVE/GHSA, severity, KEV/EPSS or the honest
 *    "bilinmiyor"), proposed version + update type (major highlighted), source;
 *    filters Tümü / Açığı olanlar / Eski paketler; expandable row detail.
 *  - Selecting packages with a proposed update → [Seçilenleri güncelle] →
 *    `packages.prepareUpdate` → E-27 dialog → `approvals.decide` → E-28.
 */
import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useNavigate, useSearchParams } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import {
  errorCode,
  errorMessage,
  readUpdateIdFromDecision,
  toPackageInventoryView,
  toPackageUpdatePayloadView,
  type PackageInventoryView,
  type PackageItemView,
  type PackageUpdatePayloadView,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { usePackageInventoryLatest } from '../../app/queries';
import { fixedTr } from '../../domain/format';
import {
  PACKAGE_FILTER_OPTIONS,
  PKG_DEV_TAG,
  PKG_DIRECT_TAG,
  PKG_DETAIL_ADVISORIES_HEADING,
  PKG_DETAIL_KIND_LABEL,
  PKG_DETAIL_RANGE_LABEL,
  PKG_DETAIL_SOURCE_LABEL,
  PKG_ECO_LABELS,
  PKG_EMPTY_ECO,
  PKG_EXTRACT,
  PKG_FILTER_EMPTY,
  PKG_FILTER_LABEL,
  PKG_CLEAR_FILTERS,
  PKG_CONTEXT_CHANGED,
  PKG_GLOBAL_JSON_LABEL,
  PKG_GUIDANCE_OPEN,
  PKG_INTRO,
  PKG_KNOWLEDGE_LABEL,
  PKG_LOADING,
  PKG_LOCKFILES_LABEL,
  PKG_NO_ADVISORY_KNOWN,
  PKG_NO_ADVISORY_UNKNOWN,
  PKG_NO_INVENTORY,
  PKG_PREPARING,
  PKG_READONLY_NOTE,
  PKG_READONLY_SHORT,
  PKG_REFRESH,
  PKG_REFRESHING,
  PKG_SDK_BOX_TITLE,
  PKG_SDK_INSTALLED_LABEL,
  PKG_SDK_NO_INSTALL_NOTE,
  PKG_TABS_LABEL,
  PKG_TRANSITIVE_TAG,
  PKG_UNSUPPORTED,
  PKG_UPDATE_SELECTED,
  filterPackageItems,
  formatInventoryCounts,
  packageKnowledgeLabel,
  type PackageFilter,
} from '../../domain/packages';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { cx } from '../../components/cx';
import { PackageUpdateApprovalDialog } from './PackageUpdateApprovalDialog';
import styles from '../screens.module.css';

type EcoTab = 'dotnet' | 'npm';

function ecoOfTab(tab: EcoTab): PackageItemView['ecosystem'] {
  return tab === 'dotnet' ? 'nuget' : 'npm';
}

export function PackagesPanel({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [searchParams, setSearchParams] = useSearchParams();
  const latestQuery = usePackageInventoryLatest();

  const [inventoryOverride, setInventoryOverride] = useState<
    PackageInventoryView | null | undefined
  >(undefined);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [filter, setFilter] = useState<PackageFilter>('all');
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [preparing, setPreparing] = useState(false);
  const [approval, setApproval] = useState<{
    approvalId: string;
    payload: PackageUpdatePayloadView;
  } | null>(null);
  const [approving, setApproving] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);

  const eco: EcoTab = searchParams.get('eco') === 'npm' ? 'npm' : 'dotnet';
  const unsupported = shell.activeWorkspace?.kind === 'unsupported';

  const loading = latestQuery.isPending && inventoryOverride === undefined;
  const loadError = latestQuery.isError && inventoryOverride === undefined;

  function inventory(): PackageInventoryView | null {
    if (inventoryOverride !== undefined) return inventoryOverride;
    return latestQuery.data ?? null;
  }

  async function refresh(options: { keepNotice?: boolean } = {}): Promise<void> {
    if (refreshing) return;
    setRefreshing(true);
    setError(null);
    if (!options.keepNotice) setNotice(null);
    try {
      const raw = await client.request('packages.inventory.refresh', {});
      const view = toPackageInventoryView(raw);
      setInventoryOverride(view);
      setSelected(new Set());
      setExpanded(new Set());
      await queryClient.invalidateQueries({ queryKey: ['package-inventory'] });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setRefreshing(false);
    }
  }

  async function prepareSelected(): Promise<void> {
    const inv = inventory();
    if (!inv || preparing) return;
    const chosen = inv.items.filter((item) => selected.has(item.id) && item.selectable);
    if (chosen.length === 0) return;
    setPreparing(true);
    setError(null);
    setNotice(null);
    try {
      const raw = await client.request('packages.prepareUpdate', {
        inventory_id: inv.id,
        items: chosen.map((item) => ({
          inventory_item_id: item.id,
          to_version: item.proposedVersion as string,
        })),
      });
      const payload = toPackageUpdatePayloadView(raw);
      if (!payload) {
        setError(errorMessage({ code: 'INTERNAL_ERROR' }));
        return;
      }
      setDialogError(null);
      setApproval({ approvalId: raw.approval_id, payload });
    } catch (caught) {
      if (errorCode(caught) === 'INVENTORY_NOT_FOUND') setInventoryOverride(null);
      setError(errorMessage(caught));
    } finally {
      setPreparing(false);
    }
  }

  async function approveUpdate(confirmations?: Record<string, boolean>): Promise<void> {
    if (!approval || approving) return;
    setApproving(true);
    setDialogError(null);
    try {
      const result = await client.request('approvals.decide', {
        approval_id: approval.approvalId,
        decision: 'approve',
        ...(confirmations ? { confirmations } : {}),
        client_request_id: `pkg-update-${approval.approvalId}`,
      });
      const updateId = readUpdateIdFromDecision(result) ?? approval.payload.updateId;
      setApproval(null);
      setSelected(new Set());
      await queryClient.invalidateQueries({ queryKey: ['package-inventory'] });
      if (updateId) navigate(`/security/packages/updates/${updateId}`);
    } catch (caught) {
      const code = errorCode(caught);
      if (code === 'APPROVAL_CONTEXT_CHANGED') {
        setApproval(null);
        setNotice(PKG_CONTEXT_CHANGED);
        await refresh({ keepNotice: true });
      } else if (code === 'APPROVAL_ALREADY_DECIDED') {
        setApproval(null);
        setNotice(errorMessage(caught));
        await refresh({ keepNotice: true });
      } else {
        setDialogError(errorMessage(caught));
      }
    } finally {
      setApproving(false);
    }
  }

  async function cancelUpdate(): Promise<void> {
    if (!approval || approving) return;
    const approvalId = approval.approvalId;
    setApproval(null);
    try {
      await client.request('approvals.cancel', { approval_id: approvalId });
    } catch (caught) {
      setNotice(errorMessage(caught));
    }
    await queryClient.invalidateQueries({ queryKey: ['package-inventory'] });
  }

  function toggleSelected(id: string, checked: boolean): void {
    setSelected((prev) => {
      const next = new Set(prev);
      if (checked) next.add(id);
      else next.delete(id);
      return next;
    });
  }

  function toggleExpanded(id: string): void {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function handleEcoChange(key: string): void {
    const target: EcoTab = key === 'npm' ? 'npm' : 'dotnet';
    setSearchParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        next.set('tab', 'packages');
        next.set('eco', target);
        return next;
      },
      { replace: true },
    );
  }

  const inv = inventory();
  const selectedUpdatable = inv
    ? inv.items.filter((item) => selected.has(item.id) && item.selectable).length
    : 0;

  if (unsupported) {
    return (
      <div className={styles.stack}>
        {notice ? (
          <p role="alert" className={styles.noticeStatus}>
            {notice}
          </p>
        ) : null}
        <p className={styles.small}>{PKG_INTRO}</p>
        <EmptyState
          actions={
            <Button variant="primary" onClick={() => navigate('/onboarding/workspace')}>
              Başka klasör seç
            </Button>
          }
        >
          <p className={styles.lead}>{PKG_UNSUPPORTED}</p>
        </EmptyState>
      </div>
    );
  }

  if (loading) {
    return (
      <p role="status" data-testid="pkg-loading">
        {PKG_LOADING}
      </p>
    );
  }

  if (loadError) {
    return (
      <ErrorBox
        message={errorMessage(latestQuery.error)}
        actionLabel="Yeniden dene"
        onAction={() => void latestQuery.refetch()}
      />
    );
  }

  const dialog = approval ? (
    <PackageUpdateApprovalDialog
      payload={approval.payload}
      busy={approving}
      error={dialogError}
      onApprove={(confirmations) => void approveUpdate(confirmations)}
      onCancel={() => void cancelUpdate()}
    />
  ) : null;

  if (!inv) {
    return (
      <div className={styles.stack}>
        {notice ? (
          <p role="alert" className={styles.noticeStatus}>
            {notice}
          </p>
        ) : null}
        <p className={styles.small}>{PKG_INTRO}</p>
        <p className={styles.small} data-testid="pkg-readonly-note">
          {PKG_READONLY_NOTE}
        </p>
        {refreshing ? (
          <p role="status" className={styles.noticeStatus} data-testid="pkg-refreshing">
            {PKG_REFRESHING}
          </p>
        ) : null}
        {error ? <ErrorBox message={error} /> : null}
        <EmptyState
          actions={
            <Button variant="primary" onClick={() => void refresh()} disabled={refreshing}>
              {PKG_EXTRACT}
            </Button>
          }
        >
          <p className={styles.lead}>{PKG_NO_INVENTORY}</p>
        </EmptyState>
      </div>
    );
  }

  function renderEco(tab: EcoTab) {
    if (!inv) return null;
    const ecosystem = ecoOfTab(tab);
    const items = inv.items.filter((item) => item.ecosystem === ecosystem);
    const filtered = filterPackageItems(items, filter);
    const counts = formatInventoryCounts(items);
    const hasAnyItems = inv.items.length > 0;

    return (
      <div className={styles.stack}>
        {tab === 'dotnet' ? (
          inv.sdkGuidance && inv.sdkGuidance.status !== 'ok' ? (
            <section
              role="alert"
              className={styles.riskBlock}
              aria-labelledby="pkg-sdk-alert-title"
              data-testid="pkg-sdk-alert"
            >
              <p id="pkg-sdk-alert-title" className={styles.riskBlockTitle}>
                {PKG_SDK_BOX_TITLE}
              </p>
              <p data-testid="pkg-sdk-message">{inv.sdkGuidance.message}</p>
              {inv.sdkGuidance.guidance ? (
                <p data-testid="pkg-sdk-guidance">Yönlendirme: {inv.sdkGuidance.guidance}</p>
              ) : null}
              <p className={styles.small}>{PKG_SDK_NO_INSTALL_NOTE}</p>
              <details className={styles.pkgSdkDetails}>
                <summary>{PKG_GUIDANCE_OPEN}</summary>
                <dl className={styles.pkgMetaList}>
                  {inv.dotnetTfm ? (
                    <div>
                      <dt>Hedef çatı</dt>
                      <dd>{inv.dotnetTfm}</dd>
                    </div>
                  ) : null}
                  {inv.dotnetSdk?.globalJsonPin ? (
                    <div>
                      <dt>{PKG_GLOBAL_JSON_LABEL}</dt>
                      <dd>{inv.dotnetSdk.globalJsonPin}</dd>
                    </div>
                  ) : null}
                  <div>
                    <dt>{PKG_SDK_INSTALLED_LABEL}</dt>
                    <dd>
                      {inv.dotnetSdk && inv.dotnetSdk.installedSdks.length > 0
                        ? inv.dotnetSdk.installedSdks.join(', ')
                        : '—'}
                    </dd>
                  </div>
                </dl>
              </details>
            </section>
          ) : (
            <p className={styles.small} data-testid="pkg-sdk-ok">
              Hedef çatı {inv.dotnetTfm ?? '—'}
              {inv.sdkGuidance?.message ? ` • ${inv.sdkGuidance.message}` : ''}
              {inv.dotnetSdk && inv.dotnetSdk.installedSdks.length > 0
                ? ` • ${PKG_SDK_INSTALLED_LABEL}: ${inv.dotnetSdk.installedSdks.join(', ')}`
                : ''}
            </p>
          )
        ) : (
          <p className={styles.small} data-testid="pkg-angular-version">
            Angular sürümü: {inv.angularVersion ?? '—'}
          </p>
        )}

        {inv.lockfiles.length > 0 ? (
          <p className={styles.small} data-testid="pkg-lockfiles">
            {PKG_LOCKFILES_LABEL}: {inv.lockfiles.join(', ')}
          </p>
        ) : null}

        {items.length === 0 ? (
          <EmptyState>
            <p className={styles.lead}>
              {hasAnyItems ? PKG_EMPTY_ECO : PKG_NO_INVENTORY}
            </p>
          </EmptyState>
        ) : (
          <>
            <p className={styles.small} data-testid="pkg-counts">
              {counts}
            </p>

            <div role="group" aria-label={PKG_FILTER_LABEL} className={styles.testFilters}>
              {PACKAGE_FILTER_OPTIONS.map((option) => (
                <Button
                  key={option.id}
                  variant={filter === option.id ? 'primary' : 'secondary'}
                  aria-pressed={filter === option.id}
                  onClick={() => setFilter(option.id)}
                >
                  {option.label}
                </Button>
              ))}
            </div>

            {filtered.length === 0 ? (
              <EmptyState
                actions={
                  <Button variant="secondary" onClick={() => setFilter('all')}>
                    {PKG_CLEAR_FILTERS}
                  </Button>
                }
              >
                <p>{PKG_FILTER_EMPTY}</p>
              </EmptyState>
            ) : (
              <ul className={styles.pkgList} aria-label={`Paketler: ${PKG_ECO_LABELS[tab]}`}>
                {filtered.map((item) => {
                  const open = expanded.has(item.id);
                  const detailId = `pkg-detail-${item.id}`;
                  return (
                    <li key={item.id} className={styles.pkgRow} data-testid="pkg-row">
                      <div className={styles.pkgRowHead}>
                        {item.selectable ? (
                          <input
                            type="checkbox"
                            className={styles.checkbox}
                            checked={selected.has(item.id)}
                            aria-label={`${item.name} güncellemesini seç`}
                            onChange={(event) => toggleSelected(item.id, event.target.checked)}
                          />
                        ) : (
                          <span className={styles.pkgNoSelect} aria-hidden="true" />
                        )}
                        <button
                          type="button"
                          className={styles.pkgRowButton}
                          aria-expanded={open}
                          aria-controls={detailId}
                          onClick={() => toggleExpanded(item.id)}
                        >
                          <span className={styles.pkgName}>{item.name}</span>{' '}
                          <span className={styles.pkgVersion}>
                            {item.installedVersion ?? '—'} → {item.proposedVersion ?? 'öneri yok'}
                          </span>{' '}
                          <span
                            className={cx(
                              styles.pkgTag,
                              item.updateType === 'major' ? styles.pkgMajor : undefined,
                            )}
                          >
                            {item.updateTypeLabel}
                          </span>{' '}
                          <span
                            className={cx(
                              styles.pkgTag,
                              item.advisoryLevel === 'critical' || item.advisoryLevel === 'high'
                                ? styles.pkgVulnHigh
                                : undefined,
                            )}
                          >
                            {item.advisoryBadge}
                          </span>
                          {item.exploitTags.map((tag) => (
                            <span key={tag}>
                              {' '}
                              <span className={styles.pkgTag}>{tag}</span>
                            </span>
                          ))}{' '}
                          <span className={styles.pkgTag}>kaynak: {item.sourceLabel}</span>
                          {item.isDev ? (
                            <>
                              {' '}
                              <span className={styles.pkgTag}>{PKG_DEV_TAG}</span>
                            </>
                          ) : null}
                          {item.sourceNote ? (
                            <>
                              {' '}
                              <span className={styles.pkgSourceNote}>{item.sourceNote}</span>
                            </>
                          ) : null}
                        </button>
                      </div>
                      {open ? (
                        <div
                          id={detailId}
                          className={styles.pkgDetail}
                          data-testid="pkg-detail"
                        >
                          <h4 className={styles.detailSubLabel}>
                            {PKG_DETAIL_ADVISORIES_HEADING}
                          </h4>
                          {item.advisories.length === 0 ? (
                            <p className={styles.small} data-testid="pkg-no-advisory">
                              {item.knowledge === 'known'
                                ? PKG_NO_ADVISORY_KNOWN
                                : PKG_NO_ADVISORY_UNKNOWN}
                            </p>
                          ) : (
                            <ul
                              className={styles.pkgAdvisoryList}
                              aria-label={`${item.name} ${PKG_DETAIL_ADVISORIES_HEADING}`}
                            >
                              {item.advisories.map((advisory) => (
                                <li
                                  key={advisory.osvId}
                                  className={styles.pkgAdvisory}
                                  data-testid="pkg-advisory"
                                >
                                  <p>
                                    <strong>{advisory.titleLine}</strong>
                                    {advisory.cvssScore !== null
                                      ? ` • CVSS ${fixedTr(advisory.cvssScore, 1)}`
                                      : ''}
                                  </p>
                                  {advisory.summary ? (
                                    <p className={styles.small}>{advisory.summary}</p>
                                  ) : null}
                                  <p className={styles.small}>
                                    {advisory.osvId}
                                    {advisory.aliases.length > 0
                                      ? ` • ${advisory.aliases.join(', ')}`
                                      : ''}{' '}
                                    • {advisory.kevLabel} • {advisory.epssLabel} •{' '}
                                    {PKG_KNOWLEDGE_LABEL}: {advisory.knowledgeLabel}
                                  </p>
                                  <p className={styles.small}>
                                    Düzeltilmiş sürümler:{' '}
                                    {advisory.fixedVersions.length > 0
                                      ? advisory.fixedVersions.join(', ')
                                      : '—'}
                                  </p>
                                </li>
                              ))}
                            </ul>
                          )}
                          <dl className={styles.pkgMetaList}>
                            {item.sourceFile ? (
                              <div>
                                <dt>{PKG_DETAIL_SOURCE_LABEL}</dt>
                                <dd>
                                  <code className={styles.inlineCode}>{item.sourceFile}</code>
                                </dd>
                              </div>
                            ) : null}
                            {item.dependencyKind ? (
                              <div>
                                <dt>{PKG_DETAIL_KIND_LABEL}</dt>
                                <dd>{item.dependencyKind}</dd>
                              </div>
                            ) : null}
                            <div>
                              <dt>Bağımlılık</dt>
                              <dd>{item.isDirect ? PKG_DIRECT_TAG : PKG_TRANSITIVE_TAG}</dd>
                            </div>
                            {item.isDev ? (
                              <div>
                                <dt>Kullanım</dt>
                                <dd>{PKG_DEV_TAG}</dd>
                              </div>
                            ) : null}
                            {item.requestedRange ? (
                              <div>
                                <dt>{PKG_DETAIL_RANGE_LABEL}</dt>
                                <dd>{item.requestedRange}</dd>
                              </div>
                            ) : null}
                            <div>
                              <dt>Kaynak</dt>
                              <dd>
                                {item.sourceLabel}
                                {item.sourceNote ? ` — ${item.sourceNote}` : ''}
                              </dd>
                            </div>
                            <div>
                              <dt>{PKG_KNOWLEDGE_LABEL}</dt>
                              <dd>{packageKnowledgeLabel(item.knowledge)}</dd>
                            </div>
                          </dl>
                        </div>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            )}
          </>
        )}
      </div>
    );
  }

  return (
    <div className={styles.stack}>
      {notice ? (
        <p role="alert" className={styles.noticeStatus} data-testid="pkg-notice">
          {notice}
        </p>
      ) : null}
      <p className={styles.small}>{PKG_INTRO}</p>
      <p className={styles.small} data-testid="pkg-readonly-note">
        {PKG_READONLY_NOTE}
      </p>

      <div className={styles.pkgToolbar}>
        <Button variant="secondary" onClick={() => void refresh()} disabled={refreshing}>
          {PKG_REFRESH}
        </Button>
        <Button
          variant="primary"
          onClick={() => void prepareSelected()}
          disabled={refreshing || preparing || selectedUpdatable === 0}
        >
          {preparing ? PKG_PREPARING : PKG_UPDATE_SELECTED}
        </Button>
        {refreshing ? (
          <p role="status" className={styles.noticeStatus} data-testid="pkg-refreshing">
            {PKG_REFRESHING}
          </p>
        ) : null}
      </div>
      <p className={styles.small}>
        {PKG_READONLY_SHORT} {selectedUpdatable > 0 ? `• ${selectedUpdatable} paket seçili` : ''}
      </p>

      {error ? <ErrorBox message={error} /> : null}

      <Tabs
        selectedKey={eco}
        onSelectionChange={(key) => handleEcoChange(String(key))}
        className={styles.stack}
      >
        <TabList aria-label={PKG_TABS_LABEL} className={styles.tabList}>
          <Tab id="dotnet" className={styles.tab}>
            {PKG_ECO_LABELS.dotnet}
          </Tab>
          <Tab id="npm" className={styles.tab}>
            {PKG_ECO_LABELS.npm}
          </Tab>
        </TabList>
        {(['dotnet', 'npm'] as const).map((tab) => (
          <TabPanel key={tab} id={tab} className={styles.tabPanel}>
            {tab === eco ? renderEco(tab) : null}
          </TabPanel>
        ))}
      </Tabs>

      {dialog}
    </div>
  );
}
