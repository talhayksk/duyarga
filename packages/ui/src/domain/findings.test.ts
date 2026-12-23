import { describe, expect, it } from 'vitest';
import type { DependencyInfo, FindingStatus, Severity } from '../ipc/contract';
import {
  compareFindings,
  countFindingsBySeverity,
  countFindingsByStatus,
  fileFilterOptions,
  findingMatches,
  groupFindingsBySeverity,
  sortFindings,
  type FindingQueryFilter,
  type SortableFinding,
} from './findings';

function dep(overrides: Partial<DependencyInfo> = {}): DependencyInfo {
  return {
    ecosystem: 'NuGet',
    name: 'pkg',
    installed_version: '1.0.0',
    osv_id: '',
    aliases: [],
    cve_ids: [],
    kev: null,
    kev_due_date: null,
    epss: null,
    epss_percentile: null,
    fixed_versions: [],
    recommended_version: null,
    summary: null,
    cvss_score: null,
    cvss_vector: null,
    ...overrides,
  };
}

function finding(overrides: Partial<SortableFinding> & Pick<SortableFinding, 'finding_id'>): SortableFinding {
  return {
    origin: 'code',
    title: 'Bulgu',
    description: 'Açıklama',
    cwe_id: null,
    cwe_title: null,
    severity: 'medium',
    severity_source: 'rule',
    confidence: 'high',
    location: { file: 'src/default.cs', start_line: 1, end_line: 1 },
    snippet_masked: null,
    status: 'open',
    status_note: null,
    rule_id: null,
    rule_pack_version: null,
    category: null,
    fix_guidance: null,
    dependency: null,
    decision_history: [],
    ...overrides,
  };
}

const findings: SortableFinding[] = [
  finding({
    finding_id: 'low-dep',
    origin: 'dependency',
    severity: 'low',
    title: 'Zafiyetli bağımlılık: lodash 4.17.20',
    location: { package: 'lodash', ecosystem: 'npm', version: '4.17.20' },
    dependency: dep({
      ecosystem: 'npm',
      name: 'lodash',
      installed_version: '4.17.20',
      osv_id: 'GHSA-35jh-r3h4-6jhm',
      aliases: ['GHSA-35jh-r3h4-6jhm'],
      fixed_versions: ['4.17.21'],
    }),
    fingerprint: 'fp-dep-lodash',
  }),
  finding({
    finding_id: 'crit-code',
    origin: 'code',
    severity: 'critical',
    title: 'Güvenli olmayan deserialization (BinaryFormatter)',
    cwe_id: 'CWE-502',
    location: { file: 'src/Siparis.Api/Services/OrderImportService.cs', start_line: 48, end_line: 48 },
    fingerprint: 'fp-code-deser-502',
  }),
  finding({
    finding_id: 'med-xss',
    origin: 'code',
    severity: 'medium',
    title: 'DOM XSS',
    cwe_id: 'CWE-79',
    status: 'verified',
    location: {
      file: 'src/Siparis.Web/src/app/siparis/siparis-list.component.ts',
      start_line: 63,
      end_line: 63,
    },
    fingerprint: 'fp-code-dom-xss',
  }),
  finding({
    finding_id: 'high-secret',
    origin: 'secret',
    severity: 'high',
    title: 'Gömülü sır: AWS erişim anahtarı',
    cwe_id: 'CWE-798',
    location: { file: 'src/Siparis.Api/appsettings.json', start_line: 17, end_line: 17 },
    fingerprint: 'fp-secret-awskey',
  }),
  finding({
    finding_id: 'high-dep',
    origin: 'dependency',
    severity: 'high',
    title: 'Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3',
    status: 'untouched_user_decision',
    location: { package: 'Newtonsoft.Json', ecosystem: 'NuGet', version: '12.0.3' },
    dependency: dep({
      name: 'Newtonsoft.Json',
      installed_version: '12.0.3',
      osv_id: 'GHSA-5crp-9r3v-q9x3',
      aliases: ['GHSA-5crp-9r3v-q9x3'],
      cve_ids: ['CVE-2024-21907'],
      kev: false,
      epss: 0.0043,
      epss_percentile: 0.62,
      fixed_versions: ['13.0.3'],
      recommended_version: '13.0.3',
    }),
    fingerprint: 'fp-dep-newtonsoft',
  }),
  finding({
    finding_id: 'med-overpost',
    origin: 'code',
    severity: 'medium',
    title: 'Aşırı veri bağlama (overposting)',
    cwe_id: 'CWE-915',
    location: {
      file: 'src/Siparis.Api/Controllers/SiparislerController.cs',
      start_line: 31,
      end_line: 31,
    },
    fingerprint: 'fp-code-overpost',
  }),
];

describe('findings sorting (architecture §5.4 default order, mirrors BE SQL)', () => {
  it('sorts by severity rank descending (Kritik first) with stable tie-break', () => {
    const sorted = sortFindings(findings);
    expect(sorted.map((f) => f.severity)).toEqual(['critical', 'high', 'high', 'medium', 'medium', 'low']);
    expect(sorted[0]!.finding_id).toBe('crit-code');
    // tie-break inside "high": fingerprint asc → high-dep (epss 0.0043) before high-secret
    expect(sorted.slice(1, 3).map((f) => f.finding_id)).toEqual(['high-dep', 'high-secret']);
  });

  it('sorts ascending when asked and by file path A-Z (deterministic code-unit order)', () => {
    expect(sortFindings(findings, 'severity_rank:asc')[0]!.severity).toBe('low');
    const byFile = sortFindings(findings, 'file:asc');
    const fileOrder = byFile.map((f) =>
      'file' in f.location ? f.location.file : 'url' in f.location ? f.location.url : f.location.package,
    );
    expect(fileOrder).toEqual([
      'Newtonsoft.Json',
      'lodash',
      'src/Siparis.Api/Controllers/SiparislerController.cs',
      'src/Siparis.Api/Services/OrderImportService.cs',
      'src/Siparis.Api/appsettings.json',
      'src/Siparis.Web/src/app/siparis/siparis-list.component.ts',
    ]);
  });

  it('falls back to finding_id when list items carry no fingerprint', () => {
    const a = finding({ finding_id: 'a-1', severity: 'high' });
    const b = finding({ finding_id: 'a-2', severity: 'high' });
    expect(compareFindings(a, b)).toBeLessThan(0);
    expect(compareFindings(a, { ...a })).toBe(0);
  });
});

describe('findings filtering', () => {
  it('filters by severity, origin, status and file/package', () => {
    const bySeverity: FindingQueryFilter = { severity: ['high'] };
    expect(sortFindings(findings.filter((f) => findingMatches(f, bySeverity))).map((f) => f.finding_id)).toEqual([
      'high-dep',
      'high-secret',
    ]);

    const byOrigin: FindingQueryFilter = { origin: ['dependency'] };
    expect(findings.filter((f) => findingMatches(f, byOrigin)).map((f) => f.finding_id)).toEqual([
      'low-dep',
      'high-dep',
    ]);

    const byStatus: FindingQueryFilter = { status: ['verified', 'untouched_user_decision'] };
    expect(findings.filter((f) => findingMatches(f, byStatus)).map((f) => f.finding_id)).toEqual([
      'med-xss',
      'high-dep',
    ]);

    const byFile: FindingQueryFilter = { file: 'src/Siparis.Api/appsettings.json' };
    expect(findings.filter((f) => findingMatches(f, byFile)).map((f) => f.finding_id)).toEqual([
      'high-secret',
    ]);

    const byPackage: FindingQueryFilter = { file: 'Newtonsoft.Json' };
    expect(findings.filter((f) => findingMatches(f, byPackage)).map((f) => f.finding_id)).toEqual([
      'high-dep',
    ]);
  });

  it('searches title, CWE, rule id, file and advisory ids case-insensitively (Turkish locale)', () => {
    const search = (q: string) => findings.filter((f) => findingMatches(f, { search: q })).map((f) => f.finding_id);
    expect(search('aws')).toEqual(['high-secret']);
    expect(search('DOM XSS')).toEqual(['med-xss']);
    expect(search('CWE-915')).toEqual(['med-overpost']);
    expect(search('CVE-2024-21907')).toEqual(['high-dep']);
    expect(search('ghsa-35jh')).toEqual(['low-dep']);
    expect(search('GÜVENLİ OLMAYAN')).toEqual(['crit-code']);
    expect(search('SiparislerController')).toEqual(['med-overpost']);
  });

  it('combines filters with AND semantics', () => {
    const filter: FindingQueryFilter = { severity: ['medium', 'low'], status: ['open'] };
    expect(findings.filter((f) => findingMatches(f, filter)).map((f) => f.finding_id)).toEqual([
      'low-dep',
      'med-overpost',
    ]);
    expect(findings.filter((f) => findingMatches(f, { origin: ['dependency'], search: 'newtonsoft' })).map((f) => f.finding_id)).toEqual([
      'high-dep',
    ]);
  });

  it('exposes unique file/package options for the file filter', () => {
    expect(fileFilterOptions(findings)).toEqual([
      { value: 'Newtonsoft.Json', label: 'Newtonsoft.Json 12.0.3 (NuGet)' },
      { value: 'lodash', label: 'lodash 4.17.20 (npm)' },
      { value: 'src/Siparis.Api/Controllers/SiparislerController.cs', label: 'SiparislerController.cs' },
      { value: 'src/Siparis.Api/Services/OrderImportService.cs', label: 'OrderImportService.cs' },
      { value: 'src/Siparis.Api/appsettings.json', label: 'appsettings.json' },
      { value: 'src/Siparis.Web/src/app/siparis/siparis-list.component.ts', label: 'siparis-list.component.ts' },
    ]);
  });
});

describe('findings counts and grouping', () => {
  it('counts by status in fixed dictionary order, including zeros', () => {
    const counts = countFindingsByStatus(findings);
    const expected: Record<FindingStatus, number> = {
      open: 4,
      untouched_user_decision: 1,
      risk_accepted: 0,
      fixed_unverified: 0,
      verified: 1,
    };
    expect(counts).toEqual(expected);
    expect(Object.keys(counts)).toEqual([
      'open',
      'untouched_user_decision',
      'risk_accepted',
      'fixed_unverified',
      'verified',
    ]);
  });

  it('counts by severity, including zeros', () => {
    const counts = countFindingsBySeverity(findings);
    const expected: Record<Severity, number> = {
      critical: 1,
      high: 2,
      medium: 2,
      low: 1,
      info: 0,
      unknown: 0,
    };
    expect(counts).toEqual(expected);
  });

  it('groups by severity in rank order, omitting empty groups', () => {
    const groups = groupFindingsBySeverity(sortFindings(findings));
    expect(groups.map((g) => g.severity)).toEqual(['critical', 'high', 'medium', 'low']);
    expect(groups.map((g) => g.items.length)).toEqual([1, 2, 2, 1]);
    expect(groups.every((g) => g.items.every((f) => f.severity === g.severity))).toBe(true);
  });
});
