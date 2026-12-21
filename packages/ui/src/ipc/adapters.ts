/**
 * Explicit UI adapter layer: turns the BE wire payloads (src/generated types)
 * into the view models the screens consume and derives UI-only facts that are
 * not part of the core contract (update-channel label, last completed scan,
 * offline flag, consent subject label, module card copy, scan summary view,
 * client-side finding pagination).
 *
 * Both MockTransport and TauriTransport return identical BE-shaped payloads;
 * every transformation lives here (or in src/domain/*) so screens never parse
 * raw wire shapes.
 */
import type {
  AppBootstrap,
  Consent,
  FindingListItem,
  FindingsCounts,
  FindingsListParams,
  FindingsListResult,
  KbStatus,
  ScanListResult,
  ScanSummary,
  SettingsGetResult,
  Workspace,
  WorkspaceDetection,
  WorkspaceKind,
  Origin,
  Severity,
} from './contract';
import { PRIVACY_TEXT_ID, PRIVACY_TEXT_VERSION } from './contract';
import { IpcClientError } from './client';
import { userMessageForError, type ErrorLike } from './errors';
import { compareText } from '../domain/findings';
import {
  FINDING_STATUS_LABELS,
  FINDING_STATUS_ORDER,
  ORIGIN_LABELS,
  ORIGIN_ORDER,
  SEVERITY_LABELS,
  SEVERITY_ORDER,
  type ModuleCard,
} from '../domain/labels';
import { formatDate, formatDateTime, formatDuration } from '../domain/format';
import {
  deriveModuleCards,
  describeLanguage,
  describeUnsupportedFiles,
  detectionWarnings,
  isNotAProjectRoot,
  isSupportedProject,
  projectTypeLabel,
} from '../domain/modules';

/* ------------------------------------------------------------------ */
/* Errors                                                              */
/* ------------------------------------------------------------------ */

function toErrorLike(error: unknown): ErrorLike {
  if (error instanceof IpcClientError) return error;
  if (typeof error === 'object' && error !== null && typeof (error as { code?: unknown }).code === 'string') {
    return error as ErrorLike;
  }
  return { code: 'INTERNAL_ERROR' };
}

/** Maps any thrown value to the fixed Turkish user message (never the English diagnostic). */
export function errorMessage(error: unknown): string {
  return userMessageForError(toErrorLike(error));
}

export function errorCode(error: unknown): string {
  return toErrorLike(error).code;
}

/** E-01 fixed copy when the consent record cannot be written (UX §8.5). */
export const CONSENT_SAVE_FAILED_MESSAGE =
  'Onayınız kaydedilemedi; bu yüzden devam edilemiyor. Disk alanını veya klasör izinlerini kontrol edip yeniden deneyin.';

export function consentSaveErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  if (like.code === 'DB_WRITE_FAILED' || like.code === 'DB_ERROR') return CONSENT_SAVE_FAILED_MESSAGE;
  return userMessageForError(like);
}

/* ------------------------------------------------------------------ */
/* Shell data (bootstrap + settings + scans)                           */
/* ------------------------------------------------------------------ */

/**
 * Local user label recorded as `consents.subject_label`. The BE contract has
 * no command that exposes the OS user name, so the UI sends the generic
 * "yerel kullanıcı" label (UX E-06: "Kabul eden: … (yerel kullanıcı)").
 */
export const PRIVACY_SUBJECT_LABEL = 'yerel kullanıcı';

export interface AppView {
  version: string;
  channelLabel: string;
  contractVersion: number;
  dbSchema: number;
  platform: string;
}

/** 'stable' -> 'kararlı', 'beta' -> 'beta' (BE settings `update_channel`). */
export function channelLabel(updateChannel: unknown): string {
  if (updateChannel === 'stable') return 'kararlı';
  if (updateChannel === 'beta') return 'beta';
  if (typeof updateChannel === 'string' && updateChannel.trim().length > 0) return updateChannel;
  return 'kararlı';
}

export interface ShellData {
  bootstrap: AppBootstrap;
  app: AppView;
  consentRequired: boolean;
  privacyConsent: Consent | null;
  privacyText: { textId: string; textVersion: string };
  activeWorkspace: Workspace | null;
  scans: ScanSummary[];
  /** Most recent completed scan (derived from `scan.list`, newest first). */
  lastScan: ScanSummary | null;
  kb: KbStatus;
  ai: AppBootstrap['ai'];
  d: AppBootstrap['d'];
  settings: Record<string, unknown>;
  telemetryEnabled: boolean;
}

/** Newest completed scan in a `scan.list` result (BE lists all statuses newest first). */
export function findLastCompletedScan(scans: readonly ScanSummary[]): ScanSummary | null {
  return scans.find((scan) => scan.status === 'completed') ?? null;
}

export function buildShellData(
  bootstrap: AppBootstrap,
  settings: SettingsGetResult,
  scans: ScanListResult | null,
): ShellData {
  const values = settings.values ?? {};
  const list = scans?.items ?? [];
  return {
    bootstrap,
    app: {
      version: bootstrap.app.app_version,
      channelLabel: channelLabel(values.update_channel),
      contractVersion: bootstrap.app.contract_version,
      dbSchema: bootstrap.app.db_schema,
      platform: bootstrap.app.platform,
    },
    consentRequired: bootstrap.consent_required,
    privacyConsent: bootstrap.privacy_consent,
    privacyText: {
      textId: bootstrap.privacy_text_id || PRIVACY_TEXT_ID,
      textVersion: bootstrap.privacy_text_version || PRIVACY_TEXT_VERSION,
    },
    activeWorkspace: bootstrap.active_workspace,
    scans: list,
    lastScan: findLastCompletedScan(list),
    kb: bootstrap.kb,
    ai: bootstrap.ai,
    d: bootstrap.d,
    settings: values,
    telemetryEnabled: values.telemetry_enabled === true,
  };
}

/* ------------------------------------------------------------------ */
/* Consents (E-01, E-06)                                               */
/* ------------------------------------------------------------------ */

export function isActivePrivacyConsent(consent: Consent | null | undefined): consent is Consent {
  return (
    !!consent &&
    consent.kind === 'privacy_onboarding' &&
    consent.granted &&
    consent.revoked_at === null
  );
}

/** Latest granted, non-revoked privacy onboarding consent from `consents.list`. */
export function findActivePrivacyConsent(items: readonly Consent[]): Consent | null {
  let latest: Consent | null = null;
  for (const item of items) {
    if (!isActivePrivacyConsent(item)) continue;
    if (latest === null || item.granted_at > latest.granted_at) latest = item;
  }
  return latest;
}

/** "Kabul eden: …" value: adds "(yerel kullanıcı)" to a real name, keeps the generic label as is. */
export function formatConsentSubject(subjectLabel: string): string {
  const label = subjectLabel.trim();
  if (label.length === 0) return PRIVACY_SUBJECT_LABEL;
  return label === PRIVACY_SUBJECT_LABEL ? label : `${label} (yerel kullanıcı)`;
}

/* ------------------------------------------------------------------ */
/* Knowledge base (E-14, E-16)                                         */
/* ------------------------------------------------------------------ */

export interface RulePackVersion {
  packId: string;
  label: string;
  version: string;
}

export function rulePackLabel(packId: string): string {
  if (packId === 'dotnet_csharp') return '.NET';
  if (packId === 'angular_ts') return 'Angular';
  return packId;
}

function rulePackOrder(packId: string): number {
  if (packId === 'dotnet_csharp') return 0;
  if (packId === 'angular_ts') return 1;
  return 2;
}

function compareRulePackIds(a: string, b: string): number {
  return rulePackOrder(a) - rulePackOrder(b) || compareText(a, b);
}

/** Active rule packs in fixed display order: .NET first, then Angular, then others by pack id. */
export function rulePackViews(kb: KbStatus): RulePackVersion[] {
  return [...kb.rule_packs]
    .sort((a, b) => compareRulePackIds(a.pack_id, b.pack_id))
    .map((pack) => ({ packId: pack.pack_id, label: rulePackLabel(pack.pack_id), version: pack.version }));
}

/** "Kural paketi .NET 2026.12.1, Angular 2026.12.1" */
export function rulePackLine(rulePacks: readonly RulePackVersion[]): string {
  return rulePacks.length > 0
    ? `Kural paketi ${rulePacks.map((p) => `${p.label} ${p.version}`).join(', ')}`
    : 'Kural paketi yok';
}

/** "Bilgi tabanı 2026.12.21 • 21.12.2026 • Kaynak: OSV/GHSA …" */
export function kbCardLine(kb: KbStatus): string {
  return `Bilgi tabanı ${kb.active_version} • ${formatDate(kb.built_at)} • Kaynak: ${kb.source_label}`;
}

/* ------------------------------------------------------------------ */
/* Detection view (E-02, E-03)                                         */
/* ------------------------------------------------------------------ */

export interface DetectionLanguageLine {
  language: 'dotnet' | 'angular';
  label: string;
  text: string;
}

export interface DetectionView {
  path: string;
  name: string;
  kind: WorkspaceKind;
  supported: boolean;
  notAProjectRoot: boolean;
  projectTypeLabel: string;
  languageLines: DetectionLanguageLine[];
  unsupportedLines: string[];
  /** Detected build signals (relative paths) shown on the E-02 selected card. */
  signals: string[];
  warnings: string[];
  modules: ModuleCard[];
  isGitRepo: boolean;
  gitRemoteUrl: string | null;
  gitRemoteProvider: string | null;
}

export function toDetectionView(detection: WorkspaceDetection): DetectionView {
  const languageLines: DetectionLanguageLine[] = [];
  const dotnetText = describeLanguage(detection, 'dotnet');
  if (dotnetText) languageLines.push({ language: 'dotnet', label: '.NET/C#', text: dotnetText });
  const angularText = describeLanguage(detection, 'angular');
  if (angularText) languageLines.push({ language: 'angular', label: 'Angular/TypeScript', text: angularText });

  return {
    path: detection.path,
    name: detection.name,
    kind: detection.kind,
    supported: isSupportedProject(detection),
    notAProjectRoot: isNotAProjectRoot(detection),
    projectTypeLabel: projectTypeLabel(detection),
    languageLines,
    unsupportedLines: describeUnsupportedFiles(detection),
    signals: [...detection.signals],
    warnings: detectionWarnings(detection),
    modules: deriveModuleCards(detection),
    isGitRepo: detection.is_git_repo,
    gitRemoteUrl: detection.git_remote_url,
    gitRemoteProvider: detection.git_remote_provider,
  };
}

/* ------------------------------------------------------------------ */
/* Scan summary view + fixed copy (E-14..E-16)                         */
/* ------------------------------------------------------------------ */

export interface SkippedFileView {
  path: string;
  reason: string;
  reasonLabel: string;
}

export interface ScanSummaryView {
  scanId: string;
  sessionId: string;
  workspaceId: string;
  kind: ScanSummary['kind'];
  status: ScanSummary['status'];
  startedAt: string;
  finishedAt: string | null;
  durationMs: number | null;
  filesScanned: number;
  filesTotal: number;
  unsupportedFiles: number;
  filesSkipped: SkippedFileView[];
  kbVersion: string;
  kbBuiltAt: string | null;
  kbSourceLabel: string | null;
  rulePacks: RulePackVersion[];
  languages: Array<'dotnet' | 'angular'>;
  byClass: Record<Origin, number>;
  bySeverity: Record<Severity, number>;
  findingsTotal: number;
  errorCode: string | null;
}

export function skippedReasonLabel(reason: string): string {
  if (reason === 'unsupported') return 'desteklenmiyor';
  if (reason === 'unreadable' || reason === 'permission_denied' || reason === 'not_found') {
    return 'okunamadı';
  }
  return 'atlandı';
}

/** Languages to show in the scope line, derived from the workspace kind. */
export function languagesForWorkspace(workspace: Workspace | null | undefined): Array<'dotnet' | 'angular'> {
  switch (workspace?.kind) {
    case 'dotnet_angular':
      return ['dotnet', 'angular'];
    case 'dotnet':
      return ['dotnet'];
    case 'angular':
      return ['angular'];
    default:
      return [];
  }
}

export function toScanSummaryView(
  summary: ScanSummary,
  ctx: { kb?: KbStatus | null; workspace?: Workspace | null } = {},
): ScanSummaryView {
  const byClass = {} as Record<Origin, number>;
  for (const origin of ORIGIN_ORDER) byClass[origin] = summary.by_class[origin] ?? 0;
  const bySeverity = {} as Record<Severity, number>;
  for (const severity of SEVERITY_ORDER) bySeverity[severity] = summary.by_severity[severity] ?? 0;

  const kbMatches = !!ctx.kb && ctx.kb.active_version === summary.kb_snapshot_version;
  const rulePacks: RulePackVersion[] = Object.entries(summary.rule_pack_versions)
    .filter((entry): entry is [string, string] => typeof entry[1] === 'string')
    .sort((a, b) => compareRulePackIds(a[0], b[0]))
    .map(([packId, version]) => ({ packId, label: rulePackLabel(packId), version }));

  return {
    scanId: summary.scan_id,
    sessionId: summary.session_id,
    workspaceId: summary.workspace_id,
    kind: summary.kind,
    status: summary.status,
    startedAt: summary.started_at,
    finishedAt: summary.finished_at,
    durationMs: summary.duration_ms,
    filesScanned: summary.files_scanned ?? 0,
    filesTotal: summary.files_total ?? 0,
    unsupportedFiles: summary.unsupported_files,
    filesSkipped: summary.files_skipped.map((file) => ({
      path: file.path,
      reason: file.reason,
      reasonLabel: skippedReasonLabel(file.reason),
    })),
    kbVersion: summary.kb_snapshot_version,
    kbBuiltAt: kbMatches && ctx.kb ? ctx.kb.built_at : null,
    kbSourceLabel: kbMatches && ctx.kb ? ctx.kb.source_label : null,
    rulePacks,
    languages: languagesForWorkspace(ctx.workspace),
    byClass,
    bySeverity,
    findingsTotal: summary.findings_total,
    errorCode: summary.error_code,
  };
}

/**
 * Zero-finding wording (K8): never "temiz" or "güvenli".
 * "Bulgu bulunamadı — 312 dosya tarandı. Desteklenmeyen 3 dosya taranmadı."
 */
export function formatZeroFindings(view: Pick<ScanSummaryView, 'filesScanned' | 'unsupportedFiles'>): string {
  const base = `Bulgu bulunamadı — ${view.filesScanned} dosya tarandı.`;
  return view.unsupportedFiles > 0 ? `${base} Desteklenmeyen ${view.unsupportedFiles} dosya taranmadı.` : base;
}

/** "Kritik 1, Yüksek 2, Orta 2, Düşük 1" (non-zero severities in rank order). */
export function formatSeverityBreakdown(bySeverity: Record<Severity, number>): string {
  return SEVERITY_ORDER.filter((severity) => bySeverity[severity] > 0)
    .map((severity) => `${SEVERITY_LABELS[severity]} ${bySeverity[severity]}`)
    .join(', ');
}

/** "Kod zafiyeti 3", "Gömülü sır 1", "Zafiyetli bağımlılık 2" */
export function formatClassCounts(byClass: Record<Origin, number>): string[] {
  return (['code', 'secret', 'dependency', 'active'] as const)
    .filter((origin) => origin !== 'active' || byClass[origin] > 0)
    .map((origin) => `${ORIGIN_LABELS[origin]} ${byClass[origin]}`);
}

/** "Kapsam: .NET/C# ✓, Angular/TypeScript ✓, desteklenmeyen 3 dosya" */
export function formatScopeLine(view: Pick<ScanSummaryView, 'languages' | 'unsupportedFiles'>): string {
  const parts: string[] = view.languages.map((language) =>
    language === 'dotnet' ? '.NET/C# ✓' : 'Angular/TypeScript ✓',
  );
  if (view.unsupportedFiles > 0) parts.push(`desteklenmeyen ${view.unsupportedFiles} dosya`);
  return parts.length > 0 ? `Kapsam: ${parts.join(', ')}` : 'Kapsam: desteklenen dil yok';
}

export function formatScanHeadline(view: ScanSummaryView): string {
  return `Tarama tamamlandı • ${view.filesScanned} dosya • ${formatDuration(view.durationMs)} • Bulgu ${view.findingsTotal} (${formatSeverityBreakdown(view.bySeverity)})`;
}

/** E-14 last-scan card line: "21.12.2026 14:05 • 6 bulgu • 1 dk 12 sn" */
export function formatLastScanLine(
  summary: Pick<ScanSummary, 'started_at' | 'findings_total' | 'duration_ms'>,
): string {
  return `${formatDateTime(summary.started_at)} • ${summary.findings_total} bulgu • ${formatDuration(summary.duration_ms)}`;
}

/* ------------------------------------------------------------------ */
/* Finding counts (E-05, E-17)                                         */
/* ------------------------------------------------------------------ */

export function countOf(map: Record<string, number | undefined> | undefined, key: string): number {
  return map?.[key] ?? 0;
}

/** E-05 security card: "6 bulgu: 6 açık" (fixed status order, zero statuses omitted). */
export function formatSecurityCounts(counts: FindingsCounts): string {
  if (counts.total === 0) return 'Bulgu bulunamadı';
  const parts = FINDING_STATUS_ORDER.filter((status) => countOf(counts.by_status, status) > 0).map(
    (status) => `${countOf(counts.by_status, status)} ${FINDING_STATUS_LABELS[status]}`,
  );
  return `${counts.total} bulgu: ${parts.join(', ')}`;
}

/* ------------------------------------------------------------------ */
/* Findings pagination (BE limits each page to 200)                    */
/* ------------------------------------------------------------------ */

export const FINDINGS_PAGE_SIZE = 200;

/**
 * Fetches every finding of a session by following BE `next_cursor` pages with
 * the only supported server sort (`severity_rank:desc`). Search, the alternate
 * sorts and the file/package filter are applied client-side afterwards.
 */
export async function fetchAllFindings(
  request: (params: FindingsListParams) => Promise<FindingsListResult>,
  sessionId: string,
  pageSize: number = FINDINGS_PAGE_SIZE,
): Promise<{ items: FindingListItem[]; total: number }> {
  const items: FindingListItem[] = [];
  let cursor: string | undefined;
  let total = 0;
  for (;;) {
    const params: FindingsListParams = {
      session_id: sessionId,
      sort: 'severity_rank:desc',
      limit: pageSize,
      ...(cursor ? { cursor } : {}),
    };
    const page = await request(params);
    items.push(...page.items);
    total = page.total;
    if (!page.next_cursor) break;
    cursor = page.next_cursor;
  }
  return { items, total };
}
