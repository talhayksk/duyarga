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
import { findingFamily, type FindingFamily, type SeverityCounts } from './findingFamilies';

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

/**
 * E-17 `Sırala` option (architecture §14.3-b / UX review §3.2): the three
 * grouped options plus the two ungrouped options that keep the old flat list.
 */
export type FindingSortOption = 'groups:severity' | 'groups:count' | 'groups:title' | FindingSort;

export type FindingGroupSort = 'severity' | 'count' | 'title';

export const FINDING_SORT_OPTIONS: readonly { value: FindingSortOption; label: string }[] = [
  { value: 'groups:severity', label: 'Gruplar: önem (yüksekten düşüğe)' },
  { value: 'groups:count', label: 'Gruplar: bulgu sayısı (çoktan aza)' },
  { value: 'groups:title', label: 'Gruplar: aile adı (A–Z)' },
  { value: 'file:asc', label: 'Gruplamadan: dosya (A–Z)' },
  { value: 'severity_rank:asc', label: 'Gruplamadan: önem (düşükten yükseğe)' },
];

export const DEFAULT_FINDING_SORT: FindingSortOption = 'groups:severity';

/**
 * Deterministic auto open/close threshold (architecture §14.3-b): total
 * findings <= 12 -> every group open; > 12 -> first group + single-finding
 * groups open only.
 */
export const AUTO_OPEN_THRESHOLD = 12;

/** Copy dictionary (UX review §3.4 / #34). */
export const GROUPS_EXPAND_ALL = 'Tümünü aç';
export const GROUPS_COLLAPSE_ALL = 'Tümünü kapat';
export const GROUPS_HINT = 'Aynı zafiyet ailesindeki bulgular tek başlık altında toplanır.';
export const GROUP_SELECT_ALL = 'Gruptakileri seç';

/** "Filtre etkin: n / m bulgu". */
export function filterActiveSummary(matched: number, total: number): string {
  return `Filtre etkin: ${matched} / ${total} bulgu`;
}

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

/** Family key/title of a finding (architecture §14.1). */
export function findingGroupFamily(finding: FindingListItem): FindingFamily {
  return findingFamily({
    origin: finding.origin,
    rule_id: finding.rule_id,
    cwe_id: finding.cwe_id,
    cwe_title: finding.cwe_title,
    location: finding.location,
  });
}

function compareTextTr(a: string, b: string): number {
  return a.localeCompare(b, 'tr');
}

interface LocationTuple {
  text: string;
  line: number;
}

function locationTuple(location: FindingListItem['location']): LocationTuple {
  if ('url' in location) return { text: location.url, line: 0 };
  if (isCodeLocation(location)) return { text: location.file, line: location.start_line };
  return { text: location.package, line: 0 };
}

/**
 * Within-group order (architecture §14.1): severity -> KEV -> EPSS ->
 * location (file A–Z line asc / package A–Z / URL A–Z) -> title (tr-TR) ->
 * finding_id.
 */
export function compareFindingsInGroup(a: SortableFinding, b: SortableFinding): number {
  const bySeverity = SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity];
  if (bySeverity !== 0) return bySeverity;

  const kevA = a.dependency?.kev === true ? 1 : 0;
  const kevB = b.dependency?.kev === true ? 1 : 0;
  if (kevB !== kevA) return kevB - kevA;

  const epssA = a.dependency?.epss ?? -1;
  const epssB = b.dependency?.epss ?? -1;
  if (epssB !== epssA) return epssB - epssA;

  const locA = locationTuple(a.location);
  const locB = locationTuple(b.location);
  const byLocation = compareText(locA.text, locB.text);
  if (byLocation !== 0) return byLocation;
  if (locA.line !== locB.line) return locA.line - locB.line;

  const byTitle = compareTextTr(a.title, b.title);
  if (byTitle !== 0) return byTitle;
  return compareText(a.finding_id, b.finding_id);
}

export interface FindingGroup {
  key: string;
  title: string;
  count: number;
  highestSeverity: Severity | null;
  severityCounts: SeverityCounts;
  statusCounts: Record<FindingStatus, number>;
  items: SortableFinding[];
}

function highestSeverityOf(findings: readonly FindingListItem[]): Severity | null {
  let best: Severity | null = null;
  for (const finding of findings) {
    if (best === null || SEVERITY_RANK[finding.severity] > SEVERITY_RANK[best]) {
      best = finding.severity;
    }
  }
  return best;
}

function severityRankOf(group: FindingGroup): number {
  return group.highestSeverity === null ? -1 : SEVERITY_RANK[group.highestSeverity];
}

function compareGroupsByImportance(a: FindingGroup, b: FindingGroup): number {
  const bySeverity = severityRankOf(b) - severityRankOf(a);
  if (bySeverity !== 0) return bySeverity;
  if (b.count !== a.count) return b.count - a.count;
  const byTitle = compareTextTr(a.title, b.title);
  if (byTitle !== 0) return byTitle;
  return compareText(a.key, b.key);
}

/** Groups findings by family (architecture §14.1); empty groups are never produced. */
export function groupFindingsByFamily(
  findings: readonly SortableFinding[],
  sort: FindingGroupSort = 'severity',
): FindingGroup[] {
  const buckets = new Map<string, { family: FindingFamily; items: SortableFinding[] }>();
  for (const finding of findings) {
    const family = findingGroupFamily(finding);
    const bucket = buckets.get(family.key);
    if (bucket) bucket.items.push(finding);
    else buckets.set(family.key, { family, items: [finding] });
  }

  const groups: FindingGroup[] = [...buckets.values()].map(({ family, items }) => {
    const sortedItems = [...items].sort(compareFindingsInGroup);
    return {
      key: family.key,
      title: family.title,
      count: sortedItems.length,
      highestSeverity: highestSeverityOf(sortedItems),
      severityCounts: countFindingsBySeverity(sortedItems),
      statusCounts: countFindingsByStatus(sortedItems),
      items: sortedItems,
    };
  });

  if (sort === 'count') {
    return groups.sort((a, b) => {
      if (b.count !== a.count) return b.count - a.count;
      return compareGroupsByImportance(a, b);
    });
  }
  if (sort === 'title') {
    return groups.sort((a, b) => {
      const byTitle = compareTextTr(a.title, b.title);
      return byTitle !== 0 ? byTitle : compareText(a.key, b.key);
    });
  }
  return groups.sort(compareGroupsByImportance);
}

/** Translation of the E-17 sort option into the group sort or the flat list sort. */
export function groupSortOf(sort: FindingSortOption): FindingGroupSort | null {
  if (sort === 'groups:severity') return 'severity';
  if (sort === 'groups:count') return 'count';
  if (sort === 'groups:title') return 'title';
  return null;
}

/**
 * Default expanded group keys (architecture §14.3-b): filtering/all matched
 * groups open; total <= AUTO_OPEN_THRESHOLD -> all open; otherwise the first
 * group (importance -> count -> title -> key) plus single-finding groups.
 */
export function autoOpenGroupKeys(
  groups: readonly FindingGroup[],
  filterActive: boolean,
  threshold: number = AUTO_OPEN_THRESHOLD,
): string[] {
  if (groups.length === 0) return [];
  if (filterActive) return groups.map((group) => group.key);
  const total = groups.reduce((sum, group) => sum + group.count, 0);
  if (total <= threshold) return groups.map((group) => group.key);
  const firstKey = [...groups].sort(compareGroupsByImportance)[0]!.key;
  return groups
    .filter((group) => group.key === firstKey || group.count === 1)
    .map((group) => group.key);
}

/** Group heading accessible name: "<title>, N bulgu, [en yüksek <Önem>, ]açık|daraltılmış". */
export function groupToggleAccessibleName(group: FindingGroup, expanded: boolean): string {
  const parts = [group.title, `${group.count} bulgu`];
  if (group.highestSeverity) parts.push(`en yüksek ${SEVERITY_LABELS[group.highestSeverity]}`);
  parts.push(expanded ? 'açık' : 'daraltılmış');
  return parts.join(', ');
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
