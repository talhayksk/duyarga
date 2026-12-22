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

/* ------------------------------------------------------------------ */
/* KB update state, status card + history (E-08, B-12, B-31, #05)     */
/* ------------------------------------------------------------------ */

export const KB_UPDATING_MESSAGE = 'Güncelleniyor… paketler indiriliyor ve doğrulanıyor';
export const KB_OFFLINE_UPDATE_MESSAGE = 'Çevrimdışısınız; güncelleme denenmedi.';
export const KB_SINGLE_DIRECTION_NOTE =
  'Güncelleme yalnızca indirme yönlüdür: bilgi tabanı ve kural paketleri indirilir; kod, bulgular veya kullanıcı verisi dışarı gönderilmez.';
export const KB_RULEPACK_VERIFY_NOTE =
  'Kural paketleri yalnızca doğrulanmış kaynaktan kabul edilir; doğrulanamayan veya bozuk paket reddedilir, son başarılı sürüm korunur.';

/** G2 empty state: only the bundled seed KB is in use. */
export function kbBundledSeedMessage(version: string): string {
  return `Yalnızca gömülü başlangıç sürümü kullanılıyor (${version}). Güncellemek için 'Şimdi güncelle'ye basın.`;
}

/** Bar / status bar / card summary when the last KB update failed. */
export function kbErrorHeadline(version: string): string {
  return `Bilgi tabanı güncellenemedi — son sürüm ${version} kullanılıyor`;
}

export function kbOfflineNote(version: string): string {
  return `Çevrimdışı: son kayıtlı bilgi tabanı (${version}) kullanılacak.`;
}

export function kbLastGoodLine(version: string): string {
  return `Son başarılı sürüm kullanılmaya devam ediyor: ${version}. Tarama ve envanter çalışmaya devam eder.`;
}

export interface KbRulePackLine {
  packId: string;
  label: string;
  version: string;
  ruleCount: number;
}

/** Active rule packs in fixed display order (.NET then Angular) with rule counts. */
export function kbRulePackList(kb: KbStatus): KbRulePackLine[] {
  return kbRulePackViewsWithCounts(kb).map((pack) => ({
    packId: pack.pack_id,
    label: rulePackLabel(pack.pack_id),
    version: pack.version,
    ruleCount: pack.rule_count,
  }));
}

function kbRulePackViewsWithCounts(kb: KbStatus): KbStatus['rule_packs'] {
  return [...kb.rule_packs].sort((a, b) => compareRulePackIds(a.pack_id, b.pack_id));
}

/** ".NET 2026.12.2 (14 kural)" */
export function kbRulePackListLine(pack: KbRulePackLine): string {
  return `${pack.label} ${pack.version} (${pack.ruleCount} kural)`;
}

/** Runtime KB update phase tracked in the UI store (fed by events and update results). */
export type KbRuntimePhase = 'idle' | 'updating' | 'failed' | 'offline';

export interface KbRuntimeSnapshot {
  phase: KbRuntimePhase;
  errorCode: string | null;
}

export type KbCardState = 'ok' | 'bundled_seed' | 'updating' | 'error' | 'offline';

export interface KbCardModel {
  state: KbCardState;
  version: string;
  builtAt: string;
  sourceLabel: string;
  bundledSeed: boolean;
  errorCode: string | null;
  errorMessage: string | null;
  /** "Bilgi tabanı v • date • Kaynak: …" */
  versionLine: string;
  rulePacks: RulePackVersion[];
  /** "Kural paketi .NET 2026.12.2, Angular 2026.12.2" */
  rulePackLine: string;
  rulePackList: KbRulePackLine[];
  /** State-specific headline (B-31). */
  headline: string;
}

/**
 * B-31 KB status card state machine.
 * Priority: updating > error > offline > bundled seed only > up to date.
 */
export function buildKbCardModel(
  kb: KbStatus,
  runtime: KbRuntimeSnapshot,
  offline: boolean,
): KbCardModel {
  const version = kb.active_version;
  const state: KbCardState =
    runtime.phase === 'updating'
      ? 'updating'
      : runtime.phase === 'failed'
        ? 'error'
        : runtime.phase === 'offline' || offline
          ? 'offline'
          : kb.origin === 'bundled_seed'
            ? 'bundled_seed'
            : 'ok';

  const errorCode =
    state === 'error' || (state === 'offline' && runtime.errorCode !== null) ? runtime.errorCode : null;
  const errorMessage =
    errorCode !== null && errorCode !== 'OFFLINE' ? userMessageForError({ code: errorCode }) : null;

  const headline =
    state === 'updating'
      ? KB_UPDATING_MESSAGE
      : state === 'error'
        ? kbErrorHeadline(version)
        : state === 'offline'
          ? kbOfflineNote(version)
          : state === 'bundled_seed'
            ? kbBundledSeedMessage(version)
            : 'Güncel';

  const rulePacks = rulePackViews(kb);
  const versionLine = kbCardLine(kb);
  return {
    state,
    version,
    builtAt: kb.built_at,
    sourceLabel: kb.source_label,
    bundledSeed: kb.origin === 'bundled_seed',
    errorCode,
    errorMessage,
    versionLine,
    rulePacks,
    rulePackLine: rulePackLine(rulePacks),
    rulePackList: kbRulePackList(kb),
    headline,
  };
}

/* ---------------------- KB update wire adapters --------------------- */

function readString(value: unknown): string | null {
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function readNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function readBool(value: unknown): boolean | null {
  return typeof value === 'boolean' ? value : null;
}

export interface KbUpdateRunView {
  id: string;
  kind: string;
  trigger: string;
  startedAt: string;
  finishedAt: string | null;
  status: string;
  fromVersion: string | null;
  toVersion: string | null;
  source: string | null;
  bytesIn: number;
  errorCode: string | null;
}

/** One `update_runs` row (history list). Lenient to snake_case / camelCase and missing optionals. */
export function toKbUpdateRunView(raw: unknown, index = 0): KbUpdateRunView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const startedAt = readString(r.started_at) ?? readString(r.startedAt);
  const status = readString(r.status);
  if (startedAt === null && status === null) return null;
  return {
    id: readString(r.id) ?? `kb-run-${index}`,
    kind: readString(r.kind) ?? 'kb',
    trigger: readString(r.trigger) ?? 'manual',
    startedAt: startedAt ?? '',
    finishedAt: readString(r.finished_at) ?? readString(r.finishedAt),
    status: status ?? '',
    fromVersion: readString(r.from_version) ?? readString(r.fromVersion),
    toVersion: readString(r.to_version) ?? readString(r.toVersion),
    source: readString(r.source),
    bytesIn: readNumber(r.bytes_in) ?? readNumber(r.bytesIn) ?? 0,
    errorCode: readString(r.error_code) ?? readString(r.errorCode),
  };
}

/** Accepts `{items: [...]}` (BE list wrapper) or a bare array. */
export function toKbHistoryView(result: unknown): KbUpdateRunView[] {
  const list = Array.isArray(result)
    ? result
    : typeof result === 'object' && result !== null && Array.isArray((result as { items?: unknown }).items)
      ? ((result as { items: unknown[] }).items)
      : [];
  return list
    .map((raw, index) => toKbUpdateRunView(raw, index))
    .filter((run): run is KbUpdateRunView => run !== null);
}

/** Fixed Turkish labels for `update_runs.status`. */
export function kbUpdateRunStatusLabel(status: string): string {
  switch (status) {
    case 'succeeded':
      return 'başarılı';
    case 'failed':
      return 'başarısız';
    case 'no_update':
      return 'güncelleme yok';
    case 'offline':
      return 'çevrimdışı';
    case 'running':
      return 'sürüyor';
    default:
      return status;
  }
}

/** Fixed Turkish labels for `update_runs.kind`. */
export function kbUpdateRunKindLabel(kind: string): string {
  switch (kind) {
    case 'kb':
      return 'Bilgi tabanı';
    case 'rule_pack':
      return 'Kural paketi';
    case 'version_metadata':
      return 'Denetim';
    case 'app':
      return 'Uygulama';
    default:
      return kind;
  }
}

/**
 * Human-readable from/to version for a history row. `rule_pack` rows carry the
 * BE `pack_versions_label` (`angular_ts=2026.12.2,dotnet_csharp=2026.12.2`);
 * displayed as ".NET 2026.12.2, Angular 2026.12.2" in the fixed pack order.
 */
export function kbRunVersionLabel(kind: string, value: string | null): string {
  if (value === null || value.length === 0) return '—';
  if (kind !== 'rule_pack') return value;
  const parts = value
    .split(',')
    .map((part) => part.trim())
    .filter((part) => part.length > 0)
    .map((part) => {
      const eq = part.indexOf('=');
      if (eq <= 0) return { id: part, text: part };
      const id = part.slice(0, eq);
      return { id, text: `${rulePackLabel(id)} ${part.slice(eq + 1)}` };
    })
    .sort((a, b) => compareRulePackIds(a.id, b.id));
  return parts.map((part) => part.text).join(', ');
}

export type KbUpdateOutcomeStatus = 'succeeded' | 'no_update' | 'failed' | 'offline';

export interface KbUpdateOutcome {
  status: KbUpdateOutcomeStatus;
  activeVersion: string | null;
  previousVersion: string | null;
  errorCode: string | null;
}

/**
 * Interprets the result of `kb.updateNow` (BE `KbUpdateResult`:
 * `{updated, kb_updated, rules_updated, previous_version, status: KbStatus}`).
 * Failures are returned as an error envelope (handled by the caller's catch);
 * older/simpler `{status: 'succeeded' | ...}` shapes are still accepted.
 */
export function toKbUpdateOutcome(result: unknown, fallbackVersion: string | null): KbUpdateOutcome {
  const r = typeof result === 'object' && result !== null ? (result as Record<string, unknown>) : {};
  const nested =
    typeof r.status === 'object' && r.status !== null ? (r.status as Record<string, unknown>) : null;
  const errorCode =
    readString(r.error_code) ??
    readString(r.errorCode) ??
    (nested ? readString(nested.last_error_code) : null);
  const rawStatus = readString(r.status) ?? readString(r.state);
  const nestedState = nested ? readString(nested.state) : null;
  const updatedFlag =
    typeof r.updated === 'boolean'
      ? r.updated
      : typeof r.kb_updated === 'boolean' || Array.isArray(r.rules_updated)
        ? r.kb_updated === true || (Array.isArray(r.rules_updated) && r.rules_updated.length > 0)
        : null;

  let status: KbUpdateOutcomeStatus;
  if (rawStatus === 'succeeded' || rawStatus === 'no_update' || rawStatus === 'offline') {
    status = rawStatus;
  } else if (rawStatus === 'failed') {
    status = errorCode === 'OFFLINE' ? 'offline' : 'failed';
  } else if (nestedState === 'offline' || nestedState === 'error') {
    status = nestedState === 'offline' ? 'offline' : 'failed';
  } else if (errorCode !== null) {
    status = errorCode === 'OFFLINE' ? 'offline' : 'failed';
  } else if (updatedFlag !== null) {
    status = updatedFlag ? 'succeeded' : 'no_update';
  } else {
    status = 'succeeded';
  }
  if (status === 'succeeded' && errorCode !== null) {
    status = errorCode === 'OFFLINE' ? 'offline' : 'failed';
  }
  return {
    status,
    activeVersion:
      (nested ? readString(nested.active_version) : null) ??
      readString(r.active_version) ??
      readString(r.to_version) ??
      readString(r.kb_version) ??
      readString(r.version) ??
      fallbackVersion,
    previousVersion:
      readString(r.previous_version) ?? readString(r.from_version) ?? fallbackVersion,
    errorCode,
  };
}

export interface KbCheckOutcome {
  updateAvailable: boolean;
  kbUpdateAvailable: boolean;
  rulesUpdateAvailable: boolean;
  latestVersion: string | null;
  activeVersion: string;
  errorCode: string | null;
}

/**
 * Interprets the result of `kb.checkNow` (BE `KbCheckResult`:
 * `{checked_at, active_version, available_version, kb_update_available,
 * rules_update_available, newer_rule_packs}`).
 */
export function toKbCheckOutcome(result: unknown, currentVersion: string): KbCheckOutcome {
  const r = typeof result === 'object' && result !== null ? (result as Record<string, unknown>) : {};
  const activeVersion =
    readString(r.active_version) ?? readString(r.current_version) ?? currentVersion;
  const latestVersion =
    readString(r.available_version) ?? readString(r.latest_version) ?? readString(r.to_version);
  const errorCode = readString(r.error_code);
  const flag = readBool(r.update_available) ?? readBool(r.available) ?? readBool(r.has_update);
  const kbUpdateAvailable =
    errorCode !== null
      ? false
      : (readBool(r.kb_update_available) ??
        flag ??
        (latestVersion !== null && latestVersion !== activeVersion));
  const rulesUpdateAvailable = errorCode !== null ? false : (readBool(r.rules_update_available) ?? false);
  return {
    updateAvailable: kbUpdateAvailable || rulesUpdateAvailable,
    kbUpdateAvailable,
    rulesUpdateAvailable,
    latestVersion,
    activeVersion,
    errorCode,
  };
}

export interface KbUpdatedEventView {
  state: string;
  activeVersion: string | null;
  errorCode: string | null;
}

/** `evt.kb.updated {state, active_version, error_code?}` (architecture §5.2). */
export function toKbUpdatedEvent(payload: unknown): KbUpdatedEventView | null {
  if (typeof payload !== 'object' || payload === null) return null;
  const r = payload as Record<string, unknown>;
  const state = readString(r.state);
  if (state === null) return null;
  return {
    state,
    activeVersion: readString(r.active_version) ?? readString(r.activeVersion),
    errorCode: readString(r.error_code) ?? readString(r.errorCode),
  };
}

export type KbEventPhase = 'updating' | 'ok' | 'failed' | 'offline';

/** Maps `evt.kb.updated.state` to the UI runtime phase. */
export function kbEventPhase(state: string): KbEventPhase {
  const s = state.toLowerCase();
  if (s === 'failed' || s === 'error') return 'failed';
  if (s === 'offline') return 'offline';
  if (
    s === 'updating' ||
    s === 'running' ||
    s === 'downloading' ||
    s === 'checking' ||
    s === 'staging' ||
    s === 'verifying' ||
    s === 'started'
  ) {
    return 'updating';
  }
  return 'ok';
}

export interface KbLastSuccessLine {
  time: string;
  origin: 'bundled' | 'downloaded';
  text: string;
}

/**
 * "Son başarılı güncelleme" line for E-08: BE `KbStatus.last_success_at`
 * (time of the last successful update or seed activation), falling back to
 * `built_at` when the runtime state was never recorded.
 */
export function kbLastSuccessLine(kb: KbStatus): KbLastSuccessLine {
  const time = formatDateTime(kb.last_success_at ?? kb.built_at);
  const origin: KbLastSuccessLine['origin'] = kb.origin === 'bundled_seed' ? 'bundled' : 'downloaded';
  const label = origin === 'bundled' ? 'gömülü başlangıç' : 'indirilen anlık görüntü';
  return { time, origin, text: `Son başarılı güncelleme: ${time} (${label})` };
}
