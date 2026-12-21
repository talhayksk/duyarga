import { describe, expect, it } from 'vitest';
import type { DependencyInfo, FindingListItem } from '../ipc/contract';
import {
  FINDING_STATUS_LABELS,
  FINDING_STATUS_ORDER,
  ORIGIN_LABELS,
  SEVERITY_LABELS,
  SEVERITY_ORDER,
  capitalizeFirst,
  formatDependencyAdvisory,
  formatDependencyExploit,
  formatFindingLocation,
  formatFindingMeta,
  formatSuggestedVersion,
} from './labels';

describe('fixed status dictionary (UX §8.4)', () => {
  it('uses the exact five Turkish labels and never abbreviations', () => {
    expect(FINDING_STATUS_ORDER).toEqual([
      'open',
      'untouched_user_decision',
      'risk_accepted',
      'fixed_unverified',
      'verified',
    ]);
    expect(FINDING_STATUS_ORDER.map((s) => FINDING_STATUS_LABELS[s])).toEqual([
      'açık',
      'dokunulmadı (kullanıcı kararı)',
      'risk kabul edildi',
      'düzeltildi (doğrulanmadı)',
      'doğrulandı',
    ]);
  });

  it('never uses forbidden synonyms for the zero-finding wording', () => {
    const forbidden = ['temiz', 'güvenli', 'kapatıldı', 'giderildi', 'yoksayıldı', 'çözüldü'];
    const labels = Object.values(FINDING_STATUS_LABELS).join(' ').toLocaleLowerCase('tr-TR');
    for (const word of forbidden) {
      expect(labels).not.toContain(word);
    }
  });

  it('labels severities and origins with fixed names', () => {
    expect(SEVERITY_ORDER.map((s) => SEVERITY_LABELS[s])).toEqual([
      'Kritik',
      'Yüksek',
      'Orta',
      'Düşük',
      'Bilgi',
      'Bilinmiyor',
    ]);
    expect(ORIGIN_LABELS).toEqual({
      code: 'Kod zafiyeti',
      secret: 'Gömülü sır',
      dependency: 'Zafiyetli bağımlılık',
      active: 'Aktif test',
    });
  });

  it('capitalizes chip labels with Turkish rules', () => {
    expect(capitalizeFirst('açık')).toBe('Açık');
    expect(capitalizeFirst('dokunulmadı (kullanıcı kararı)')).toBe('Dokunulmadı (kullanıcı kararı)');
    expect(capitalizeFirst('risk kabul edildi')).toBe('Risk kabul edildi');
  });
});

function dependency(overrides: Partial<DependencyInfo> = {}): DependencyInfo {
  return {
    ecosystem: 'NuGet',
    name: 'Newtonsoft.Json',
    installed_version: '12.0.3',
    osv_id: 'GHSA-5crp-9r3v-q9x3',
    aliases: ['GHSA-5crp-9r3v-q9x3'],
    cve_ids: ['CVE-2024-21907'],
    kev: false,
    kev_due_date: null,
    epss: 0.0043,
    epss_percentile: 0.62,
    fixed_versions: ['13.0.3'],
    recommended_version: '13.0.3',
    summary: null,
    cvss_score: null,
    cvss_vector: null,
    ...overrides,
  };
}

describe('finding location and dependency formatting', () => {
  const base: Omit<FindingListItem, 'finding_id' | 'location'> = {
    origin: 'code',
    title: 't',
    description: 'd',
    cwe_id: null,
    cwe_title: null,
    severity: 'high',
    severity_source: 'rule',
    confidence: null,
    snippet_masked: null,
    status: 'open',
    status_note: null,
    rule_id: null,
    rule_pack_version: null,
    category: null,
    fix_guidance: null,
    dependency: null,
    decision_history: [],
  };

  it('formats a code location as short file:line for cards and full path for detail', () => {
    const finding: FindingListItem = {
      ...base,
      finding_id: 'f',
      location: {
        file: 'src/Siparis.Api/Services/OrderImportService.cs',
        start_line: 48,
        end_line: 48,
      },
    };
    expect(formatFindingLocation(finding.location, 'short')).toBe('OrderImportService.cs:48');
    expect(formatFindingLocation(finding.location, 'full')).toBe(
      'src/Siparis.Api/Services/OrderImportService.cs:48',
    );
    expect(formatFindingMeta(finding)).toBe('OrderImportService.cs:48');
  });

  it('formats a line range when start and end differ', () => {
    expect(
      formatFindingLocation({ file: 'src/a.cs', start_line: 10, end_line: 14 }, 'short'),
    ).toBe('a.cs:10–14');
  });

  it('formats a package location with version and ecosystem', () => {
    expect(
      formatFindingLocation(
        { package: 'Newtonsoft.Json', ecosystem: 'NuGet', version: '12.0.3' },
        'short',
      ),
    ).toBe('Newtonsoft.Json 12.0.3 (NuGet)');
  });

  it('shows advisory ids (CVE/GHSA) or bilinmiyor for dependencies', () => {
    const dep = dependency();
    expect(formatDependencyAdvisory(dep)).toBe('CVE-2024-21907');
    expect(
      formatDependencyAdvisory(dependency({ cve_ids: [], aliases: ['GHSA-35jh-r3h4-6jhm'] })),
    ).toBe('GHSA-35jh-r3h4-6jhm');
    expect(
      formatDependencyAdvisory(dependency({ cve_ids: [], aliases: [], osv_id: '' })),
    ).toBe('bilinmiyor');
    expect(formatDependencyExploit(dep)).toEqual({
      kev: 'CISA KEV: Hayır',
      epss: 'EPSS: %0,43 (yüzdelik 0,62)',
    });
    expect(formatDependencyExploit(dependency({ kev: true, kev_due_date: '2027-01-15' })).kev).toBe(
      'CISA KEV: Evet (son tarih 15.01.2027)',
    );
    expect(
      formatDependencyExploit(
        dependency({ kev: null, epss: null, epss_percentile: null }),
      ),
    ).toEqual({ kev: 'CISA KEV: bilinmiyor', epss: 'EPSS: bilinmiyor' });
  });

  it('prefers BE recommended_version, falls back to fixed_versions and marks major jumps', () => {
    expect(formatSuggestedVersion(dependency())).toBe('13.0.3 (major)');
    expect(
      formatSuggestedVersion(dependency({ recommended_version: null, fixed_versions: ['13.0.3'] })),
    ).toBe('13.0.3 (major)');
    expect(
      formatSuggestedVersion(
        dependency({
          installed_version: '4.17.20',
          fixed_versions: ['4.17.21'],
          recommended_version: '4.17.21',
        }),
      ),
    ).toBe('4.17.21');
    expect(
      formatSuggestedVersion(dependency({ recommended_version: null, fixed_versions: [] })),
    ).toBe('bilinmiyor');
  });
});
