/**
 * Pure finding query helpers: sorting, filtering, search, counts, grouping and
 * filter options, operating on the BE `FindingListItem` wire shape.
 *
 * BE `findings.list` only supports server filters `{severity, origin, status,
 * file}` and `sort: "severity_rank:desc"` (crates/contract commands.rs). The
 * free-text search and the alternate sorts (severity ascending, file A–Z) are
 * therefore applied client-side over the fetched items with these functions;
 * so is the file/package filter (BE matches `file_path` only, which would miss
 * dependency packages).
 *
 * Default order matches architecture §5.4 / BE SQL:
 * severity_rank DESC, kev DESC, epss DESC, fingerprint ASC, id ASC.
 */
import type {
  DependencyInfo,
  FindingListItem,
  FindingLocation,
  FindingOrigin,
  FindingStatus,
  Severity,
} from '../ipc/contract';
import {
  FINDING_STATUS_ORDER,
  ORIGIN_ORDER,
  SEVERITY_LABELS,
  SEVERITY_ORDER,
  SEVERITY_RANK,
  formatLocationFilterLabel,
  isCodeLocation,
} from './labels';

/** Finding plus the optional detail-only fingerprint (list items omit it; mock/tests may provide it). */
export type SortableFinding = FindingListItem & { fingerprint?: string };

/** Client-side query filter used by E-17 (search is UI-only, not part of BE FindingsFilter). */
export interface FindingQueryFilter {
  status?: FindingStatus[];
  severity?: Severity[];
  origin?: FindingOrigin[];
  /** Exact file path (code/secret) or package name (dependency). */
  file?: string;
  /** Case-insensitive search over title, description, CWE, file/package, rule id, advisory ids. */
  search?: string;
}

export type FindingSort = 'severity_rank:desc' | 'severity_rank:asc' | 'file:asc';

/** Plain code-unit comparison: deterministic across locales and platforms. */
export function compareText(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function locationKey(location: FindingLocation): string {
  if ('url' in location) return location.url;
  return isCodeLocation(location) ? location.file : location.package;
}

function advisoryIds(dep: DependencyInfo | null): string[] {
  if (!dep) return [];
  return [dep.osv_id, ...dep.aliases, ...dep.cve_ids].filter(
    (v): v is string => typeof v === 'string' && v.length > 0,
  );
}

export function severityRank(severity: Severity): number {
  return SEVERITY_RANK[severity];
}

/** Default order per architecture §5.4 (mirrors the BE store SQL). */
export function compareFindings(a: SortableFinding, b: SortableFinding): number {
  const bySeverity = SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity];
  if (bySeverity !== 0) return bySeverity;

  const kevA = a.dependency?.kev === true ? 1 : 0;
  const kevB = b.dependency?.kev === true ? 1 : 0;
  if (kevB !== kevA) return kevB - kevA;

  const epssA = a.dependency?.epss ?? -1;
  const epssB = b.dependency?.epss ?? -1;
  if (epssB !== epssA) return epssB - epssA;

  const byFingerprint = compareText(a.fingerprint ?? a.finding_id, b.fingerprint ?? b.finding_id);
  if (byFingerprint !== 0) return byFingerprint;
  return compareText(a.finding_id, b.finding_id);
}

export function sortFindings(
  findings: readonly SortableFinding[],
  sort: FindingSort = 'severity_rank:desc',
): SortableFinding[] {
  const copy = [...findings];
  if (sort === 'severity_rank:asc') {
    return copy.sort((a, b) => -compareFindings(a, b));
  }
  if (sort === 'file:asc') {
    return copy.sort((a, b) => {
      const byLocation = compareText(locationKey(a.location), locationKey(b.location));
      return byLocation !== 0 ? byLocation : compareFindings(a, b);
    });
  }
  return copy.sort(compareFindings);
}

function normalize(text: string): string {
  return text.toLocaleLowerCase('tr-TR');
}

/** Searchable text of a finding: title, description, CWE, rule, location and advisory ids. */
export function findingSearchText(finding: FindingListItem): string {
  const parts: string[] = [
    finding.title,
    finding.description,
    finding.cwe_id ?? '',
    finding.cwe_title ?? '',
    finding.rule_id ?? '',
    locationKey(finding.location),
    finding.dependency?.name ?? '',
    finding.dependency?.installed_version ?? '',
    ...advisoryIds(finding.dependency),
  ];
  return normalize(parts.join(' '));
}

export function findingMatches(finding: FindingListItem, filter: FindingQueryFilter): boolean {
  if (filter.status && filter.status.length > 0 && !filter.status.includes(finding.status)) {
    return false;
  }
  if (filter.severity && filter.severity.length > 0 && !filter.severity.includes(finding.severity)) {
    return false;
  }
  if (filter.origin && filter.origin.length > 0 && !filter.origin.includes(finding.origin)) {
    return false;
  }
  if (filter.file && locationKey(finding.location) !== filter.file) {
    return false;
  }
  if (filter.search) {
    const query = normalize(filter.search.trim());
    if (query.length > 0 && !findingSearchText(finding).includes(query)) {
      return false;
    }
  }
  return true;
}

export function filterFindings<T extends FindingListItem>(
  findings: readonly T[],
  filter: FindingQueryFilter,
): T[] {
  return findings.filter((f) => findingMatches(f, filter));
}

export function countFindingsByStatus(findings: readonly FindingListItem[]): Record<FindingStatus, number> {
  const counts = {} as Record<FindingStatus, number>;
  for (const status of FINDING_STATUS_ORDER) counts[status] = 0;
  for (const f of findings) counts[f.status] += 1;
  return counts;
}

export function countFindingsBySeverity(findings: readonly FindingListItem[]): Record<Severity, number> {
  const counts = {} as Record<Severity, number>;
  for (const severity of SEVERITY_ORDER) counts[severity] = 0;
  for (const f of findings) counts[f.severity] += 1;
  return counts;
}

export function countFindingsByOrigin(findings: readonly FindingListItem[]): Record<FindingOrigin, number> {
  const counts = {} as Record<FindingOrigin, number>;
  for (const origin of ORIGIN_ORDER) counts[origin] = 0;
  for (const f of findings) counts[f.origin] += 1;
  return counts;
}

export interface SeverityGroup {
  severity: Severity;
  label: string;
  items: SortableFinding[];
}

/** Groups findings by severity in rank order (Kritik -> ...), omitting empty groups. */
export function groupFindingsBySeverity(sorted: readonly SortableFinding[]): SeverityGroup[] {
  const groups: SeverityGroup[] = [];
  for (const severity of SEVERITY_ORDER) {
    const items = sorted.filter((f) => f.severity === severity);
    if (items.length > 0) {
      groups.push({ severity, label: SEVERITY_LABELS[severity], items });
    }
  }
  return groups;
}

export interface FileFilterOption {
  value: string;
  label: string;
}

/** Unique file paths (code/secret) or package names (dependency) for the file filter. */
export function fileFilterOptions(findings: readonly FindingListItem[]): FileFilterOption[] {
  const seen = new Map<string, string>();
  for (const f of findings) {
    const value = locationKey(f.location);
    if (!seen.has(value)) {
      seen.set(value, formatLocationFilterLabel(f.location));
    }
  }
  return [...seen.entries()]
    .map(([value, label]) => ({ value, label }))
    .sort((a, b) => compareText(a.value, b.value));
}
