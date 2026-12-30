/**
 * Finding family (vulnerability family) table — architecture §14.1, the single
 * FE source shared with BE `crates/report/src/families.rs` through the parity
 * fixture `fixtures/finding-families.json` (tested in findingFamilies.test.ts).
 *
 * Priority order:
 *  1. origin=dependency (package location) -> dep-<eco>-<package>-<version>
 *  2. origin=active (check class from DUY-ACT-<nnn>) -> active-<check class>
 *  3. origin=secret or CWE-798 -> cwe-798
 *  4. known code CWE map -> cwe-<n>
 *  5. CWE id + title -> cwe-<n> (title "<cwe_title> (CWE-<n>)")
 *  6. rule id only -> rule-<rule_id slug>
 *  7. nothing -> origin-<origin>
 */
import type { ActiveCheckClass, FindingLocation, FindingOrigin, Severity } from '../ipc/contract';
import { ACTIVE_CHECK_CLASSES } from './activeTest';
import { FINDING_STATUS_LABELS, FINDING_STATUS_ORDER, SEVERITY_LABELS, SEVERITY_ORDER } from './labels';

export interface FindingFamily {
  key: string;
  title: string;
}

/** Minimal input needed to derive a finding family (BE `families::family_of` parity). */
export interface FindingFamilyInput {
  origin: FindingOrigin;
  rule_id: string | null;
  cwe_id: string | null;
  cwe_title: string | null;
  location: FindingLocation | null;
}

/** Known code CWE table (architecture §14.1 row 4). */
const KNOWN_CWE_TITLES: Record<string, string> = {
  'CWE-79': 'XSS (CWE-79)',
  'CWE-89': 'SQL enjeksiyonu (CWE-89)',
  'CWE-502': 'Güvenli olmayan deserialization (CWE-502)',
  'CWE-918': 'SSRF (CWE-918)',
  'CWE-95': 'Dinamik kod çalıştırma (CWE-95)',
  'CWE-922': 'Hassas veri saklama (CWE-922)',
  'CWE-321': 'Sabit kodlanmış kriptografik anahtar (CWE-321)',
  'CWE-352': 'CSRF (CWE-352)',
  'CWE-915': 'Aşırı bağlama (overposting) (CWE-915)',
  'CWE-1321': 'Prototype pollution (CWE-1321)',
};

/** Architecture §14.1 rule: lowercase ASCII slug (non-alphanumeric -> '-', repeats collapsed). */
export function familySlug(value: string): string {
  const lowered = value.toLocaleLowerCase('tr-TR');
  const ascii = lowered
    .replace(/ğ/g, 'g')
    .replace(/ü/g, 'u')
    .replace(/ş/g, 's')
    .replace(/ı/g, 'i')
    .replace(/ö/g, 'o')
    .replace(/ç/g, 'c')
    .replace(/İ/g, 'i')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return ascii;
}

function activeCheckClassFromRule(ruleId: string | null): ActiveCheckClass | null {
  if (!ruleId) return null;
  const match = /^DUY-ACT-(\d+)$/.exec(ruleId.trim());
  if (!match) return null;
  const num = Number(match[1]);
  if (num >= 1 && num <= 9) return 'security_headers_config';
  if (num >= 10 && num <= 12) return 'tls_basics';
  if (num === 20) return 'auth_required_probe';
  if (num === 21) return 'input_reflection_probe';
  return null;
}

function activeClassLabel(checkClass: ActiveCheckClass): string {
  return ACTIVE_CHECK_CLASSES.find((item) => item.id === checkClass)?.label ?? checkClass;
}

/** Family key/title of one active check class (E-25 groups by `evidence.check_class`). */
export function activeCheckClassFamily(checkClass: ActiveCheckClass): FindingFamily {
  return { key: `active-${familySlug(checkClass)}`, title: activeClassLabel(checkClass) };
}

interface PackageLocation {
  package: string;
  ecosystem: string;
  version: string;
}

function packageLocation(location: FindingLocation | null): PackageLocation | null {
  if (!location || typeof location !== 'object') return null;
  if (
    'package' in location &&
    typeof location.package === 'string' &&
    location.package !== '' &&
    typeof location.ecosystem === 'string' &&
    typeof location.version === 'string'
  ) {
    return { package: location.package, ecosystem: location.ecosystem, version: location.version };
  }
  return null;
}

function normalizeCweId(cweId: string | null): string | null {
  if (!cweId) return null;
  const trimmed = cweId.trim().toUpperCase();
  if (trimmed === '') return null;
  return /^CWE-\d+$/.test(trimmed) ? trimmed : null;
}

function cweNumber(cweId: string): string {
  return cweId.slice(4);
}

/** Derives the family key + title for one finding (architecture §14.1 table). */
export function findingFamily(input: FindingFamilyInput): FindingFamily {
  const origin = input.origin;
  const cweId = normalizeCweId(input.cwe_id);
  const ruleId = input.rule_id && input.rule_id.trim() !== '' ? input.rule_id.trim() : null;

  // 1) dependency (package location)
  if (origin === 'dependency') {
    const pkg = packageLocation(input.location);
    if (pkg) {
      const ecoSlug = familySlug(pkg.ecosystem);
      const key = `dep-${ecoSlug}-${familySlug(pkg.package)}-${familySlug(pkg.version)}`;
      const title = `Bağımlılık açığı — ${pkg.package} ${pkg.version} (${pkg.ecosystem})`;
      return { key, title };
    }
  }

  // 2) authorized active test: check class from the rule id, never a single CWE
  if (origin === 'active') {
    const checkClass = activeCheckClassFromRule(ruleId);
    if (checkClass) {
      return activeCheckClassFamily(checkClass);
    }
  }

  // 3) secret origin or CWE-798
  if (origin === 'secret' || cweId === 'CWE-798') {
    return { key: 'cwe-798', title: 'Gömülü sırlar (CWE-798)' };
  }

  // 4) known code CWE map
  if (cweId) {
    const known = KNOWN_CWE_TITLES[cweId];
    if (known) return { key: `cwe-${cweNumber(cweId)}`, title: known };
  }

  // 5) CWE with a title
  if (cweId && input.cwe_title && input.cwe_title.trim() !== '') {
    return { key: `cwe-${cweNumber(cweId)}`, title: `${input.cwe_title.trim()} (${cweId})` };
  }

  // 6) rule only
  if (ruleId) {
    return { key: `rule-${familySlug(ruleId)}`, title: ruleId };
  }

  // 7) fallback by origin (secret already resolved to cwe-798 above)
  if (origin === 'code') return { key: 'origin-code', title: 'Diğer kod bulguları' };
  return { key: `origin-${familySlug(origin)}`, title: 'Diğer bulgular' };
}

/* ------------------------------------------------------------------ */
/* Group severity / status summaries (E-17 copy dictionary §3.4)       */
/* ------------------------------------------------------------------ */

export type SeverityCounts = Record<Severity, number>;

export interface GroupSummaryInput {
  highestSeverity: Severity | null;
  severityCounts: SeverityCounts;
  statusCounts: Record<string, number> | null;
}

/** "Orta 2 · Düşük 4" — non-zero severities only, fixed order. */
export function formatSeverityDistribution(counts: SeverityCounts): string {
  return SEVERITY_ORDER.filter((severity) => counts[severity] > 0)
    .map((severity) => `${SEVERITY_LABELS[severity]} ${counts[severity]}`)
    .join(' · ');
}

/** "açık 6 · dokunulmadı (kullanıcı kararı) 1 · doğrulandı 2" — non-zero statuses only, fixed order. */
export function formatStatusDistribution(counts: Record<string, number> | null): string {
  if (!counts) return '';
  return FINDING_STATUS_ORDER.filter((status) => (counts[status] ?? 0) > 0)
    .map((status) => `${FINDING_STATUS_LABELS[status]} ${counts[status]}`)
    .join(' · ');
}

/** True when at least one finding is not `open` (E-17 shows the status summary then). */
export function hasNonOpenStatus(counts: Record<string, number> | null): boolean {
  if (!counts) return false;
  const open = counts.open ?? 0;
  const total = FINDING_STATUS_ORDER.reduce((sum, status) => sum + (counts[status] ?? 0), 0);
  return total > open;
}

/** "N bulgu" (also "1 bulgu"). */
export function findingCountLabel(count: number): string {
  return `${count} bulgu`;
}

/** "En yüksek: Orta" label fragment. */
export function highestSeverityLabel(highest: Severity | null): string | null {
  return highest ? `En yüksek: ${SEVERITY_LABELS[highest]}` : null;
}
