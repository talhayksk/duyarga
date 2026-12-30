/**
 * Design D2 pure-helper tests (#34-FE grouping rules, E-30 class grouping,
 * E-25 active grouping + single-date header, E-33 title/message helpers,
 * E-12 TOC counters).
 */
import { describe, expect, it } from 'vitest';
import type { ActiveRunFinding, FindingListItem, FindingStatus, Severity } from '../ipc/contract';
import {
  AUTO_OPEN_THRESHOLD,
  FINDING_SORT_OPTIONS,
  autoOpenGroupKeys,
  filterActiveSummary,
  groupFindingsByFamily,
  groupSortOf,
  groupToggleAccessibleName,
  type FindingGroup,
  type SortableFinding,
} from './findings';
import {
  TEST_GROUP_COLLAPSE_ABOVE,
  groupFailedTestsByClass,
  testClassGroupHeading,
  testClassTitle,
  testDetailMessageText,
  testDetailTitle,
  testGroupStartsCollapsed,
  testPassedGroupLabel,
  testSkippedGroupLabel,
  type TestResultView,
} from './tests';
import { groupActiveFindings } from '../screens/security/activeGrouping';
import { activeResultMetaLine, activeStopReasonLabel } from './activeTest';
import { reportGroupHeading, reportTocCounts } from './report';

function finding(overrides: Partial<FindingListItem> & { finding_id: string }): SortableFinding {
  return {
    origin: 'code',
    title: 'Bulgu',
    description: 'açıklama',
    cwe_id: 'CWE-79',
    cwe_title: 'XSS',
    severity: 'medium' as Severity,
    severity_source: 'rule',
    confidence: 'high',
    location: { file: 'src/a.ts', start_line: 1, end_line: 1 },
    snippet_masked: null,
    status: 'open' as FindingStatus,
    status_note: null,
    rule_id: 'DUY-NG-004',
    rule_pack_version: '2026.12.2',
    category: 'xss',
    fix_guidance: null,
    dependency: null,
    decision_history: [],
    first_seen_at: '2026-12-21T11:05:00.000Z',
    last_seen_at: '2026-12-21T11:05:00.000Z',
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: '2026-12-21T11:05:00.000Z',
    updated_at: '2026-12-21T11:05:00.000Z',
    ...overrides,
  } as SortableFinding;
}

describe('#34-FE finding family grouping helpers', () => {
  it('uses 12 as the single auto-open threshold and offers the five group sort options', () => {
    expect(AUTO_OPEN_THRESHOLD).toBe(12);
    expect(FINDING_SORT_OPTIONS.map((option) => option.value)).toEqual([
      'groups:severity',
      'groups:count',
      'groups:title',
      'file:asc',
      'severity_rank:asc',
    ]);
    expect(groupSortOf('groups:severity')).toBe('severity');
    expect(groupSortOf('groups:count')).toBe('count');
    expect(groupSortOf('groups:title')).toBe('title');
    expect(groupSortOf('file:asc')).toBeNull();
  });

  it('groups by family, counts severities/statuses and orders within a group', () => {
    const findings = [
      finding({ finding_id: 'a', title: 'XSS B', severity: 'medium', location: { file: 'src/b.ts', start_line: 5, end_line: 5 } }),
      finding({ finding_id: 'b', title: 'XSS A', severity: 'high', location: { file: 'src/a.ts', start_line: 9, end_line: 9 } }),
      finding({ finding_id: 'c', title: 'XSS A', severity: 'high', location: { file: 'src/a.ts', start_line: 2, end_line: 2 } }),
      finding({ finding_id: 'd', cwe_id: 'CWE-502', rule_id: 'DUY-NET-001', title: 'Deser', severity: 'critical' }),
      finding({ finding_id: 'e', cwe_id: 'CWE-89', rule_id: 'DUY-NET-010', title: 'SQL', severity: 'medium' }),
    ];
    const groups = groupFindingsByFamily(findings, 'severity');
    expect(groups.map((group) => [group.key, group.count, group.highestSeverity])).toEqual([
      ['cwe-502', 1, 'critical'],
      ['cwe-79', 3, 'high'],
      ['cwe-89', 1, 'medium'],
    ]);
    const xss = groups[1]!;
    expect(xss.title).toBe('XSS (CWE-79)');
    expect(xss.severityCounts).toEqual({ critical: 0, high: 2, medium: 1, low: 0, info: 0, unknown: 0 });
    expect(xss.statusCounts).toEqual({
      open: 3,
      untouched_user_decision: 0,
      risk_accepted: 0,
      fixed_unverified: 0,
      verified: 0,
    });
    // severity desc, then location (file A–Z, line asc), then title
    expect(xss.items.map((item) => item.finding_id)).toEqual(['c', 'b', 'a']);
  });

  it('sorts groups by count desc and by title tr-TR', () => {
    const findings = [
      finding({ finding_id: '1', cwe_id: 'CWE-502', rule_id: 'DUY-NET-001', severity: 'critical' }),
      finding({ finding_id: '2' }),
      finding({ finding_id: '3', title: 'XSS 2' }),
      finding({ finding_id: '4', cwe_id: 'CWE-89', rule_id: 'DUY-NET-010', severity: 'high' }),
    ];
    expect(groupFindingsByFamily(findings, 'count').map((group) => group.key)).toEqual([
      'cwe-79',
      'cwe-502',
      'cwe-89',
    ]);
    const byTitle = groupFindingsByFamily(findings, 'title');
    expect(byTitle.map((group) => group.title)).toEqual([
      'Güvenli olmayan deserialization (CWE-502)',
      'SQL enjeksiyonu (CWE-89)',
      'XSS (CWE-79)',
    ]);
  });

  it('opens all groups when total <= 12 or filter active; > 12 opens first group + single groups', () => {
    const small: FindingGroup[] = [
      { key: 'a', title: 'A', count: 6, highestSeverity: 'medium', severityCounts: {} as never, statusCounts: {} as never, items: [] },
      { key: 'b', title: 'B', count: 6, highestSeverity: 'low', severityCounts: {} as never, statusCounts: {} as never, items: [] },
    ];
    expect(autoOpenGroupKeys(small, false)).toEqual(['a', 'b']);

    const many: FindingGroup[] = [
      { key: 'xss', title: 'XSS (CWE-79)', count: 11, highestSeverity: 'medium', severityCounts: {} as never, statusCounts: {} as never, items: [] },
      { key: 'cwe-502', title: 'Deser', count: 1, highestSeverity: 'critical', severityCounts: {} as never, statusCounts: {} as never, items: [] },
      { key: 'overpost', title: 'Overposting', count: 3, highestSeverity: 'medium', severityCounts: {} as never, statusCounts: {} as never, items: [] },
      { key: 'sql', title: 'SQL', count: 1, highestSeverity: 'high', severityCounts: {} as never, statusCounts: {} as never, items: [] },
    ];
    // first group by importance (critical cwe-502) + single-finding groups
    expect(autoOpenGroupKeys(many, false).sort()).toEqual(['cwe-502', 'sql']);
    // filter/arama active: every matched group is open
    expect(autoOpenGroupKeys(many, true)).toEqual(['xss', 'cwe-502', 'overpost', 'sql']);

    const nullSeverity: FindingGroup[] = many.map((group) => ({ ...group, highestSeverity: null }));
    // Without severities: first group by count desc is XSS (11) + single-finding groups.
    expect(autoOpenGroupKeys(nullSeverity, false).sort()).toEqual(['cwe-502', 'sql', 'xss']);
  });

  it('builds the spoken group toggle name and the filter summary line', () => {
    const group: FindingGroup = {
      key: 'cwe-79',
      title: 'XSS (CWE-79)',
      count: 6,
      highestSeverity: 'medium',
      severityCounts: {} as never,
      statusCounts: {} as never,
      items: [],
    };
    expect(groupToggleAccessibleName(group, false)).toBe('XSS (CWE-79), 6 bulgu, en yüksek Orta, daraltılmış');
    expect(groupToggleAccessibleName(group, true)).toBe('XSS (CWE-79), 6 bulgu, en yüksek Orta, açık');
    expect(groupToggleAccessibleName({ ...group, highestSeverity: null }, false)).toBe(
      'XSS (CWE-79), 6 bulgu, daraltılmış',
    );
    expect(filterActiveSummary(3, 21)).toBe('Filtre etkin: 3 / 21 bulgu');
  });
});

function testResult(
  overrides: Partial<TestResultView> & { id: string; name: string; outcome: TestResultView['outcome'] },
): TestResultView {
  return {
    runId: 'run-1',
    testKey: overrides.name,
    framework: 'dotnet',
    durationMs: 10,
    failureMessage: null,
    locationFile: null,
    locationLine: null,
    stackTrace: null,
    remainingSteps: [],
    screenshotPath: null,
    outputExcerpt: null,
    skipReason: null,
    isGenerated: false,
    ...overrides,
  };
}

describe('#34-FE E-30 failed-test class grouping helpers', () => {
  it('derives the class title from FQN prefix, else location file, else "Diğer testler"', () => {
    expect(testClassTitle({ name: 'Siparis.Tests.OrderTests.Total', locationFile: 'a.cs' })).toBe(
      'Siparis.Tests.OrderTests',
    );
    expect(testClassTitle({ name: 'liste yüklenir', locationFile: 'src/list.spec.ts' })).toBe(
      'src/list.spec.ts',
    );
    expect(testClassTitle({ name: 'liste yüklenir', locationFile: null })).toBe('Diğer testler');
    expect(testClassGroupHeading('Siparis.Tests.OrderTests', 2)).toBe('Siparis.Tests.OrderTests — 2 kaldı');
    expect(testPassedGroupLabel(3)).toBe('Geçti (3)');
    expect(testSkippedGroupLabel(1)).toBe('Atlandı (1)');
  });

  it('groups failed tests by class, sorted by failed count desc then class name', () => {
    const results = [
      testResult({ id: '1', name: 'B.Tests.Two', outcome: 'failed', locationFile: 'a.cs' }),
      testResult({ id: '2', name: 'A.Tests.One', outcome: 'failed', locationFile: 'b.cs' }),
      testResult({ id: '3', name: 'B.Tests.Three', outcome: 'failed', locationFile: 'a.cs' }),
      testResult({ id: '4', name: 'B.Tests.Pass', outcome: 'passed' }),
      testResult({ id: '5', name: 'e2e testi', outcome: 'failed', locationFile: 'e2e/a.spec.ts' }),
    ];
    const groups = groupFailedTestsByClass(results);
    expect(groups.map((group) => [group.title, group.count])).toEqual([
      ['B.Tests', 2],
      ['A.Tests', 1],
      ['e2e/a.spec.ts', 1],
    ]);
  });

  it('collapses passed/skipped groups only above 5 tests', () => {
    expect(TEST_GROUP_COLLAPSE_ABOVE).toBe(5);
    expect(testGroupStartsCollapsed(5)).toBe(false);
    expect(testGroupStartsCollapsed(6)).toBe(true);
  });
});

describe('E-25 active grouping helpers', () => {
  const activeFinding = (
    id: string,
    checkClass: ActiveRunFinding['evidence']['check_class'],
    severity: Severity,
    title: string,
  ): ActiveRunFinding =>
    ({
      finding_id: id,
      rule_id: 'DUY-ACT-001',
      title,
      severity,
      origin: 'active',
      status: 'open',
      url: 'https://app.example.com/',
      evidence: {
        check_class: checkClass,
        method: 'GET',
        request_summary: 'GET /',
        response_summary: '200',
        reproduction_steps: ['x'],
      },
    }) as ActiveRunFinding;

  it('groups by control class with check-class labels and highest severity', () => {
    const groups = groupActiveFindings([
      activeFinding('1', 'security_headers_config', 'medium', 'Başlık B'),
      activeFinding('2', 'tls_basics', 'high', 'TLS A'),
      activeFinding('3', 'security_headers_config', 'medium', 'Başlık A'),
      activeFinding('4', 'security_headers_config', 'high', 'Başlık C'),
    ]);
    expect(groups.map((group) => [group.key, group.title, group.count, group.highestSeverity])).toEqual([
      ['active-security-headers-config', 'Güvenlik başlıkları ve yapılandırma', 3, 'high'],
      ['active-tls-basics', 'TLS temelleri', 1, 'high'],
    ]);
    expect(groups[0]!.items.map((item) => item.finding_id)).toEqual(['4', '3', '1']);
  });

  it('builds the E-25 header line with the date exactly once', () => {
    const sameDay = activeResultMetaLine({
      started_at: '2026-12-21T11:05:00.000Z',
      finished_at: '2026-12-21T11:07:00.000Z',
      status: 'completed',
      stop_reason: undefined,
    });
    expect(sameDay).toBe('Aktif test • 21.12.2026 14:05 – 14:07 • Tamamlandı');
    expect(sameDay.split('21.12.2026').length - 1).toBe(1);

    const equalTimes = activeResultMetaLine({
      started_at: '2026-12-21T11:05:00.000Z',
      finished_at: '2026-12-21T11:05:00.000Z',
      status: 'stopped',
      stop_reason: 'stopped_by_user',
    });
    expect(equalTimes).toBe(
      `Aktif test • 21.12.2026 14:05 • ${activeStopReasonLabel('stopped_by_user', 'stopped')}`,
    );
    expect(equalTimes.split('21.12.2026').length - 1).toBe(1);
  });
});

describe('E-33 title/message helpers and E-12 TOC counters', () => {
  it('maps the E-33 heading by outcome and hides empty failure messages', () => {
    expect(testDetailTitle('failed')).toBe('Başarısız test ayrıntısı');
    expect(testDetailTitle('passed')).toBe('Test ayrıntısı');
    expect(testDetailTitle('skipped')).toBe('Test ayrıntısı');
    expect(testDetailMessageText('Assert.Equal() Failure')).toBe('Assert.Equal() Failure');
    expect(testDetailMessageText('')).toBeNull();
    expect(testDetailMessageText('   \n ')).toBeNull();
    expect(testDetailMessageText(null)).toBeNull();
  });

  it('formats E-12 TOC counters and group headings', () => {
    expect(reportTocCounts({ items: [1], tables: [1, 2], groups: [1, 2, 3] })).toBe(
      '· 1 kayıt · 2 tablo · 3 grup',
    );
    expect(reportTocCounts({ items: [], tables: [], groups: [] })).toBe('');
    expect(reportGroupHeading('XSS (CWE-79)', 3)).toBe('XSS (CWE-79) — 3 bulgu');
  });
});
