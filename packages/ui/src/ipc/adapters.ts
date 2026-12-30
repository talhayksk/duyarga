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
  ActiveEvidence,
  ActiveRun,
  ActiveRunDetail,
  AppBootstrap,
  AiConnectionKind,
  CliAgentId,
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
  TestEndpointSelection,
  TestFlowSelection,
  TestFramework,
  TestGenerationTarget,
  TestGenerateSelection,
  TestModuleSelection,
  TestOutcome,
  TestRunStatus,
  CiStatus,
  CiSummary,
  GitChange,
  GitRemote,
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
import { formatDate, formatDateTime, formatDuration, fixedTr } from '../domain/format';
import {
  AI_CONNECT_ERROR_401,
  AI_CONNECT_ERROR_OFFLINE,
  AI_CONNECT_ERROR_TIMEOUT,
  AI_CONNECT_INVALID_PARAMS_ERROR,
  AI_CONNECT_UNEXPECTED_ERROR,
  OWN_EDITOR_UNCHANGED_ERROR,
  aiConnectCliFailedError,
  aiConnectCliNotFoundError,
  aiConnectLocalUnavailableError,
  aiConnectModelNotFoundError,
  aiConnectedLine,
  cliAgentFromLabel,
  decisionOptionLabel,
  decisionOutcomeLabel,
} from '../domain/decisions';
import {
  deriveModuleCards,
  describeLanguage,
  describeUnsupportedFiles,
  detectionWarnings,
  isNotAProjectRoot,
  isSupportedProject,
  projectTypeLabel,
} from '../domain/modules';

import type { DiffLineKind, FixState, RescanOutcome } from './contract';
import type { ReportFormat } from './contract';
import {
  REPORT_GENERATION_FAILED,
  reportFormatExtension,
  reportFormatLabel,
  REPORT_FORMATS,
} from '../domain/report';
import {
  ACTIVE_PREPARE_CONTEXT_CHANGED,
  ACTIVE_PREPARE_OFFLINE,
  activeCheckClassLabel,
  activeRunTitle,
  activeStopReasonLabel,
  toActiveEvidenceView,
  type ActiveEvidenceView,
} from '../domain/activeTest';
import {
  TESTS_BUILD_FAILED_GENERIC,
  TESTS_FILTER_ALL,
  TESTS_FILTER_FAILED,
  TESTS_FILTER_SKIPPED,
  TESTS_RUN_FAILED_GENERIC,
  TESTS_UNSUPPORTED_RUNNER,
  TESTS_UNSUPPORTED_PROJECT,
  TESTS_E2E_UNSUPPORTED,
  TEST_FRAMEWORK_ORDER,
  isImageDataUrl,
  sortTestResults,
  testCancelledMessage,
  testCrashedMessage,
  type TestDiscoveryView,
  type TestProjectView,
  type TestResultFilter,
  type TestResultView,
  type TestRunView,
} from '../domain/tests';
import type {
  PackageAdvisory,
  PackageEcosystem,
  PackageInventoryItem,
  PackageKnowledge,
  PackageSeverity,
  PackageUpdateItem,
  PackageUpdateStep,
  PackageUpdateStepStatus,
  PackageUpdateTestSummary,
  PackageUpdateType,
} from './contract';
import {
  GITHUB_DEVICE_APP_NOT_CONFIGURED,
  GITHUB_PAT_INVALID,
} from '../domain/git';
import {
  PKG_FIX_GUARD_BLOCKED,
  PKG_UNKNOWN,
  formatEpss,
  formatKev,
  packageChangeTypeLabel,
  packageKnowledgeLabel,
  packageSeverityLabel,
  packageSourceLabel,
  packageStepLabel,
  packageStepStatusLabel,
  severityRank,
  shortHash,
  updateTypeLabel,
  type PackageAdvisoryView,
  type PackageInventoryView,
  type PackageItemView,
  type PackageSdkGuidanceView,
  type PackageUpdateFileView,
  type PackageUpdateItemView,
  type PackageUpdatePayloadView,
  type PackageUpdateStepView,
  type PackageUpdateView,
} from '../domain/packages';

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

/** INVALID_PARAMS details.field (e.g. form field mapping), or null. */
export function errorField(error: unknown): string | null {
  const details = toErrorLike(error).details;
  if (typeof details !== 'object' || details === null) return null;
  const field = (details as Record<string, unknown>).field;
  return typeof field === 'string' ? field : null;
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

/* ------------------------------------------------------------------ */
/* Round 3 adapters (#06 decisions, #07 AI key/context, #08 fixes)     */
/* ------------------------------------------------------------------ */

/* ---------------------------- Finding decisions -------------------------- */

export interface DecisionHistoryView {
  id: string;
  option: string;
  optionLabel: string;
  outcome: 'onay' | 'ret' | null;
  statusBefore: string;
  statusAfter: string;
  statusAfterLabel: string;
  note: string | null;
  /** Typed instruction of the "Kendi önerimi uygula" flow (BE `own_proposal_text`), #09. */
  instruction: string | null;
  decidedBy: string;
  decidedAt: string;
  /** "21.12.2026 14:05 • yerel kullanıcı • Öyle kalsın / Dokunma" */
  line: string;
}

/** Renders one `finding_decisions` row (who / when / option / note / approval-ret). */
export function toDecisionHistoryView(raw: unknown, index = 0): DecisionHistoryView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const option = readString(r.option) ?? '';
  if (option === '') return null;
  const decidedAt = readString(r.decided_at) ?? readString(r.decidedAt) ?? '';
  const decidedBy = readString(r.decided_by) ?? readString(r.decidedBy) ?? 'yerel kullanıcı';
  const statusBefore = readString(r.status_before) ?? readString(r.statusBefore) ?? '';
  const statusAfter = readString(r.status_after) ?? readString(r.statusAfter) ?? '';
  const note = readString(r.user_note) ?? readString(r.userNote) ?? readString(r.note);
  const optionLabel = decisionOptionLabel(option);
  const explicitOutcome = readString(r.approval_status) ?? readString(r.decision) ?? null;
  const outcome =
    explicitOutcome === 'approved' || explicitOutcome === 'approve'
      ? 'onay'
      : explicitOutcome === 'denied' || explicitOutcome === 'rejected'
        ? 'ret'
        : decisionOutcomeLabel(option);
  const statusAfterLabel =
    statusAfter in FINDING_STATUS_LABELS
      ? FINDING_STATUS_LABELS[statusAfter as keyof typeof FINDING_STATUS_LABELS]
      : statusAfter;
  const parts = [formatDateTime(decidedAt), decidedBy, optionLabel];
  if (outcome) parts.push(outcome);
  if (note) parts.push(`Not: ${note}`);
  const instruction =
    readString(r.own_proposal_text) ?? readString(r.ownProposalText) ?? null;
  if (instruction) parts.push(`Talimat: ${instruction}`);
  return {
    id: readString(r.id) ?? `decision-${index}`,
    option,
    optionLabel,
    outcome,
    statusBefore,
    statusAfter,
    statusAfterLabel,
    note,
    instruction,
    decidedBy,
    decidedAt,
    line: parts.join(' • '),
  };
}

export function toDecisionHistoryViews(raw: unknown): DecisionHistoryView[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map((item, index) => toDecisionHistoryView(item, index))
    .filter((item): item is DecisionHistoryView => item !== null);
}

/* ------------------------------ BYOK AI key ------------------------------ */

const PROVIDER_LABELS: Record<string, string> = {
  openai: 'OpenAI',
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
  google: 'Google Gemini',
  azure_openai: 'Azure OpenAI',
  openai_compatible: 'OpenAI uyumlu',
};

/** Fixed provider display name (never the raw id when known). */
export function aiProviderLabel(id: string | null | undefined): string {
  if (!id) return 'sağlayıcı';
  return PROVIDER_LABELS[id] ?? id;
}

export interface AiProviderView {
  id: string;
  label: string;
  requiresBaseUrl: boolean;
  defaultModel: string;
  models: string[];
}

/** `ai.providers.list` — accepts the BE `AiProvidersListResult` (`{providers:[…]}`) or a bare array. */
export function toAiProvidersView(raw: unknown): AiProviderView[] {
  const list = Array.isArray(raw)
    ? raw
    : typeof raw === 'object' && raw !== null
      ? ((raw as { providers?: unknown }).providers)
      : null;
  if (!Array.isArray(list)) return [];
  const out: AiProviderView[] = [];
  for (const item of list) {
    if (typeof item === 'string') {
      out.push({
        id: item,
        label: aiProviderLabel(item),
        requiresBaseUrl: item === 'azure_openai' || item === 'openai_compatible',
        defaultModel: '',
        models: [],
      });
      continue;
    }
    if (typeof item !== 'object' || item === null) continue;
    const r = item as Record<string, unknown>;
    const id = readString(r.id) ?? readString(r.provider) ?? '';
    if (id === '') continue;
    out.push({
      id,
      label:
        readString(r.display_name) ??
        readString(r.label) ??
        readString(r.name) ??
        aiProviderLabel(id),
      requiresBaseUrl:
        readBool(r.needs_base_url) ??
        readBool(r.requires_base_url) ??
        readBool(r.base_url_required) ??
        (id === 'azure_openai' || id === 'openai_compatible'),
      defaultModel: readString(r.default_model) ?? readString(r.defaultModel) ?? '',
      models: Array.isArray(r.models) ? r.models.filter((m): m is string => typeof m === 'string') : [],
    });
  }
  return out;
}

export interface AiKeyStatusView {
  connected: boolean;
  /** `byok` | `cli` | `local` (null when disconnected). */
  connectionKind: AiConnectionKind | null;
  provider: string | null;
  /** Type label: "OpenAI" (BYOK), "CLI: opencode (kendi oturumu)", "Yerel model — Ollama". */
  providerLabel: string | null;
  maskedKey: string | null;
  model: string | null;
  baseUrl: string | null;
  lastUsedAt: string | null;
  lastUsedLabel: string;
  verifiedAt: string | null;
  /** Heading line of the connected card: "Bağlı: CLI: opencode (kendi oturumu)". */
  titleLine: string;
  /** Detail lines under the heading: "Anahtar: …", "Son kullanım: …", "Adres: …", "Model: …". */
  details: string[];
  /** One-line summary: "Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —". */
  line: string;
}

const CONNECTION_KINDS: ReadonlyArray<AiConnectionKind> = ['byok', 'cli', 'local'];

/** Narrow a wire value to the connection-kind enum (null when absent/unknown). */
export function readConnectionKind(value: unknown): AiConnectionKind | null {
  return typeof value === 'string' && (CONNECTION_KINDS as ReadonlyArray<string>).includes(value)
    ? (value as AiConnectionKind)
    : null;
}

function inferConnectionKind(provider: string | null, masked: string | null): AiConnectionKind {
  if (provider?.startsWith('cli:')) return 'cli';
  if (provider?.startsWith('local:')) return 'local';
  if (masked !== null || provider !== null) return 'byok';
  return 'byok';
}

/** Connection kind implied by the `ai_calls.provider` wire ref (`cli:<agent>` / `local:<base_url>` / BYOK). */
function inferKindFromProvider(provider: string): AiConnectionKind {
  if (provider.startsWith('cli:')) return 'cli';
  if (provider.startsWith('local:')) return 'local';
  return 'byok';
}

/** "CLI: opencode (kendi oturumu)" derived from `cli:<agent>` when the label is absent. */
export function cliConnectionLabel(agent: string): string {
  return `CLI: ${agent} (kendi oturumu)`;
}

/**
 * `ai.keyStatus` / `ai.keySet` / `ai.connectCli` / `ai.connectLocal` result
 * (BE `AiKeyStatusResult`): `{connected, provider, connection_kind,
 * provider_label, display_name, model, base_url, masked_hint, connected_at,
 * last_used_at}`. Never exposes a raw key.
 *  - BYOK: `Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —`
 *  - CLI: `Bağlı: CLI: opencode (kendi oturumu) • Anahtar: gerekmez • Son kullanım: —`
 *  - local: `Bağlı: Yerel model — Ollama • Adres: http://… • Model: llama3.2 • Anahtar: gerekmez • Son kullanım: —`
 */
export function toAiKeyStatusView(raw: unknown): AiKeyStatusView {
  const r = typeof raw === 'object' && raw !== null ? (raw as Record<string, unknown>) : {};
  const nested =
    typeof r.status === 'object' && r.status !== null ? (r.status as Record<string, unknown>) : r;
  const provider = readString(nested.provider) ?? readString(nested.provider_id);
  const masked =
    readString(nested.masked_hint) ??
    readString(nested.masked_key) ??
    readString(nested.maskedKey) ??
    readString(nested.key_mask);
  const rawKind = readConnectionKind(nested.connection_kind);
  const connected =
    readBool(nested.connected) ?? (rawKind !== null || provider !== null || masked !== null);
  const kind: AiConnectionKind | null = connected
    ? (rawKind ?? inferConnectionKind(provider, masked))
    : null;
  const displayName =
    readString(nested.provider_label) ??
    readString(nested.providerLabel) ??
    readString(nested.display_name) ??
    readString(nested.displayName);
  let providerLabel: string | null = null;
  if (connected) {
    if (displayName) providerLabel = displayName;
    else if (kind === 'cli' && provider) providerLabel = cliConnectionLabel(provider.slice('cli:'.length));
    else if (kind === 'local') providerLabel = 'Yerel model';
    else if (provider) providerLabel = aiProviderLabel(provider);
  }
  const lastUsedAt = readString(nested.last_used_at) ?? readString(nested.lastUsedAt);
  const lastUsedLabel = lastUsedAt ? formatDateTime(lastUsedAt) : '—';
  const baseUrl = readString(nested.base_url) ?? readString(nested.baseUrl);
  const model = readString(nested.model);
  const lastUsedDetail = `Son kullanım: ${lastUsedLabel}`;

  let titleLine = '';
  let details: string[] = [];
  let line = '';
  if (connected && providerLabel) {
    if (kind === 'cli') {
      titleLine = `Bağlı: ${providerLabel}`;
      details = ['Anahtar: gerekmez', lastUsedDetail];
    } else if (kind === 'local') {
      titleLine = `Bağlı: ${providerLabel}`;
      details = [
        ...(baseUrl ? [`Adres: ${baseUrl}`] : []),
        ...(model ? [`Model: ${model}`] : []),
        'Anahtar: gerekmez',
        lastUsedDetail,
      ];
    } else if (masked) {
      // BYOK: unchanged single-line card text.
      line = aiConnectedLine(providerLabel, masked, lastUsedLabel);
      titleLine = line;
      details = [`Anahtar: ${masked}`, lastUsedDetail];
    } else {
      titleLine = `Bağlı: ${providerLabel}`;
      details = [lastUsedDetail];
    }
    if (line === '' && details.length > 0) {
      line = `${titleLine} • ${details.join(' • ')}`;
    }
  }

  return {
    connected,
    connectionKind: kind,
    provider: connected ? provider : null,
    providerLabel,
    maskedKey: connected ? masked : null,
    model,
    baseUrl,
    lastUsedAt,
    lastUsedLabel,
    verifiedAt:
      readString(nested.connected_at) ??
      readString(nested.verified_at) ??
      readString(nested.verifiedAt),
    titleLine,
    details,
    line,
  };
}

/**
 * Status bar label (UX Ek-7): BYOK `AI: Bağlı (OpenAI)`, CLI `AI: Bağlı
 * (opencode CLI)`, local `AI: Bağlı (Yerel model — Ollama)`; disconnected
 * keeps "AI: Bağlı değil —" (plus the link).
 */
export function aiStatusBarLabel(
  connected: boolean,
  status: AiKeyStatusView | undefined,
  fallbackProvider: string | null,
): string {
  if (!connected) return 'AI: Bağlı değil —';
  if (status?.connected) {
    if (status.connectionKind === 'cli' && status.providerLabel) {
      const agent = cliAgentFromLabel(status.providerLabel) ?? status.providerLabel;
      return `AI: Bağlı (${agent} CLI)`;
    }
    if (status.providerLabel) return `AI: Bağlı (${status.providerLabel})`;
  }
  // Fallback while `ai.keyStatus` is loading: derive what the bootstrap summary allows.
  if (fallbackProvider?.startsWith('cli:')) {
    return `AI: Bağlı (${fallbackProvider.slice('cli:'.length)} CLI)`;
  }
  if (fallbackProvider?.startsWith('local:')) return 'AI: Bağlı (Yerel model)';
  if (fallbackProvider === null || fallbackProvider === undefined) return 'AI: Bağlı';
  return `AI: Bağlı (${aiProviderLabel(fallbackProvider)})`;
}

/* --------------------- #33 discovery (E-07 "Sistemde bulunanlar") -------- */

export interface CliAgentView {
  id: CliAgentId;
  displayName: string;
}

export interface LocalEndpointView {
  id: string;
  displayName: string;
  baseUrl: string;
  models: string[];
}

export interface AiDiscoveryView {
  /** Only `found: true` allowlisted agents, allowlist order. */
  cliAgents: CliAgentView[];
  /** Only reachable endpoints with at least one model, server order. */
  localEndpoints: LocalEndpointView[];
}

const CLI_AGENT_ORDER: ReadonlyArray<CliAgentId> = ['opencode', 'claude', 'codex', 'gemini'];
const CLI_AGENT_LABELS: Record<CliAgentId, string> = {
  opencode: 'opencode',
  claude: 'claude',
  codex: 'codex',
  gemini: 'gemini',
};

/** `ai.discover` result (BE `AiDiscoveryResult`). Not found agents / empty endpoints are dropped. */
export function toAiDiscoveryView(raw: unknown): AiDiscoveryView {
  const r = typeof raw === 'object' && raw !== null ? (raw as Record<string, unknown>) : {};
  const cliRaw = Array.isArray(r.cli_agents) ? r.cli_agents : [];
  const found = new Map<CliAgentId, CliAgentView>();
  for (const item of cliRaw) {
    if (typeof item !== 'object' || item === null) continue;
    const row = item as Record<string, unknown>;
    const id = readString(row.id);
    if (id === null || !(CLI_AGENT_ORDER as ReadonlyArray<string>).includes(id)) continue;
    if (readBool(row.found) !== true) continue;
    const agentId = id as CliAgentId;
    found.set(agentId, {
      id: agentId,
      displayName: readString(row.display_name) ?? CLI_AGENT_LABELS[agentId],
    });
  }
  const cliAgents = CLI_AGENT_ORDER.filter((id) => found.has(id)).map((id) => found.get(id)!);

  const localRaw = Array.isArray(r.local_endpoints) ? r.local_endpoints : [];
  const localEndpoints: LocalEndpointView[] = [];
  const seenUrls = new Set<string>();
  for (const item of localRaw) {
    if (typeof item !== 'object' || item === null) continue;
    const row = item as Record<string, unknown>;
    const baseUrl = readString(row.base_url) ?? '';
    if (baseUrl === '' || seenUrls.has(baseUrl)) continue;
    const models = (Array.isArray(row.models) ? row.models : []).filter(
      (model): model is string => typeof model === 'string' && model.trim() !== '',
    );
    if (models.length === 0) continue;
    const displayName = readString(row.display_name) ?? readString(row.id) ?? baseUrl;
    seenUrls.add(baseUrl);
    localEndpoints.push({
      id: readString(row.id) ?? baseUrl,
      displayName,
      baseUrl,
      models,
    });
  }
  return { cliAgents, localEndpoints };
}

/**
 * E-07 connect error copy (UX Ek-5 table): "what happened + what didn't
 * change"; recovery is the section's single [Yeniden tara] button.
 */
export function aiConnectErrorMessage(
  error: unknown,
  context: { agent?: string | null; displayName?: string | null; baseUrl?: string | null; model?: string | null },
): string {
  const like = toErrorLike(error);
  switch (like.code) {
    case 'AI_CLI_NOT_FOUND':
      return aiConnectCliNotFoundError(context.agent ?? 'CLI');
    case 'AI_CLI_FAILED':
      return aiConnectCliFailedError(context.agent ?? 'CLI');
    case 'AI_LOCAL_UNAVAILABLE':
      return aiConnectLocalUnavailableError(
        context.displayName ?? 'Yerel',
        context.baseUrl ?? '',
      );
    case 'AI_MODEL_NOT_FOUND':
      return aiConnectModelNotFoundError(context.displayName ?? 'Yerel', context.model ?? '');
    case 'INVALID_PARAMS':
      return AI_CONNECT_INVALID_PARAMS_ERROR;
    default:
      return AI_CONNECT_UNEXPECTED_ERROR;
  }
}

/** E-07 connect-error mapping (401 / offline / timeout / validation). */
export function aiKeySetErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  switch (like.code) {
    case 'AI_AUTH_FAILED':
      return AI_CONNECT_ERROR_401;
    case 'AI_OFFLINE':
    case 'OFFLINE':
      return AI_CONNECT_ERROR_OFFLINE;
    case 'AI_TIMEOUT':
      return AI_CONNECT_ERROR_TIMEOUT;
    default:
      return userMessageForError(like);
  }
}

/* --------------------------- AI context (E-13) --------------------------- */

export interface AiContextItemView {
  label: string;
  kind: string | null;
  bytes: number;
  /** "0,4 KB" | "1,2 KB" | "412 B" */
  sizeLabel: string;
  preview: string | null;
}

export interface AiCallView {
  aiCallId: string;
  connectionKind: AiConnectionKind;
  provider: string;
  providerLabel: string;
  model: string | null;
  status: string;
  purpose: string | null;
  findingId: string | null;
  fixId: string | null;
  errorCode: string | null;
  items: AiContextItemView[];
  notSent: string[];
  preview: string | null;
  totalBytes: number;
}

/** "412 B" / "1,2 KB" (UX §8.1 human-readable size). */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const kb = bytes / 1024;
  return `${fixedTr(kb, 1)} KB`;
}

const DEFAULT_NOT_SENT = ['Projenin geri kalanı', 'Diğer dosyalar', 'Diğer bulgular'];

function toContextItems(raw: unknown): AiContextItemView[] {
  if (!Array.isArray(raw)) return [];
  const items: AiContextItemView[] = [];
  for (const item of raw) {
    if (typeof item !== 'object' || item === null) continue;
    const r = item as Record<string, unknown>;
    const label = readString(r.label) ?? readString(r.name) ?? '';
    if (label === '') continue;
    const bytes = readNumber(r.bytes) ?? 0;
    items.push({
      label,
      kind: readString(r.kind) ?? readString(r.type),
      bytes,
      sizeLabel: formatBytes(bytes),
      preview: readString(r.preview) ?? readString(r.preview_text),
    });
  }
  return items;
}

/** `fix.prepareAi` result: accepts a flat AiCall or `{ai_call: {...}}`; manifest aliases. */
export function toAiCallView(raw: unknown): AiCallView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const r =
    typeof outer.ai_call === 'object' && outer.ai_call !== null
      ? (outer.ai_call as Record<string, unknown>)
      : outer;
  const aiCallId = readString(r.ai_call_id) ?? readString(r.aiCallId) ?? readString(r.id);
  if (aiCallId === null) return null;
  const manifestRaw =
    (typeof r.context_manifest === 'object' && r.context_manifest !== null
      ? (r.context_manifest as Record<string, unknown>)
      : null) ??
    (typeof r.manifest === 'object' && r.manifest !== null
      ? (r.manifest as Record<string, unknown>)
      : null);
  const items = toContextItems(
    manifestRaw && Array.isArray(manifestRaw.items)
      ? manifestRaw.items
      : Array.isArray(r.context_manifest)
        ? r.context_manifest
        : Array.isArray(r.items)
          ? r.items
          : [],
  );
  const notSentRaw = manifestRaw && Array.isArray(manifestRaw.not_sent)
    ? manifestRaw.not_sent
    : Array.isArray(r.not_sent)
      ? r.not_sent
      : [];
  const notSent = notSentRaw.filter((item): item is string => typeof item === 'string');
  const provider = readString(r.provider) ?? '';
  const connectionKind: AiConnectionKind =
    readConnectionKind(r.connection_kind) ?? inferKindFromProvider(provider);
  const displayName =
    readString(r.provider_label) ??
    readString(r.providerLabel) ??
    readString(r.display_name) ??
    readString(r.displayName);
  const totalBytes =
    readNumber(manifestRaw?.total_bytes) ?? readNumber(r.context_bytes) ?? items.reduce((s, i) => s + i.bytes, 0);
  return {
    aiCallId,
    connectionKind,
    provider,
    providerLabel: displayName ?? aiProviderLabel(provider),
    model: readString(r.model),
    status: readString(r.status) ?? 'awaiting_approval',
    purpose: readString(r.purpose),
    findingId: readString(r.finding_id) ?? readString(r.linked_entity_id),
    fixId: readString(r.fix_id),
    errorCode: readString(r.error_code) ?? readString(r.errorCode),
    items,
    notSent: notSent.length > 0 ? notSent : [...DEFAULT_NOT_SENT],
    preview:
      readString(manifestRaw?.preview) ??
      readString(r.context_preview) ??
      (items
        .map((item) => item.preview)
        .filter((p): p is string => p !== null && p !== '')
        .join('\n\n') || null),
    totalBytes,
  };
}

export interface AiUpdatedEventView {
  /** Absent for connection-level events (`keySet`/`keyRemove`). */
  aiCallId: string | null;
  status: string;
  fixId: string | null;
  /** Additive for `generate_tests` calls (#14): the proposed generated test row. */
  generatedTestId: string | null;
}

/** `evt.ai.updated {ai_call_id?, status, fix_id?, generated_test_id?}` (BE `AiUpdatedEvent`). */
export function toAiUpdatedEvent(payload: unknown): AiUpdatedEventView | null {
  if (typeof payload !== 'object' || payload === null) return null;
  const r = payload as Record<string, unknown>;
  const status = readString(r.status);
  if (status === null) return null;
  return {
    aiCallId: readString(r.ai_call_id) ?? readString(r.aiCallId),
    status,
    fixId: readString(r.fix_id) ?? readString(r.fixId),
    generatedTestId: readString(r.generated_test_id) ?? readString(r.generatedTestId),
  };
}

export interface FixUpdatedEventView {
  fixId: string;
  state: string;
  rescanOutcome: RescanOutcome | null;
}

/** `evt.fix.updated {fix_id, state, rescan_outcome?}` (BE `FixUpdatedEvent`). */
export function toFixUpdatedEvent(payload: unknown): FixUpdatedEventView | null {
  if (typeof payload !== 'object' || payload === null) return null;
  const r = payload as Record<string, unknown>;
  const fixId = readString(r.fix_id) ?? readString(r.fixId);
  const state = readString(r.state) ?? readString(r.status);
  if (fixId === null || state === null) return null;
  const outcomeRaw = readString(r.rescan_outcome) ?? readString(r.rescanOutcome);
  const rescanOutcome: RescanOutcome | null =
    outcomeRaw === 'verified' || outcomeRaw === 'still_open' || outcomeRaw === 'unverified'
      ? outcomeRaw
      : null;
  return { fixId, state, rescanOutcome };
}

/* ------------------------------ Fix / diff ------------------------------- */

export interface FixLineView {
  kind: DiffLineKind;
  marker: '+' | '−' | ' ';
  /** Screen-reader word (colour is never the only carrier, UX §6.1). */
  spokenKind: 'Eklendi' | 'Çıkarıldı' | 'Bağlam';
  oldLine: number | null;
  newLine: number | null;
  text: string;
}

export interface FixFileView {
  path: string;
  fileName: string;
  changeType: string | null;
  added: number;
  removed: number;
  isTestFile: boolean;
  lines: FixLineView[];
}

export interface FixProposalView {
  fixId: string;
  findingId: string | null;
  /** `ai_solve` | `ai_own_proposal` | `user_edited` | `ai_test_fix` | … (BE `FixDetail.origin`). */
  origin: string | null;
  /** Typed instruction of the "Kendi önerimi uygula" flow (#09), null otherwise. */
  ownProposalText: string | null;
  /** `updates.id` of an `ai_update_fix` proposal (#20); null for other fixes. */
  updateId?: string | null;
  state: FixState;
  summary: string | null;
  /** Root-cause paragraph of a failed-test fix (#16); null for finding fixes. */
  rootCause: string | null;
  /** `test_results.id` of the failed test a `ai_test_fix` proposal belongs to (#16). */
  testResultId: string | null;
  /** Single-test rerun run id of a `ai_test_fix` proposal (#16). */
  rerunRunId: string | null;
  /** Outcome of that single-test rerun (`passed` | `failed` | `skipped`) (#16). */
  rerunOutcome: TestRerunOutcome | null;
  /** Fixed Turkish note about the rerun (skipped / still failed / not run) (#16). */
  rerunNote: string | null;
  files: FixFileView[];
  added: number;
  removed: number;
  touchesTests: boolean;
  testExpectationChange: boolean;
  guardResult: string | null;
  /** True when the test guard blocks the proposal (test removal/skip/.only/binary). */
  guardBlocked: boolean;
  approvalId: string | null;
  snapshotId: string | null;
  rescanScanId: string | null;
  rescanOutcome: RescanOutcome | null;
  rescanNote: string | null;
  appliedAt: string | null;
  revertedAt: string | null;
  rescanFinishedAt: string | null;
  createdAt: string | null;
  /** "1 dosya değişecek: src/... (+12 −4)." */
  filesSummary: string;
}

function normalizeDiffKind(value: string): DiffLineKind {
  const k = value.toLowerCase();
  if (k === 'add' || k === 'added' || k === 'insert' || k === '+') return 'add';
  if (k === 'del' || k === 'delete' || k === 'deleted' || k === 'removed' || k === '-' || k === 'remove')
    return 'del';
  return 'context';
}

function toFixLine(raw: unknown): FixLineView | null {
  if (typeof raw === 'string') {
    if (raw.startsWith('@@')) return null;
    if (raw.startsWith('+')) {
      return {
        kind: 'add',
        marker: '+',
        spokenKind: 'Eklendi',
        oldLine: null,
        newLine: null,
        text: raw.slice(1),
      };
    }
    if (raw.startsWith('-')) {
      return {
        kind: 'del',
        marker: '−',
        spokenKind: 'Çıkarıldı',
        oldLine: null,
        newLine: null,
        text: raw.slice(1),
      };
    }
    return {
      kind: 'context',
      marker: ' ',
      spokenKind: 'Bağlam',
      oldLine: null,
      newLine: null,
      text: raw.startsWith(' ') ? raw.slice(1) : raw,
    };
  }
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const kind = normalizeDiffKind(
    readString(r.kind) ?? readString(r.type) ?? readString(r.op) ?? '',
  );
  const marker: FixLineView['marker'] = kind === 'add' ? '+' : kind === 'del' ? '−' : ' ';
  const spokenKind: FixLineView['spokenKind'] =
    kind === 'add' ? 'Eklendi' : kind === 'del' ? 'Çıkarıldı' : 'Bağlam';
  return {
    kind,
    marker,
    spokenKind,
    oldLine: readNumber(r.old_line) ?? readNumber(r.oldLine),
    newLine: readNumber(r.new_line) ?? readNumber(r.newLine),
    text: readString(r.text) ?? readString(r.content) ?? readString(r.line) ?? '',
  };
}

function toFixLines(raw: unknown): FixLineView[] {
  let list: unknown[];
  if (Array.isArray(raw)) list = raw;
  else if (typeof raw === 'string') list = raw.split(/\r?\n/);
  else return [];
  return list
    .map((line) => toFixLine(line))
    .filter((line): line is FixLineView => line !== null);
}

function toFixFileView(raw: unknown, fallbackPath: string): FixFileView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const rawLines = r.diff ?? r.lines ?? r.hunks ?? r.edits ?? [];
  const lines = toFixLines(rawLines);
  const added = readNumber(r.added) ?? lines.filter((l) => l.kind === 'add').length;
  const removed = readNumber(r.removed) ?? lines.filter((l) => l.kind === 'del').length;
  const path = readString(r.path) ?? readString(r.file) ?? fallbackPath;
  return {
    path,
    fileName: path.slice(path.lastIndexOf('/') + 1),
    changeType: readString(r.change_type) ?? readString(r.changeType) ?? readString(r.op),
    added,
    removed,
    isTestFile: readBool(r.is_test_file) ?? readBool(r.isTestFile) ?? false,
    lines,
  };
}

const FIX_STATES: readonly FixState[] = [
  'proposed',
  'rejected',
  'invalidated',
  'applied',
  'failed',
  'reverted',
];

function normalizeFixState(value: string | null): FixState {
  return value !== null && (FIX_STATES as readonly string[]).includes(value)
    ? (value as FixState)
    : 'proposed';
}

export type TestRerunOutcome = 'passed' | 'failed' | 'skipped';

function normalizeOutcome(value: string | null): RescanOutcome | null {
  return value === 'verified' || value === 'still_open' || value === 'unverified' ? value : null;
}

function normalizeRerunOutcome(value: string | null): TestRerunOutcome | null {
  return value === 'passed' || value === 'failed' || value === 'skipped' ? value : null;
}

/** `fix.get` / `fix.prepareApply.payload` — accepts nested `{fix}` and payload-only shapes. */
export function toFixProposalView(raw: unknown): FixProposalView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const inner =
    typeof outer.fix === 'object' && outer.fix !== null
      ? (outer.fix as Record<string, unknown>)
      : outer;
  const payload =
    typeof outer.payload === 'object' && outer.payload !== null
      ? (outer.payload as Record<string, unknown>)
      : null;
  const src: Record<string, unknown> =
    payload && inner.fix_id === undefined && (payload.fix_id !== undefined || payload.files !== undefined)
      ? { ...inner, ...payload }
      : inner;
  const fixId = readString(src.fix_id) ?? readString(src.fixId) ?? readString(src.id) ?? '';
  if (fixId === '' && !Array.isArray(src.files)) return null;
  const rawFiles = Array.isArray(src.files)
    ? src.files
    : typeof src.diff === 'string' || Array.isArray(src.diff)
      ? [{ path: readString(src.path) ?? '', diff: src.diff }]
      : [];
  const files = rawFiles
    .map((file) => toFixFileView(file, fixId))
    .filter((file): file is FixFileView => file !== null);
  for (const file of files) {
    if (file.lines.length === 0) {
      const fallback = toFixFileView(
        { path: file.path, diff: src.diff ?? [], added: file.added, removed: file.removed },
        file.path,
      );
      if (fallback) file.lines = fallback.lines;
    }
  }
  const added =
    readNumber(src.added) ??
    readNumber(src.summary_added) ??
    files.reduce((sum, f) => sum + f.added, 0);
  const removed =
    readNumber(src.removed) ??
    readNumber(src.summary_removed) ??
    files.reduce((sum, f) => sum + f.removed, 0);
  const guard = readString(src.guard_result) ?? readString(src.guardResult);
  const requiresConfirmations = Array.isArray(src.requires_confirmations)
    ? src.requires_confirmations.filter((v): v is string => typeof v === 'string')
    : [];
  const filesSummary = files.map((f) => `${f.path} (+${f.added} −${f.removed})`).join(', ');
  return {
    fixId: fixId || 'fix',
    findingId: readString(src.finding_id) ?? readString(src.findingId),
    origin: readString(src.origin),
    ownProposalText:
      readString(src.own_proposal_text) ?? readString(src.ownProposalText) ?? null,
    updateId: readString(src.update_id) ?? readString(src.updateId) ?? null,
    state: normalizeFixState(readString(src.state)),
    summary: readString(src.summary),
    rootCause: readString(src.root_cause) ?? readString(src.rootCause) ?? null,
    testResultId: readString(src.test_result_id) ?? readString(src.testResultId) ?? null,
    rerunRunId: readString(src.rerun_run_id) ?? readString(src.rerunRunId) ?? null,
    rerunOutcome: normalizeRerunOutcome(readString(src.rerun_outcome) ?? readString(src.rerunOutcome)),
    rerunNote: readString(src.rerun_note) ?? readString(src.rerunNote) ?? null,
    files,
    added,
    removed,
    touchesTests: readBool(src.touches_tests) ?? readBool(src.touchesTests) ?? false,
    testExpectationChange:
      readBool(src.test_expectation_changed) === true ||
      readBool(src.test_expectation_change) === true ||
      requiresConfirmations.includes('test_expectation_change') ||
      guard === 'expectation_requires_confirm',
    guardResult: guard,
    guardBlocked: guard !== null && guard.startsWith('blocked'),
    approvalId: readString(src.approval_id) ?? readString(outer.approval_id),
    snapshotId: readString(src.snapshot_id),
    rescanScanId: readString(src.rescan_scan_id),
    rescanOutcome: normalizeOutcome(readString(src.rescan_outcome)),
    rescanNote: readString(src.rescan_note),
    appliedAt: readString(src.applied_at),
    revertedAt: readString(src.reverted_at),
    rescanFinishedAt: readString(src.rescan_finished_at) ?? readString(src.rescanFinishedAt),
    createdAt: readString(src.created_at),
    filesSummary,
  };
}

/** `fix.prepareApply` (`{approval_id, fix_id, payload_hash, payload, requires_confirmations}`),
 * `approvals.get` (`Approval`) or `fix.prepareApply` payload envelope. */
export function toApprovalView(raw: unknown): {
  approvalId: string;
  status: string;
  payload: FixProposalView | null;
  risks: string[];
} | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const r =
    typeof outer.approval === 'object' && outer.approval !== null
      ? (outer.approval as Record<string, unknown>)
      : outer;
  const approvalId = readString(r.approval_id) ?? readString(r.approvalId);
  if (approvalId === null) return null;
  const payloadRaw = r.payload;
  let payload: FixProposalView | null = null;
  if (typeof payloadRaw === 'object' && payloadRaw !== null) {
    const pr = payloadRaw as Record<string, unknown>;
    payload = toFixProposalView({
      ...pr,
      fix_id:
        readString(pr.fix_id) ?? readString(r.fix_id) ?? readString(r.subject_id) ?? 'fix',
    });
  }
  const nestedRisks =
    typeof payloadRaw === 'object' && payloadRaw !== null && Array.isArray((payloadRaw as { risks?: unknown }).risks)
      ? ((payloadRaw as { risks: unknown[] }).risks)
      : [];
  const nestedRequires =
    typeof payloadRaw === 'object' &&
    payloadRaw !== null &&
    Array.isArray((payloadRaw as { requires_confirmations?: unknown }).requires_confirmations)
      ? ((payloadRaw as { requires_confirmations: unknown[] }).requires_confirmations)
      : [];
  const risksRaw = Array.isArray(r.risks)
    ? r.risks
    : Array.isArray(r.requires_confirmations)
      ? r.requires_confirmations
      : nestedRisks.length > 0
        ? nestedRisks
        : nestedRequires;
  const risks = risksRaw.filter((item): item is string => typeof item === 'string');
  return {
    approvalId,
    status: readString(r.status) ?? 'pending',
    payload,
    risks,
  };
}

export interface ApprovalDecisionView {
  approvalId: string;
  status: string;
  fixId: string | null;
  snapshotId: string | null;
  rescanScanId: string | null;
  rescanOutcome: RescanOutcome | null;
  findingStatus: string | null;
  /** Additive (#14/#16): generated test row / started test run id. */
  generatedTestId: string | null;
  testRunId: string | null;
  /** Additive (#19): package update row started by a `package_update` approval. */
  updateId: string | null;
}

/** `approvals.decide` result (BE `{approval: Approval}`; `approval.result` is parsed JSON). */
export function toApprovalDecisionView(raw: unknown): ApprovalDecisionView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const approval =
    typeof outer.approval === 'object' && outer.approval !== null
      ? (outer.approval as Record<string, unknown>)
      : outer;
  const approvalId = readString(approval.approval_id) ?? readString(approval.approvalId);
  if (approvalId === null) return null;
  const resultRaw =
    typeof approval.result === 'object' && approval.result !== null
      ? (approval.result as Record<string, unknown>)
      : typeof outer.result === 'object' && outer.result !== null
        ? (outer.result as Record<string, unknown>)
        : {};
  const outcomeRaw =
    readString(resultRaw.rescan_outcome) ??
    readString(resultRaw.rerun_outcome) ??
    readString(resultRaw.rescan_outcome);
  return {
    approvalId,
    status: readString(approval.status) ?? 'executed',
    fixId: readString(resultRaw.fix_id) ?? readString(approval.subject_id),
    snapshotId: readString(resultRaw.snapshot_id),
    rescanScanId: readString(resultRaw.rescan_scan_id),
    rescanOutcome: normalizeOutcome(outcomeRaw),
    findingStatus: readString(resultRaw.finding_status),
    generatedTestId:
      readString(outer.generated_test_id) ??
      readString(approval.generated_test_id) ??
      readString(resultRaw.generated_test_id) ??
      (approval.subject_type === 'generated_test' ? readString(approval.subject_id) : null),
    testRunId:
      readString(outer.test_run_id) ??
      readString(approval.test_run_id) ??
      readString(resultRaw.test_run_id) ??
      readString(resultRaw.rerun_run_id),
    updateId:
      readString(outer.update_id) ??
      readString(approval.update_id) ??
      readString(resultRaw.update_id) ??
      (approval.kind === 'package_update' ? readString(approval.subject_id) : null),
  };
}

/** `approvals.decide` result of a `package_update` approval → the created/updated `update_id`. */
export function readUpdateIdFromDecision(result: unknown): string | null {
  if (typeof result !== 'object' || result === null) return null;
  const r = result as Record<string, unknown>;
  const direct = readString(r.update_id) ?? readString(r.updateId);
  if (direct !== null && direct !== '') return direct;
  return toApprovalDecisionView(result)?.updateId ?? null;
}

/** Merge the fix proposal with the approval payload (prefer the approved payload content). */
export function mergeApprovalIntoFix(
  fix: FixProposalView,
  approvalPayload: FixProposalView | null,
): FixProposalView {
  if (!approvalPayload) return fix;
  const files = approvalPayload.files.length > 0 ? approvalPayload.files : fix.files;
  const added = approvalPayload.files.length > 0 ? approvalPayload.added : fix.added;
  const removed = approvalPayload.files.length > 0 ? approvalPayload.removed : fix.removed;
  const filesSummary = files
    .map((f) => `${f.path} (+${f.added} −${f.removed})`)
    .join(', ');
  return {
    ...fix,
    files,
    added,
    removed,
    filesSummary,
    testExpectationChange: fix.testExpectationChange || approvalPayload.testExpectationChange,
    summary: approvalPayload.summary ?? fix.summary,
    ownProposalText: fix.ownProposalText ?? approvalPayload.ownProposalText,
    origin: fix.origin ?? approvalPayload.origin,
  };
}

export const FIX_STATE_LABELS: Record<FixState, string> = {
  proposed: 'öneri',
  rejected: 'reddedildi',
  invalidated: 'geçersiz',
  applied: 'uygulandı',
  failed: 'başarısız',
  reverted: 'geri alındı',
};

export function fixationOutcomeLabel(outcome: RescanOutcome | null): string {
  if (outcome === 'verified') return 'doğrulandı';
  if (outcome === 'still_open') return 'hâlâ açık';
  if (outcome === 'unverified') return 'düzeltildi (doğrulanmadı)';
  return '—';
}

/* ------------------------------------------------------------------ */
/* Round 4 (#09 own edit errors, #10 evidence report views)            */
/* ------------------------------------------------------------------ */

const OWN_EDIT_PATH_ERROR =
  'Dosya yolu veya içerik geçersiz. Yalnız çalışma alanındaki dosyanın tam metni düzenlenebilir.';

/** Guard / path errors of `fix.prepareUserDiff` mapped to fixed Turkish copy (#09). */
export function ownEditErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  if (like.code === 'INVALID_PARAMS') {
    const details =
      typeof like.details === 'object' && like.details !== null
        ? (like.details as Record<string, unknown>)
        : {};
    const field = readString(details.field);
    const reason = readString(details.reason);
    if (reason === 'no_change') return OWN_EDITOR_UNCHANGED_ERROR;
    if (reason === 'not_text') return 'Bu dosya ikili (binary) olduğu için metin olarak düzenlenemez.';
    if (reason === 'too_large') return 'Dosya çok büyük; düzenlenebilir dosya sınırı 1 MB.';
    if (reason === 'not_found' || reason === 'not_a_file') {
      return 'Dosya çalışma alanında bulunamadı.';
    }
    if (reason === 'empty_file') {
      return 'Dosya boş olduğu için toplu değiştirme ile düzenlenemez.';
    }
    if (reason === 'unapplicable_edit') {
      return 'Düzenleme mevcut dosyaya uygulanamadı. İçeriği kontrol edip yeniden deneyin.';
    }
    if (
      field === 'files' ||
      field === 'path' ||
      field === 'content_after' ||
      reason === 'path_not_allowed' ||
      reason === 'invalid_path' ||
      reason === 'outside_workspace' ||
      reason === 'duplicate_path'
    ) {
      return OWN_EDIT_PATH_ERROR;
    }
    if (field === 'finding_id') return MESSAGES_FALLBACK_FINDING;
  }
  return userMessageForError(like);
}

const MESSAGES_FALLBACK_FINDING = 'Bulgu bulunamadı.';

export interface ReportFieldView {
  label: string;
  value: string;
}

export interface ReportItemView {
  title: string;
  fields: ReportFieldView[];
  body: string | null;
}

export interface ReportTableView {
  /** Deterministic table title (`ReportTable.title`, #39: shown above the table). */
  title: string;
  columns: string[];
  rows: string[][];
}

export interface ReportSeverityCountsView {
  critical: number;
  high: number;
  medium: number;
  low: number;
  info: number;
  unknown: number;
}

/** `ReportGroup` view model (architecture §14.1; parsed defensively from the wire). */
export interface ReportGroupView {
  key: string;
  title: string;
  count: number;
  highestSeverity: Severity | null;
  severityCounts: ReportSeverityCountsView;
  statusCounts: Record<string, number> | null;
  items: ReportItemView[];
  tables: ReportTableView[];
}

export interface ReportSectionView {
  key: string;
  title: string;
  items: ReportItemView[];
  tables: ReportTableView[];
  /** Family groups (primary content when non-empty; `[]` for ungrouped sections). */
  groups: ReportGroupView[];
}

export interface ReportFormatView {
  format: ReportFormat;
  label: string;
  extension: string;
  supported: boolean;
  reasonCode: string | null;
}

export interface ReportContentView {
  sessionId: string;
  sessionTitle: string;
  workspaceName: string;
  generatedAt: string;
  suggestedFileName: string;
  sections: ReportSectionView[];
  summary: {
    findingsTotal: number;
    findingsByStatus: Record<string, number>;
    decisionsTotal: number;
    appliedChanges: number;
    rescansVerified: number;
    rescansStillOpen: number;
    rescansUnverified: number;
    includedSections: string[];
    omittedSections: string[];
  };
  formats: ReportFormatView[];
}

function toReportItem(raw: unknown): ReportItemView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const title = readString(r.title) ?? '';
  const fields: ReportFieldView[] = [];
  if (Array.isArray(r.fields)) {
    for (const field of r.fields) {
      if (typeof field !== 'object' || field === null) continue;
      const f = field as Record<string, unknown>;
      const label = readString(f.label) ?? '';
      const value = readString(f.value) ?? '';
      if (label !== '' || value !== '') fields.push({ label, value });
    }
  }
  const body = readString(r.body);
  if (title === '' && fields.length === 0 && body === null) return null;
  return { title, fields, body };
}

function toReportTable(raw: unknown): ReportTableView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const title = readString(r.title) ?? '';
  const columns = Array.isArray(r.columns)
    ? r.columns.filter((c): c is string => typeof c === 'string')
    : [];
  const rows: string[][] = [];
  if (Array.isArray(r.rows)) {
    for (const row of r.rows) {
      if (!Array.isArray(row)) continue;
      rows.push(row.map((cell) => (typeof cell === 'string' ? cell : String(cell ?? ''))));
    }
  }
  if (columns.length === 0 && rows.length === 0) return null;
  return { title, columns, rows };
}

const REPORT_SEVERITIES: readonly Severity[] = ['critical', 'high', 'medium', 'low', 'info', 'unknown'];

function toReportSeverityCounts(raw: unknown): ReportSeverityCountsView {
  const counts: ReportSeverityCountsView = {
    critical: 0,
    high: 0,
    medium: 0,
    low: 0,
    info: 0,
    unknown: 0,
  };
  if (typeof raw !== 'object' || raw === null) return counts;
  const r = raw as Record<string, unknown>;
  for (const severity of REPORT_SEVERITIES) {
    const value = readNumber(r[severity]);
    if (value !== null) counts[severity] = value;
  }
  return counts;
}

function toReportStatusCounts(raw: unknown): Record<string, number> | null {
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return null;
  const counts: Record<string, number> = {};
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    const n = readNumber(value);
    if (n !== null) counts[key] = n;
  }
  return Object.keys(counts).length > 0 ? counts : null;
}

/** Parses one wire `ReportGroup`; unknown shapes are dropped (architecture §14.1). */
function toReportGroup(raw: unknown): ReportGroupView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const key = readString(r.key);
  const title = readString(r.title);
  const count = readNumber(r.count);
  if (!key || !title || count === null || count < 1) return null;
  let highestSeverity: Severity | null = null;
  const rawHighest = r.highest_severity;
  if (rawHighest !== undefined && rawHighest !== null) {
    if (typeof rawHighest !== 'string' || !REPORT_SEVERITIES.includes(rawHighest as Severity)) {
      return null;
    }
    highestSeverity = rawHighest as Severity;
  }
  const items = Array.isArray(r.items)
    ? r.items.map((item) => toReportItem(item)).filter((item): item is ReportItemView => item !== null)
    : [];
  const tables = Array.isArray(r.tables)
    ? r.tables
        .map((table) => toReportTable(table))
        .filter((table): table is ReportTableView => table !== null)
    : [];
  return {
    key,
    title,
    count,
    highestSeverity,
    severityCounts: toReportSeverityCounts(r.severity_counts),
    statusCounts: toReportStatusCounts(r.status_counts),
    items,
    tables,
  };
}

function normalizeReportFormat(value: unknown): ReportFormat | null {
  if (value === 'pdf' || value === 'html' || value === 'markdown') return value;
  return null;
}

function toReportFormats(raw: unknown): ReportFormatView[] {
  const statuses = new Map<ReportFormat, { supported: boolean; reasonCode: string | null }>();
  if (Array.isArray(raw)) {
    for (const item of raw) {
      if (typeof item !== 'object' || item === null) continue;
      const r = item as Record<string, unknown>;
      const format = normalizeReportFormat(r.format);
      if (!format) continue;
      statuses.set(format, {
        supported: readBool(r.supported) ?? true,
        reasonCode: readString(r.reason_code) ?? readString(r.reasonCode),
      });
    }
  }
  return REPORT_FORMATS.map((option) => {
    const status = statuses.get(option.id) ?? { supported: true, reasonCode: null };
    return {
      format: option.id,
      label: reportFormatLabel(option.id),
      extension: reportFormatExtension(option.id),
      supported: status.supported,
      reasonCode: status.reasonCode,
    };
  });
}

/**
 * `reports.preview` result -> E-12 view model. Sections absent from the session
 * (`present:false`/`hidden:true`, listed in `summary.omitted_sections`, or
 * carrying no items and no tables) are dropped so empty sections never render.
 */
export function toReportPreviewView(raw: unknown): ReportContentView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const content =
    typeof outer.content === 'object' && outer.content !== null
      ? (outer.content as Record<string, unknown>)
      : outer;
  const summaryRaw =
    typeof content.summary === 'object' && content.summary !== null
      ? (content.summary as Record<string, unknown>)
      : {};
  const omitted = Array.isArray(summaryRaw.omitted_sections)
    ? summaryRaw.omitted_sections.filter((s): s is string => typeof s === 'string')
    : [];
  const omittedSet = new Set(omitted);
  const included = Array.isArray(summaryRaw.included_sections)
    ? summaryRaw.included_sections.filter((s): s is string => typeof s === 'string')
    : [];

  const sections: ReportSectionView[] = [];
  if (Array.isArray(content.sections)) {
    for (const section of content.sections) {
      if (typeof section !== 'object' || section === null) continue;
      const s = section as Record<string, unknown>;
      const key = readString(s.key) ?? '';
      const title = readString(s.title) ?? key;
      if (key === '' && title === '') continue;
      if (readBool(s.present) === false || readBool(s.hidden) === true) continue;
      if (key !== '' && omittedSet.has(key)) continue;
      const items = Array.isArray(s.items)
        ? s.items.map((item) => toReportItem(item)).filter((item): item is ReportItemView => item !== null)
        : [];
      const tables = Array.isArray(s.tables)
        ? s.tables
            .map((table) => toReportTable(table))
            .filter((table): table is ReportTableView => table !== null)
        : [];
      const groups = Array.isArray(s.groups)
        ? s.groups
            .map((group) => toReportGroup(group))
            .filter((group): group is ReportGroupView => group !== null)
        : [];
      if (items.length === 0 && tables.length === 0 && groups.length === 0) continue;
      sections.push({ key: key || `section-${sections.length}`, title, items, tables, groups });
    }
  }

  const byStatus: Record<string, number> = {};
  if (typeof summaryRaw.findings_by_status === 'object' && summaryRaw.findings_by_status !== null) {
    for (const [key, value] of Object.entries(summaryRaw.findings_by_status as Record<string, unknown>)) {
      byStatus[key] = readNumber(value) ?? 0;
    }
  }

  return {
    sessionId: readString(content.session_id) ?? '',
    sessionTitle: readString(content.session_title) ?? '',
    workspaceName: readString(content.workspace_name) ?? '',
    generatedAt: readString(content.generated_at) ?? '',
    suggestedFileName: readString(content.suggested_file_name) ?? '',
    sections,
    summary: {
      findingsTotal: readNumber(summaryRaw.findings_total) ?? 0,
      findingsByStatus: byStatus,
      decisionsTotal: readNumber(summaryRaw.decisions_total) ?? 0,
      appliedChanges: readNumber(summaryRaw.applied_changes) ?? 0,
      rescansVerified: readNumber(summaryRaw.rescans_verified) ?? 0,
      rescansStillOpen: readNumber(summaryRaw.rescans_still_open) ?? 0,
      rescansUnverified: readNumber(summaryRaw.rescans_unverified) ?? 0,
      includedSections: included,
      omittedSections: omitted,
    },
    formats: toReportFormats(outer.formats),
  };
}

export interface ReportExportView {
  reportId: string;
  sessionId: string;
  format: ReportFormat;
  fileName: string;
  targetPath: string;
  bytes: number;
  createdAt: string;
}

/** `reports.export` result -> view model (location shown in "Rapor kaydedildi: <konum>"). */
export function toReportExportView(raw: unknown): ReportExportView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const targetPath = readString(r.target_path) ?? readString(r.targetPath);
  if (targetPath === null || targetPath === '') return null;
  const format = normalizeReportFormat(r.format) ?? 'html';
  return {
    reportId: readString(r.report_id) ?? '',
    sessionId: readString(r.session_id) ?? '',
    format,
    fileName: readString(r.file_name) ?? targetPath,
    targetPath,
    bytes: readNumber(r.bytes) ?? 0,
    createdAt: readString(r.created_at) ?? '',
  };
}

/** Export failures: unreadable session/data becomes "Rapor oluşturulamadı (veri dosyası okunamadı)." */
export function reportExportErrorMessage(error: unknown): string {
  const code = errorCode(error);
  if (
    code === 'DB_ERROR' ||
    code === 'INTERNAL_ERROR' ||
    code === 'SESSION_NOT_FOUND' ||
    code === 'NOT_FOUND'
  ) {
    return REPORT_GENERATION_FAILED;
  }
  return errorMessage(error);
}

/* ------------------------------------------------------------------ */
/* Round 6 (#11/#12): authorized active test                           */
/* ------------------------------------------------------------------ */

/**
 * E-23 error copy: active-test start failures use fixed copy (UX F4):
 *  - OFFLINE / ACTIVE_NETWORK -> "İnternet bağlantısı yok; aktif test başlatılamadı. …"
 *  - APPROVAL_CONTEXT_CHANGED -> "Yetki/kapsam değişti; onay ekranı yenilenmeli."
 * Everything else falls back to the shared error dictionary.
 */
export function activePrepareErrorMessage(error: unknown): string {
  const code = errorCode(error);
  if (code === 'OFFLINE' || code === 'ACTIVE_NETWORK') return ACTIVE_PREPARE_OFFLINE;
  if (code === 'APPROVAL_CONTEXT_CHANGED') return ACTIVE_PREPARE_CONTEXT_CHANGED;
  return errorMessage(error);
}

export interface ActiveRunSummaryView {
  runId: string;
  title: string;
  statusLabel: string;
  budgetUsage: string;
  findingsCount: number;
  stopLabel: string | null;
}

/** E-25 run list / history row summary. */
export function toActiveRunSummaryView(run: ActiveRun): ActiveRunSummaryView {
  return {
    runId: run.id,
    title: activeRunTitle(run),
    statusLabel: activeStopReasonLabel(run.stop_reason, run.status),
    budgetUsage: `${run.requests_sent}/${run.budget_requests}`,
    findingsCount: run.findings_count,
    stopLabel: run.stop_reason ?? null,
  };
}

export interface ActiveRunRecordView {
  authorizationLine: string;
  scopeTargets: string[];
  budgetUsage: string;
  stopStateLabel: string;
  durationLabel: string;
  classLabels: string[];
}

/** E-25 "Çalıştırma kaydı": written authorization, budget usage, stop state, duration. */
export function toActiveRunRecordView(detail: ActiveRunDetail): ActiveRunRecordView {
  const { run, authorization } = detail;
  const targets = authorization.targets;
  return {
    authorizationLine: `${authorization.accepted_by} • ${formatDateTime(authorization.accepted_at)} • ${authorization.targets.length} hedef`,
    scopeTargets: targets.map((target) => `${target.origin} (${target.path_prefix || '/'})`),
    budgetUsage: `${run.requests_sent}/${run.budget_requests}`,
    stopStateLabel: activeStopReasonLabel(run.stop_reason, run.status),
    durationLabel: formatDuration(
      run.finished_at
        ? Math.max(0, Date.parse(run.finished_at) - Date.parse(run.started_at))
        : null,
    ),
    classLabels: run.check_classes.map((cls) => activeCheckClassLabel(cls)),
  };
}

/** Evidence view for an E-25 finding or a FindingDetail.active_evidence (#11/#12). */
export function toFindingActiveEvidenceView(
  evidence: ActiveEvidence | null | undefined,
): ActiveEvidenceView | null {
  return evidence ? toActiveEvidenceView(evidence) : null;
}

/**
 * `approvals.decide` may carry an additive `active_run_id` (#11); read it
 * defensively from the result or the embedded approval row (until generated).
 */
export function readActiveRunId(result: unknown): string | null {
  if (typeof result !== 'object' || result === null) return null;
  const rec = result as Record<string, unknown>;
  if (typeof rec.active_run_id === 'string' && rec.active_run_id !== '') return rec.active_run_id;
  const approval = rec.approval;
  if (typeof approval === 'object' && approval !== null) {
    const a = approval as Record<string, unknown>;
    const inner = a.result;
    if (typeof inner === 'object' && inner !== null) {
      const r = inner as Record<string, unknown>;
      if (typeof r.active_run_id === 'string' && r.active_run_id !== '') return r.active_run_id;
    }
    if (typeof a.subject_id === 'string' && a.subject_type === 'active_run' && a.subject_id !== '') {
      return a.subject_id;
    }
  }
  return null;
}

/* ------------------------------------------------------------------ */
/* Round 7 (#13/#15): running existing .NET and Angular tests          */
/* ------------------------------------------------------------------ */

function isTestFramework(value: unknown): value is TestFramework {
  return value === 'dotnet' || value === 'angular' || value === 'angular_e2e';
}

export function readTestFramework(value: unknown): TestFramework | null {
  return isTestFramework(value) ? value : null;
}

export function readTestOutcome(value: unknown): TestOutcome | null {
  return value === 'passed' || value === 'failed' || value === 'skipped' ? value : null;
}

export function readTestRunStatus(value: unknown): TestRunStatus {
  if (typeof value !== 'string') return 'failed';
  switch (value) {
    case 'running':
    case 'completed':
    case 'failed':
    case 'cancelled':
    case 'build_failed':
    case 'runner_missing':
    case 'unsupported':
    case 'crashed':
      return value;
    default:
      return 'failed';
  }
}

function readNumberOrNull(value: unknown): number | null {
  if (typeof value === 'number' && Number.isFinite(value)) return value;
  if (typeof value === 'string' && value.trim() !== '' && Number.isFinite(Number(value))) {
    return Number(value);
  }
  return null;
}

function readStringArray(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.filter((item): item is string => typeof item === 'string' && item.trim() !== '');
  }
  if (typeof value === 'string' && value.trim() !== '') {
    try {
      const parsed: unknown = JSON.parse(value);
      if (Array.isArray(parsed)) {
        return parsed.filter((item): item is string => typeof item === 'string' && item.trim() !== '');
      }
    } catch {
      return [];
    }
  }
  return [];
}

function toTestProjectView(
  raw: unknown,
  fallbackFramework: TestFramework | null,
): TestProjectView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const framework = readTestFramework(r.framework) ?? fallbackFramework;
  const name = readString(r.name) ?? readString(r.project) ?? readString(r.path) ?? '';
  const path = readString(r.path) ?? readString(r.root) ?? readString(r.target) ?? name;
  if (framework === null || (name === '' && path === '')) return null;
  const testCount =
    readNumberOrNull(r.test_count) ??
    readNumberOrNull(r.testCount) ??
    (Array.isArray(r.tests) ? r.tests.length : null);
  return {
    name: name || path,
    path,
    framework,
    runner: readString(r.runner),
    testCount,
    supported: readBool(r.supported) ?? true,
    reasonCode: readString(r.reason_code) ?? readString(r.reason),
  };
}

/** `tests.discover` result -> E-30 view model (supported frameworks + projects). */
export function toTestDiscoveryView(raw: unknown): TestDiscoveryView {
  if (typeof raw !== 'object' || raw === null) {
    return { supportedFrameworks: [], projects: [] };
  }
  const r = raw as Record<string, unknown>;
  const supportedRaw = Array.isArray(r.supported_frameworks)
    ? r.supported_frameworks
    : Array.isArray(r.frameworks)
      ? r.frameworks
      : [];
  const supportedSet = new Set<TestFramework>(
    supportedRaw.filter((item): item is TestFramework => isTestFramework(item)),
  );
  const projects: TestProjectView[] = [];
  if (Array.isArray(r.projects)) {
    for (const item of r.projects) {
      const project = toTestProjectView(item, null);
      if (project) projects.push(project);
    }
  }
  return {
    supportedFrameworks: TEST_FRAMEWORK_ORDER.filter((framework) => supportedSet.has(framework)),
    projects,
  };
}

/** One wire or view test run -> view model (defensive across optional fields). */
export function toTestRunView(raw: unknown): TestRunView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const id = readString(r.id) ?? readString(r.run_id);
  if (id === null || id === '') return null;
  const framework = readTestFramework(r.framework) ?? 'dotnet';
  const passed = readNumberOrNull(r.totals_passed) ?? readNumberOrNull(r.passed) ?? 0;
  const failed = readNumberOrNull(r.totals_failed) ?? readNumberOrNull(r.failed) ?? 0;
  const skipped = readNumberOrNull(r.totals_skipped) ?? readNumberOrNull(r.skipped) ?? 0;
  const total = Math.max(readNumberOrNull(r.totals_total) ?? readNumberOrNull(r.total) ?? 0, passed + failed + skipped);
  return {
    id,
    sessionId: readString(r.session_id) ?? '',
    workspaceId: readString(r.workspace_id) ?? '',
    framework,
    target: readString(r.target) ?? readString(r.project_target),
    status: readTestRunStatus(r.status),
    passed,
    failed,
    skipped,
    total,
    completed: passed + failed + skipped,
    startedAt: readString(r.started_at) ?? '',
    finishedAt: readString(r.finished_at),
    durationMs: readNumberOrNull(r.duration_ms),
    errorCode: readString(r.error_code),
    errorMessage: readString(r.error_message),
  };
}

/** One wire test result -> view model (accepts both JSON names and raw column names). */
export function toTestResultView(
  raw: unknown,
  fallbackFramework: TestFramework = 'dotnet',
): TestResultView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const outcome = readTestOutcome(r.status ?? r.outcome);
  const testKey = readString(r.test_key) ?? readString(r.id);
  const name =
    readString(r.name) ?? readString(r.test_name) ?? readString(r.full_name) ?? testKey;
  if (outcome === null || name === null || name === '') return null;
  const id = readString(r.id) ?? testKey ?? name;
  const locationFile = readString(r.location_file) ?? readString(r.failure_file);
  const locationLine = readNumberOrNull(r.location_line) ?? readNumberOrNull(r.failure_line);
  const stackTrace = readString(r.stack_trace);
  return {
    id,
    runId: readString(r.run_id) ?? '',
    testKey: testKey ?? id,
    name,
    framework: readTestFramework(r.framework) ?? fallbackFramework,
    outcome,
    durationMs: readNumberOrNull(r.duration_ms),
    failureMessage: readString(r.failure_message),
    locationFile,
    locationLine,
    stackTrace: stackTrace && stackTrace.trim() !== '' ? stackTrace : null,
    remainingSteps: readStringArray(r.remaining_steps ?? r.remaining_steps_json),
    screenshotPath: readString(r.screenshot_path) ?? readString(r.screenshot_ref),
    outputExcerpt: readString(r.output_excerpt) ?? readString(r.output_tail),
    skipReason: readString(r.skip_reason),
    isGenerated: readBool(r.is_generated) ?? readBool(r.isGenerated) ?? false,
  };
}

export interface TestRunDetailView {
  run: TestRunView;
  results: TestResultView[];
}

/** `tests.get` (or `{ run, results }`) -> view model with failed tests first. */
export function toTestRunDetailView(raw: unknown): TestRunDetailView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const runRaw =
    typeof outer.run === 'object' && outer.run !== null ? (outer.run as Record<string, unknown>) : outer;
  const run = toTestRunView(runRaw);
  if (!run) return null;
  const resultList = Array.isArray(outer.results) ? outer.results : [];
  const results: TestResultView[] = [];
  for (const item of resultList) {
    const result = toTestResultView(item, run.framework);
    if (result) results.push(result);
  }
  return { run, results: sortTestResults(results) };
}

/** `tests.results` page -> view models (server order preserved: failed, skipped, passed). */
export function toTestResultListView(raw: unknown): { items: TestResultView[]; nextCursor: string | null } {
  if (typeof raw !== 'object' || raw === null) return { items: [], nextCursor: null };
  const r = raw as Record<string, unknown>;
  const list = Array.isArray(r.items) ? r.items : [];
  const items: TestResultView[] = [];
  for (const item of list) {
    const result = toTestResultView(item);
    if (result) items.push(result);
  }
  return { items, nextCursor: readString(r.next_cursor) };
}

/** `tests.history` result -> run views (newest first as sent by the core). */
export function toTestHistoryView(raw: unknown): TestRunView[] {
  const list = Array.isArray(raw)
    ? raw
    : typeof raw === 'object' && raw !== null
      ? (() => {
          const r = raw as Record<string, unknown>;
          if (Array.isArray(r.runs)) return r.runs;
          if (Array.isArray(r.items)) return r.items;
          return [];
        })()
      : [];
  const runs: TestRunView[] = [];
  for (const item of list) {
    const run = toTestRunView(item);
    if (run) runs.push(run);
  }
  return runs;
}

/**
 * Reads the run record returned by `tests.run` / `tests.cancel`, accepting
 * either the bare run or a `{ run }` envelope (BE additive tolerance).
 */
export function readTestRunFromResult(result: unknown): TestRunView | null {
  if (typeof result !== 'object' || result === null) return null;
  const r = result as Record<string, unknown>;
  if (typeof r.run === 'object' && r.run !== null) return toTestRunView(r.run);
  return toTestRunView(r);
}

/** Normalizes `tests.run`/`tests.cancel`/`tests.get` results to the wire run for the store. */
export function readTestRunWire(result: unknown): Record<string, unknown> | null {
  if (typeof result !== 'object' || result === null) return null;
  const r = result as Record<string, unknown>;
  if (typeof r.run === 'object' && r.run !== null && typeof (r.run as Record<string, unknown>).id === 'string') {
    return r.run as Record<string, unknown>;
  }
  if (typeof r.id === 'string') return r;
  return null;
}

/**
 * Honest state copy for a non-completed test run (cancelled / build_failed /
 * runner_missing / unsupported / crashed / interrupted / failed).
 */
export function testRunStateMessage(run: TestRunView): string | null {
  switch (run.status) {
    case 'build_failed':
      return run.errorMessage && run.errorMessage.trim() !== ''
        ? run.errorMessage
        : TESTS_BUILD_FAILED_GENERIC;
    case 'runner_missing':
      return errorMessage({
        code:
          run.errorCode ?? (run.framework === 'angular_e2e' ? 'PLAYWRIGHT_UNAVAILABLE' : 'RUNNER_MISSING'),
      });
    case 'unsupported':
      return run.errorCode
        ? errorMessage({ code: run.errorCode })
        : run.framework === 'angular_e2e'
          ? TESTS_E2E_UNSUPPORTED
          : TESTS_UNSUPPORTED_RUNNER;
    case 'crashed':
      return testCrashedMessage(run.completed);
    case 'cancelled':
      return testCancelledMessage(run.completed);
    case 'failed':
      return run.errorCode ? errorMessage({ code: run.errorCode }) : TESTS_RUN_FAILED_GENERIC;
    default:
      return null;
  }
}

/** Unsupported-project copy for E-30 (backlog #13/#15 fixed set line). */
export function testUnsupportedProjectMessage(): string {
  return TESTS_UNSUPPORTED_PROJECT;
}

export function testResultFilterLabel(filter: TestResultFilter): string {
  if (filter === 'failed') return TESTS_FILTER_FAILED;
  if (filter === 'skipped') return TESTS_FILTER_SKIPPED;
  return TESTS_FILTER_ALL;
}

/* ------------------------------------------------------------------ */
/* Round 8 (#14/#16): AI test generation and failed-test fix           */
/* ------------------------------------------------------------------ */

export function readTestGenerationTarget(value: unknown): TestGenerationTarget {
  return value === 'angular_e2e' ? 'angular_e2e' : 'dotnet';
}

export interface TestWriteFileView {
  path: string;
  fileName: string;
  changeType: 'add' | 'modify';
  isNew: boolean;
  contentSha256: string;
  content: string;
  diff: string;
  /** True when this modify changes an existing test file's expectation (#14/#16). */
  expectationChanged: boolean;
  added: number;
  removed: number;
  lines: FixLineView[];
}

/** One proposed generated test file (`TestWriteFile` / `GeneratedTestFile`): new files render their content as added lines. */
export function toTestWriteFileView(raw: unknown): TestWriteFileView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const path = readString(r.path) ?? '';
  if (path === '') return null;
  const isNew = readBool(r.is_new) ?? readString(r.change_type) !== 'modify';
  const changeType: 'add' | 'modify' = isNew ? 'add' : 'modify';
  const content = readString(r.content) ?? '';
  const diff = readString(r.diff) ?? '';
  let lines = diff.trim() !== '' ? toFixLines(diff) : [];
  if (lines.length === 0 && content !== '') {
    lines = content.split(/\r?\n/).map((text, index) => ({
      kind: 'add' as const,
      marker: '+' as const,
      spokenKind: 'Eklendi' as const,
      oldLine: null,
      newLine: index + 1,
      text,
    }));
  }
  const added = lines.filter((line) => line.kind === 'add').length;
  const removed = lines.filter((line) => line.kind === 'del').length;
  return {
    path,
    fileName: path.slice(path.lastIndexOf('/') + 1),
    changeType,
    isNew,
    contentSha256: readString(r.content_sha256) ?? readString(r.contentSha256) ?? '',
    content,
    diff,
    expectationChanged: readBool(r.expectation_changed) ?? readBool(r.expectationChanged) ?? false,
    added,
    removed,
    lines,
  };
}

export interface TestWritePayloadView {
  kind: string;
  generatedTestId: string;
  target: TestGenerationTarget;
  sessionId: string;
  testEnvUrl: string | null;
  testProject: string;
  files: TestWriteFileView[];
  runAfterApproval: boolean;
  testExpectationChanged: boolean;
  expectationChangeFiles: string[];
  requiresConfirmations: string[];
  statements: string[];
  reversibility: string;
}

function readStringList(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];
}

function toTestWritePayloadView(raw: unknown): TestWritePayloadView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const rawFiles = Array.isArray(r.files) ? r.files : [];
  const files = rawFiles
    .map((file) => toTestWriteFileView(file))
    .filter((file): file is TestWriteFileView => file !== null);
  const expectationFiles = readStringList(r.expectation_change_files ?? r.expectationChangeFiles);
  const requires = readStringList(r.requires_confirmations ?? r.requiresConfirmations);
  const testExpectationChanged =
    readBool(r.test_expectation_changed) ??
    readBool(r.testExpectationChanged) ??
    requires.includes('test_expectation_change');
  return {
    kind: readString(r.kind) ?? 'test_write',
    generatedTestId: readString(r.generated_test_id) ?? readString(r.generatedTestId) ?? '',
    target: readTestGenerationTarget(r.target),
    sessionId: readString(r.session_id) ?? readString(r.sessionId) ?? '',
    testEnvUrl: readString(r.test_env_url) ?? readString(r.testEnvUrl),
    testProject: readString(r.test_project) ?? readString(r.testProject) ?? '',
    files,
    runAfterApproval: readBool(r.run_after_approval) ?? readBool(r.runAfterApproval) ?? true,
    testExpectationChanged: testExpectationChanged === true || requires.includes('test_expectation_change'),
    expectationChangeFiles: expectationFiles,
    requiresConfirmations: requires,
    statements: readStringList(r.statements),
    reversibility: readString(r.reversibility) ?? '',
  };
}

export interface GeneratedTestView {
  id: string;
  sessionId: string;
  target: TestGenerationTarget;
  selection: TestGenerateSelection;
  files: TestWriteFileView[];
  state: string;
  approvalId: string | null;
  snapshotId: string | null;
  aiCallId: string | null;
  runId: string | null;
  testExpectationChanged: boolean;
  expectationChangeFiles: string[];
  createdAt: string | null;
  writtenAt: string | null;
}

function toSelectionView(raw: unknown): TestGenerateSelection {
  if (typeof raw !== 'object' || raw === null) return {};
  const r = raw as Record<string, unknown>;
  const methods: ReadonlyArray<string> = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];
  const endpoints = Array.isArray(r.endpoints)
    ? r.endpoints
        .map((item) => {
          if (typeof item !== 'object' || item === null) return null;
          const e = item as Record<string, unknown>;
          const method = readString(e.method);
          const path = readString(e.path);
          if (!method || !path || !methods.includes(method)) return null;
          const description = readString(e.description);
          return {
            method: method as TestEndpointSelection['method'],
            path,
            ...(description ? { description } : {}),
          };
        })
        .filter((item): item is TestEndpointSelection => item !== null)
    : [];
  const modules = Array.isArray(r.modules)
    ? r.modules
        .map((item) => {
          if (typeof item !== 'object' || item === null) return null;
          const m = item as Record<string, unknown>;
          const name = readString(m.name);
          if (!name) return null;
          const description = readString(m.description);
          return { name, ...(description ? { description } : {}) };
        })
        .filter((item): item is TestModuleSelection => item !== null)
    : [];
  const project = readString(r.project);
  const testEnvUrl = readString(r.test_env_url) ?? readString(r.testEnvUrl);
  const baseUrl = readString(r.base_url) ?? readString(r.baseUrl);
  const flows = Array.isArray(r.flows)
    ? r.flows
        .map((item) => {
          if (typeof item !== 'object' || item === null) return null;
          const f = item as Record<string, unknown>;
          const name = readString(f.name);
          const description = readString(f.description);
          if (!name || !description) return null;
          return { name, description };
        })
        .filter((item): item is TestFlowSelection => item !== null)
    : [];
  return {
    ...(endpoints.length > 0 ? { endpoints } : {}),
    ...(modules.length > 0 ? { modules } : {}),
    ...(project ? { project } : {}),
    ...(testEnvUrl ? { test_env_url: testEnvUrl } : {}),
    ...(baseUrl ? { base_url: baseUrl } : {}),
    ...(flows.length > 0 ? { flows } : {}),
  };
}

/** `tests.generate.get` result (`GeneratedTest`) -> view model. */
export function toGeneratedTestView(raw: unknown): GeneratedTestView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const r =
    typeof outer.generated_test === 'object' && outer.generated_test !== null
      ? (outer.generated_test as Record<string, unknown>)
      : outer;
  const id = readString(r.id) ?? readString(r.generated_test_id) ?? readString(r.generatedTestId);
  if (id === null || id === '') return null;
  const rawFiles = Array.isArray(r.files) ? r.files : [];
  const files = rawFiles
    .map((file) => toTestWriteFileView(file))
    .filter((file): file is TestWriteFileView => file !== null);
  return {
    id,
    sessionId: readString(r.session_id) ?? '',
    target: readTestGenerationTarget(r.target),
    selection: toSelectionView(r.selection),
    files,
    state: readString(r.state) ?? 'proposed',
    approvalId: readString(r.approval_id),
    snapshotId: readString(r.snapshot_id),
    aiCallId: readString(r.ai_call_id),
    runId: readString(r.run_id),
    testExpectationChanged: readBool(r.test_expectation_changed) ?? false,
    expectationChangeFiles: readStringList(r.expectation_change_files),
    createdAt: readString(r.created_at),
    writtenAt: readString(r.written_at),
  };
}

/** `tests.generate.prepareWrite` result (`{approval_id, payload}`) -> E-32 view model. */
export function toTestWriteApprovalView(raw: unknown): {
  approvalId: string;
  payload: TestWritePayloadView | null;
} | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const r =
    typeof outer.approval === 'object' && outer.approval !== null
      ? (outer.approval as Record<string, unknown>)
      : outer;
  const approvalId = readString(r.approval_id) ?? readString(outer.approval_id);
  if (approvalId === null) return null;
  const payloadRaw =
    typeof r.payload === 'object' && r.payload !== null
      ? r.payload
      : typeof outer.payload === 'object' && outer.payload !== null
        ? outer.payload
        : r;
  return { approvalId, payload: toTestWritePayloadView(payloadRaw) };
}

/** `ai.decide` result: generated test id for `generate_tests` calls (#14). */
export function readGeneratedTestIdFromDecision(result: unknown): string | null {
  if (typeof result !== 'object' || result === null) return null;
  const rec = result as Record<string, unknown>;
  const direct = readString(rec.generated_test_id) ?? readString(rec.generatedTestId);
  if (direct) return direct;
  const approval = rec.approval;
  if (typeof approval === 'object' && approval !== null) {
    const a = approval as Record<string, unknown>;
    const inner = a.result;
    if (typeof inner === 'object' && inner !== null) {
      const r = inner as Record<string, unknown>;
      const nested = readString(r.generated_test_id) ?? readString(r.generatedTestId);
      if (nested) return nested;
    }
    if (a.subject_type === 'generated_test') return readString(a.subject_id);
  }
  return null;
}

/** `approvals.decide` result: started test run id (generated run or single-test rerun). */
export function readTestRunIdFromDecision(result: unknown): string | null {
  if (typeof result !== 'object' || result === null) return null;
  const rec = result as Record<string, unknown>;
  const direct = readString(rec.test_run_id) ?? readString(rec.testRunId);
  if (direct) return direct;
  const approval = rec.approval;
  if (typeof approval === 'object' && approval !== null) {
    const a = approval as Record<string, unknown>;
    const inner = a.result;
    if (typeof inner === 'object' && inner !== null) {
      const r = inner as Record<string, unknown>;
      const nested =
        readString(r.test_run_id) ?? readString(r.rerun_run_id) ?? readString(r.testRunId);
      if (nested) return nested;
    }
  }
  return null;
}

/** Converts proposed generated test files to the shared B-02 diff viewer model. */
export function testWriteFilesToFixFiles(files: readonly TestWriteFileView[]): FixFileView[] {
  return files.map((file) => ({
    path: file.path,
    fileName: file.fileName,
    changeType: file.isNew ? 'new' : 'modify',
    added: file.added,
    removed: file.removed,
    isTestFile: true,
    lines: file.lines,
  }));
}

/** #17: `tests.screenshot` result -> view model (only image data URLs are rendered). */
export interface TestScreenshotView {
  resultId: string;
  mime: string;
  dataUrl: string;
  bytes: number;
}

export function toTestScreenshotView(raw: unknown): TestScreenshotView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const dataUrl = readString(r.data_url) ?? readString(r.dataUrl);
  if (dataUrl === null || !isImageDataUrl(dataUrl)) return null;
  const mime = readString(r.mime) ?? 'image/png';
  const match = /^data:(image\/[a-z0-9.+-]+);base64,/i.exec(dataUrl);
  return {
    resultId: readString(r.test_result_id) ?? readString(r.result_id) ?? '',
    mime: match ? match[1]! : mime,
    dataUrl,
    bytes: readNumberOrNull(r.bytes) ?? 0,
  };
}

/** #14/#17: context-aware error copy for the test-generation flow (explains guard/selection errors). */
export function testGenerationErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  if (like.code === 'FIX_GUARD_BLOCKED') {
    return 'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.';
  }
  if (like.code === 'TEST_FRAMEWORK_UNSUPPORTED') {
    const details =
      typeof like.details === 'object' && like.details !== null
        ? (like.details as Record<string, unknown>)
        : {};
    if (details.target === 'angular_e2e' || details.framework === 'angular_e2e') {
      return 'Bu proje bir Angular projesi değil veya Angular test projesi bulunamadı. Desteklenen ilk set: .NET/C# + Angular/TypeScript.';
    }
  }
  if (like.code === 'INVALID_PARAMS') {
    const details =
      typeof like.details === 'object' && like.details !== null
        ? (like.details as Record<string, unknown>)
        : {};
    const field = readString(details.field);
    if (field === 'selection.base_url') {
      return 'Başlangıç adresi geçersiz veya eksik. Adres tam bir http(s) URL olmalı (ör. http://localhost:4200).';
    }
    if (field === 'selection.flows' || field === 'selection.flow') {
      return 'Kullanıcı akışları geçersiz veya eksik. En az bir akış gerekli; akış adı en fazla 80, adımlar en fazla 2000 karakter olmalı.';
    }
    if (field === 'selection' || field?.startsWith('selection.')) {
      return 'Seçim geçersiz veya eksik. Uç nokta yolu / ile başlamalı; API testleri için test ortamı adresi gerekli.';
    }
  }
  return userMessageForError(like);
}

/** #16: context-aware error copy for the failed-test fix flow (test-result specific reasons). */
export function testFixErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  if (like.code === 'FIX_NOT_APPLICABLE') {
    const details =
      typeof like.details === 'object' && like.details !== null
        ? (like.details as Record<string, unknown>)
        : {};
    if (readString(details.test_result_id)) {
      return 'Bu test için AI düzeltmesi uygulanamaz (test başarısız değil veya desteklenen .NET testi değil). Durum değişmedi.';
    }
  }
  if (like.code === 'FIX_BAD_RESPONSE') {
    return 'Öneri üretilemedi: AI yanıtı uygulanabilir bir düzeltme içermiyor. Yeniden deneyin.';
  }
  return userMessageForError(like);
}

/* ------------------------------------------------------------------ */
/* Round 10 (#18/#19/#20): package inventory, update, post-update fix  */
/* ------------------------------------------------------------------ */

const PACKAGE_SEVERITIES: readonly PackageSeverity[] = [
  'critical',
  'high',
  'medium',
  'low',
  'info',
  'unknown',
];
const PACKAGE_UPDATE_TYPES: readonly PackageUpdateType[] = ['none', 'patch', 'minor', 'major', 'unknown'];
const PACKAGE_KNOWLEDGE_VALUES: readonly PackageKnowledge[] = ['known', 'partial', 'unknown'];
const UPDATE_STEP_STATUSES: readonly PackageUpdateStepStatus[] = [
  'pending',
  'running',
  'done',
  'failed',
  'skipped',
];

function readPackageSeverity(value: unknown): PackageSeverity {
  return typeof value === 'string' && (PACKAGE_SEVERITIES as readonly string[]).includes(value)
    ? (value as PackageSeverity)
    : 'unknown';
}

function readPackageUpdateType(value: unknown): PackageUpdateType {
  return typeof value === 'string' && (PACKAGE_UPDATE_TYPES as readonly string[]).includes(value)
    ? (value as PackageUpdateType)
    : 'unknown';
}

function readPackageKnowledge(value: unknown): PackageKnowledge {
  return typeof value === 'string' && (PACKAGE_KNOWLEDGE_VALUES as readonly string[]).includes(value)
    ? (value as PackageKnowledge)
    : 'unknown';
}

function readPackageEcosystem(value: unknown): PackageEcosystem {
  return value === 'npm' ? 'npm' : 'nuget';
}

function readStepStatus(value: unknown): PackageUpdateStepStatus {
  return typeof value === 'string' && (UPDATE_STEP_STATUSES as readonly string[]).includes(value)
    ? (value as PackageUpdateStepStatus)
    : 'pending';
}

/**
 * Row-level exploit tags: "KEV" / "EPSS %0,4" when known, otherwise the honest
 * "KEV: bilinmiyor" / "EPSS: bilinmiyor" (never guessed).
 */
function advisoryExploitTags(advisories: readonly PackageAdvisoryView[]): string[] {
  if (advisories.length === 0) return [];
  const tags: string[] = [];
  if (advisories.some((a) => a.kev === true)) tags.push('KEV');
  else if (advisories.some((a) => a.kev === false)) tags.push('KEV: hayır');
  else tags.push('KEV: bilinmiyor');
  const epss = advisories.find((a) => a.epssScore !== null)?.epssScore ?? null;
  tags.push(epss !== null ? formatEpss(epss) : 'EPSS: bilinmiyor');
  return tags;
}

export function toPackageAdvisoryView(raw: unknown): PackageAdvisoryView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Partial<PackageAdvisory> & Record<string, unknown>;
  const osvId = readString(r.osv_id) ?? readString(r.osvId);
  if (osvId === null) return null;
  const severity = readPackageSeverity(r.severity);
  const knowledge = readPackageKnowledge(r.knowledge);
  const kev = readBool(r.kev);
  const cvssScore = readNumber(r.cvss_score);
  const epssScore = readNumber(r.epss_score);
  const cveIds = readStringArray(r.cve_ids);
  const aliases = readStringArray(r.aliases);
  const severityLabel = packageSeverityLabel(severity);
  const idLabel = cveIds[0] ?? osvId;
  return {
    osvId,
    aliases,
    cveIds,
    summary: readString(r.summary),
    severity,
    severityLabel,
    cvssScore,
    cvssVector: readString(r.cvss_vector),
    kev,
    kevDueDate: readString(r.kev_due_date),
    epssScore,
    epssPercentile: readNumber(r.epss_percentile),
    fixedVersions: readStringArray(r.fixed_versions),
    kbSnapshotVersion: readString(r.kb_snapshot_version) ?? '',
    knowledge,
    titleLine: `${idLabel} · ${severityLabel}`,
    kevLabel: formatKev(kev),
    epssLabel: formatEpss(epssScore),
    knowledgeLabel: packageKnowledgeLabel(knowledge),
  };
}

function toPackageItemView(raw: unknown): PackageItemView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Partial<PackageInventoryItem> & Record<string, unknown>;
  const id = readString(r.id);
  const name = readString(r.name);
  if (id === null || name === null) return null;
  const advisories = (Array.isArray(r.advisories) ? r.advisories : [])
    .map((item) => toPackageAdvisoryView(item))
    .filter((item): item is PackageAdvisoryView => item !== null);
  const installedVersion = readString(r.installed_version);
  const proposedVersion = readString(r.proposed_version);
  const updateType = readPackageUpdateType(r.update_type);
  const knowledge = readPackageKnowledge(r.knowledge);
  const latestSource = readString(r.latest_source) ?? 'unknown';
  const advisoryCount = readNumber(r.advisory_count) ?? advisories.length;
  const isOutdated = readBool(r.is_outdated) ?? false;
  const sortedBySeverity = [...advisories].sort(
    (a, b) => severityRank(b.severity) - severityRank(a.severity),
  );
  const advisoryLevel: PackageSeverity = sortedBySeverity[0]?.severity ?? 'unknown';
  let advisoryBadge: string;
  if (advisoryCount > 0 || advisories.length > 0) {
    advisoryBadge = `${Math.max(advisoryCount, advisories.length)} açık · ${packageSeverityLabel(advisoryLevel)}`;
  } else if (knowledge === 'unknown') {
    advisoryBadge = PKG_UNKNOWN;
  } else if (knowledge === 'partial') {
    advisoryBadge = `açık yok (${packageKnowledgeLabel(knowledge)} bilgi)`;
  } else {
    advisoryBadge = 'açık yok';
  }
  const exploitTags = advisoryExploitTags(advisories);
  const selectable =
    proposedVersion !== null &&
    proposedVersion !== installedVersion &&
    updateType !== 'none';
  const typeLabel = updateTypeLabel(updateType);
  const sourceLabel = packageSourceLabel(latestSource);
  let sourceNote: string | null = null;
  if (latestSource === 'kb') sourceNote = 'öneri bilgi tabanından (çevrimdışı)';
  else if (latestSource === 'unknown') {
    sourceNote = proposedVersion
      ? 'öneri bilgi tabanından (çevrimdışı)'
      : 'çevrimdışı: öneri için kayıt defteri yok; bilgi tabanı kullanılıyor';
  }
  const rowSummaryParts = [
    `${name} ${installedVersion ?? '—'} → ${selectable ? (proposedVersion as string) : 'öneri yok'} (${typeLabel})`,
    advisoryBadge,
    ...exploitTags,
  ];
  return {
    id,
    ecosystem: readPackageEcosystem(r.ecosystem),
    name,
    installedVersion,
    requestedRange: readString(r.requested_range),
    isDirect: readBool(r.is_direct) ?? true,
    isDev: readBool(r.is_dev) ?? false,
    latestVersion: readString(r.latest_version),
    latestSource,
    proposedVersion,
    updateType,
    isOutdated,
    advisoryCount,
    sourceFile: readString(r.source_file),
    dependencyKind: readString(r.dependency_kind),
    knowledge,
    advisories,
    selectable,
    advisoryBadge,
    advisoryLevel,
    exploitTags,
    updateTypeLabel: typeLabel,
    sourceLabel,
    sourceNote,
    rowSummary: rowSummaryParts.join(' · '),
  };
}

/** `packages.inventory.latest` / `refresh` / `get` result (`{inventory}`) → E-26 view model. */
export function toPackageInventoryView(raw: unknown): PackageInventoryView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const r =
    typeof outer.inventory === 'object' && outer.inventory !== null
      ? (outer.inventory as Record<string, unknown>)
      : outer;
  const id = readString(r.id);
  if (id === null) return null;
  const items = (Array.isArray(r.items) ? r.items : [])
    .map((item) => toPackageItemView(item))
    .filter((item): item is PackageItemView => item !== null);
  // BE `dotnet_tfm` is one entry per .csproj: `{project, tfms[]}`.
  const projects = (Array.isArray(r.dotnet_tfm) ? r.dotnet_tfm : [])
    .map((raw) => {
      if (typeof raw !== 'object' || raw === null) return null;
      const t = raw as Record<string, unknown>;
      return { project: readString(t.project) ?? '', tfms: readStringArray(t.tfms) };
    })
    .filter((entry): entry is { project: string; tfms: string[] } => entry !== null);
  const tfmList = [...new Set(projects.flatMap((entry) => entry.tfms))];
  const dotnetTfm =
    tfmList.length > 0
      ? tfmList.join(', ')
      : typeof r.dotnet_tfm === 'string'
        ? readString(r.dotnet_tfm)
        : null;
  const sdkRaw =
    typeof r.dotnet_sdk === 'object' && r.dotnet_sdk !== null
      ? (r.dotnet_sdk as Record<string, unknown>)
      : null;
  const guidanceRaw =
    typeof r.sdk_guidance === 'object' && r.sdk_guidance !== null
      ? (r.sdk_guidance as Record<string, unknown>)
      : null;
  const sdkGuidance: PackageSdkGuidanceView | null = guidanceRaw
    ? {
        status: readString(guidanceRaw.status) ?? 'ok',
        message: readString(guidanceRaw.message) ?? '',
        guidance: readString(guidanceRaw.guidance),
      }
    : null;
  const summaryRaw =
    typeof r.summary === 'object' && r.summary !== null
      ? (r.summary as Record<string, unknown>)
      : null;
  const computedVuln = items.filter((i) => i.advisoryCount > 0 || i.advisories.length > 0).length;
  const computedOutdated = items.filter((i) => i.selectable).length;
  return {
    id,
    sessionId: readString(r.session_id) ?? '',
    state: readString(r.state) ?? 'complete',
    dotnetTfm,
    dotnetSdk: sdkRaw
      ? {
          globalJsonPin: readString(sdkRaw.global_json_pin),
          installedSdks: readStringArray(sdkRaw.installed_sdks),
          installedRuntimes: readStringArray(sdkRaw.installed_runtimes),
        }
      : null,
    sdkGuidance,
    angularVersion: readString(r.angular_version),
    lockfiles: readStringArray(r.lockfiles),
    summary: {
      totalItems: readNumber(summaryRaw?.total_items) ?? items.length,
      vulnItems: readNumber(summaryRaw?.vuln_items) ?? computedVuln,
      outdatedItems: readNumber(summaryRaw?.outdated_items) ?? computedOutdated,
    },
    createdAt: readString(r.created_at) ?? '',
    items,
  };
}

function toPackageUpdateItemView(raw: unknown): PackageUpdateItemView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Partial<PackageUpdateItem> & Record<string, unknown>;
  const name = readString(r.package);
  const toVersion = readString(r.to_version);
  if (name === null || toVersion === null) return null;
  const updateType = readPackageUpdateType(r.update_type);
  return {
    package: name,
    ecosystem: readPackageEcosystem(r.ecosystem),
    fromVersion: readString(r.from_version),
    toVersion,
    updateType,
    updateTypeLabel: updateTypeLabel(updateType),
  };
}

function toPackageUpdateFileView(raw: unknown): PackageUpdateFileView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const path = readString(r.path);
  if (path === null) return null;
  const changeType = readString(r.change_type);
  return {
    path,
    changeType,
    changeLabel: packageChangeTypeLabel(changeType),
    beforeShaShort: shortHash(readString(r.before_sha256)),
    afterShaShort: shortHash(readString(r.after_sha256)),
  };
}

function toPackageUpdateStepView(raw: unknown): PackageUpdateStepView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Partial<PackageUpdateStep> & Record<string, unknown>;
  const step = readString(r.step);
  if (step === null) return null;
  const status = readStepStatus(r.status);
  return {
    step,
    label: packageStepLabel(step),
    status,
    statusLabel: packageStepStatusLabel(status),
    message: readString(r.message),
  };
}

function toPackageTestSummary(raw: unknown): PackageUpdateTestSummary | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const passed = readNumber(r.passed) ?? 0;
  const failed = readNumber(r.failed) ?? 0;
  const skipped = readNumber(r.skipped) ?? 0;
  const total = readNumber(r.total) ?? passed + failed + skipped;
  return { passed, failed, skipped, total };
}

/** Normalises `PackageUpdate.diff` (unified diff string / string lines / file objects) to B-02 files. */
function toPackageDiffFiles(rawDiff: unknown, rawFiles: unknown): FixFileView[] {
  const filesFallback = Array.isArray(rawFiles)
    ? rawFiles
        .map((file) => (typeof file === 'object' && file !== null ? readString((file as Record<string, unknown>).path) : null))
        .filter((path): path is string => path !== null)
    : [];
  const fallbackPath = filesFallback.length > 0 ? filesFallback.join(', ') : 'Bağımlılık dosyaları';
  const list: FixFileView[] = [];
  const pushFile = (value: unknown, path: string): void => {
    const view = toFixFileView(value, path);
    if (view) list.push(view);
  };
  if (typeof rawDiff === 'string') {
    if (rawDiff.trim() !== '') {
      // Split per-file unified diff sections (`--- a/...`) and drop the
      // `---`/`+++`/`@@` header lines so only content lines reach the B-02 viewer.
      const sections = rawDiff.split(/\r?\n(?=--- )/).filter((part) => part.trim() !== '');
      for (const section of sections) {
        const header = /^--- (?:a\/)?(.+)$/m.exec(section);
        const path = header?.[1]?.trim() || fallbackPath;
        const body = section
          .split(/\r?\n/)
          .filter(
            (line) => !line.startsWith('--- ') && !line.startsWith('+++ ') && !line.startsWith('@@'),
          )
          .join('\n');
        pushFile({ path, change_type: 'modify', diff: body }, path);
      }
    }
  } else if (Array.isArray(rawDiff)) {
    const stringLines = rawDiff.filter((line): line is string => typeof line === 'string');
    const objects = rawDiff.filter(
      (line): line is Record<string, unknown> => typeof line === 'object' && line !== null,
    );
    if (objects.length > 0) {
      for (const obj of objects) {
        const path = readString(obj.path) ?? fallbackPath;
        pushFile(obj, path);
      }
    } else if (stringLines.length > 0) {
      pushFile({ path: fallbackPath, change_type: 'modify', diff: stringLines }, fallbackPath);
    }
  } else if (typeof rawDiff === 'object' && rawDiff !== null) {
    const d = rawDiff as Record<string, unknown>;
    if (Array.isArray(d.files)) {
      for (const file of d.files) {
        const path =
          typeof file === 'object' && file !== null
            ? (readString((file as Record<string, unknown>).path) ?? fallbackPath)
            : fallbackPath;
        pushFile(file, path);
      }
    } else {
      const path = readString(d.path) ?? fallbackPath;
      pushFile(d, path);
    }
  }
  return list;
}

/** `packages.update.get` / `revert` (`PackageUpdate`) → E-28 view model. */
export function toPackageUpdateView(raw: unknown): PackageUpdateView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const r =
    typeof outer.update === 'object' && outer.update !== null
      ? (outer.update as Record<string, unknown>)
      : outer;
  const id = readString(r.id);
  if (id === null) return null;
  const items = (Array.isArray(r.items) ? r.items : [])
    .map((item) => toPackageUpdateItemView(item))
    .filter((item): item is PackageUpdateItemView => item !== null);
  const files = (Array.isArray(r.files) ? r.files : [])
    .map((file) => toPackageUpdateFileView(file))
    .filter((file): file is PackageUpdateFileView => file !== null);
  const steps = (Array.isArray(r.steps) ? r.steps : [])
    .map((step) => toPackageUpdateStepView(step))
    .filter((step): step is PackageUpdateStepView => step !== null);
  return {
    id,
    inventoryId: readString(r.inventory_id) ?? '',
    state: readString(r.state) ?? 'proposed',
    hasMajor: readBool(r.has_major) ?? items.some((item) => item.updateType === 'major'),
    items,
    files,
    steps,
    diffFiles: toPackageDiffFiles(r.diff, r.files),
    buildOk: readBool(r.build_ok),
    testSummary: toPackageTestSummary(r.test_summary),
    errorMessage: readString(r.error_message),
    guidance: readString(r.guidance),
    fixId: readString(r.fix_id),
    createdAt: readString(r.created_at) ?? '',
    startedAt: readString(r.started_at),
    finishedAt: readString(r.finished_at),
    revertedAt: readString(r.reverted_at),
  };
}

/** `packages.prepareUpdate` (`{approval_id, payload}`) → E-27 view model. */
export function toPackageUpdatePayloadView(raw: unknown): PackageUpdatePayloadView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const p =
    typeof outer.payload === 'object' && outer.payload !== null
      ? (outer.payload as Record<string, unknown>)
      : outer;
  const updateId = readString(p.update_id);
  if (updateId === null) return null;
  const items = (Array.isArray(p.items) ? p.items : [])
    .map((raw) => {
      if (typeof raw !== 'object' || raw === null) return null;
      const item = raw as Record<string, unknown>;
      const name = readString(item.package);
      const toVersion = readString(item.to_version);
      if (name === null || toVersion === null) return null;
      const updateType = readPackageUpdateType(item.update_type);
      return {
        package: name,
        ecosystem: readPackageEcosystem(item.ecosystem),
        fromVersion: readString(item.from_version),
        toVersion,
        updateType,
        updateTypeLabel: updateTypeLabel(updateType),
      };
    })
    .filter((item): item is PackageUpdateItemView => item !== null);
  const files = (Array.isArray(p.files) ? p.files : [])
    .map((file) => toPackageUpdateFileView(file))
    .filter((file): file is PackageUpdateFileView => file !== null);
  const steps = readStringArray(p.steps).map((step) => packageStepLabel(step));
  return {
    updateId,
    inventoryId: readString(p.inventory_id) ?? '',
    items,
    files,
    hasMajor: readBool(p.has_major) ?? items.some((item) => item.updateType === 'major'),
    steps,
    reversibilityNote: readString(p.reversibility_note) ?? readString(p.reversibility),
    statements: readStringArray(p.statements),
  };
}

/** #20: context-aware error copy for the post-update AI fix flow. */
export function packageFixErrorMessage(error: unknown): string {
  const like = toErrorLike(error);
  if (like.code === 'FIX_GUARD_BLOCKED' || like.code === 'GUARD_BLOCKED') {
    return PKG_FIX_GUARD_BLOCKED;
  }
  if (like.code === 'UPDATE_FIX_BAD_RESPONSE' || like.code === 'FIX_BAD_RESPONSE') {
    return 'AI yanıtı uygulanabilir bir düzeltme içermiyor; dosyalarda değişiklik yok. Yeniden deneyin.';
  }
  return userMessageForError(like);
}

/* Re-export view-model types consumed by the E-26...E-29 screens. */
export type {
  PackageAdvisoryView,
  PackageInventoryView,
  PackageItemView,
  PackageSdkGuidanceView,
  PackageUpdateFileView,
  PackageUpdateItemView,
  PackageUpdatePayloadView,
  PackageUpdateStepView,
  PackageUpdateView,
  PackageResultKind,
  PackageFilter,
  PackageFixOutcome,
} from '../domain/packages';

/* ------------------------------------------------------------------ */
/* Round 11 (#21/#22/#23): Git/CI approvals, PR/CI views and errors     */
/* ------------------------------------------------------------------ */

export interface GitBranchPayloadView {
  name: string;
  fromBranch: string;
  remote: GitRemote;
  statements: string[];
  workspaceName: string | null;
}

export interface GitCommitPayloadView {
  files: string[];
  changes: GitChange[];
  branch: string;
  message: string;
  remote: GitRemote;
  diffSummary: { filesChanged: number; added: number; removed: number } | null;
  statements: string[];
  workspaceName: string | null;
}

export interface GitPushPayloadView {
  branch: string;
  remote: GitRemote;
  commitSha: string;
  commitSubject: string;
  statements: string[];
  workspaceName: string | null;
}

export interface GitPrPayloadView {
  title: string;
  body: string;
  head: string;
  base: string;
  remote: GitRemote;
  files: string[];
  commitSha: string;
  includeEvidence: boolean;
  evidenceSummary: string | null;
  statements: string[];
  workspaceName: string | null;
}

/** Hashed approval payload of the four `git_*` approval kinds (E-36/E-37/E-38 + E-40 steps). */
export type GitApprovalPayloadView =
  | { kind: 'git_branch_create'; branch: GitBranchPayloadView }
  | { kind: 'git_commit'; commit: GitCommitPayloadView }
  | { kind: 'git_push'; push: GitPushPayloadView }
  | { kind: 'git_pr_create'; pr: GitPrPayloadView };

function readRecord(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : {};
}

function readGitRemote(raw: unknown): GitRemote {
  const r = readRecord(raw);
  const kind: GitRemote['kind'] = r.kind === 'github' || r.kind === 'other' ? r.kind : 'none';
  const remote: GitRemote = { kind };
  const name = readString(r.name);
  const url = readString(r.url_sanitized);
  const owner = readString(r.owner);
  const repo = readString(r.repo);
  const host = readString(r.host);
  if (name !== null) remote.name = name;
  if (url !== null) remote.url_sanitized = url;
  if (owner !== null) remote.owner = owner;
  if (repo !== null) remote.repo = repo;
  if (host !== null) remote.host = host;
  return remote;
}

function readGitChange(raw: unknown): GitChange | null {
  const r = readRecord(raw);
  const path = readString(r.path);
  if (path === null) return null;
  const statusRaw = r.status;
  const status: GitChange['status'] =
    statusRaw === 'added' ||
    statusRaw === 'deleted' ||
    statusRaw === 'renamed' ||
    statusRaw === 'untracked'
      ? statusRaw
      : 'modified';
  const change: GitChange = { path, status };
  const added = readNumber(r.added);
  const removed = readNumber(r.removed);
  if (added !== null) change.added = added;
  if (removed !== null) change.removed = removed;
  return change;
}

function readGitChanges(raw: unknown): GitChange[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map((item) => readGitChange(item))
    .filter((item): item is GitChange => item !== null);
}

function readGitDiffSummary(raw: unknown): { filesChanged: number; added: number; removed: number } | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const filesChanged = readNumber(r.files_changed);
  if (filesChanged === null) return null;
  return {
    filesChanged,
    added: readNumber(r.added) ?? 0,
    removed: readNumber(r.removed) ?? 0,
  };
}

/**
 * Parses the `payload` of `git.prepare*` / `autoPlan.prepareStep` into the
 * typed view model of the matching `git_*` approval kind. The `kind` field is
 * authoritative; when absent it is inferred from the payload shape.
 */
export function toGitApprovalPayloadView(raw: unknown): GitApprovalPayloadView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const p = raw as Record<string, unknown>;
  const workspaceName = readString(p.workspace_name);
  const remote = readGitRemote(p.remote);
  const statements = readStringArray(p.statements);
  const kind = readString(p.kind);
  const inferred =
    kind ??
    (readString(p.title) !== null
      ? 'git_pr_create'
      : readString(p.message) !== null || Array.isArray(p.changes)
        ? 'git_commit'
        : readString(p.name) !== null
          ? 'git_branch_create'
          : readString(p.commit_sha) !== null
            ? 'git_push'
            : null);
  if (inferred === 'git_branch_create') {
    const name = readString(p.name);
    if (name === null) return null;
    return {
      kind: 'git_branch_create',
      branch: {
        name,
        fromBranch: readString(p.from_branch) ?? '—',
        remote,
        statements,
        workspaceName,
      },
    };
  }
  if (inferred === 'git_commit') {
    const branch = readString(p.branch);
    const message = readString(p.message);
    if (branch === null || message === null) return null;
    return {
      kind: 'git_commit',
      commit: {
        files: readStringArray(p.files),
        changes: readGitChanges(p.changes),
        branch,
        message,
        remote,
        diffSummary: readGitDiffSummary(p.diff_summary),
        statements,
        workspaceName,
      },
    };
  }
  if (inferred === 'git_push') {
    const branch = readString(p.branch);
    const commitSha = readString(p.commit_sha);
    if (branch === null || commitSha === null) return null;
    return {
      kind: 'git_push',
      push: {
        branch,
        remote,
        commitSha,
        commitSubject: readString(p.commit_subject) ?? '',
        statements,
        workspaceName,
      },
    };
  }
  if (inferred === 'git_pr_create') {
    const title = readString(p.title);
    const head = readString(p.head);
    const base = readString(p.base);
    if (title === null || head === null || base === null) return null;
    return {
      kind: 'git_pr_create',
      pr: {
        title,
        body: typeof p.body === 'string' ? p.body : '',
        head,
        base,
        remote,
        files: readStringArray(p.files),
        commitSha: readString(p.commit_sha) ?? '',
        includeEvidence: readBool(p.include_evidence) ?? false,
        evidenceSummary: readString(p.evidence_summary),
        statements,
        workspaceName,
      },
    };
  }
  return null;
}

export interface GitApprovalPrepareView {
  approvalId: string;
  payloadHash: string | null;
  payload: GitApprovalPayloadView | null;
}

/** `git.prepareBranch/Commit/Push/Pr` result (`{approval_id, payload_hash, payload}`). */
export function toGitPrepareView(raw: unknown): GitApprovalPrepareView | null {
  const r = readRecord(raw);
  const approvalId = readString(r.approval_id);
  if (approvalId === null) return null;
  return {
    approvalId,
    payloadHash: readString(r.payload_hash),
    payload: toGitApprovalPayloadView(r.payload),
  };
}

export interface AutoPlanPrepareView extends GitApprovalPrepareView {
  stepId: string;
  planId: string;
  stepKind: string | null;
}

/** `autoPlan.prepareStep` result (`{approval_id, step_id, plan_id, kind, payload_hash, payload}`). */
export function toAutoPlanPrepareView(raw: unknown): AutoPlanPrepareView | null {
  const r = readRecord(raw);
  const approvalId = readString(r.approval_id);
  const stepId = readString(r.step_id);
  const planId = readString(r.plan_id);
  if (approvalId === null || stepId === null || planId === null) return null;
  return {
    approvalId,
    stepId,
    planId,
    stepKind: readString(r.kind),
    payloadHash: readString(r.payload_hash),
    payload: toGitApprovalPayloadView(r.payload),
  };
}

export interface GitDecisionView {
  approvalId: string | null;
  status: string;
  gitActionId: string | null;
  commitSha: string | null;
  prId: string | null;
  prNumber: number | null;
  prUrl: string | null;
  planId: string | null;
  stepId: string | null;
  outputSummary: string | null;
  errorCode: string | null;
}

/** `approvals.decide` result of a `git_*` / `auto_plan_step` approval (outer + `approval.result`). */
export function toGitDecisionView(raw: unknown): GitDecisionView | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const outer = raw as Record<string, unknown>;
  const approval = readRecord(outer.approval);
  const resultRaw = readRecord(
    typeof approval.result === 'object' && approval.result !== null ? approval.result : outer.result,
  );
  const approvalId = readString(approval.approval_id) ?? readString(outer.approval_id);
  if (approvalId === null && Object.keys(resultRaw).length === 0) return null;
  return {
    approvalId,
    status: readString(approval.status) ?? 'executed',
    gitActionId:
      readString(outer.git_action_id) ??
      readString(approval.git_action_id) ??
      readString(resultRaw.id),
    commitSha:
      readString(outer.commit_sha) ??
      readString(approval.commit_sha) ??
      readString(resultRaw.commit_sha),
    prId: readString(outer.pr_id) ?? readString(approval.pr_id),
    prNumber:
      readNumber(outer.pr_number) ??
      readNumber(approval.pr_number) ??
      readNumber(resultRaw.pr_number),
    prUrl: readString(outer.pr_url) ?? readString(approval.pr_url) ?? readString(resultRaw.pr_url),
    planId: readString(outer.plan_id) ?? readString(approval.plan_id),
    stepId: readString(outer.step_id) ?? readString(approval.step_id),
    outputSummary: readString(resultRaw.output_summary),
    errorCode: readString(resultRaw.error_code) ?? readString(approval.error_code),
  };
}

/** PR record view for E-39: last known CI status is kept when the summary is `unknown` + error. */
export interface GitPrView {
  id: string;
  workspaceId: string;
  sessionId: string;
  number: number;
  url: string;
  title: string;
  headBranch: string;
  baseBranch: string;
  state: string;
  ciStatus: CiStatus;
  ciCheckedAt: string | null;
  ciSummary: CiSummary | null;
  /** Set when the last CI refresh failed (`last_ci_summary.overall === 'unknown'`). */
  ciError: string | null;
  ciFailedStepName: string | null;
  ciFailedStepUrl: string | null;
  ciFailedStepSummary: string | null;
}

function toCiSummary(raw: unknown): CiSummary | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const overall = readCiStatus(r.overall);
  const checks = (Array.isArray(r.checks) ? r.checks : [])
    .map((item) => {
      const c = readRecord(item);
      const name = readString(c.name);
      if (name === null) return null;
      const check: CiSummary['checks'][number] = { name };
      const status = readString(c.status);
      const conclusion = readString(c.conclusion);
      const url = readString(c.url);
      if (status !== null) check.status = status;
      if (conclusion !== null) check.conclusion = conclusion;
      if (url !== null) check.url = url;
      return check;
    })
    .filter((item): item is CiSummary['checks'][number] => item !== null);
  const summary: CiSummary = { overall, checks };
  const failedName = readString(r.failed_step_name);
  const failedUrl = readString(r.failed_step_url);
  const failedSummary = readString(r.failed_step_summary);
  const error = readString(r.error);
  if (failedName !== null) summary.failed_step_name = failedName;
  if (failedUrl !== null) summary.failed_step_url = failedUrl;
  if (failedSummary !== null) summary.failed_step_summary = failedSummary;
  if (error !== null) summary.error = error;
  return summary;
}

export function readCiStatus(value: unknown): CiStatus {
  if (value === 'pending' || value === 'passed' || value === 'failed') return value;
  return 'unknown';
}

export function toGitPrView(raw: unknown): GitPrView | null {
  const r = readRecord(raw);
  const id = readString(r.id);
  const number = readNumber(r.number);
  const url = readString(r.url);
  if (id === null || number === null || url === null) return null;
  const summary = toCiSummary(r.last_ci_summary);
  return {
    id,
    workspaceId: readString(r.workspace_id) ?? '',
    sessionId: readString(r.session_id) ?? '',
    number,
    url,
    title: readString(r.title) ?? '',
    headBranch: readString(r.head_branch) ?? '',
    baseBranch: readString(r.base_branch) ?? '',
    state: readString(r.state) ?? 'open',
    ciStatus: readCiStatus(r.last_ci_status),
    ciCheckedAt: readString(r.last_ci_checked_at),
    ciSummary: summary,
    ciError: summary && summary.overall === 'unknown' ? summary.error ?? 'bilinmiyor' : null,
    ciFailedStepName: summary?.failed_step_name ?? null,
    ciFailedStepUrl: summary?.failed_step_url ?? null,
    ciFailedStepSummary: summary?.failed_step_summary ?? null,
  };
}

/** `git.prs.list` (`{prs: [...]}`) → view list. */
export function toGitPrsView(raw: unknown): GitPrView[] {
  const r = readRecord(raw);
  if (!Array.isArray(r.prs)) return [];
  return r.prs.map((item) => toGitPrView(item)).filter((item): item is GitPrView => item !== null);
}

function errorDetails(error: unknown): Record<string, unknown> {
  const details = toErrorLike(error).details;
  return typeof details === 'object' && details !== null ? (details as Record<string, unknown>) : {};
}

/** `GIT_COMMIT_FAILED` / `GIT_PUSH_FAILED` details.output_summary (bounded git output). */
export function gitFailureOutput(error: unknown): string | null {
  const details = errorDetails(error);
  return readString(details.output_summary) ?? readString(details.output);
}

/** Context-aware git error copy (adds the bounded command output when BE attaches it). */
export function gitErrorMessage(error: unknown): string {
  const code = toErrorLike(error).code;
  const output = gitFailureOutput(error);
  if (code === 'GIT_COMMIT_FAILED' && output) return `Commit oluşturulamadı: ${output}`;
  if (code === 'GIT_PUSH_FAILED' && output) return `Push tamamlanamadı: ${output}`;
  return userMessageForError(toErrorLike(error));
}

/** GitHub connect error copy per method (`setPat` vs device flow). */
export function gitAuthErrorMessage(error: unknown, mode: 'device' | 'pat'): string {
  const code = toErrorLike(error).code;
  if (mode === 'pat' && code === 'GITHUB_AUTH_FAILED') return GITHUB_PAT_INVALID;
  if (code === 'GITHUB_APP_NOT_CONFIGURED') return GITHUB_DEVICE_APP_NOT_CONFIGURED;
  return userMessageForError(toErrorLike(error));
}

/** `GITHUB_PR_EXISTS` details: existing PR identity when the backend attaches it. */
export function gitPrExistsInfo(error: unknown): {
  prId: string | null;
  prNumber: number | null;
  prUrl: string | null;
} {
  const details = errorDetails(error);
  const nested = readRecord(details.existing);
  return {
    prId: readString(details.pr_id) ?? readString(nested.id),
    prNumber: readNumber(details.pr_number) ?? readNumber(nested.number),
    prUrl: readString(details.pr_url) ?? readString(nested.url),
  };
}
