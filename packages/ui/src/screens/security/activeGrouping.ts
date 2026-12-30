/**
 * E-25 active-run finding grouping (architecture §14.1): active findings are
 * grouped by their control class (`active-<check_class>`), ordered by highest
 * severity -> count -> title (tr-TR) -> key; within a group by severity ->
 * title (tr-TR) -> finding_id.
 */
import type { ActiveRunFinding, FindingStatus, Severity } from '../../ipc/contract';
import { activeCheckClassFamily, type FindingFamily, type SeverityCounts } from '../../domain/findingFamilies';
import { FINDING_STATUS_ORDER, SEVERITY_ORDER, SEVERITY_RANK } from '../../domain/labels';

export interface ActiveFindingGroup {
  key: string;
  title: string;
  count: number;
  highestSeverity: Severity | null;
  severityCounts: SeverityCounts;
  statusCounts: Record<FindingStatus, number>;
  items: ActiveRunFinding[];
}

export function comparisonTr(a: string, b: string): number {
  return a.localeCompare(b, 'tr');
}

function emptySeverityCounts(): SeverityCounts {
  const counts = {} as SeverityCounts;
  for (const severity of SEVERITY_ORDER) counts[severity] = 0;
  return counts;
}

function emptyStatusCounts(): Record<FindingStatus, number> {
  const counts = {} as Record<FindingStatus, number>;
  for (const status of FINDING_STATUS_ORDER) counts[status] = 0;
  return counts;
}

function compareActiveFindings(a: ActiveRunFinding, b: ActiveRunFinding): number {
  const bySeverity = SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity];
  if (bySeverity !== 0) return bySeverity;
  const byTitle = comparisonTr(a.title, b.title);
  if (byTitle !== 0) return byTitle;
  return a.finding_id < b.finding_id ? -1 : a.finding_id > b.finding_id ? 1 : 0;
}

export function groupActiveFindings(findings: readonly ActiveRunFinding[]): ActiveFindingGroup[] {
  const buckets = new Map<string, { family: FindingFamily; items: ActiveRunFinding[] }>();
  for (const finding of findings) {
    const family = activeCheckClassFamily(finding.evidence.check_class);
    const bucket = buckets.get(family.key);
    if (bucket) bucket.items.push(finding);
    else buckets.set(family.key, { family, items: [finding] });
  }

  const groups: ActiveFindingGroup[] = [...buckets.values()].map(({ family, items }) => {
    const sorted = [...items].sort(compareActiveFindings);
    const severityCounts = emptySeverityCounts();
    const statusCounts = emptyStatusCounts();
    let highestSeverity: Severity | null = null;
    for (const item of sorted) {
      severityCounts[item.severity] += 1;
      statusCounts[item.status] += 1;
      if (highestSeverity === null || SEVERITY_RANK[item.severity] > SEVERITY_RANK[highestSeverity]) {
        highestSeverity = item.severity;
      }
    }
    return {
      key: family.key,
      title: family.title,
      count: sorted.length,
      highestSeverity,
      severityCounts,
      statusCounts,
      items: sorted,
    };
  });

  const rankOf = (group: ActiveFindingGroup): number =>
    group.highestSeverity === null ? -1 : SEVERITY_RANK[group.highestSeverity];
  return groups.sort((a, b) => {
    const bySeverity = rankOf(b) - rankOf(a);
    if (bySeverity !== 0) return bySeverity;
    if (b.count !== a.count) return b.count - a.count;
    const byTitle = comparisonTr(a.title, b.title);
    if (byTitle !== 0) return byTitle;
    return a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
  });
}
