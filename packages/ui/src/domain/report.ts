/**
 * E-12 evidence report fixed copy and format helpers (#10, UX F9 / G4 / K10).
 * The export formats are PDF / HTML / Markdown; the file name stem comes from
 * the core (`ReportContent.suggested_file_name`, e.g.
 * `duyarga-kanit-raporu-2026-12-21-1405-siparisyontetimi`).
 */
import type { ReportFormat, Severity } from '../ipc/contract';
import type { ScanSummary, Workspace } from '../ipc/contract';
import { formatDateTime } from './format';
import { FINDING_STATUS_LABELS, FINDING_STATUS_ORDER, SEVERITY_LABELS, SEVERITY_ORDER } from './labels';

export const REPORT_SCREEN_TITLE = 'Kanıt raporu';
export const REPORT_SELECT_LABEL = 'Oturum';
export const REPORT_FORMAT_LABEL = 'Biçim';
export const REPORT_TARGET_LABEL = 'Kaydetme konumu';
export const REPORT_TOC_LABEL = 'İçindekiler';
export const REPORT_PREVIEW_LABEL = 'Rapor önizlemesi';
export const REPORT_PREVIEW_LOADING = 'Rapor önizlemesi hazırlanıyor…';
export const REPORT_EXPORT_BUTTON = 'Dışa aktar';
export const REPORT_EXPORTING_BUTTON = 'Dışa aktarılıyor…';
export const REPORT_EXPORTING = 'Rapor oluşturuluyor…';
export const REPORT_EMPTY_COPY =
  'Henüz kanıt raporu oluşturacak bir oturum yok. İlk taramayı başlatın; kararlarınız ve doğrulamalarınız otomatik olarak rapora işlenir.';
export const REPORT_TRUST_NOTE =
  'Bu rapor cihazınızda oluşturulur; hiçbir yere otomatik gönderilmez. Sırlar maskelenir; AI anahtarı raporda bulunmaz.';
export const REPORT_GENERATION_FAILED = 'Rapor oluşturulamadı (veri dosyası okunamadı).';
export const REPORT_TARGET_REQUIRED = 'Kaydetme konumu boş olamaz. Bir dosya yolu yazın.';
export const REPORT_OVERWRITE_TITLE = 'Dosya zaten var';
export const REPORT_OVERWRITE_CONFIRM = 'Üzerine yaz';
export const REPORT_OVERWRITE_CANCEL = 'Vazgeç';
export const REPORT_CHANGE_LOCATION = 'Farklı konum seç';
export const REPORT_RETRY = 'Yeniden dene';
export const REPORT_PDF_UNSUPPORTED_NOTE =
  'PDF bu sürümde dışa aktarılamıyor; HTML veya Markdown seçin.';
export const REPORT_FORMAT_UNSUPPORTED_NOTE = (label: string): string =>
  `${label} bu sürümde dışa aktarılamıyor; farklı bir biçim seçin.`;
export const REPORT_SAVE_CANCELLED = 'Kaydetme konumu seçilmedi; rapor dışa aktarılmadı.';
export const REPORT_TARGET_PLACEHOLDER = 'Örn. C:\\Users\\kullanici\\Belgeler\\rapor.pdf';

export function reportSavedMessage(location: string): string {
  return `Rapor kaydedildi: ${location}`;
}

export function reportOverwriteBody(location: string): string {
  return `${location} konumunda aynı adlı bir dosya zaten var. Üzerine yazılsın mı?`;
}

export interface ReportFormatOption {
  id: ReportFormat;
  label: string;
  extension: string;
  filterName: string;
}

/** Display order follows UX F9: PDF / HTML / Markdown. */
export const REPORT_FORMATS: readonly ReportFormatOption[] = [
  { id: 'pdf', label: 'PDF', extension: 'pdf', filterName: 'PDF belgesi' },
  { id: 'html', label: 'HTML', extension: 'html', filterName: 'HTML belgesi' },
  { id: 'markdown', label: 'Markdown', extension: 'md', filterName: 'Markdown belgesi' },
];

export function reportFormatOption(format: ReportFormat): ReportFormatOption {
  return REPORT_FORMATS.find((option) => option.id === format) ?? REPORT_FORMATS[1]!;
}

export function reportFormatLabel(format: ReportFormat): string {
  return reportFormatOption(format).label;
}

export function reportFormatExtension(format: ReportFormat): string {
  return reportFormatOption(format).extension;
}

export function reportFormatFilter(format: ReportFormat): {
  name: string;
  extensions: string[];
} {
  const option = reportFormatOption(format);
  return { name: option.filterName, extensions: [option.extension] };
}

/** `duyarga-kanit-raporu-2026-12-21-1405-siparisyontetimi` + `pdf` -> `….pdf` */
export function suggestedReportFileName(stem: string, format: ReportFormat): string {
  return `${stem}.${reportFormatExtension(format)}`;
}

/** Browser/mock fallback for the save location when no OS save dialog is available. */
export function defaultReportTargetPath(fileName: string): string {
  return `C:\\Users\\kullanici\\Belgeler\\${fileName}`;
}

/** Last path segment for both `/` and `\` separators. */
export function fileNameFromPath(path: string): string {
  const trimmed = path.trim().replace(/[\\/]+$/, '');
  const idx = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
}

const EXTENSION_RE = /\.(pdf|html|md)$/i;

/**
 * Switches the trailing report extension when the format changes. Paths the
 * user typed without a known report extension get the new extension appended.
 */
export function replaceReportExtension(path: string, format: ReportFormat): string {
  const ext = reportFormatExtension(format);
  const trimmed = path.trim();
  if (trimmed === '') return trimmed;
  if (EXTENSION_RE.test(trimmed)) return trimmed.replace(EXTENSION_RE, `.${ext}`);
  return `${trimmed}.${ext}`;
}

const TR_LOWER: Record<string, string> = {
  ç: 'c',
  ğ: 'g',
  ı: 'i',
  İ: 'i',
  ö: 'o',
  ş: 's',
  ü: 'u',
  Ç: 'c',
  Ğ: 'g',
  Ö: 'o',
  Ş: 's',
  Ü: 'u',
};

/** Project folder name -> ASCII slug (`SiparisYonetimi` -> `siparisyontetimi`). */
export function slugifyProjectName(name: string): string {
  let out = '';
  for (const ch of name) {
    out += TR_LOWER[ch] ?? ch;
  }
  return out
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '');
}

/** `YYYY-MM-DD-HHMM` in Europe/Istanbul (fixed UTC+3), used for the suggested file stem. */
export function reportFileTimestamp(date: Date): string {
  const shifted = new Date(date.getTime() + 3 * 60 * 60 * 1000);
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${shifted.getUTCFullYear()}-${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())}-${pad(
    shifted.getUTCHours(),
  )}${pad(shifted.getUTCMinutes())}`;
}

/**
 * BE `ReportContent.suggested_file_name`:
 * `duyarga-kanit-raporu-<YYYY-MM-DD-HHMM>-<proje>`.
 */
export function buildReportFileStem(date: Date, workspaceName: string): string {
  const slug = slugifyProjectName(workspaceName) || 'proje';
  return `duyarga-kanit-raporu-${reportFileTimestamp(date)}-${slug}`;
}

/* -------------------------- E-12 session selector ------------------------- */

export interface ReportSessionOption {
  sessionId: string;
  /** "21.12.2026 14:05 — SiparisYonetimi" */
  label: string;
  hasCompleted: boolean;
  latestStartedAt: string;
}

/**
 * Session list for the E-12 selector, derived from `scan.list`: one option per
 * `session_id` (newest first), labelled with the session's first scan time and
 * the active workspace name when the scan belongs to it.
 */
export function buildReportSessionOptions(
  scans: readonly ScanSummary[],
  activeWorkspace: Workspace | null,
): ReportSessionOption[] {
  const grouped = new Map<
    string,
    { earliest: string; latest: string; hasCompleted: boolean; workspaceId: string }
  >();
  for (const scan of scans) {
    const existing = grouped.get(scan.session_id);
    if (!existing) {
      grouped.set(scan.session_id, {
        earliest: scan.started_at,
        latest: scan.started_at,
        hasCompleted: scan.status === 'completed',
        workspaceId: scan.workspace_id,
      });
      continue;
    }
    if (scan.started_at < existing.earliest) existing.earliest = scan.started_at;
    if (scan.started_at > existing.latest) existing.latest = scan.started_at;
    if (scan.status === 'completed') existing.hasCompleted = true;
  }
  return [...grouped.entries()]
    .map(([sessionId, info]) => {
      const workspaceName =
        activeWorkspace && activeWorkspace.id === info.workspaceId ? activeWorkspace.name : null;
      return {
        sessionId,
        label: `${formatDateTime(info.earliest)} — ${workspaceName ?? 'Çalışma alanı'}`,
        hasCompleted: info.hasCompleted,
        latestStartedAt: info.latest,
      };
    })
    .sort((a, b) => (a.latestStartedAt < b.latestStartedAt ? 1 : a.latestStartedAt > b.latestStartedAt ? -1 : 0));
}

/**
 * Preselects the session from navigation (`?session=<id>`) when it exists,
 * otherwise the session of the latest completed scan, otherwise the newest.
 */
export function pickReportSession(
  requested: string | null,
  scans: readonly ScanSummary[],
  options: readonly ReportSessionOption[],
): string | null {
  if (requested && options.some((option) => option.sessionId === requested)) return requested;
  const latestCompleted = scans.find((scan) => scan.status === 'completed');
  if (latestCompleted && options.some((option) => option.sessionId === latestCompleted.session_id)) {
    return latestCompleted.session_id;
  }
  return options[0]?.sessionId ?? null;
}

/* ------------------------------------------------------------------ */
/* #34 / #39: grouped report preview helpers                           */
/* ------------------------------------------------------------------ */

export interface ReportGroupSummaryInput {
  highestSeverity?: Severity | null;
  severityCounts: Record<Severity, number>;
  statusCounts?: Record<string, number | undefined> | null;
}

/**
 * E-12 group summary line (architecture §14.1 — parity with BE
 * `report::families::group_summary`, verified against
 * `fixtures/finding-families.json`).
 *
 * "En yüksek: Yüksek • Kritik 0 · Yüksek 2 · Orta 1 · Düşük 0 · Bilgi 0 · Bilinmiyor 0 • Durum: 2 açık, 1 doğrulandı"
 * The "En yüksek: … • " prefix is omitted when highestSeverity is null.
 */
export function formatGroupSummary(group: ReportGroupSummaryInput): string {
  const parts: string[] = [];
  if (group.highestSeverity) parts.push(`En yüksek: ${SEVERITY_LABELS[group.highestSeverity]}`);
  parts.push(
    SEVERITY_ORDER.map(
      (severity) => `${SEVERITY_LABELS[severity]} ${group.severityCounts[severity] ?? 0}`,
    ).join(' · '),
  );
  const statusParts = FINDING_STATUS_ORDER.filter(
    (status) => (group.statusCounts?.[status] ?? 0) > 0,
  ).map((status) => `${group.statusCounts?.[status]} ${FINDING_STATUS_LABELS[status]}`);
  if (statusParts.length > 0) parts.push(`Durum: ${statusParts.join(', ')}`);
  return parts.join(' • ');
}

/** E-12 group heading: "<Aile> — N bulgu". */
export function reportGroupHeading(title: string, count: number): string {
  return `${title} — ${count} bulgu`;
}

/** TOC counters: "· N kayıt · N tablo · N grup" (non-zero parts only). */
export function reportTocCounts(section: {
  items: readonly unknown[];
  tables: readonly unknown[];
  groups: readonly unknown[];
}): string {
  const parts: string[] = [];
  if (section.items.length > 0) parts.push(`${section.items.length} kayıt`);
  if (section.tables.length > 0) parts.push(`${section.tables.length} tablo`);
  if (section.groups.length > 0) parts.push(`${section.groups.length} grup`);
  return parts.map((part) => `· ${part}`).join(' ');
}
