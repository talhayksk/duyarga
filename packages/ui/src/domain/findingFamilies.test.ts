import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { FindingOrigin, FindingLocation, Severity } from '../ipc/contract';
import {
  familySlug,
  findingFamily,
  formatSeverityDistribution,
  formatStatusDistribution,
  hasNonOpenStatus,
  type SeverityCounts,
} from './findingFamilies';

interface FixtureCase {
  name: string;
  input: {
    origin: FindingOrigin;
    rule_id: string | null;
    cwe_id: string | null;
    cwe_title: string | null;
    location: unknown;
  };
  expected: { key: string; title: string };
}

interface FixtureSummary {
  name: string;
  group: {
    key: string;
    title: string;
    count: number;
    highest_severity?: Severity;
    severity_counts: Record<Severity, number>;
    status_counts?: Record<string, number>;
  };
  summary: string;
}

interface Fixture {
  cases: FixtureCase[];
  summaries: FixtureSummary[];
}

const fixture = JSON.parse(
  readFileSync(resolve(__dirname, '../../../../fixtures/finding-families.json'), 'utf8'),
) as Fixture;

describe('finding family parity with fixtures/finding-families.json (architecture §14.1)', () => {
  it('fixture covers at least 12 cases, the 10 XSS family, a dependency family and all four active classes', () => {
    expect(fixture.cases.length).toBeGreaterThanOrEqual(12);
    const keys = fixture.cases.map((c) => c.expected.key);
    expect(keys.filter((k) => k === 'cwe-79').length).toBeGreaterThan(0);
    expect(keys).toContain('dep-nuget-newtonsoft-json-12-0-3');
    for (const active of [
      'active-security-headers-config',
      'active-tls-basics',
      'active-auth-required-probe',
      'active-input-reflection-probe',
    ]) {
      expect(keys, active).toContain(active);
    }
  });

  for (const testCase of fixture.cases) {
    it(`matches the shared fixture case: ${testCase.name}`, () => {
      const input = {
        origin: testCase.input.origin,
        rule_id: testCase.input.rule_id,
        cwe_id: testCase.input.cwe_id,
        cwe_title: testCase.input.cwe_title,
        location: testCase.input.location as FindingLocation | null,
      };
      expect(findingFamily(input)).toEqual(testCase.expected);
    });
  }

  it('groups ten XSS findings under one family key', () => {
    const keys = new Set(
      Array.from({ length: 10 }, (_, index) =>
        findingFamily({
          origin: 'code',
          rule_id: `DUY-NG-00${(index % 4) + 1}`,
          cwe_id: 'CWE-79',
          cwe_title: 'Cross-site Scripting',
          location: { file: `src/app/c${index}.component.ts`, start_line: index + 1, end_line: index + 1 },
        }).key,
      ),
    );
    expect([...keys]).toEqual(['cwe-79']);
  });

  it('slugifies family keys to ASCII lowercase with single dashes', () => {
    expect(familySlug('Newtonsoft.Json 12.0.3')).toBe('newtonsoft-json-12-0-3');
    expect(familySlug('DUY-NET-003')).toBe('duy-net-003');
    expect(familySlug('Çğışöü/İ')).toBe('cgisou-i');
  });

  it('derives active family titles from ACTIVE_CHECK_CLASSES labels (never a single CWE)', () => {
    const family = findingFamily({
      origin: 'active',
      rule_id: 'DUY-ACT-001',
      cwe_id: 'CWE-693',
      cwe_title: 'Protection Mechanism Failure',
      location: { url: 'https://app.example.com/', host: 'app.example.com' },
    });
    expect(family).toEqual({
      key: 'active-security-headers-config',
      title: 'Güvenlik başlıkları ve yapılandırma',
    });
  });

  it('falls through to the rule family when an active rule id has no known check class', () => {
    const family = findingFamily({
      origin: 'active',
      rule_id: 'DUY-ACT-999',
      cwe_id: null,
      cwe_title: null,
      location: { url: 'https://app.example.com/', host: 'app.example.com' },
    });
    expect(family).toEqual({ key: 'rule-duy-act-999', title: 'DUY-ACT-999' });
  });
});

describe('group summary parts (E-17 copy dictionary §3.4)', () => {
  it('formats only non-zero severities in fixed order', () => {
    const counts: SeverityCounts = { critical: 0, high: 0, medium: 2, low: 4, info: 0, unknown: 0 };
    expect(formatSeverityDistribution(counts)).toBe('Orta 2 · Düşük 4');
  });

  it('formats only non-zero statuses with the five fixed terms', () => {
    expect(
      formatStatusDistribution({
        open: 6,
        untouched_user_decision: 1,
        risk_accepted: 0,
        fixed_unverified: 0,
        verified: 2,
      }),
    ).toBe('açık 6 · dokunulmadı (kullanıcı kararı) 1 · doğrulandı 2');
  });

  it('shows the status summary only when at least one finding is not open', () => {
    expect(hasNonOpenStatus({ open: 3, untouched_user_decision: 0, risk_accepted: 0, fixed_unverified: 0, verified: 0 })).toBe(false);
    expect(hasNonOpenStatus({ open: 2, untouched_user_decision: 1, risk_accepted: 0, fixed_unverified: 0, verified: 0 })).toBe(true);
    expect(hasNonOpenStatus(null)).toBe(false);
  });
});
