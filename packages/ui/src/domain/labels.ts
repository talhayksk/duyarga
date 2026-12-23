/**
 * The single fixed dictionary for finding status, severity and class labels
 * (UX §8.2 / §8.4, architecture §4.3). Screens must take labels from here;
 * never abbreviate or invent synonyms.
 */
import type {
  DependencyInfo,
  FindingListItem,
  FindingLocation,
  FindingOrigin,
  FindingStatus,
  Severity,
} from '../ipc/contract';
import { formatDate, formatPercent, fixedTr } from './format';

export const FINDING_STATUS_ORDER: readonly FindingStatus[] = [
  'open',
  'untouched_user_decision',
  'risk_accepted',
  'fixed_unverified',
  'verified',
];

export const FINDING_STATUS_LABELS: Record<FindingStatus, string> = {
  open: 'açık',
  untouched_user_decision: 'dokunulmadı (kullanıcı kararı)',
  risk_accepted: 'risk kabul edildi',
  fixed_unverified: 'düzeltildi (doğrulanmadı)',
  verified: 'doğrulandı',
};

export const SEVERITY_ORDER: readonly Severity[] = [
  'critical',
  'high',
  'medium',
  'low',
  'info',
  'unknown',
];

export const SEVERITY_LABELS: Record<Severity, string> = {
  critical: 'Kritik',
  high: 'Yüksek',
  medium: 'Orta',
  low: 'Düşük',
  info: 'Bilgi',
  unknown: 'Bilinmiyor',
};

/** Severity rank used for sorting (architecture §5.4 `severity_rank DESC`). */
export const SEVERITY_RANK: Record<Severity, number> = {
  critical: 5,
  high: 4,
  medium: 3,
  low: 2,
  info: 1,
  unknown: 0,
};

export const ORIGIN_ORDER: readonly FindingOrigin[] = ['code', 'secret', 'dependency', 'active'];

export const ORIGIN_LABELS: Record<FindingOrigin, string> = {
  code: 'Kod zafiyeti',
  secret: 'Gömülü sır',
  dependency: 'Zafiyetli bağımlılık',
  active: 'Aktif test',
};

/** Turkish-aware first-letter capitalisation for chip labels ("açık" -> "Açık"). */
export function capitalizeFirst(text: string): string {
  if (!text) return text;
  return text.charAt(0).toLocaleUpperCase('tr-TR') + text.slice(1);
}

function basename(path: string): string {
  const normalized = path.replace(/\\/g, '/');
  const idx = normalized.lastIndexOf('/');
  return idx >= 0 ? normalized.slice(idx + 1) : normalized;
}

/**
 * Active-test findings carry the tested URL in `location.url` (round 6 additive
 * variant `{url, host}`); code/secret findings carry `file`, dependency
 * findings carry `package`.
 */
export function urlFromLocation(location: FindingLocation): string | null {
  return 'url' in location && typeof location.url === 'string' && location.url !== ''
    ? location.url
    : null;
}

export function isCodeLocation(
  location: FindingLocation,
): location is Extract<FindingLocation, { file: string }> {
  return 'file' in location;
}

/** "OrderImportService.cs:48" | "OrderImportService.cs:10–14" | "Newtonsoft.Json 12.0.3 (NuGet)" | active URL */
export function formatFindingLocation(location: FindingLocation, mode: 'short' | 'full'): string {
  const activeUrl = urlFromLocation(location);
  if (activeUrl !== null) return activeUrl;
  if (isCodeLocation(location)) {
    const file = mode === 'short' ? basename(location.file) : location.file;
    const range =
      location.end_line > location.start_line
        ? `${location.start_line}–${location.end_line}`
        : `${location.start_line}`;
    return `${file}:${range}`;
  }
  const pkg = location as Extract<FindingLocation, { package: string }>;
  return `${pkg.package} ${pkg.version} (${pkg.ecosystem})`;
}

/** Label for the file filter select: basename for files, "pkg version (ecosystem)" for packages. */
export function formatLocationFilterLabel(location: FindingLocation): string {
  const activeUrl = urlFromLocation(location);
  if (activeUrl !== null) return activeUrl;
  if (isCodeLocation(location)) return basename(location.file);
  const pkg = location as Extract<FindingLocation, { package: string }>;
  return `${pkg.package} ${pkg.version} (${pkg.ecosystem})`;
}

/** Short location line shown on finding cards. */
export function formatFindingMeta(finding: FindingListItem): string {
  return formatFindingLocation(finding.location, 'short');
}

/** Known advisory id (CVE first, then GHSA alias, then OSV id) or "bilinmiyor". */
export function formatDependencyAdvisory(dep: DependencyInfo): string {
  return dep.cve_ids[0] ?? dep.aliases[0] ?? (dep.osv_id || null) ?? 'bilinmiyor';
}

/** Exploit intelligence lines; missing information is always written as "bilinmiyor". */
export function formatDependencyExploit(dep: DependencyInfo): { kev: string; epss: string } {
  let kev: string;
  if (dep.kev === true) {
    kev = dep.kev_due_date ? `CISA KEV: Evet (son tarih ${formatDate(dep.kev_due_date)})` : 'CISA KEV: Evet';
  } else if (dep.kev === false) {
    kev = 'CISA KEV: Hayır';
  } else {
    kev = 'CISA KEV: bilinmiyor';
  }
  let epss: string;
  if (dep.epss === null) {
    epss = 'EPSS: bilinmiyor';
  } else if (dep.epss_percentile !== null) {
    epss = `EPSS: ${formatPercent(dep.epss)} (yüzdelik ${fixedTr(dep.epss_percentile, 2)})`;
  } else {
    epss = `EPSS: ${formatPercent(dep.epss)}`;
  }
  return { kev, epss };
}

/**
 * Suggested fixed version: BE `recommended_version` first, then the first
 * `fixed_versions` entry; "(major)" is appended when the major number changes.
 */
export function formatSuggestedVersion(dep: DependencyInfo): string {
  const suggested = dep.recommended_version ?? dep.fixed_versions[0] ?? null;
  if (!suggested) return 'bilinmiyor';
  const installedMajor = dep.installed_version.split('.')[0];
  const suggestedMajor = suggested.split('.')[0];
  return suggestedMajor !== installedMajor ? `${suggested} (major)` : suggested;
}

/* ------------------------------------------------------------------ */
/* Module availability labels (E-03)                                   */
/* ------------------------------------------------------------------ */

export type ModuleId = 'A' | 'B' | 'C' | 'D';

export interface ModuleCard {
  id: ModuleId;
  name: string;
  /** Status line, e.g. "Hazır" or "GitHub bağlı değil — uzak depo: owner/repo". */
  status: string;
  /** Secondary line (e.g. test discovery pending, unsupported reason). */
  detail: string | null;
  /** Visible reason when the module is unavailable; never colour alone. */
  reason: string | null;
  available: boolean;
}

export const MODULE_NAMES: Record<ModuleId, string> = {
  A: 'Güvenlik',
  B: 'Testler',
  C: 'Git/CI',
  D: 'İzleme',
};
