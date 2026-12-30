/**
 * In-memory stand-in for the Rust core (Transport implementation).
 *
 * Behaviour and wire shapes mirror crates/contract + crates/core:
 *  - app.bootstrap / consents.* / workspace.* / settings.get / kb.status
 *  - scan.start is synchronous in BE: it emits `evt.scan.updated` running,
 *    progress frames 1..6 of 6 (`evt.scan.progress`), then findings.updated +
 *    scan.updated completed, and only then resolves with the ScanStartResult.
 *    In manual mode (tests) `advance()` drives the frames; in autoTick mode
 *    (browser preview) a timer does. `scan.cancel` / `runtime.stopAll` cancel
 *    the running scan, persist a cancelled row, emit scan.updated cancelled
 *    and resolve the pending scan.start with status 'cancelled'.
 *  - findings.list returns FindingListItem rows in BE order (fingerprint tie-break)
 *    and only supports `sort: "severity_rank:desc"` plus the BE filter
 *    {severity, origin, status, file}; findings.get returns FindingDetail.
 *
 * It never touches the network or the file system.
 */
import type {
  ActiveCheckClass,
  ActiveEvidence,
  ActiveProgressEvent,
  ActiveReflectionProbe,
  ActiveRun,
  ActiveRunApprovalPayload,
  ActiveRunDetail,
  ActiveRunFinding,
  ActiveRunIdParams,
  ActiveRunListParams,
  ActiveRunListResult,
  ActiveRunPrepareParams,
  ActiveRunPrepareResult,
  ActiveRunStatus,
  ActiveUpdatedEvent,
  Authorization,
  AuthorizationGetParams,
  AuthorizationGetResult,
  AuthorizationSaveParams,
  AiCallDecision,
  AiConnectCliParams,
  AiConnectLocalParams,
  AiConnectionKind,
  AiContextItem,
  AiDecideParams,
  AiDecideResult,
  AiDiscoveryResult,
  AiKeyRemoveResult,
  AiKeySetParams,
  AiKeyStatusResult,
  AiProvidersListResult,
  AiUpdatedEvent,
  AppBootstrap,
  AppUpdateCheckResult,
  AppUpdateCheckStatus,
  AppUpdateEvent,
  AppUpdateInstallParams,
  AppUpdateInstallResult,
  AppUpdatePrepareInstallParams,
  AppUpdatePrepareInstallResult,
  AppUpdateState,
  Approval,
  ApprovalConfirmations,
  DDeleteAllResult,
  DDeleteEventsResult,
  DEventItem,
  DEventsDeleteParams,
  DEventsEvent,
  DEventsFilter,
  DEventsGetParams,
  DEventsListParams,
  DEventsListResult,
  DExtensionMatch,
  DExtensionSetEnabledParams,
  DExtensionStatus,
  DExtensionStatusEvent,
  DExtensionStatusResult,
  DInstallProgressEvent,
  DMonitoringPeriod,
  DPrepareActivateParams,
  DPrepareActivateResult,
  DResolveStopChoiceParams,
  DResolveStopChoiceResult,
  DStatus,
  DStatusEvent,
  DStopResult,
  ApprovalsCancelParams,
  ApprovalsCancelResult,
  ApprovalsDecideParams,
  ApprovalsDecideResult,
  ApprovalsGetParams,
  Location,
  CliAgentId,
  CliAgentInfo,
  Consent,
  ConsentGrantParams,
  ConsentRevokeParams,
  EventListener,
  FindingDecisionOption,
  FindingDetail,
  FindingsClearDecisionParams,
  FindingsCounts,
  FindingsDecideParams,
  FindingsDecideResult,
  FindingsFilter,
  FindingsListParams,
  FindingsListResult,
  FindingListItem,
  FindingsUpdatedEvent,
  FixDetail,
  FixIdParams,
  FixPrepareAiParams,
  FixPrepareAiResult,
  FixPrepareApplyParams,
  FixPrepareApplyResult,
  FixPrepareUserDiffParams,
  FixUserEditBaseParams,
  UserEditBase,
  FixUpdatedEvent,
  LocalEndpointInfo,
  ReportContent,
  ReportGroup,
  Severity,
  ReportExportResult,
  ReportField,
  ReportFormat,
  ReportFormatStatus,
  ReportItem,
  ReportPreviewResult,
  ReportSection,
  ReportTable,
  ReportsExportParams,
  ReportsPreviewParams,
  IpcErrorPayload,
  IpcRequest,
  IpcResponse,
  KbCheckResult,
  KbHistoryParams,
  KbHistoryResult,
  KbStatus,
  KbUpdateResult,
  KbUpdateRun,
  RescanOutcome,
  RuntimeStopAllResult,
  ScanCancelResult,
  ScanIdParams,
  ScanListParams,
  ScanListResult,
  ScanProgressEvent,
  ScanStartParams,
  ScanStartResult,
  ScanSummary,
  ScanUpdatedEvent,
  SettingsGetParams,
  SettingsGetResult,
  SettingsSetParams,
  SettingsSetResult,
  TestDiscoveryResult,
  TestFixPrepareAiResult,
  TestFlowSelection,
  TestFramework,
  TestGeneratePrepareResult,
  TestGeneratePrepareWriteResult,
  TestGenerateSelection,
  TestGenerationTarget,
  TestHistoryResult,
  TestHttpMethod,
  TestOutcome,
  TestProjectInfo,
  TestResultsResult,
  TestRun,
  TestRunCancelResult,
  TestRunDetail,
  TestRunStatus,
  TestsDiscoverParams,
  TestsHistoryParams,
  TestsProgressEvent,
  TestsResultsParams,
  TestsRunIdParams,
  TestsRunParams,
  TestsFixPrepareAiParams,
  TestsGenerateGetParams,
  TestsGeneratePrepareParams,
  TestsGeneratePrepareWriteParams,
  TestsUpdatedEvent,
  TestResultItem,
  TestScreenshotResult,
  TestsScreenshotParams,
  TestWriteApprovalPayload,
  TestWriteFile,
  GeneratedTest,
  GeneratedTestFile,
  PackageInventory,
  PackagesInventoryGetParams,
  PackagesInventoryLatestParams,
  PackagesInventoryRefreshParams,
  PackageUpdate,
  PackagesFixPrepareAiParams,
  UpdateFixPrepareAiResult,
  PackagesUpdateIdParams,
  PackageUpdatePlanItem,
  PackagesPrepareUpdateParams,
  PackageUpdatePrepareResult,
  PackageUpdateStep,
  PackageUpdateStepStatus,
  PackageUpdateTestSummary,
  Workspace,
  WorkspaceChooseResult,
  WorkspaceDetection,
  WorkspaceGetActiveResult,
  WorkspacePathParams,
  WorkspaceSetActiveParams,
  AutoPlan,
  AutoPlanEditStepParams,
  AutoPlanGenerateParams,
  AutoPlanIdParams,
  AutoPlanPrepareStepResult,
  AutoPlanStep,
  AutoPlanStepEditParams,
  AutoPlanStepIdParams,
  AutoPlanStepKind,
  AutoPlanStepParams,
  DeviceFlowPoll,
  DeviceFlowStart,
  GitAction,
  GitActionKind,
  GitAuthMethod,
  GitAuthSetPatParams,
  GitAuthStatus,
  GitBranchApprovalPayload,
  GitCommitApprovalPayload,
  GitPrepareBranchParams,
  GitPrepareCommitParams,
  GitPreparePrParams,
  GitPreparePushParams,
  GitPrepareResult,
  GitPrApprovalPayload,
  GitPrRefreshCiParams,
  GitPrsListParams,
  GitPrsListResult,
  GitPushApprovalPayload,
  GitStatus,
  GitStatusParams,
  PullRequestRecord,
} from '../contract';
import {
  ACTIVE_STATEMENT_VERSION,
  EVENTS,
  PACKAGES_UPDATED_EVENT,
  PRIVACY_TEXT_ID,
  PRIVACY_TEXT_VERSION,
} from '../contract';
import {
  buildReportFileStem,
  fileNameFromPath,
  formatGroupSummary,
  REPORT_FORMATS,
  reportFormatLabel,
} from '../../domain/report';
import { formatDateTime } from '../../domain/format';
import { activeCheckClassFamily, findingFamily, type FindingFamily } from '../../domain/findingFamilies';
import {
  FINDING_STATUS_LABELS,
  FINDING_STATUS_ORDER,
  SEVERITY_LABELS,
  formatFindingLocation,
} from '../../domain/labels';
import { contextDestinationLabel, decisionOptionLabel } from '../../domain/decisions';
import {
  FIX_STATE_LABELS,
  fixationOutcomeLabel,
  gitErrorMessage,
  toFixProposalView,
  toPackageUpdateView,
} from '../adapters';
import {
  GIT_REPORT_SECTION_TITLE,
  GIT_STATEMENTS_LINE,
  autoPlanCiResultSummary,
  gitActionKindLabel,
  gitActionStatusLabel,
  gitShortSha,
  reportAutoPlanStateLabel,
  reportAutoPlanStepKindLabel,
  reportAutoPlanStepStateLabel,
  reportCiStatusLabel,
  reportGitPrRef,
  reportPrStateLabel,
  validateBranchName,
} from '../../domain/git';
import {
  formatTestSummary,
  formatUpdateItemChange,
  packageResultCopy,
} from '../../domain/packages';
import {
  ACTIVE_CHECK_CLASSES,
  activeCheckClassLabel,
  activeStopReasonLabel,
  validateProtectedPaths,
  validateReflectionProbes,
} from '../../domain/activeTest';
import { SCAN_TOTAL_STEPS, type ScanStepKey } from '../../domain/scanProgress';
import {
  TESTS_SUMMARY_NOTE,
  TEST_FRAMEWORK_LONG,
  testRunStatusLabel,
  testSummaryLine,
} from '../../domain/tests';
import {
  compareFindings,
  countFindingsByOrigin,
  countFindingsBySeverity,
  countFindingsByStatus,
} from '../../domain/findings';
import {
  ACTIVE_ACCEPTED_BY,
  AI_PROVIDERS,
  ANGULAR_TEST_PLAN,
  APP_UPDATE_AVAILABLE_VERSION,
  CLI_AGENT_ORDER,
  D_SAMPLE_PERIOD_ID,
  DEFAULT_SETTINGS,
  dDefaultStatus,
  dSampleEvents,
  dSampleExtensionItems,
  DOTNET_TEST_PLAN,
  E2E_CONFIG_FILE,
  E2E_TEST_PLAN,
  FIRST_SCAN_ID,
  FIRST_SESSION_ID,
  PACKAGE_FIX_SERVICE_BEFORE,
  PACKAGE_FIX_SERVICE_FILE,
  buildPackageApprovalPayload,
  buildPackageFixProposal,
  buildPackageInventory,
  buildPackageUpdateDiff,
  fixtureSha,
  packageUpdateFiles,
  type MockPackageFixGuard,
  type MockPackageInventoryPreset,
  type MockPackageUpdateOutcome,
  MOCK_CLI_AGENTS,
  MOCK_LOCAL_CANDIDATES,
  MOCK_LOCAL_OLLAMA,
  MOCK_PATHS,
  MOCK_SCREENSHOT_BYTES,
  MOCK_SCREENSHOT_DATA_URL,
  MOCK_SCREENSHOT_MIME,
  MOCK_TEST_PROJECTS,
  SAMPLE_FINDING_DETAILS,
  SCAN_DURATION_MS,
  KB_UPDATED_VERSION,
  MOCK_WORKSPACE_FILES,
  type MockTestFixGuard,
  type MockTestPlanItem,
  appInfo,
  buildAiContextManifest,
  buildApprovalPayload,
  buildFixProposal,
  buildGeneratedE2eRunPlan,
  buildGeneratedE2eTestFiles,
  buildGeneratedRunPlan,
  buildGeneratedTestFiles,
  buildScanSummary,
  buildTestFixProposal,
  cliConnectionLabel,
  detectionFromSpec,
  folderSpecFor,
  kbSnapshotOf,
  kbStatus,
  localConnectionLabel,
  maskApiKey,
  normalizeMockPath,
  packVersionsLabel,
  providerById,
  toFindingListItem,
  updatedKbStatus,
  workspaceFromDetection,
  type FolderSpec,
  MOCK_GIT_DEFAULT_BRANCH,
  MOCK_GIT_EVIDENCE_SUMMARY,
  MOCK_GIT_SUGGESTED_BRANCH,
  MOCK_GIT_SUGGESTED_MESSAGE,
  MOCK_PR_BODY,
  buildMockGitState,
  mockGitChangesSummary,
  type MockGitPreset,
  type MockGitWorkspaceState,
} from './fixtures';

export type {
  MockPackageFixGuard,
  MockPackageInventoryPreset,
  MockPackageUpdateOutcome,
  MockGitPreset,
} from './fixtures';

/**
 * Module D activation outcome for the mock `approvals.decide` of a `d_activate`
 * approval (mirrors S5a `dTestKit` `InstallOutcome`).
 */
export type MockDInstallOutcome =
  | 'ok'
  | 'elevation_denied'
  | 'permission_required'
  | 'install_failed'
  | 'unsupported_kernel';

/** Deterministic outcome of `appUpdate.*` in the mock (P3 / #32). */
export type MockAppUpdateScenario =
  | 'up_to_date'
  | 'available'
  | 'offline'
  | 'check_error'
  | 'network_error'
  | 'signature_error'
  | 'not_available'
  | 'install_failed';

export interface MockDOptions {
  status?: Partial<DStatus>;
  events?: DEventItem[];
  extensionItems?: DExtensionMatch[];
  installOutcome?: MockDInstallOutcome;
  /** Test-only: caps `d.events.list` page size to exercise `next_cursor` paging. */
  pageSizeOverride?: number;
}

export interface MockTransportOptions {
  /** Clock used for timestamps; inject a fixed clock in tests. */
  now?: () => Date;
  /** Artificial response delay in ms (keep 0 in tests). */
  latencyMs?: number;
  /** When true, a running scan advances itself on a timer (browser preview). */
  autoTick?: boolean;
  /** Interval between automatic scan progress frames in ms. */
  tickMs?: number;
  /** Module D mock state (S5b). Defaults to disabled + three sample events. */
  d?: MockDOptions;
  /** Application update scenario (P3). Defaults to `up_to_date`. */
  appUpdate?: MockAppUpdateScenario;
}

interface RunningScan {
  scan_id: string;
  session_id: string;
  workspace_id: string;
  kind: 'passive';
  started_at: string;
  /** Index of the next frame in SCAN_FRAMES to emit; frames are exhausted at length. */
  frameIndex: number;
  spec: FolderSpec;
  resolve: (result: ScanStartResult) => void;
}

interface RunningKbUpdate {
  startedAt: string;
  fromVersion: string;
  resolve: (result: KbUpdateResult) => void;
  reject: (error: MockError) => void;
}

interface KbUpdateFailurePlan {
  code: string;
  message: string;
  /** 'offline' records an offline attempt (update_runs.status='offline') instead of a failure. */
  status?: 'failed' | 'offline';
}

/* Round 3 (#06 / #07 / #08) internal mock rows. */

interface MockAiKey {
  /** Single active connection kind (`byok` | `cli` | `local`). */
  kind: AiConnectionKind;
  /** Wire provider ref: BYOK provider id | `cli:<agent>` | `local:<base_url>`. */
  provider: string;
  /** Type label: catalog name | "CLI: opencode (kendi oturumu)" | "Yerel model — Ollama". */
  providerLabel: string;
  model: string;
  baseUrl: string | null;
  /** BYOK only; never leaves the mock. */
  rawKey: string | null;
  /** BYOK masked hint; null for CLI/local ("anahtar gerekmez"). */
  maskedHint: string | null;
  connectedAt: string;
  lastUsedAt: string | null;
  /** CLI only. */
  agentId?: CliAgentId;
  /** Local only (endpoint display name, e.g. "Ollama"). */
  endpointName?: string;
}

interface MockAiCall {
  ai_call_id: string;
  finding_id: string | null;
  purpose: 'finding_fix' | 'generate_tests' | 'test_fix' | 'update_fix';
  provider: string;
  model: string;
  status: string;
  fix_id: string | null;
  context_hash: string;
  context_bytes: number;
  items: AiContextItem[];
  not_sent: string[];
  created_at: string;
  decided_at: string | null;
  /** Trimmed instruction for `mode:'own_proposal'` (#09); null for `solve`. */
  instruction: string | null;
  /** #14/#17: generation target + selection carried by a `generate_tests` call. */
  target: TestGenerationTarget;
  selection: TestGenerateSelection | null;
  /** #14: generated test produced when the call is approved. */
  generated_test_id: string | null;
  /** #16: failed test result a `test_fix` call belongs to. */
  test_result_id: string | null;
  /** #20: unverified package update an `update_fix` call belongs to. */
  update_id: string | null;
}

interface MockFix {
  detail: FixDetail;
  findingId: string | null;
  sessionId: string;
  /** Mock workspace file state of a `user_edited` whole-file fix (#09, QA-R4-01). */
  filePath?: string;
  fileBefore?: string;
  fileAfter?: string;
  /** #16: single-test rerun run id of a test fix (also on detail.rerun_run_id). */
  testRerunRunId?: string | null;
  /** #20: package update id of an `ai_update_fix` proposal. */
  updateId?: string | null;
}

/** #21/#22: deterministic CI refresh outcomes for `git.pr.refreshCi`. */
export type MockCiOutcome = 'pending' | 'passed' | 'failed' | 'unknown';

/** #21/#22: executed git action row (`git_actions`). */
interface MockGitActionRecord {
  action: GitAction;
  approvalId: string | null;
  workspaceId: string;
  sessionId: string;
}

/** #22: one pull request record (`pr_records`). */
interface MockPrRecord {
  pr: PullRequestRecord;
  sessionId: string;
}

/** #23: one auto plan (`auto_plans` + `auto_plan_steps`). */
interface MockAutoPlanRecord {
  plan: AutoPlan;
  workspaceId: string;
  sessionId: string;
}

/** #18/#19/#20: one package inventory row bound to a workspace. */
interface MockPackageInventoryRecord {
  inventory: PackageInventory;
  workspaceId: string;
}

/** #19/#20: internal package update row with its deterministic step plan. */
interface MockPackageUpdateRecord {
  update: PackageUpdate;
  sessionId: string;
  workspaceId: string;
  approvalId: string;
  outcome: MockPackageUpdateOutcome;
  finalSteps: PackageUpdateStep[];
  nextIdx: number;
  fixId: string | null;
  fixOutcome: 'verified' | 'still_open' | 'unverified' | null;
  fixFinalSteps: PackageUpdateStep[];
  fixNextIdx: number;
}

type MockApprovalStatus =
  | 'pending'
  | 'approved'
  | 'rejected'
  | 'invalidated'
  | 'executed'
  | 'failed'
  | 'cancelled';

type MockGitApprovalKind =
  | 'git_branch_create'
  | 'git_commit'
  | 'git_push'
  | 'git_pr_create';

interface MockApproval {
  approval_id: string;
  session_id: string | null;
  kind:
    | 'fix_apply'
    | 'active_run'
    | 'test_write'
    | 'package_update'
    | 'd_activate'
    | MockGitApprovalKind;
  subject_type:
    | 'fix'
    | 'active_run'
    | 'generated_test'
    | 'package_update'
    | 'git_action'
    | 'auto_plan_step'
    | 'd_service';
  subject_id: string;
  status: MockApprovalStatus;
  payload: Record<string, unknown>;
  payload_hash: string;
  confirmations: ApprovalConfirmations | null;
  clientRequestId: string | null;
  requested_at: string;
  decided_at: string | null;
  decided_by: string | null;
  executed_at: string | null;
  invalidated_reason: string | null;
  result: Record<string, unknown> | null;
}

interface RunningRescan {
  scan_id: string;
  fix_id: string;
  session_id: string;
  workspace_id: string;
  started_at: string;
  frameIndex: number;
}

/** Round 6 (#11/#12): one planned, non-destructive active-test request. */
interface ActivePlanStep {
  method: 'GET' | 'HEAD';
  url: string;
  /** Short progress summary shown in E-24 (`GET /api/siparisler → 200`). */
  summary: string;
  /** Optional finding produced by this request (deterministic). */
  finding: {
    check_class: ActiveCheckClass;
    rule_id: string;
    title: string;
    severity: 'critical' | 'high' | 'medium' | 'low' | 'info' | 'unknown';
    cwe_id: string;
    cwe_title: string;
    request_summary: string;
    response_summary: string;
    reproduction_steps: string[];
    fix_guidance: {
      summary: string;
      steps: string[];
      safe_example?: string;
    } | null;
  } | null;
}

interface MockActivePreparation {
  approval_id: string;
  runId: string;
  workspaceId: string;
  authorization: Authorization;
  checkClasses: ActiveCheckClass[];
  budgetRequests: number;
  rateLimitPerSec: number;
  protectedPaths: string[];
  reflectionProbes: ActiveReflectionProbe[];
}

interface MockActiveRunRecord {
  run: ActiveRun;
  authorization: Authorization;
  findings: ActiveRunFinding[];
  sessionId: string;
  plan: ActivePlanStep[];
  nextIndex: number;
  timer: ReturnType<typeof setInterval> | null;
}

/**
 * Round 7 (#13/#15): deterministic test-run outcomes for tests / preview.
 *  - ok: plan runs to `completed`
 *  - empty: no tests found for the framework (0 totals)
 *  - karma: Angular discovery reports KARMA_UNSUPPORTED (unsupported)
 *  - runner_missing: dotnet SDK / Node missing -> `runner_missing`
 *  - build_failed: compilation error before tests -> `build_failed`
 *  - unsupported: runner/config unsupported -> `unsupported`
 *  - crashed: runner dies after two tests -> `crashed` with completed results kept
 */
export type MockTestsScenario =
  | 'ok'
  | 'empty'
  | 'karma'
  | 'runner_missing'
  | 'build_failed'
  | 'unsupported'
  | 'crashed';

/**
 * Round 9 (#17): deterministic Angular e2e outcomes.
 *  - ok: plan runs to `completed` (2 passed, 1 failed, 1 skipped)
 *  - no_playwright: discovery reports the e2e project unsupported (`NO_PLAYWRIGHT`)
 *  - no_config: discovery reports the e2e project unsupported (`NO_E2E_CONFIG`)
 *  - runner_missing: run ends `runner_missing` (`PLAYWRIGHT_UNAVAILABLE`)
 *  - crashed: runner dies after two tests
 *  - empty: no e2e tests found (0 totals)
 */
export type MockE2eScenario =
  | 'ok'
  | 'no_playwright'
  | 'no_config'
  | 'no_tests'
  | 'runner_missing'
  | 'crashed'
  | 'empty';

type MockTestResultItem = TestResultItem;

interface MockTestRunRecord {
  run: TestRun;
  results: MockTestResultItem[];
  plan: MockTestPlanItem[];
  nextIndex: number;
  scenario: MockTestsScenario;
  sessionId: string;
  workspaceId: string;
  timer: ReturnType<typeof setInterval> | null;
  /** #14/#16: marks a run's results as AI-generated / from a test-fix rerun. */
  generated?: boolean;
}

/** #14: one generated test row (`generated_tests`). */
interface MockGeneratedTest {
  id: string;
  sessionId: string;
  workspaceId: string;
  target: TestGenerationTarget;
  selection: TestGenerateSelection;
  files: GeneratedTestFile[];
  state: 'proposed' | 'approved_written' | 'rejected' | 'failed';
  approvalId: string | null;
  snapshotId: string | null;
  aiCallId: string | null;
  runId: string | null;
  testExpectationChanged: boolean;
  expectationChangeFiles: string[];
  createdAt: string;
  writtenAt: string | null;
}

const MOCK_BUILD_ERROR_MESSAGE =
  'OrderImportServiceTests.cs(41,17): error CS1061: JObject türünde ToObject üyesi bulunamadı.\n' +
  'OrderImportServiceTests.cs(52,9): error CS0029: string türü örtük olarak int türüne dönüştürülemez.';

const TEST_FIX_SOURCE_PREVIEW =
  'public class OrderImportServiceTests\n' +
  '{\n' +
  '    [Fact]\n' +
  '    public async Task Import_Json_Dosyasi_Siparis_Uretir()\n' +
  '    {\n' +
  '        var response = await _client.PostAsync("/api/siparisler/ice-aktar", content);\n' +
  '        Assert.Equal(201, response.StatusCode);\n' +
  '    }\n' +
  '}';

const RESCAN_FRAMES: ReadonlyArray<{ step: ScanStepKey; current: number; total: number }> = [
  { step: 'dotnet_rules', current: 2, total: SCAN_TOTAL_STEPS },
  { step: 'angular_rules', current: 3, total: SCAN_TOTAL_STEPS },
  { step: 'secrets', current: 4, total: SCAN_TOTAL_STEPS },
  { step: 'dependencies', current: 5, total: SCAN_TOTAL_STEPS },
  { step: 'report', current: 6, total: SCAN_TOTAL_STEPS },
];

const SCAN_FRAMES: ReadonlyArray<{ step: ScanStepKey; current: number; total: number }> = [
  { step: 'dotnet_rules', current: 2, total: SCAN_TOTAL_STEPS },
  { step: 'angular_rules', current: 3, total: SCAN_TOTAL_STEPS },
  { step: 'secrets', current: 4, total: SCAN_TOTAL_STEPS },
  { step: 'dependencies', current: 5, total: SCAN_TOTAL_STEPS },
  { step: 'report', current: 6, total: SCAN_TOTAL_STEPS },
];

const UNREADABLE_NORMALIZED = normalizeMockPath(MOCK_PATHS.unreadable);

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export class MockTransport {
  private readonly now: () => Date;
  private readonly latencyMs: number;
  private readonly autoTick: boolean;
  private readonly tickMs: number;

  private readonly listeners = new Set<EventListener>();
  private consents: Consent[] = [];
  private workspaces: Workspace[] = [];
  private activeWorkspaceId: string | null = null;
  private scans: ScanSummary[] = [];
  private sessions = new Map<string, FindingDetail[]>();
  private sessionGenerations = new Map<string, number>();
  private workspaceSessions = new Map<string, string>();
  private settingsValues: Record<string, unknown> = { ...DEFAULT_SETTINGS };
  private currentScan: RunningScan | null = null;
  private scanSeq = 0;
  private sessionSeq = 0;
  private workspaceSeq = 0;
  private consentSeq = 0;
  private timer: ReturnType<typeof setInterval> | null = null;

  /* KB state (#05): current snapshot, update history and a staged update in flight. */
  private kb: KbStatus = kbStatus();
  private kbHistory: KbUpdateRun[] = [];
  private runningKbUpdate: RunningKbUpdate | null = null;
  private kbFailureQueue: KbUpdateFailurePlan[] = [];
  private kbSeq = 0;
  private kbTimer: ReturnType<typeof setInterval> | null = null;

  /* Round 3 state: finding decisions, BYOK AI key/calls, fixes, approvals, rescan. */
  private decisionSeq = 0;
  private aiKey: MockAiKey | null = null;
  private aiCalls: MockAiCall[] = [];
  private fixes: MockFix[] = [];
  private approvals: MockApproval[] = [];
  private aiCallSeq = 0;
  private fixSeq = 0;
  private approvalSeq = 0;
  private snapshotSeq = 0;
  private aiFailureQueue: string[] = [];
  private nextFixTestExpectationChange = false;
  private contextChangeQueue: Array<string | null> = [];
  private rescanOutcomeQueue: RescanOutcome[] = [];
  private runningRescan: RunningRescan | null = null;
  private rescanTimer: ReturnType<typeof setInterval> | null = null;

  /* Round 5 (#33) state: discovery config (which allowlisted CLIs are on PATH, reachable local endpoints). */
  private discoveryCliFound: Record<CliAgentId, boolean> = {
    opencode: true,
    claude: true,
    codex: false,
    gemini: false,
  };
  private discoveryEndpoints: LocalEndpointInfo[] = [clone(MOCK_LOCAL_OLLAMA)];

  /* Round 4 (#09) state: mock workspace file overrides (whole-file user edits). */
  private fileOverrides = new Map<string, string>();

  /* Round 6 (#11/#12) state: written authorizations per workspace + active test runs. */
  private authorizations = new Map<string, Authorization>();
  private activeRuns: MockActiveRunRecord[] = [];
  private activePreparations = new Map<string, MockActivePreparation>();
  private activeContextChangeQueue: boolean[] = [];
  private authorizationSeq = 0;
  private activeRunSeq = 0;
  private activeFindingSeq = 0;
  private activeRequestSeq = 0;
  private runningActiveRunId: string | null = null;
  private activeTimer: ReturnType<typeof setInterval> | null = null;

  /* Round 7 (#13/#15) state: existing test runs + per-framework scenario overrides. */
  private testRuns: MockTestRunRecord[] = [];
  private testsScenario: { dotnet: MockTestsScenario; angular: MockTestsScenario; e2e: MockE2eScenario } =
    { dotnet: 'ok', angular: 'ok', e2e: 'ok' };
  private runningTestRunId: string | null = null;
  private testsTimer: ReturnType<typeof setInterval> | null = null;
  private testRunSeq = 0;
  private testResultSeq = 0;
  /* Round 8 (#14/#16): test generation + failed-test fix. */
  private generatedTests: MockGeneratedTest[] = [];
  private generatedTestSeq = 0;
  private testWriteContextChangeQueue: Array<string | null> = [];
  private testWriteTargetChangeQueue: Array<string | null> = [];
  private testFixRerunQueue: Array<'verified' | 'still_open' | 'skipped' | 'unverified'> = [];
  private nextTestFixGuard: MockTestFixGuard = 'ok';
  private testFixSeq = 0;

  /* Round 10 (#18/#19/#20): package inventories, updates, update fixes. */
  private packageInventories: MockPackageInventoryRecord[] = [];
  private packageInventoryPreset: MockPackageInventoryPreset = 'dotnet_angular';
  private packageInventorySeq = 0;
  private packageUpdateRecords: MockPackageUpdateRecord[] = [];
  private packageUpdateOutcomeQueue: MockPackageUpdateOutcome[] = [];
  private packageContextChangeQueue: boolean[] = [];
  private packageRevertConflictQueue: boolean[] = [];
  private packageUpdateSeq = 0;
  private nextPackageFixGuard: MockPackageFixGuard = 'ok';
  private packageFixOutcomeQueue: Array<'verified' | 'still_open' | 'unverified'> = [];
  private packageFixSeq = 0;
  private packageTimer: ReturnType<typeof setInterval> | null = null;

  /* Round 11 (#21/#22/#23): git state, GitHub auth, PR/CI records, auto plans. */
  private gitPreset: MockGitPreset = 'github_changes';
  private gitStates = new Map<string, MockGitWorkspaceState>();
  private gitAuthState: {
    connected: boolean;
    method: GitAuthMethod | null;
    login: string | null;
    appConfigured: boolean;
  } = { connected: false, method: null, login: null, appConfigured: true };
  private devicePollScript: DeviceFlowPoll[] | null = null;
  private gitContextChangeQueue: boolean[] = [];
  private gitCommitFailureQueue: Array<string | null> = [];
  private gitPushFailureQueue: Array<string | null> = [];
  private prExistsQueue: boolean[] = [];
  private gitActionSeq = 0;
  private gitCommitSeq = 0;
  private approvalGitSeq = 0;
  private gitActions: MockGitActionRecord[] = [];
  private prRecords: MockPrRecord[] = [];
  private prSeq = 0;
  private ciOutcomeQueue: MockCiOutcome[] = [];
  private autoPlans: MockAutoPlanRecord[] = [];
  private autoPlanSeq = 0;
  private autoPlanStepSeq = 0;

  /* Round 4 (#10) state: evidence report exports + simulated file system + format support. */
  private reportExports: ReportExportResult[] = [];
  private reportFiles = new Map<string, string>();
  private reportSeq = 0;
  /**
   * Mirrors BE `duyarga_report::format_statuses()`: this build ships HTML and
   * Markdown; PDF is reported unsupported with a reason code (a build with a
   * platform print path can flip it via `setReportFormatSupport`).
   */
  private reportFormatSupport: Record<
    ReportFormat,
    { supported: boolean; reasonCode: string | null }
  > = {
    pdf: { supported: false, reasonCode: 'pdf_not_supported_in_build' },
    html: { supported: true, reasonCode: null },
    markdown: { supported: true, reasonCode: null },
  };

  private readonly gates = new Map<string, Array<Promise<void>>>();
  private readonly failures = new Map<string, IpcErrorPayload[]>();

  /* Module D (S5b): state machine mirroring S5a dTestKit and the S0 core. */
  private readonly dStatus: DStatus;
  private dEvents: DEventItem[];
  private dExtensionItems: DExtensionMatch[];
  private readonly dInstallOutcome: MockDInstallOutcome;
  private readonly dPageSizeOverride: number | null;
  private dApprovalSeq = 0;

  /* Application update (#32 / P3). */
  private readonly appUpdateScenario: MockAppUpdateScenario;
  private appUpdateCheckStatus: AppUpdateCheckStatus = 'idle';
  private appUpdateState: AppUpdateState = 'idle';
  private appUpdateLatest: string | null = null;
  private appUpdateErrorCode: string | null = null;
  private appUpdatePending: { token: string; version: string; expiresAtMs: number } | null = null;
  private appUpdateTokenSeq = 0;

  constructor(options: MockTransportOptions = {}) {
    this.now = options.now ?? (() => new Date());
    this.latencyMs = options.latencyMs ?? 0;
    this.autoTick = options.autoTick ?? false;
    this.tickMs = options.tickMs ?? 400;
    const nowIso = this.now().toISOString();
    const dOptions = options.d ?? {};
    this.dStatus = { ...dDefaultStatus(), ...(dOptions.status ?? {}) };
    this.dEvents = clone(dOptions.events ?? dSampleEvents(nowIso));
    this.dExtensionItems = clone(dOptions.extensionItems ?? dSampleExtensionItems(nowIso));
    this.dInstallOutcome = dOptions.installOutcome ?? 'ok';
    this.dPageSizeOverride = dOptions.pageSizeOverride ?? null;
    this.appUpdateScenario = options.appUpdate ?? 'up_to_date';
  }

  /* ---------------------------- Transport ---------------------------- */

  subscribe(listener: EventListener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  async call(request: IpcRequest): Promise<IpcResponse<unknown>> {
    await this.waitGate(request.method);
    if (this.latencyMs > 0) await sleep(this.latencyMs);

    const queuedFailure = this.failures.get(request.method)?.shift();
    if (queuedFailure) return { id: request.id, error: queuedFailure };

    try {
      const result = await this.handle(request.method, request.params ?? {});
      return { id: request.id, result: clone(result) };
    } catch (error) {
      if (error instanceof MockError) {
        return {
          id: request.id,
          error: { code: error.code, message: error.message, details: error.details } as unknown as IpcErrorPayload,
        };
      }
      return {
        id: request.id,
        error: {
          code: 'INTERNAL_ERROR',
          message: error instanceof Error ? error.message : 'Mock transport failure',
        },
      };
    }
  }

  /* ------------------------- Test / preview API ---------------------- */

  /** Emits the next progress frame; completes the scan after the last frame. */
  advance(): void {
    const scan = this.currentScan;
    if (!scan) return;
    if (scan.frameIndex < SCAN_FRAMES.length) {
      const frame = SCAN_FRAMES[scan.frameIndex]!;
      scan.frameIndex += 1;
      this.emitProgress(scan.scan_id, frame.step, frame.current, frame.total);
      return;
    }
    this.completeScan(scan);
  }

  /** Holds the next call of `method` until the returned release function is invoked. */
  hold(method: string): () => void {
    let release!: () => void;
    const promise = new Promise<void>((resolve) => {
      release = resolve;
    });
    const list = this.gates.get(method) ?? [];
    list.push(promise);
    this.gates.set(method, list);
    return release;
  }

  /** Makes the next call of `method` fail with the given error envelope. */
  failNext(method: string, error: { code: string; message: string; details?: unknown }): void {
    const list = this.failures.get(method) ?? [];
    list.push(error as unknown as IpcErrorPayload);
    this.failures.set(method, list);
  }

  /**
   * Test/preview control for the D live stream (S5b): stores the events in the
   * mock period and emits one `evt.d.events` batch (`events.len() <= 200`, plus
   * `dropped`). Returns the emitted payload.
   */
  emitDEvents(events: DEventItem[], dropped = 0): DEventsEvent {
    const batch = events.slice(0, 200);
    this.dEvents.push(...batch);
    const active = this.dStatus.active_period;
    if (active) {
      const added = batch.filter(
        (item) => (item.period_id ?? D_SAMPLE_PERIOD_ID) === active.id,
      ).length;
      if (added > 0) active.event_count += added;
    }
    const payload: DEventsEvent = { events: clone(batch), dropped };
    this.emit(EVENTS.dEvents, payload);
    return payload;
  }

  emit(event: string, payload: unknown): void {
    for (const listener of this.listeners) listener(event, payload);
  }

  dispose(): void {
    this.clearTimer();
    this.clearKbTimer();
    this.clearRescanTimer();
    this.clearActiveTimer();
    this.clearTestsTimer();
    this.clearPackageTimer();
  }

  /**
   * Test/preview control for a KB update in flight: finishes the pending
   * `kb.updateNow` call and emits the terminal `evt.kb.updated` event, mirroring
   * BE `perform_update`: success (`up_to_date`, new snapshot + rule packs),
   * `no_update`, or the queued failure (error envelope + `error`/`offline`
   * event, runtime state persisted, active snapshot unchanged). In autoTick
   * mode a timer calls this.
   */
  advanceKbUpdate(): void {
    const running = this.runningKbUpdate;
    if (!running) return;
    this.clearKbTimer();
    this.runningKbUpdate = null;
    const finishedAt = this.nowIso();
    const failure = this.kbFailureQueue.shift();
    const fromRules = packVersionsLabel(this.kb.rule_packs);

    if (failure) {
      const offline = failure.status === 'offline' || failure.code === 'OFFLINE';
      const runStatus = offline ? 'offline' : 'failed';
      const runtimeState = offline ? 'offline' : 'error';
      this.recordKbUpdateRuns({
        startedAt: running.startedAt,
        finishedAt,
        status: runStatus,
        fromVersion: running.fromVersion,
        fromRules,
        toVersion: null,
        toRules: null,
        errorCode: failure.code,
        errorMessage: failure.message,
        kbBytesIn: 0,
        ruleBytesIn: 0,
      });
      this.kb = {
        ...this.kb,
        state: runtimeState,
        update_available: false,
        last_checked_at: finishedAt,
        last_error_code: failure.code,
      };
      this.emit(EVENTS.kbUpdated, {
        state: runtimeState,
        active_version: this.kb.active_version,
        error_code: failure.code,
      });
      running.reject(new MockError(failure.code, failure.message));
      return;
    }

    if (this.kb.active_version === KB_UPDATED_VERSION) {
      this.recordKbUpdateRuns({
        startedAt: running.startedAt,
        finishedAt,
        status: 'no_update',
        fromVersion: running.fromVersion,
        fromRules,
        toVersion: null,
        toRules: null,
        errorCode: null,
        errorMessage: null,
        kbBytesIn: 0,
        ruleBytesIn: 0,
      });
      this.kb = {
        ...this.kb,
        state: 'up_to_date',
        update_available: false,
        last_checked_at: finishedAt,
        last_error_code: null,
      };
      this.emit(EVENTS.kbUpdated, {
        state: 'up_to_date',
        active_version: this.kb.active_version,
      });
      running.resolve({
        updated: false,
        kb_updated: false,
        rules_updated: [],
        previous_version: running.fromVersion,
        status: this.kbStatus(),
      });
      return;
    }

    const next = updatedKbStatus(finishedAt);
    this.kb = next;
    this.recordKbUpdateRuns({
      startedAt: running.startedAt,
      finishedAt,
      status: 'succeeded',
      fromVersion: running.fromVersion,
      fromRules,
      toVersion: next.active_version,
      toRules: packVersionsLabel(next.rule_packs),
      errorCode: null,
      errorMessage: null,
      kbBytesIn: 482_304,
      ruleBytesIn: 29_312,
    });
    this.emit(EVENTS.kbUpdated, {
      state: 'up_to_date',
      active_version: next.active_version,
    });
    running.resolve({
      updated: true,
      kb_updated: true,
      rules_updated: ['dotnet_csharp', 'angular_ts'],
      previous_version: running.fromVersion,
      status: this.kbStatus(),
    });
  }

  /** Queues the failure outcome of the next `kb.updateNow` completion (tests / preview error demos). */
  queueKbUpdateFailure(failure: KbUpdateFailurePlan): void {
    this.kbFailureQueue.push(failure);
  }

  /* ------------- Round 3 test / preview controls (#06-#08) ------------- */

  /** Seeds a connected BYOK key directly (bypasses the E-07 form; tests / preview). */
  connectAi(
    options: {
      provider?: string;
      apiKey?: string;
      model?: string;
      baseUrl?: string;
      /** #33: seed a CLI/local connection instead of BYOK. */
      kind?: AiConnectionKind;
      agentId?: CliAgentId;
      endpoint?: LocalEndpointInfo;
    } = {},
  ): void {
    if (options.kind === 'cli') {
      const agent = options.agentId ?? 'opencode';
      this.aiKey = {
        kind: 'cli',
        provider: `cli:${agent}`,
        providerLabel: cliConnectionLabel(agent),
        model: 'cli-default',
        baseUrl: null,
        rawKey: null,
        maskedHint: null,
        connectedAt: this.nowIso(),
        lastUsedAt: null,
        agentId: agent,
      };
      return;
    }
    if (options.kind === 'local') {
      const endpoint = options.endpoint ?? MOCK_LOCAL_OLLAMA;
      this.aiKey = {
        kind: 'local',
        provider: `local:${endpoint.base_url}`,
        providerLabel: localConnectionLabel(endpoint.display_name),
        model: options.model ?? endpoint.models[0] ?? 'llama3.2',
        baseUrl: endpoint.base_url,
        rawKey: null,
        maskedHint: null,
        connectedAt: this.nowIso(),
        lastUsedAt: null,
        endpointName: endpoint.display_name,
      };
      return;
    }
    const provider = options.provider ?? 'openai';
    const info = providerById(provider);
    const apiKey = options.apiKey ?? 'sk-demo-1234567890abcd';
    this.aiKey = {
      kind: 'byok',
      provider,
      providerLabel: info?.display_name ?? provider,
      model: options.model ?? info?.default_model ?? 'gpt-4o-mini',
      baseUrl: options.baseUrl ?? null,
      rawKey: apiKey,
      maskedHint: maskApiKey(apiKey),
      connectedAt: this.nowIso(),
      lastUsedAt: null,
    };
  }

  /**
   * #33: overrides what `ai.discover` reports (tests / preview): which
   * allowlisted CLI agents are on PATH and which local endpoints answer
   * `/models`. Defaults mirror UX Ek-10 (opencode + claude; Ollama only).
   */
  setDiscoveryConfig(config: {
    cliFound?: Partial<Record<CliAgentId, boolean>>;
    localEndpoints?: LocalEndpointInfo[];
  }): void {
    if (config.cliFound) {
      this.discoveryCliFound = { ...this.discoveryCliFound, ...config.cliFound };
    }
    if (config.localEndpoints) {
      this.discoveryEndpoints = clone(config.localEndpoints);
    }
  }

  /**
   * Queues a provider failure for the next `ai.decide(approve)`: the call is
   * marked failed, `evt.ai.updated {status:'failed'}` is emitted and the call
   * rejects with that error code (BE returns an error envelope).
   */
  queueAiCallFailure(code: string): void {
    this.aiFailureQueue.push(code);
  }

  /** Queues the rescan outcome used by the next completed rescan (default `verified`). */
  queueRescanOutcome(outcome: RescanOutcome): void {
    this.rescanOutcomeQueue.push(outcome);
  }

  /**
   * Queues a file-change context before the next `approvals.decide(approve)`:
   * the approval and fix are invalidated and the call rejects with
   * `APPROVAL_CONTEXT_CHANGED` (details.files, details.reason), mirroring BE.
   */
  queueContextChange(file?: string): void {
    this.contextChangeQueue.push(file ?? null);
  }

  /** Marks the next AI fix as touching test expectations (requires a confirmation). */
  setNextFixTestExpectationChange(value: boolean): void {
    this.nextFixTestExpectationChange = value;
  }

  /**
   * Simulates the BE `reports.preview` format status (#10): e.g. PDF can be
   * reported unsupported with a reason code, disabling the option in E-12.
   */
  setReportFormatSupport(format: ReportFormat, supported: boolean, reasonCode?: string): void {
    this.reportFormatSupport[format] = {
      supported,
      reasonCode: supported ? null : (reasonCode ?? 'format_not_supported'),
    };
  }

  /** Emits one rescan progress frame; finishes the rescan after the last frame. */
  advanceRescan(): void {
    const rescan = this.runningRescan;
    if (!rescan) return;
    if (rescan.frameIndex < RESCAN_FRAMES.length) {
      const frame = RESCAN_FRAMES[rescan.frameIndex]!;
      rescan.frameIndex += 1;
      this.emitProgress(rescan.scan_id, frame.step, frame.current, frame.total);
      return;
    }
    this.clearRescanTimer();
    this.runningRescan = null;
    const outcome = this.rescanOutcomeQueue.shift() ?? 'verified';
    this.finishRescan(rescan, outcome, false);
  }

  /* ------------- Round 6 test / preview controls (#11/#12) ------------- */

  /**
   * Queues a context change before the next `run.prepare` approval: the
   * approval is invalidated and `approvals.decide(approve)` rejects with
   * `APPROVAL_CONTEXT_CHANGED` (mirrors a scope/authorization edit in flight).
   */
  queueActiveContextChange(): void {
    this.activeContextChangeQueue.push(true);
  }

  /** Emits one `evt.active.progress` frame; finishes the run after the last planned request or budget. */
  advanceActiveRun(): void {
    const record = this.runningActiveRunRecord();
    if (!record) return;
    if (record.run.requests_sent >= record.run.budget_requests) {
      this.finishActiveRun(record, 'completed', 'budget_exhausted');
      return;
    }
    if (record.nextIndex >= record.plan.length) {
      this.finishActiveRun(record, 'completed', null);
      return;
    }
    const step = record.plan[record.nextIndex]!;
    record.nextIndex += 1;
    record.run.requests_sent += 1;
    this.activeRequestSeq += 1;
    let findingAdded = false;
    if (step.finding) {
      findingAdded = this.recordActiveRunFinding(record, step);
    }
    const progress: ActiveProgressEvent = {
      run_id: record.run.id,
      requests_sent: record.run.requests_sent,
      budget_requests: record.run.budget_requests,
      last_request_summary: step.summary,
    };
    record.run.last_request_summary = step.summary;
    this.emit(EVENTS.activeProgress, progress);
    if (findingAdded) {
      this.emit(EVENTS.findingsUpdated, { session_id: record.sessionId });
    }
    if (record.run.requests_sent >= record.run.budget_requests) {
      this.finishActiveRun(record, 'completed', 'budget_exhausted');
      return;
    }
    if (record.nextIndex >= record.plan.length) {
      this.finishActiveRun(record, 'completed', null);
    }
  }

  /** Advances the active run until it stops (deterministic, bounded). */
  advanceActiveRunAll(maxSteps = 1000): void {
    for (let i = 0; i < maxSteps; i += 1) {
      if (!this.runningActiveRunRecord()) return;
      this.advanceActiveRun();
    }
  }

  /* ------------- Round 7 test / preview controls (#13/#15) ------------- */

  /**
   * Overrides the deterministic outcome of the next test runs per framework
   * (tests / preview error demos). `karma` changes Angular discovery too.
   */
  setTestsScenario(config: {
    dotnet?: MockTestsScenario;
    angular?: MockTestsScenario;
    e2e?: MockE2eScenario;
  }): void {
    if (config.dotnet) this.testsScenario.dotnet = config.dotnet;
    if (config.angular) this.testsScenario.angular = config.angular;
    if (config.e2e) this.testsScenario.e2e = config.e2e;
  }

  /* ------------- Round 8 test / preview controls (#14/#16) ------------- */

  /** #14: makes the next generation AI call fail with `code` (default bad response). */
  queueGenerationFailure(code = 'TEST_GENERATION_BAD_RESPONSE'): void {
    this.aiFailureQueue.push(code);
  }

  /** #16: sets the guard variant of the next failed-test fix proposal. */
  setNextTestFixGuard(guard: MockTestFixGuard): void {
    this.nextTestFixGuard = guard;
  }

  /** #16: queues the outcome of the next single-test rerun (default `verified`). */
  queueTestFixRerunOutcome(
    outcome: 'verified' | 'still_open' | 'skipped' | 'unverified',
  ): void {
    this.testFixRerunQueue.push(outcome);
  }

  /** #14: queues a context change before the next test_write approval (`APPROVAL_CONTEXT_CHANGED`). */
  queueTestWriteContextChange(file?: string): void {
    this.testWriteContextChangeQueue.push(file ?? null);
  }

  /** #14: queues a target-file change before the next test_write approval (`TARGET_FILE_CHANGED`). */
  queueTestWriteTargetChanged(file?: string): void {
    this.testWriteTargetChangeQueue.push(file ?? null);
  }

  /**
   * Emits the next `evt.tests.progress` frame of the running test run, or the
   * terminal `evt.tests.updated` (completed / cancelled / build_failed /
   * runner_missing / unsupported / crashed). In autoTick mode a timer calls this.
   */
  advanceTestRun(): void {
    const record = this.runningTestRunRecord();
    if (!record) return;
    const { run, scenario } = record;
    if (scenario === 'runner_missing') {
      this.finishTestRun(
        record,
        'runner_missing',
        run.framework === 'dotnet'
          ? 'DOTNET_SDK_NOT_FOUND'
          : run.framework === 'angular_e2e'
            ? 'PLAYWRIGHT_UNAVAILABLE'
            : 'NODE_NOT_FOUND',
      );
      return;
    }
    if (scenario === 'karma') {
      this.finishTestRun(record, 'unsupported', 'KARMA_UNSUPPORTED');
      return;
    }
    if (scenario === 'build_failed') {
      this.finishTestRun(record, 'build_failed', 'BUILD_FAILED', MOCK_BUILD_ERROR_MESSAGE);
      return;
    }
    if (scenario === 'unsupported') {
      this.finishTestRun(record, 'unsupported', 'UNSUPPORTED_RUNNER');
      return;
    }
    if (record.nextIndex >= record.plan.length) {
      this.finishTestRun(record, 'completed');
      return;
    }
    const item = record.plan[record.nextIndex]!;
    record.nextIndex += 1;
    this.testResultSeq += 1;
    const result: MockTestResultItem = {
      id: `test-result-${this.testResultSeq}`,
      run_id: run.id,
      test_key: item.test_key,
      name: item.name,
      framework: run.framework,
      status: item.outcome,
      duration_ms: item.duration_ms,
      ...(item.failure_message ? { failure_message: item.failure_message } : {}),
      ...(item.location_file ? { location_file: item.location_file } : {}),
      ...(item.location_line !== undefined ? { location_line: item.location_line } : {}),
      ...(item.stack_trace ? { stack_trace: item.stack_trace } : {}),
      ...(item.remaining_steps ? { remaining_steps: [...item.remaining_steps] } : {}),
      ...(item.screenshot_path ? { screenshot_path: item.screenshot_path } : {}),
      ...(item.output_excerpt ? { output_excerpt: item.output_excerpt } : {}),
      ...(record.generated ? { is_generated: true } : {}),
    };
    record.results.push(result);
    if (item.outcome === 'passed') run.totals_passed += 1;
    else if (item.outcome === 'failed') run.totals_failed += 1;
    else run.totals_skipped += 1;
    const progress: TestsProgressEvent = {
      run_id: run.id,
      passed: run.totals_passed,
      failed: run.totals_failed,
      skipped: run.totals_skipped,
      completed: record.results.length,
      total: record.plan.length,
    };
    this.emit(EVENTS.testsProgress, progress);
    if (scenario === 'crashed' && record.nextIndex >= 2) {
      this.finishTestRun(record, 'crashed', 'RUNNER_CRASHED');
      return;
    }
    if (record.nextIndex >= record.plan.length) {
      this.finishTestRun(record, 'completed');
    }
  }

  /** Advances the running test run until it finishes (deterministic, bounded). */
  advanceTestRunAll(maxSteps = 1000): void {
    for (let i = 0; i < maxSteps; i += 1) {
      if (!this.runningTestRunRecord()) return;
      this.advanceTestRun();
    }
  }

  /* ------------- Round 10 test / preview controls (#18-#20) ------------- */

  /** Selects the inventory preset used by the next `packages.inventory.refresh`. */
  setPackageInventoryPreset(preset: MockPackageInventoryPreset): void {
    this.packageInventoryPreset = preset;
  }

  /** Drops stored inventories so `packages.inventory.latest` returns none (E-26 empty state). */
  clearPackageInventories(): void {
    this.packageInventories = [];
  }

  /** Queues the outcome of the next package update (default `verified`). */
  queuePackageUpdateOutcome(outcome: MockPackageUpdateOutcome): void {
    this.packageUpdateOutcomeQueue.push(outcome);
  }

  /** Queues a file-change context before the next package update approval (`APPROVAL_CONTEXT_CHANGED`). */
  queuePackageContextChange(): void {
    this.packageContextChangeQueue.push(true);
  }

  /** Makes the next `packages.update.revert` fail with `UPDATE_REVERT_CONFLICT`. */
  queuePackageRevertConflict(): void {
    this.packageRevertConflictQueue.push(true);
  }

  /** Marks the next post-update AI fix proposal as expectation-changing or guard-blocked. */
  setNextPackageFixGuard(guard: MockPackageFixGuard): void {
    this.nextPackageFixGuard = guard;
  }

  /** Queues the outcome of the next post-update AI fix rerun (default `verified`). */
  queuePackageFixOutcome(outcome: 'verified' | 'still_open' | 'unverified'): void {
    this.packageFixOutcomeQueue.push(outcome);
  }

  /** Advances the running package update by one step (and emits `evt.packages.updated`). */
  advancePackageUpdate(): void {
    const record = this.packageUpdateRecords.find((item) => item.update.state === 'running');
    if (!record) return;
    if (record.update.fix_id) {
      this.advancePackageFixRecord(record);
      return;
    }
    const finalStep = record.finalSteps[record.nextIdx];
    if (!finalStep) {
      this.finalizePackageUpdate(record);
      return;
    }
    record.update.steps = record.update.steps.map((step) =>
      step.step === finalStep.step
        ? {
            step: step.step,
            status: finalStep.status,
            ...(finalStep.message !== undefined ? { message: finalStep.message } : {}),
          }
        : step,
    );
    record.nextIdx += 1;
    const next = record.finalSteps[record.nextIdx];
    if (!next) {
      this.finalizePackageUpdate(record);
      return;
    }
    record.update.steps = record.update.steps.map((step) =>
      step.step === next.step ? { step: step.step, status: 'running' } : step,
    );
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: record.update.inventory_id });
  }

  /** Advances the running package update until it settles (deterministic, bounded). */
  advancePackageUpdateAll(maxSteps = 50): void {
    for (let i = 0; i < maxSteps; i += 1) {
      const running = this.packageUpdateRecords.some((item) => item.update.state === 'running');
      if (!running) return;
      this.advancePackageUpdate();
    }
  }

  /* ------------- Round 11 test / preview controls (#21-#23) ------------- */

  /** Selects the workspace git state preset (resets any in-memory git state). */
  setGitPreset(preset: MockGitPreset): void {
    this.gitPreset = preset;
    this.gitStates.clear();
  }

  /** Marks the GitHub App client id as configured / missing (`DUYARGA_GITHUB_CLIENT_ID`). */
  setGitAppConfigured(configured: boolean): void {
    this.gitAuthState.appConfigured = configured;
  }

  /** Directly connects GitHub (bypasses the device flow / PAT validation for tests). */
  connectGitHub(args: { login?: string; method?: GitAuthMethod } = {}): void {
    this.gitAuthState.connected = true;
    this.gitAuthState.method = args.method ?? 'app';
    this.gitAuthState.login = args.login ?? 'elif-kaya';
    this.emit(EVENTS.gitUpdated, { workspace_id: this.activeWorkspaceId ?? 'mock-ws' });
  }

  /** Scripts the device-flow poll results returned by successive `git.auth.pollDeviceFlow` calls. */
  queueDeviceFlowPolls(polls: DeviceFlowPoll[]): void {
    this.devicePollScript = polls.map((poll) => clone(poll));
  }

  /** Next `git_commit` / `git_pr_create` approval: `APPROVAL_CONTEXT_CHANGED` (files changed). */
  queueGitContextChange(): void {
    this.gitContextChangeQueue.push(true);
  }

  /** Next approved commit fails with `GIT_COMMIT_FAILED` and the given bounded output. */
  queueGitCommitFailure(outputSummary?: string): void {
    this.gitCommitFailureQueue.push(outputSummary ?? null);
  }

  /** Next approved push fails with `GIT_PUSH_FAILED` and the given bounded output. */
  queueGitPushFailure(outputSummary?: string): void {
    this.gitPushFailureQueue.push(outputSummary ?? null);
  }

  /** Next `git_pr_create` approval finds an existing open PR (`GITHUB_PR_EXISTS`). */
  queuePrExists(): void {
    this.prExistsQueue.push(true);
  }

  /** Queues the outcome of the next `git.pr.refreshCi` (default: `passed`). */
  queueCiOutcome(outcome: MockCiOutcome): void {
    this.ciOutcomeQueue.push(outcome);
  }

  /** Current persisted status of one finding (tests). */
  getFindingStatus(findingId: string): string | null {
    for (const findings of this.sessions.values()) {
      const found = findings.find((f) => f.finding_id === findingId);
      if (found) return found.status;
    }
    return null;
  }

  /** Current content of a mock workspace file (tests: apply/revert whole-file checks). */
  getMockFile(path: string): string | null {
    if (this.fileOverrides.has(path)) return this.fileOverrides.get(path)!;
    return MOCK_WORKSPACE_FILES[path] ?? null;
  }

  /** Initial mock workspace file text for a path (same as MOCK_WORKSPACE_FILES). */
  private currentFileContent(path: string): string | null {
    return this.getMockFile(path);
  }

  /** Seeds a prior completed scan/session (tests and preview deep links). */
  seedCompletedScan(
    args: { workspacePath?: string; findingSet?: 'default' | 'none' | 'many' } = {},
  ): ScanSummary {
    const path = args.workspacePath ?? MOCK_PATHS.siparis;
    const ws = this.ensureWorkspace(path);
    const baseSpec = folderSpecFor(path) ?? folderSpecFor(MOCK_PATHS.siparis)!;
    const spec: FolderSpec = args.findingSet
      ? { ...baseSpec, findingSet: args.findingSet }
      : baseSpec;
    const sessionId = this.ensureActiveSession(ws);
    const scanId = this.nextScanId();
    const started = this.now();
    const finished = new Date(started.getTime() + SCAN_DURATION_MS);
    const findings = this.nextFindings(
      spec,
      sessionId,
      scanId,
      started.toISOString(),
      finished.toISOString(),
    );
    this.sessions.get(sessionId)!.push(...findings);
    const summary = buildScanSummary({
      scan_id: scanId,
      session_id: sessionId,
      workspace_id: ws.id,
      kind: 'passive',
      status: 'completed',
      started_at: started.toISOString(),
      finished_at: finished.toISOString(),
      duration_ms: SCAN_DURATION_MS,
      spec,
      findings,
      kbSnapshot: kbSnapshotOf(this.kb),
    });
    this.scans.unshift(summary);
    return clone(summary);
  }

  /** Read-only view of the in-memory backend for assertions. */
  getState(): {
    consents: Consent[];
    workspaces: Workspace[];
    activeWorkspaceId: string | null;
    scans: ScanSummary[];
    runningScanId: string | null;
    sessionIds: string[];
    findingsCounts: Record<string, number>;
    kb: KbStatus;
    kbHistory: KbUpdateRun[];
    kbUpdating: boolean;
    settings: Record<string, unknown>;
    aiKey: {
      kind: AiConnectionKind;
      provider: string;
      providerLabel: string;
      maskedKey: string | null;
      model: string;
      lastUsedAt: string | null;
    } | null;
    aiCalls: Array<{ ai_call_id: string; status: string; fix_id: string | null }>;
    fixes: FixDetail[];
    approvals: Array<{ approval_id: string; status: string; fix_id: string }>;
    reportExports: ReportExportResult[];
    reportFiles: string[];
    authorization: Authorization | null;
    activeRuns: ActiveRun[];
    testRuns: TestRun[];
    testResults: Record<string, TestResultItem[]>;
    /** #14: generated test rows (written or proposed). */
    generatedTests: GeneratedTest[];
    /** S5b: current D status, stored events and extension submission rows. */
    d: DStatus;
    dEvents: DEventItem[];
    dExtensionItems: DExtensionMatch[];
    /** P3: application update state machine snapshot. */
    appUpdate: {
      checkStatus: AppUpdateCheckStatus;
      state: AppUpdateState;
      latestVersion: string | null;
      errorCode: string | null;
      pendingInstall: boolean;
    };
  } {
    const findingsCounts: Record<string, number> = {};
    for (const [id, list] of this.sessions.entries()) findingsCounts[id] = list.length;
    return {
      consents: clone(this.consents),
      workspaces: clone(this.workspaces),
      activeWorkspaceId: this.activeWorkspaceId,
      scans: clone(this.scans),
      runningScanId: this.currentScan ? this.currentScan.scan_id : null,
      sessionIds: [...this.sessions.keys()],
      findingsCounts,
      kb: clone(this.kb),
      kbHistory: clone(this.kbHistory),
      kbUpdating: this.runningKbUpdate !== null,
      settings: clone(this.settingsValues),
      aiKey: this.aiKey
        ? {
            kind: this.aiKey.kind,
            provider: this.aiKey.provider,
            providerLabel: this.aiKey.providerLabel,
            maskedKey: this.aiKey.maskedHint,
            model: this.aiKey.model,
            lastUsedAt: this.aiKey.lastUsedAt,
          }
        : null,
      aiCalls: this.aiCalls.map((c) => ({
        ai_call_id: c.ai_call_id,
        status: c.status,
        fix_id: c.fix_id,
      })),
      fixes: clone(this.fixes.map((f) => f.detail)),
      approvals: this.approvals.map((a) => ({
        approval_id: a.approval_id,
        status: a.status,
        fix_id: a.subject_id,
      })),
      reportExports: clone(this.reportExports),
      reportFiles: [...this.reportFiles.keys()],
      authorization: this.currentAuthorization(),
      activeRuns: clone(this.activeRuns.map((record) => record.run)),
      testRuns: clone(this.testRuns.map((record) => record.run)),
      testResults: Object.fromEntries(
        this.testRuns.map((record) => [record.run.id, clone(record.results)]),
      ),
      generatedTests: clone(this.generatedTests.map((test) => this.generatedTestWire(test))),
      d: clone(this.dStatus),
      dEvents: clone(this.dEvents),
      dExtensionItems: clone(this.dExtensionItems),
      appUpdate: {
        checkStatus: this.appUpdateCheckStatus,
        state: this.appUpdateState,
        latestVersion: this.appUpdateLatest,
        errorCode: this.appUpdateErrorCode,
        pendingInstall: this.appUpdatePending !== null,
      },
    };
  }

  private generatedTestWire(test: MockGeneratedTest): GeneratedTest {
    return {
      id: test.id,
      session_id: test.sessionId,
      target: test.target,
      selection: clone(test.selection),
      files: clone(test.files),
      state: test.state,
      approval_id: test.approvalId,
      snapshot_id: test.snapshotId,
      ai_call_id: test.aiCallId,
      run_id: test.runId,
      test_expectation_changed: test.testExpectationChanged,
      expectation_change_files: [...test.expectationChangeFiles],
      created_at: test.createdAt,
      written_at: test.writtenAt,
    };
  }

  /* ---------------------------- Handlers ----------------------------- */

  private async handle(method: string, params: Record<string, unknown>): Promise<unknown> {
    switch (method) {
      case 'app.info':
        return appInfo();
      case 'app.bootstrap':
        return this.bootstrap();
      case 'consents.list':
        return { items: clone(this.consents) };
      case 'consents.grant':
        return this.grantConsent(params as unknown as ConsentGrantParams);
      case 'consents.revoke':
        return this.revokeConsent(params as unknown as ConsentRevokeParams);
      case 'workspace.detect':
        return this.detectWorkspace(params as unknown as WorkspacePathParams);
      case 'workspace.choose':
        return this.chooseWorkspace(params as unknown as WorkspacePathParams);
      case 'workspace.setActive':
        return this.setActiveWorkspace(params as unknown as WorkspaceSetActiveParams);
      case 'workspace.getActive':
        return this.getActiveWorkspace();
      case 'settings.get':
        return this.getSettings(params as unknown as SettingsGetParams);
      case 'settings.set':
        return this.setSetting(params as unknown as SettingsSetParams);
      case 'kb.status':
        return this.kbStatus();
      case 'kb.checkNow':
        return this.checkKb();
      case 'kb.updateNow':
        return this.startKbUpdate();
      case 'kb.history':
        return this.kbHistoryList(params as unknown as KbHistoryParams);
      case 'scan.start':
        return this.startScan(params as unknown as ScanStartParams);
      case 'scan.cancel':
        return this.cancelScan(params as unknown as ScanIdParams);
      case 'scan.get':
      case 'scan.summary':
        return this.getScan(params as unknown as ScanIdParams);
      case 'scan.list':
        return this.listScans(params as unknown as ScanListParams);
      case 'findings.list':
        return this.listFindings(params as unknown as FindingsListParams);
      case 'findings.get':
        return this.getFinding(params as Record<string, unknown>);
      case 'findings.counts':
        return this.countFindings(params as Record<string, unknown>);
      case 'findings.decide':
        return this.decideFindings(params as unknown as FindingsDecideParams);
      case 'findings.clearDecision':
        return this.clearFindingDecision(params as unknown as FindingsClearDecisionParams);
      case 'ai.providers.list':
        return this.providersList();
      case 'ai.discover':
        return this.aiDiscover();
      case 'ai.connectCli':
        return this.aiConnectCli(params as unknown as AiConnectCliParams);
      case 'ai.connectLocal':
        return this.aiConnectLocal(params as unknown as AiConnectLocalParams);
      case 'ai.keyStatus':
        return this.aiKeyStatus();
      case 'ai.keySet':
        return this.aiKeySet(params as unknown as AiKeySetParams);
      case 'ai.keyRemove':
        return this.aiKeyRemove();
      case 'ai.decide':
        return this.aiDecide(params as unknown as AiDecideParams);
      case 'fix.prepareAi':
        return this.prepareAi(params as unknown as FixPrepareAiParams);
      case 'fix.get':
        return this.getFix(params as unknown as FixIdParams);
      case 'fix.prepareApply':
        return this.prepareApply(params as unknown as FixPrepareApplyParams);
      case 'fix.reject':
        return this.rejectFix(params as unknown as FixIdParams);
      case 'fix.revert':
        return this.revertFix(params as unknown as FixIdParams);
      case 'fix.prepareUserDiff':
        return this.prepareUserDiff(params as unknown as FixPrepareUserDiffParams);
      case 'fix.getUserEditBase':
        return this.getUserEditBase(params as unknown as FixUserEditBaseParams);
      case 'reports.preview':
        return this.reportsPreview(params as unknown as ReportsPreviewParams);
      case 'reports.export':
        return this.reportsExport(params as unknown as ReportsExportParams);
      case 'approvals.get':
        return this.getApproval(params as unknown as ApprovalsGetParams);
      case 'approvals.decide':
        return this.decideApproval(params as unknown as ApprovalsDecideParams);
      case 'approvals.cancel':
        return this.cancelApproval(params as unknown as ApprovalsCancelParams);
      case 'authorization.save':
        return this.saveAuthorization(params as unknown as AuthorizationSaveParams);
      case 'authorization.get':
        return this.getAuthorization(params as unknown as AuthorizationGetParams);
      case 'run.prepare':
        return this.prepareActiveRun(params as unknown as ActiveRunPrepareParams);
      case 'run.get':
        return this.getActiveRun(params as unknown as ActiveRunIdParams);
      case 'run.list':
        return this.listActiveRuns(params as unknown as ActiveRunListParams);
      case 'run.stop':
        return this.stopActiveRun(params as unknown as ActiveRunIdParams);
      case 'tests.discover':
        return this.discoverTests(params as unknown as TestsDiscoverParams);
      case 'tests.run':
        return this.startTestRun(params as unknown as TestsRunParams);
      case 'tests.cancel':
        return this.cancelTestRun(params as unknown as TestsRunIdParams);
      case 'tests.get':
        return this.getTestRun(params as unknown as TestsRunIdParams);
      case 'tests.results':
        return this.listTestResults(params as unknown as TestsResultsParams);
      case 'tests.history':
        return this.listTestRuns(params as unknown as TestsHistoryParams);
      case 'tests.screenshot':
        return this.screenshotTestResult(params as unknown as TestsScreenshotParams);
      case 'tests.generate.prepare':
        return this.testsGeneratePrepare(params as unknown as TestsGeneratePrepareParams);
      case 'tests.generate.prepareWrite':
        return this.testsGeneratePrepareWrite(params as unknown as TestsGeneratePrepareWriteParams);
      case 'tests.generate.get':
        return this.testsGenerateGet(params as unknown as TestsGenerateGetParams);
      case 'tests.fix.prepareAi':
        return this.testsFixPrepareAi(params as unknown as TestsFixPrepareAiParams);
      case 'packages.inventory.refresh':
        return this.packageInventoryRefresh(params as unknown as PackagesInventoryRefreshParams);
      case 'packages.inventory.latest':
        return this.packageInventoryLatest(params as unknown as PackagesInventoryLatestParams);
      case 'packages.inventory.get':
        return this.packageInventoryGet(params as unknown as PackagesInventoryGetParams);
      case 'packages.prepareUpdate':
        return this.packagePrepareUpdate(params as unknown as PackagesPrepareUpdateParams);
      case 'packages.update.get':
        return this.packageUpdateGet(params as unknown as PackagesUpdateIdParams);
      case 'packages.update.revert':
        return this.packageUpdateRevert(params as unknown as PackagesUpdateIdParams);
      case 'packages.fix.prepareAi':
        return this.packageFixPrepareAi(params as unknown as PackagesFixPrepareAiParams);
      case 'git.status':
        return this.gitStatus(params as unknown as GitStatusParams);
      case 'git.auth.status':
        return this.gitAuthStatus();
      case 'git.auth.startDeviceFlow':
        return this.gitAuthStartDeviceFlow();
      case 'git.auth.pollDeviceFlow':
        return this.gitAuthPollDeviceFlow();
      case 'git.auth.setPat':
        return this.gitAuthSetPat(params as unknown as GitAuthSetPatParams);
      case 'git.auth.signOut':
        return this.gitAuthSignOut();
      case 'git.prepareBranch':
        return this.gitPrepareBranch(params as unknown as GitPrepareBranchParams);
      case 'git.prepareCommit':
        return this.gitPrepareCommit(params as unknown as GitPrepareCommitParams);
      case 'git.preparePush':
        return this.gitPreparePush(params as unknown as GitPreparePushParams);
      case 'git.preparePr':
        return this.gitPreparePr(params as unknown as GitPreparePrParams);
      case 'git.prs.list':
        return this.gitPrsList(params as unknown as GitPrsListParams);
      case 'git.pr.refreshCi':
        return this.gitPrRefreshCi(params as unknown as GitPrRefreshCiParams);
      case 'autoPlan.generate':
        return this.autoPlanGenerate(params as unknown as AutoPlanGenerateParams);
      case 'autoPlan.get':
        return this.autoPlanGet(params as unknown as AutoPlanIdParams);
      case 'autoPlan.editStep':
        return this.autoPlanEditStep(params as unknown as AutoPlanEditStepParams);
      case 'autoPlan.prepareStep':
        return this.autoPlanPrepareStep(params as unknown as AutoPlanStepIdParams);
      case 'autoPlan.retryStep':
        return this.autoPlanRetryStep(params as unknown as AutoPlanStepIdParams);
      case 'autoPlan.rejectAll':
        return this.autoPlanRejectAll(params as unknown as AutoPlanIdParams);
      case 'autoPlan.close':
        return this.autoPlanClose(params as unknown as AutoPlanIdParams);
      case 'd.status':
        return this.dStatusNow();
      case 'd.prepareActivate':
        return this.prepareDActivate(params as unknown as DPrepareActivateParams);
      case 'd.stop':
        return this.stopD();
      case 'd.resolveStopChoice':
        return this.resolveDStopChoice(params as unknown as DResolveStopChoiceParams);
      case 'd.events.list':
        return this.listDEvents(params as unknown as DEventsListParams);
      case 'd.events.get':
        return this.getDEvent(params as unknown as DEventsGetParams);
      case 'd.events.delete':
        return this.deleteDEvents(params as unknown as DEventsDeleteParams);
      case 'd.events.deleteAll':
        return this.deleteAllDEvents();
      case 'd.extension.status':
        return this.dExtensionStatus();
      case 'd.extension.setEnabled':
        return this.setDExtensionEnabled(params as unknown as DExtensionSetEnabledParams);
      case 'appUpdate.check':
        return this.checkAppUpdate();
      case 'appUpdate.prepareInstall':
        return this.prepareAppUpdateInstall(params as unknown as AppUpdatePrepareInstallParams);
      case 'appUpdate.install':
        return this.installAppUpdate(params as unknown as AppUpdateInstallParams);
      case 'runtime.stopAll':
        return this.stopAll();
      default:
        throw mockError('UNKNOWN_METHOD', `Unknown method: ${method}`, { method });
    }
  }

  private nowIso(): string {
    return this.now().toISOString();
  }

  /* ------------------------- Consent / workspace --------------------- */

  private activePrivacyConsent(): Consent | null {
    let latest: Consent | null = null;
    for (const consent of this.consents) {
      if (consent.kind !== 'privacy_onboarding' || !consent.granted || consent.revoked_at !== null) {
        continue;
      }
      if (latest === null || consent.granted_at > latest.granted_at) latest = consent;
    }
    return latest;
  }

  private requireConsent(): void {
    if (this.activePrivacyConsent() === null) {
      throw mockError('CONSENT_REQUIRED', 'Privacy onboarding consent has not been granted.', {
        consent_kind: 'privacy_onboarding',
      });
    }
  }

  private bootstrap(): AppBootstrap {
    const consent = this.activePrivacyConsent();
    return {
      app: appInfo(),
      consent_required: consent === null,
      privacy_consent: clone(consent),
      active_workspace: clone(this.activeWorkspace()),
      kb: this.kbStatus(),
      ai: {
        connected: this.aiKey !== null,
        provider: this.aiKey ? this.aiKey.provider : null,
      },
      d: {
        state: this.dStatus.state,
        available: this.dStatus.supported,
        reason_code: 'device_level_disabled_by_default',
      },
      privacy_text_id: PRIVACY_TEXT_ID,
      privacy_text_version: PRIVACY_TEXT_VERSION,
    };
  }

  private kbStatus(): KbStatus {
    return clone(this.kb);
  }

  /* --------------------------- KB updates (#05) ---------------------- */

  private setSetting(p: SettingsSetParams): SettingsSetResult {
    const key = String(p.key ?? '');
    if (!(key in DEFAULT_SETTINGS)) {
      throw mockError('SETTING_UNKNOWN', `Unknown setting key: ${key}`, { key });
    }
    const booleanKeys = [
      'auto_update_kb',
      'auto_update_rules',
      'system_notifications_enabled',
      'telemetry_enabled',
      'auto_select_enabled',
    ];
    if (booleanKeys.includes(key) && typeof p.value !== 'boolean') {
      throw mockError('INVALID_PARAMS', `Invalid value for setting ${key}: expected boolean`, {
        field: 'value',
        key,
        expected: 'boolean',
      });
    }
    if (key === 'update_channel' && p.value !== 'stable' && p.value !== 'beta') {
      throw mockError('INVALID_PARAMS', `Invalid value for setting ${key}: expected "stable" or "beta"`, {
        field: 'value',
        key,
      });
    }
    this.settingsValues[key] = p.value;
    return { key, value: p.value, updated_at: this.nowIso() };
  }

  /**
   * Mirrors BE `kb.checkNow`: consent gate, a `version_metadata` update_runs
   * row, runtime state update (`update_available` / `up_to_date`), event, then
   * the KbCheckResult.
   */
  private checkKb(): KbCheckResult {
    this.requireConsent();
    const checkedAt = this.nowIso();
    const active = this.kb.active_version;
    const kbUpdateAvailable = active !== KB_UPDATED_VERSION;
    const rulesUpdateAvailable = kbUpdateAvailable;
    const availableVersion = kbUpdateAvailable ? KB_UPDATED_VERSION : null;
    const anything = kbUpdateAvailable || rulesUpdateAvailable;
    const newerRulePacks = rulesUpdateAvailable ? ['angular_ts', 'dotnet_csharp'] : [];
    this.recordKbRun({
      kind: 'version_metadata',
      trigger: 'manual',
      startedAt: checkedAt,
      finishedAt: checkedAt,
      status: anything ? 'succeeded' : 'no_update',
      fromVersion: active,
      toVersion: availableVersion,
      source: 'osv_modified+kev+rule_channel',
      errorCode: null,
      errorMessage: null,
      bytesIn: 0,
    });
    this.kb = {
      ...this.kb,
      state: anything ? 'update_available' : 'up_to_date',
      update_available: anything,
      last_checked_at: checkedAt,
      last_error_code: null,
    };
    this.emit(EVENTS.kbUpdated, {
      state: this.kb.state,
      active_version: active,
    });
    return {
      checked_at: checkedAt,
      active_version: active,
      available_version: availableVersion,
      kb_update_available: kbUpdateAvailable,
      rules_update_available: rulesUpdateAvailable,
      newer_rule_packs: newerRulePacks,
    };
  }

  private kbHistoryList(p: KbHistoryParams): KbHistoryResult {
    const rawLimit = Number(p.limit ?? 20);
    const limit = Math.min(Math.max(Number.isFinite(rawLimit) ? rawLimit : 20, 1), 100);
    return { items: clone(this.kbHistory.slice(0, limit)) };
  }

  private recordKbRun(run: {
    kind: KbUpdateRun['kind'];
    trigger: 'manual' | 'auto';
    startedAt: string;
    finishedAt: string;
    status: 'succeeded' | 'failed' | 'no_update' | 'offline';
    fromVersion: string | null;
    toVersion: string | null;
    source: string | null;
    errorCode: string | null;
    errorMessage: string | null;
    bytesIn: number;
  }): void {
    this.kbHistory.unshift({
      id: `kb-run-${++this.kbSeq}`,
      kind: run.kind,
      trigger: run.trigger,
      started_at: run.startedAt,
      finished_at: run.finishedAt,
      status: run.status,
      from_version: run.fromVersion,
      to_version: run.toVersion,
      source: run.source,
      bytes_in: run.bytesIn,
      error_code: run.errorCode,
      error_message: run.errorMessage,
    });
  }

  /**
   * BE `perform_update` writes one `rule_pack` row and one `kb` row per attempt
   * (same started_at); the newest list has the kb row first (same-time tie).
   */
  private recordKbUpdateRuns(run: {
    startedAt: string;
    finishedAt: string;
    status: 'succeeded' | 'failed' | 'no_update' | 'offline';
    fromVersion: string;
    fromRules: string;
    toVersion: string | null;
    toRules: string | null;
    errorCode: string | null;
    errorMessage: string | null;
    kbBytesIn: number;
    ruleBytesIn: number;
  }): void {
    const failed = run.status === 'failed' || run.status === 'offline';
    this.recordKbRun({
      kind: 'rule_pack',
      trigger: 'manual',
      startedAt: run.startedAt,
      finishedAt: run.finishedAt,
      status: run.status,
      fromVersion: run.fromRules,
      toVersion: run.toRules,
      source: failed ? null : 'rule_channel',
      errorCode: run.errorCode,
      errorMessage: run.errorMessage,
      bytesIn: run.ruleBytesIn,
    });
    this.recordKbRun({
      kind: 'kb',
      trigger: 'manual',
      startedAt: run.startedAt,
      finishedAt: run.finishedAt,
      status: run.status,
      fromVersion: run.fromVersion,
      toVersion: run.toVersion,
      source: failed ? null : 'osv+kev+epss',
      errorCode: run.errorCode,
      errorMessage: run.errorMessage,
      bytesIn: run.kbBytesIn,
    });
  }

  /**
   * Mirrors BE `kb.updateNow`: consent gate, runtime state `updating`, emits
   * `evt.kb.updated` updating immediately and stays pending (BE downloads
   * synchronously) until `advanceKbUpdate()` finishes it with success /
   * no_update / the queued failure (error envelope + error/offline event).
   * A failure never changes the active snapshot.
   */
  private startKbUpdate(): Promise<KbUpdateResult> {
    this.requireConsent();
    if (this.runningKbUpdate) {
      throw mockError('INTERNAL_ERROR', 'A knowledge base update is already running.');
    }
    const fromVersion = this.kb.active_version;
    const startedAt = this.nowIso();
    this.kb = { ...this.kb, state: 'updating', last_error_code: null };
    return new Promise<KbUpdateResult>((resolve, reject) => {
      this.runningKbUpdate = { startedAt, fromVersion, resolve, reject };
      this.emit(EVENTS.kbUpdated, { state: 'updating', active_version: fromVersion });
      if (this.autoTick) {
        this.clearKbTimer();
        this.kbTimer = setInterval(() => this.advanceKbUpdate(), this.tickMs);
      }
    });
  }

  private clearKbTimer(): void {
    if (this.kbTimer !== null) {
      clearInterval(this.kbTimer);
      this.kbTimer = null;
    }
  }

  private grantConsent(p: ConsentGrantParams): Consent {
    if (typeof p.kind !== 'string') throw paramError('kind');
    const textId = String(p.text_id ?? '').trim();
    const textVersion = String(p.text_version ?? '').trim();
    const textSha = String(p.text_sha256 ?? '').trim().toLowerCase();
    const subject = String(p.subject_label ?? '').trim();
    if (!textId) throw paramError('text_id');
    if (!textVersion) throw paramError('text_version');
    if (!/^[0-9a-f]{64}$/.test(textSha)) throw paramError('text_sha256');
    if (!subject || subject.length > 200) throw paramError('subject_label');

    const existing = this.consents.find(
      (c) =>
        c.kind === p.kind &&
        c.text_id === textId &&
        c.text_version === textVersion &&
        c.granted &&
        c.revoked_at === null,
    );
    if (existing) return existing;

    const record: Consent = {
      id: `consent-${++this.consentSeq}`,
      kind: p.kind,
      text_id: textId,
      text_version: textVersion,
      text_sha256: textSha,
      subject_label: subject,
      granted: true,
      granted_at: this.nowIso(),
      revoked_at: null,
    };
    this.consents.push(record);
    return record;
  }

  private revokeConsent(p: ConsentRevokeParams): Consent {
    const found = this.consents.find((c) => c.id === p.id);
    if (!found) throw mockError('CONSENT_NOT_FOUND', `No consent with id ${p.id}`, { consent_id: p.id });
    if (found.granted && found.revoked_at === null) found.revoked_at = this.nowIso();
    return found;
  }

  private getSettings(p: SettingsGetParams): SettingsGetResult {
    const keys = p.keys;
    if (Array.isArray(keys)) {
      const values: Record<string, unknown> = {};
      for (const key of keys) {
        if (!(key in DEFAULT_SETTINGS)) {
          throw mockError('SETTING_UNKNOWN', `Unknown setting key: ${key}`, { key });
        }
        values[key] = this.settingsValues[key];
      }
      return { values };
    }
    const values: Record<string, unknown> = {};
    for (const key of Object.keys(DEFAULT_SETTINGS)) values[key] = this.settingsValues[key];
    return { values };
  }

  private activeWorkspace(): Workspace | null {
    return this.workspaces.find((w) => w.id === this.activeWorkspaceId) ?? null;
  }

  private resolveDetection(path: string): WorkspaceDetection {
    const trimmed = path.trim();
    if (!trimmed) throw paramError('path');
    const normalized = normalizeMockPath(trimmed);
    if (normalized === UNREADABLE_NORMALIZED) {
      throw mockError('WORKSPACE_UNREADABLE', 'Permission denied: cannot read workspace root', {
        reason: 'permission_denied',
      });
    }
    const spec = folderSpecFor(trimmed);
    if (!spec) {
      throw mockError('WORKSPACE_UNREADABLE', `workspace path does not exist: ${trimmed}`, {
        reason: 'not_found',
      });
    }
    const detection = detectionFromSpec(trimmed, spec);
    const saved = this.workspaces.find((w) => normalizeMockPath(w.path) === normalized);
    if (saved) detection.saved_workspace_id = saved.id;
    return detection;
  }

  private detectWorkspace(p: WorkspacePathParams): WorkspaceDetection {
    this.requireConsent();
    return this.resolveDetection(String(p.path ?? ''));
  }

  private ensureWorkspace(path: string): Workspace {
    const detection = this.resolveDetection(path);
    const normalized = normalizeMockPath(path);
    const now = this.nowIso();
    const existing = this.workspaces.find((w) => normalizeMockPath(w.path) === normalized);
    if (existing) {
      const updated: Workspace = {
        ...existing,
        name: detection.name,
        path: detection.path,
        kind: detection.kind,
        dotnet_tfm: detection.dotnet && detection.dotnet.tfms.length > 0 ? detection.dotnet.tfms.join(';') : null,
        dotnet_sdk_pin: detection.dotnet?.sdk_pin ?? null,
        angular_version: detection.angular?.angular_version ?? null,
        is_git_repo: detection.is_git_repo,
        git_remote_url: detection.git_remote_url,
        git_remote_provider: detection.git_remote_provider,
        git_default_branch: detection.git_default_branch,
        last_opened_at: now,
        updated_at: now,
      };
      this.workspaces = this.workspaces.map((w) => (w.id === existing.id ? updated : w));
      this.activeWorkspaceId = updated.id;
      return updated;
    }
    const fresh = workspaceFromDetection(
      `mock-ws-${++this.workspaceSeq}`,
      { ...detection, path: detection.path },
      now,
    );
    this.workspaces.push(fresh);
    this.activeWorkspaceId = fresh.id;
    return fresh;
  }

  private chooseWorkspace(p: WorkspacePathParams): WorkspaceChooseResult {
    this.requireConsent();
    const path = String(p.path ?? '');
    const detection = this.resolveDetection(path);
    const workspace = this.ensureWorkspace(path);
    detection.saved_workspace_id = workspace.id;
    return { workspace, detection };
  }

  private setActiveWorkspace(p: WorkspaceSetActiveParams): Workspace {
    this.requireConsent();
    const found = this.workspaces.find((w) => w.id === p.id);
    if (!found) {
      throw mockError('WORKSPACE_NOT_FOUND', `No workspace with id ${p.id}`, { workspace_id: p.id });
    }
    const now = this.nowIso();
    const updated: Workspace = { ...found, last_opened_at: now, updated_at: now };
    this.workspaces = this.workspaces.map((w) => (w.id === found.id ? updated : w));
    this.activeWorkspaceId = updated.id;
    return updated;
  }

  private getActiveWorkspace(): WorkspaceGetActiveResult {
    this.requireConsent();
    return { workspace: this.activeWorkspace() };
  }

  /* ------------------------------- Scan ------------------------------ */

  private nextScanId(): string {
    const seq = this.scanSeq;
    this.scanSeq += 1;
    return seq === 0 ? FIRST_SCAN_ID : `0193b7c4-7c11-7a10-9f0e-3d2c1b0a9${980 + seq}`;
  }

  private ensureActiveSession(ws: Workspace): string {
    const existing = this.workspaceSessions.get(ws.id);
    if (existing && this.sessions.has(existing)) return existing;
    const seq = this.sessionSeq;
    this.sessionSeq += 1;
    const id = seq === 0 ? FIRST_SESSION_ID : `0193b7c4-8f2a-7c31-9a11-5e0d7b6c4b${20 + seq}`;
    this.sessions.set(id, []);
    this.sessionGenerations.set(id, 0);
    this.workspaceSessions.set(ws.id, id);
    return id;
  }

  private nextFindings(
    spec: FolderSpec,
    sessionId: string,
    scanId: string,
    startedAt: string,
    finishedAt: string,
  ): FindingDetail[] {
    const generation = this.sessionGenerations.get(sessionId) ?? 0;
    this.sessionGenerations.set(sessionId, generation + 1);
    if (spec.findingSet === 'none') return [];
    const stamp = (finding: FindingDetail): FindingDetail => {
      finding.first_seen_at = startedAt;
      finding.last_seen_at = finishedAt;
      finding.created_at = finishedAt;
      finding.updated_at = finishedAt;
      finding.first_scan_id = scanId;
      finding.last_scan_id = scanId;
      return finding;
    };
    const findings = SAMPLE_FINDING_DETAILS.map((base) => {
      const finding = clone(base);
      if (generation > 0) {
        finding.finding_id = `${base.finding_id}-s${generation + 1}`;
        finding.fingerprint = `${base.fingerprint}-s${generation + 1}`;
      }
      return stamp(finding);
    });
    if (spec.findingSet === 'many') {
      const suffix = generation > 0 ? `-s${generation + 1}` : '';
      // Grouped sample: ten more XSS findings of the same family (cwe-79) ...
      const xssTemplate = SAMPLE_FINDING_DETAILS.find((finding) => finding.cwe_id === 'CWE-79');
      if (xssTemplate) {
        for (let index = 1; index <= 10; index += 1) {
          const extra = clone(xssTemplate);
          extra.finding_id = `0193b7c4-9b${String(index).padStart(2, '0')}-7d52-8e10-71c2a4b6d9${String(
            30 + index,
          )}${suffix}`;
          extra.fingerprint = `fp-code-dom-xss-${index}${suffix}`;
          extra.title = `DOM XSS (bypassSecurityTrustHtml) #${index}`;
          extra.location = {
            file: `src/Siparis.Web/src/app/siparis/siparis-list-${index}.component.ts`,
            start_line: 60 + index,
            end_line: 60 + index,
          };
          findings.push(stamp(extra));
        }
      }
      // ... and two more overposting findings (cwe-915) so two groups can collapse.
      const overpostTemplate = SAMPLE_FINDING_DETAILS.find((finding) => finding.cwe_id === 'CWE-915');
      if (overpostTemplate) {
        for (let index = 1; index <= 2; index += 1) {
          const extra = clone(overpostTemplate);
          extra.finding_id = `0193b7c4-9c${String(index).padStart(2, '0')}-7d52-8e10-71c2a4b6d9${String(
            60 + index,
          )}${suffix}`;
          extra.fingerprint = `fp-code-overpost-${index}${suffix}`;
          extra.title = `Aşırı veri bağlama (overposting) ek ${index}`;
          extra.location = {
            file: `src/Siparis.Api/Controllers/SiparislerController${index}.cs`,
            start_line: 30 + index,
            end_line: 30 + index,
          };
          findings.push(stamp(extra));
        }
      }
    }
    return findings;
  }

  private startScan(p: ScanStartParams): Promise<ScanStartResult> {
    this.requireConsent();
    const kind = p.kind ?? 'passive';
    if (kind !== 'passive') {
      throw mockError('INVALID_PARAMS', "Only 'passive' scans are supported in this build.", {
        field: 'kind',
        reason: 'unsupported_scan_kind',
      });
    }
    if (Array.isArray(p.parents) && p.parents.length > 0) {
      throw mockError('INVALID_PARAMS', "parents are only valid for a 'rescan'", {
        field: 'parents',
      });
    }
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const spec = folderSpecFor(ws.path);
    if (!spec) throw mockError('UNSUPPORTED', 'Active workspace is not a supported project.');
    if (this.currentScan) {
      throw mockError('SCAN_ALREADY_RUNNING', 'Another scan is already running.');
    }

    const sessionId = this.ensureActiveSession(ws);
    const scanId = this.nextScanId();
    const startedAt = this.nowIso();

    return new Promise<ScanStartResult>((resolve) => {
      this.currentScan = {
        scan_id: scanId,
        session_id: sessionId,
        workspace_id: ws.id,
        kind: 'passive',
        started_at: startedAt,
        frameIndex: 0,
        spec,
        resolve,
      };
      // BE emits scan.updated(running) and the first progress frame synchronously at start.
      const updated: ScanUpdatedEvent = { scan_id: scanId, status: 'running' };
      this.emit(EVENTS.scanUpdated, updated);
      this.emitProgress(scanId, 'detect', 1, SCAN_TOTAL_STEPS);
      if (this.autoTick) this.startTimer();
    });
  }

  private startTimer(): void {
    this.clearTimer();
    this.timer = setInterval(() => this.advance(), this.tickMs);
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  private emitProgress(scanId: string, step: ScanStepKey, current: number, total: number): void {
    const payload: ScanProgressEvent = { scan_id: scanId, step, current, total };
    this.emit(EVENTS.scanProgress, payload);
  }

  private completeScan(scan: RunningScan): void {
    this.clearTimer();
    this.currentScan = null;
    const started = new Date(scan.started_at);
    const finished = new Date(started.getTime() + SCAN_DURATION_MS);
    const findings = this.nextFindings(
      scan.spec,
      scan.session_id,
      scan.scan_id,
      scan.started_at,
      finished.toISOString(),
    );
    this.sessions.get(scan.session_id)!.push(...findings);
    const summary = buildScanSummary({
      scan_id: scan.scan_id,
      session_id: scan.session_id,
      workspace_id: scan.workspace_id,
      kind: scan.kind,
      status: 'completed',
      started_at: scan.started_at,
      finished_at: finished.toISOString(),
      duration_ms: SCAN_DURATION_MS,
      spec: scan.spec,
      findings,
      kbSnapshot: kbSnapshotOf(this.kb),
    });
    this.scans.unshift(summary);
    const findingsUpdated: FindingsUpdatedEvent = { session_id: scan.session_id };
    this.emit(EVENTS.findingsUpdated, findingsUpdated);
    const updated: ScanUpdatedEvent = { scan_id: scan.scan_id, status: 'completed' };
    this.emit(EVENTS.scanUpdated, updated);
    scan.resolve({ scan_id: scan.scan_id, session_id: scan.session_id, status: 'completed' });
  }

  /** Cancels the running scan: persists a cancelled row, emits, resolves the pending start. */
  private cancelRunning(): string | null {
    const scan = this.currentScan;
    if (!scan) return null;
    this.clearTimer();
    this.currentScan = null;
    const cancelled = buildScanSummary({
      scan_id: scan.scan_id,
      session_id: scan.session_id,
      workspace_id: scan.workspace_id,
      kind: scan.kind,
      status: 'cancelled',
      started_at: scan.started_at,
      finished_at: this.nowIso(),
      duration_ms: null,
      spec: scan.spec,
      findings: [],
    });
    this.scans.unshift(cancelled);
    const updated: ScanUpdatedEvent = { scan_id: scan.scan_id, status: 'cancelled' };
    this.emit(EVENTS.scanUpdated, updated);
    scan.resolve({ scan_id: scan.scan_id, session_id: scan.session_id, status: 'cancelled' });
    return scan.scan_id;
  }

  private cancelScan(p: ScanIdParams): ScanCancelResult {
    const scanId = String(p.scan_id ?? '');
    if (this.currentScan && this.currentScan.scan_id === scanId) {
      this.cancelRunning();
      return { scan_id: scanId, cancelled: true, status: 'cancelled' };
    }
    // Rescan created by an approved fix: cancelling it yields `unverified`.
    if (this.runningRescan && this.runningRescan.scan_id === scanId) {
      const rescan = this.runningRescan;
      this.clearRescanTimer();
      this.runningRescan = null;
      this.finishRescan(rescan, 'unverified', true);
      return { scan_id: scanId, cancelled: true, status: 'cancelled' };
    }
    const existing = this.scans.find((s) => s.scan_id === scanId);
    if (!existing) {
      throw mockError('SCAN_NOT_FOUND', `No scan with id ${scanId}`, { scan_id: scanId });
    }
    return { scan_id: scanId, cancelled: existing.status === 'cancelled', status: existing.status };
  }

  private getScan(p: ScanIdParams): ScanSummary {
    this.requireConsent();
    const scanId = String(p.scan_id ?? '');
    const found = this.scans.find((s) => s.scan_id === scanId);
    if (!found) throw mockError('SCAN_NOT_FOUND', `No scan with id ${scanId}`, { scan_id: scanId });
    return found;
  }

  private listScans(p: ScanListParams): ScanListResult {
    this.requireConsent();
    const limit = Math.min(Math.max(Number(p.limit ?? 50) || 50, 1), 200);
    const start = typeof p.cursor === 'string' ? Number(atob(p.cursor)) || 0 : 0;
    const items = this.scans.slice(start, start + limit);
    const next = start + limit < this.scans.length ? btoa(String(start + limit)) : null;
    return { items, next_cursor: next };
  }

  private stopAll(): RuntimeStopAllResult {
    const id = this.cancelRunning();
    const active = this.runningActiveRunRecord();
    const stopped: string[] = [];
    if (active) {
      stopped.push(active.run.id);
      this.finishActiveRun(active, 'stopped', 'stopped_by_user');
    }
    // #13/#15: a running test run is cancelled by the single-action stop too.
    const tests = this.runningTestRunRecord();
    const cancelledTests: string[] = [];
    if (tests) {
      cancelledTests.push(tests.run.id);
      this.finishTestRun(tests, 'cancelled');
    }
    // S5b / D6: the single [Durdur] also stops an enabled D monitoring service
    // (the closed period stays pending the keep/delete decision, E-47).
    let dStopped = false;
    if (this.dStatus.state === 'enabled') {
      this.closeDPeriod('user_stop', this.nowIso());
      dStopped = true;
    }
    return {
      cancelled_scan_ids: id ? [id] : [],
      stopped_active_run_ids: stopped,
      cancelled_test_run_ids: cancelledTests,
      d_stopped: dStopped,
    };
  }

  /* -------------------- Module D monitoring (S5b) -------------------- */

  private dStatusNow(): DStatus {
    this.requireConsent();
    return clone(this.dStatus);
  }

  private dPeriodEventCount(periodId: string): number {
    return this.dEvents.filter((item) => (item.period_id ?? D_SAMPLE_PERIOD_ID) === periodId).length;
  }

  private dStatusEventPayload(): DStatusEvent {
    return {
      state: this.dStatus.state,
      lost_events: this.dStatus.lost_events,
      ...(this.dStatus.last_event_at !== undefined
        ? { last_event_at: this.dStatus.last_event_at }
        : {}),
    };
  }

  private emitDInstallStep(
    step: DInstallProgressEvent['step'],
    status: DInstallProgressEvent['status'],
    errorCode?: string,
  ): void {
    this.emit(EVENTS.dInstallProgress, {
      step,
      status,
      ...(errorCode !== undefined ? { error_code: errorCode } : {}),
    } satisfies DInstallProgressEvent);
  }

  private emitDInstallOutcome(outcome: MockDInstallOutcome): void {
    switch (outcome) {
      case 'ok':
        this.emitDInstallStep('elevation', 'ok');
        this.emitDInstallStep('register', 'ok');
        this.emitDInstallStep('start', 'ok');
        this.emitDInstallStep('verify', 'ok');
        break;
      case 'elevation_denied':
        this.emitDInstallStep('elevation', 'denied', 'D_ELEVATION_DENIED');
        break;
      case 'permission_required':
        this.emitDInstallStep('elevation', 'ok');
        this.emitDInstallStep('register', 'denied', 'D_PERMISSION_REQUIRED');
        break;
      case 'install_failed':
        this.emitDInstallStep('elevation', 'ok');
        this.emitDInstallStep('register', 'ok');
        this.emitDInstallStep('start', 'failed', 'D_INSTALL_FAILED');
        break;
      case 'unsupported_kernel':
        this.emitDInstallStep('elevation', 'ok');
        this.emitDInstallStep('register', 'failed', 'UNSUPPORTED_KERNEL');
        break;
    }
  }

  private failDInstall(code: string): DStatus {
    this.dStatus.state = 'disabled';
    this.dStatus.service_running = false;
    this.dStatus.last_error_code = code;
    this.dStatus.last_error_message = code;
    this.emit(EVENTS.dStatus, this.dStatusEventPayload());
    return clone(this.dStatus);
  }

  private prepareDActivate(p: DPrepareActivateParams): DPrepareActivateResult {
    this.requireConsent();
    const ids = Array.isArray(p.consent_ids) ? p.consent_ids : [];
    const granted = ids
      .map((id) => this.consents.find((c) => c.id === id && c.granted && c.revoked_at === null))
      .filter((c): c is Consent => c !== undefined);
    const activation = granted.find((c) => c.kind === 'd_activation');
    const statement = granted.find((c) => c.kind === 'd_institution_statement');
    if (ids.length !== 2 || ids[0] === ids[1] || !activation || !statement) {
      throw mockError('CONSENT_REQUIRED', 'The two D activation consents are required.', {
        consent_kind: 'd_activation',
      });
    }
    if (this.dStatus.state === 'enabled') {
      throw mockError('D_ALREADY_ENABLED', 'Module D is already enabled.');
    }
    const clientRequestId = p.client_request_id ?? null;
    if (clientRequestId !== null) {
      const existing = this.approvals.find(
        (a) => a.kind === 'd_activate' && a.clientRequestId === clientRequestId,
      );
      if (existing) {
        return { approval_id: existing.approval_id, approval: this.approvalWire(existing) };
      }
    }
    this.dApprovalSeq += 1;
    const approvalId = `approval-d-${this.dApprovalSeq}`;
    const approval: MockApproval = {
      approval_id: approvalId,
      session_id: null,
      kind: 'd_activate',
      subject_type: 'd_service',
      subject_id: 'activate',
      status: 'pending',
      payload: {
        consent_ids: [activation.id, statement.id],
        platform: this.dStatus.platform,
        app_version: appInfo().app_version,
      },
      payload_hash: 'payload-hash',
      confirmations: null,
      clientRequestId,
      requested_at: this.nowIso(),
      decided_at: null,
      decided_by: null,
      executed_at: null,
      invalidated_reason: null,
      result: null,
    };
    this.approvals.push(approval);
    return { approval_id: approvalId, approval: this.approvalWire(approval) };
  }

  private decideDActivateApproval(
    approval: MockApproval,
    decision: 'approve' | 'reject',
    now: string,
  ): ApprovalsDecideResult {
    approval.decided_at = now;
    approval.decided_by = ACTIVE_ACCEPTED_BY;
    if (decision === 'reject') {
      approval.status = 'rejected';
      this.emitDInstallOutcome('elevation_denied');
      const rejected = this.failDInstall('D_ELEVATION_DENIED');
      return { approval: this.approvalWire(approval), d_status: rejected };
    }
    approval.status = 'approved';
    this.dStatus.state = 'enabling';
    const outcome = this.dInstallOutcome;
    this.emitDInstallOutcome(outcome);
    if (outcome === 'ok') {
      this.dStatus.state = 'enabled';
      this.dStatus.enabled_at = now;
      this.dStatus.started_at = now;
      this.dStatus.stopped_at = undefined;
      this.dStatus.service_installed = true;
      this.dStatus.service_running = true;
      this.dStatus.service_version = appInfo().app_version;
      this.dStatus.last_error_code = undefined;
      this.dStatus.last_error_message = undefined;
      this.dStatus.active_period = {
        id: D_SAMPLE_PERIOD_ID,
        started_at: now,
        records_action: 'pending',
        event_count: this.dPeriodEventCount(D_SAMPLE_PERIOD_ID),
      };
      const consentIds = Array.isArray((approval.payload as { consent_ids?: unknown }).consent_ids)
        ? ((approval.payload as { consent_ids: unknown[] }).consent_ids as unknown[])
        : [];
      if (typeof consentIds[0] === 'string') this.dStatus.consent_id = consentIds[0];
      this.emit(EVENTS.dStatus, this.dStatusEventPayload());
      approval.status = 'executed';
      approval.executed_at = now;
      return { approval: this.approvalWire(approval), d_status: clone(this.dStatus) };
    }
    const code =
      outcome === 'elevation_denied'
        ? 'D_ELEVATION_DENIED'
        : outcome === 'permission_required'
          ? 'D_PERMISSION_REQUIRED'
          : outcome === 'unsupported_kernel'
            ? 'UNSUPPORTED_KERNEL'
            : 'D_INSTALL_FAILED';
    const failed = this.failDInstall(code);
    return { approval: this.approvalWire(approval), d_status: failed };
  }

  /**
   * Closes the open monitoring period and disables D. `user_stop` leaves the
   * period pending the keep/delete decision (E-47); `upgrade` closes it as
   * `kept` with no prompt (application update, §13.6 #32).
   */
  private closeDPeriod(reason: 'user_stop' | 'upgrade', now: string): { periodId: string; eventCount: number } {
    const active = this.dStatus.active_period;
    const periodId = active?.id ?? D_SAMPLE_PERIOD_ID;
    const eventCount = this.dPeriodEventCount(periodId);
    if (reason === 'user_stop') {
      const period: DMonitoringPeriod = {
        id: periodId,
        started_at: active?.started_at ?? now,
        ended_at: now,
        stop_reason: 'user_stop',
        records_action: 'pending',
        event_count: eventCount,
      };
      this.dStatus.pending_stop_period = period;
    }
    this.dStatus.state = 'disabled';
    this.dStatus.active_period = undefined;
    this.dStatus.stopped_at = now;
    this.dStatus.service_running = false;
    this.emit(EVENTS.dStatus, this.dStatusEventPayload());
    return { periodId, eventCount };
  }

  private stopD(): DStopResult {
    this.requireConsent();
    if (this.dStatus.state !== 'enabled') {
      throw mockError('D_NOT_ACTIVATED', 'Module D is not enabled.');
    }
    const { periodId, eventCount } = this.closeDPeriod('user_stop', this.nowIso());
    return {
      state: 'disabled',
      period_id: periodId,
      event_count: eventCount,
      records_action: 'pending',
    };
  }

  private resolveDStopChoice(p: DResolveStopChoiceParams): DResolveStopChoiceResult {
    this.requireConsent();
    const pending = this.dStatus.pending_stop_period;
    if (!pending || pending.id !== p.period_id || pending.records_action !== 'pending') {
      throw mockError('D_STOP_NOT_PENDING', 'The period is not awaiting a decision.', {
        period_id: p.period_id,
      });
    }
    if (p.action !== 'keep' && p.action !== 'delete') throw paramError('action');
    let deletedEvents = 0;
    if (p.action === 'delete') {
      const before = this.dEvents.length;
      this.dEvents = this.dEvents.filter(
        (item) => (item.period_id ?? D_SAMPLE_PERIOD_ID) !== p.period_id,
      );
      deletedEvents = before - this.dEvents.length;
    }
    this.dStatus.pending_stop_period = undefined;
    return {
      period_id: p.period_id,
      records_action: p.action === 'delete' ? 'deleted' : 'kept',
      deleted_events: deletedEvents,
      deleted_extension_events: 0,
    };
  }

  private listDEvents(p: DEventsListParams): DEventsListResult {
    this.requireConsent();
    const filter: DEventsFilter = p.filter ?? {};
    const requested = Math.min(200, Math.max(1, Math.trunc(p.limit ?? 50)));
    const limit =
      this.dPageSizeOverride !== null ? Math.min(requested, this.dPageSizeOverride) : requested;
    let rows = this.dEvents.filter((item) => {
      const event = item.event;
      if (filter.app_name !== undefined && event.app.name !== filter.app_name) return false;
      if (filter.dest_host !== undefined && event.dest.host !== filter.dest_host) return false;
      if (filter.dest_ip !== undefined && event.dest.ip !== filter.dest_ip) return false;
      if (filter.from_utc !== undefined && event.ts_utc < filter.from_utc) return false;
      if (filter.to_utc !== undefined && event.ts_utc > filter.to_utc) return false;
      if (filter.period_id !== undefined && item.period_id !== filter.period_id) return false;
      return true;
    });
    rows = [...rows].sort((a, b) => {
      if (a.event.ts_utc === b.event.ts_utc) return b.id - a.id;
      return a.event.ts_utc < b.event.ts_utc ? 1 : -1;
    });
    const offset = p.cursor ? Number.parseInt(p.cursor.replace(/^cur-/, ''), 10) || 0 : 0;
    const page = rows.slice(offset, offset + limit);
    const nextCursor = offset + limit < rows.length ? `cur-${offset + limit}` : null;
    const extensionItems = this.dExtensionItems.filter((match) => {
      if (filter.dest_host !== undefined) return match.site_host === filter.dest_host;
      return true;
    });
    return {
      items: clone(page),
      extension_items: clone(extensionItems),
      next_cursor: nextCursor,
    };
  }

  private getDEvent(p: DEventsGetParams): DEventItem {
    this.requireConsent();
    const uuid = String(p.event_uuid ?? '');
    const found = this.dEvents.find((item) => item.event.event_uuid === uuid);
    if (!found) throw mockError('NOT_FOUND', 'Event not found.', { event_uuid: uuid });
    return clone(found);
  }

  private deleteDEvents(p: DEventsDeleteParams): DDeleteEventsResult {
    this.requireConsent();
    if (!Array.isArray(p.event_uuids)) throw paramError('event_uuids');
    const uuids = new Set(p.event_uuids);
    const before = this.dEvents.length;
    this.dEvents = this.dEvents.filter((item) => !uuids.has(item.event.event_uuid));
    return { deleted_events: before - this.dEvents.length, deleted_extension_events: 0 };
  }

  private deleteAllDEvents(): DDeleteAllResult {
    this.requireConsent();
    const deleted = this.dEvents.length;
    this.dEvents = [];
    this.dExtensionItems = [];
    return { deleted_events: deleted, deleted_extension_events: 0 };
  }

  private dExtensionStatus(): DExtensionStatusResult {
    this.requireConsent();
    return {
      items: clone(this.dStatus.extension),
      d_enabled: this.dStatus.state === 'enabled',
    };
  }

  private setDExtensionEnabled(p: DExtensionSetEnabledParams): DExtensionStatus {
    this.requireConsent();
    const browser = p.browser;
    if (browser !== 'chrome' && browser !== 'edge' && browser !== 'firefox') {
      throw paramError('browser');
    }
    if (typeof p.enabled !== 'boolean') throw paramError('enabled');
    const enabled = p.enabled;
    let item = this.dStatus.extension.find((entry) => entry.browser === browser);
    if (enabled) {
      const consentId = typeof p.consent_id === 'string' ? p.consent_id : '';
      const consent = this.consents.find(
        (c) =>
          c.id === consentId &&
          c.kind === 'extension_activation' &&
          c.granted &&
          c.revoked_at === null,
      );
      if (!consentId || !consent) {
        throw mockError('CONSENT_REQUIRED', 'Extension activation consent required.', {
          consent_kind: 'extension_activation',
        });
      }
      if (this.dStatus.state !== 'enabled') {
        throw mockError('D_NOT_ACTIVATED', 'Module D is not enabled.');
      }
      if (!item || item.state === 'not_installed') {
        throw mockError('D_EXTENSION_NOT_AVAILABLE', 'Extension is not installed.', { browser });
      }
      item = { ...item, state: 'enabled', disabled_at: undefined };
    } else if (!item) {
      item = { browser, state: 'installed_disabled' };
    } else {
      item = { ...item, state: 'installed_disabled', disabled_at: this.nowIso() };
    }
    const updated = item;
    this.dStatus.extension = this.dStatus.extension.map((entry) =>
      entry.browser === browser ? updated : entry,
    );
    this.emit(EVENTS.dExtensionStatus, {
      browser,
      state: updated.state,
    } satisfies DExtensionStatusEvent);
    return clone(updated);
  }

  /* ---------------- Application update (#32 / P3) -------------------- */

  private appUpdateChannel(): 'stable' | 'beta' {
    return this.settingsValues.update_channel === 'beta' ? 'beta' : 'stable';
  }

  private appUpdateEventPayload(): AppUpdateEvent {
    return {
      state: this.appUpdateState,
      ...(this.appUpdateLatest !== null ? { latest_version: this.appUpdateLatest } : {}),
    };
  }

  private appUpdateScenarioHasUpdate(): boolean {
    return (
      this.appUpdateScenario === 'available' ||
      this.appUpdateScenario === 'network_error' ||
      this.appUpdateScenario === 'signature_error' ||
      this.appUpdateScenario === 'not_available' ||
      this.appUpdateScenario === 'install_failed'
    );
  }

  private checkAppUpdate(): AppUpdateCheckResult {
    this.requireConsent();
    const current = appInfo().app_version;
    const channel = this.appUpdateChannel();
    if (this.appUpdateScenarioHasUpdate()) {
      if (this.appUpdateState === 'failed') this.appUpdateState = 'idle';
      this.appUpdateCheckStatus = 'available';
      this.appUpdateErrorCode = null;
      this.appUpdateLatest = APP_UPDATE_AVAILABLE_VERSION;
      this.emit(EVENTS.appUpdate, this.appUpdateEventPayload());
      return {
        current_version: current,
        channel,
        latest_version: APP_UPDATE_AVAILABLE_VERSION,
        status: 'available',
      };
    }
    const result = (
      status: AppUpdateCheckStatus,
      errorCode?: string,
      latest?: string,
    ): AppUpdateCheckResult => {
      this.appUpdateCheckStatus = status;
      this.appUpdateErrorCode = errorCode ?? null;
      if (latest !== undefined) this.appUpdateLatest = latest;
      return {
        current_version: current,
        channel,
        ...(this.appUpdateLatest !== null ? { latest_version: this.appUpdateLatest } : {}),
        status,
        ...(errorCode !== undefined ? { error_code: errorCode } : {}),
      };
    };
    if (this.appUpdateScenario === 'up_to_date') {
      return result('up_to_date', undefined, current);
    }
    if (this.appUpdateScenario === 'offline') {
      return result('offline', 'APP_UPDATE_NETWORK');
    }
    return result('error', 'APP_UPDATE_FAILED');
  }

  private prepareAppUpdateInstall(
    p: AppUpdatePrepareInstallParams,
  ): AppUpdatePrepareInstallResult {
    this.requireConsent();
    const version = typeof p.version === 'string' ? p.version : '';
    if (this.appUpdateState === 'installing') {
      throw mockError('APP_UPDATE_FAILED', 'An update is already installing.', {
        reason: 'installing',
      });
    }
    if (
      !version ||
      this.appUpdateCheckStatus !== 'available' ||
      this.appUpdateLatest !== version
    ) {
      throw mockError('APP_UPDATE_NOT_AVAILABLE', 'The version is not the available update.', {
        reason: this.appUpdateCheckStatus !== 'available' ? 'not_available' : 'version_not_latest',
      });
    }
    this.appUpdateTokenSeq += 1;
    // 64 hex characters, deterministic per prepare call (single-use in-memory token).
    const token = this.appUpdateTokenSeq.toString(16).padStart(8, '0').repeat(8);
    this.appUpdatePending = {
      token,
      version,
      expiresAtMs: this.now().getTime() + 600_000,
    };
    this.appUpdateState = 'downloading';
    this.appUpdateErrorCode = null;
    this.emit(EVENTS.appUpdate, this.appUpdateEventPayload());
    return { confirm_token: token };
  }

  private installAppUpdate(p: AppUpdateInstallParams): AppUpdateInstallResult {
    this.requireConsent();
    const token = typeof p.confirm_token === 'string' ? p.confirm_token : '';
    const pending = this.appUpdatePending;
    if (!pending) {
      throw mockError('APP_UPDATE_NOT_AVAILABLE', 'No pending install.', {
        reason: 'no_pending_install',
      });
    }
    if (token !== pending.token) {
      throw mockError('APP_UPDATE_NOT_AVAILABLE', 'The confirmation token does not match.', {
        reason: 'token_mismatch',
      });
    }
    const nowMs = this.now().getTime();
    if (nowMs > pending.expiresAtMs) {
      this.appUpdatePending = null;
      this.failAppUpdate('APP_UPDATE_NOT_AVAILABLE', pending.version, {
        reason: 'expired_token',
      });
    }
    if (this.appUpdateState !== 'downloading') {
      throw mockError('APP_UPDATE_NOT_AVAILABLE', 'No download is in progress.', {
        reason: 'not_downloading',
      });
    }
    // Single use: the token is consumed before any work starts.
    this.appUpdatePending = null;
    // (1) Stop an enabled D service first (no prompt; the period closes as
    // `upgrade` + `kept`, §13.6 #32 / §25.3 P0).
    if (this.dStatus.state === 'enabled') {
      this.closeDPeriod('upgrade', this.nowIso());
    }
    const version = pending.version;
    const failCode =
      this.appUpdateScenario === 'network_error'
        ? 'APP_UPDATE_NETWORK'
        : this.appUpdateScenario === 'signature_error'
          ? 'APP_UPDATE_SIGNATURE'
          : this.appUpdateScenario === 'not_available'
            ? 'APP_UPDATE_NOT_AVAILABLE'
            : this.appUpdateScenario === 'install_failed'
              ? 'APP_UPDATE_FAILED'
              : null;
    if (failCode !== null) {
      const stage =
        failCode === 'APP_UPDATE_SIGNATURE'
          ? 'verify'
          : failCode === 'APP_UPDATE_NETWORK'
            ? 'download'
            : 'install';
      this.failAppUpdate(failCode, version, { stage });
    }
    this.appUpdateState = 'installing';
    this.appUpdateErrorCode = null;
    this.emit(EVENTS.appUpdate, this.appUpdateEventPayload());
    return { state: 'installing', installed_version: version };
  }

  private failAppUpdate(
    code: string,
    version: string,
    extra: Record<string, unknown>,
  ): never {
    this.appUpdateState = 'failed';
    this.appUpdateErrorCode = code;
    this.emit(EVENTS.appUpdate, this.appUpdateEventPayload());
    throw mockError(code, `Application update failed: ${code}`, { version, ...extra });
  }

  /* ----------------------------- Findings ---------------------------- */

  private listFindings(p: FindingsListParams): FindingsListResult {
    this.requireConsent();
    if (p.sort !== undefined && p.sort !== null && p.sort !== 'severity_rank:desc') {
      throw mockError('INVALID_PARAMS', "only 'severity_rank:desc' is supported in this build", {
        field: 'sort',
      });
    }
    const session = this.sessions.get(p.session_id);
    if (!session) {
      throw mockError('SESSION_NOT_FOUND', `No session with id ${p.session_id}`, {
        session_id: p.session_id,
      });
    }
    const filter: FindingsFilter = p.filter ?? {};
    const filtered = session.filter((finding) => {
      if (filter.severity && filter.severity.length > 0 && !filter.severity.includes(finding.severity)) {
        return false;
      }
      if (filter.origin && filter.origin.length > 0 && !filter.origin.includes(finding.origin)) {
        return false;
      }
      if (filter.status && filter.status.length > 0 && !filter.status.includes(finding.status)) {
        return false;
      }
      // BE matches file_path only (dependency packages have no file path).
      if (typeof filter.file === 'string' && !('file' in finding.location && finding.location.file === filter.file)) {
        return false;
      }
      return true;
    });
    const sorted = [...filtered].sort(compareFindings);
    const limit = Math.min(Math.max(Number(p.limit ?? 50) || 50, 1), 200);
    const start = typeof p.cursor === 'string' ? Number(atob(p.cursor)) || 0 : 0;
    const items: FindingListItem[] = sorted.slice(start, start + limit).map((d) => toFindingListItem(d));
    const next = start + limit < sorted.length ? btoa(String(start + limit)) : null;
    return { items, next_cursor: next, total: sorted.length };
  }

  private getFinding(params: Record<string, unknown>): FindingDetail {
    this.requireConsent();
    const id = String(params.finding_id ?? '');
    for (const findings of this.sessions.values()) {
      const found = findings.find((f) => f.finding_id === id);
      if (found) return found;
    }
    throw mockError('FINDING_NOT_FOUND', `No finding with id ${id}`, { finding_id: id });
  }

  private countFindings(params: Record<string, unknown>): FindingsCounts {
    this.requireConsent();
    const sessionId = String(params.session_id ?? '');
    const session = this.sessions.get(sessionId);
    if (!session) {
      throw mockError('SESSION_NOT_FOUND', `No session with id ${sessionId}`, {
        session_id: sessionId,
      });
    }
    return {
      total: session.length,
      by_status: countFindingsByStatus(session),
      by_severity: countFindingsBySeverity(session),
      by_origin: countFindingsByOrigin(session),
    };
  }

  /* ------------------- Round 3: finding decisions (#06) ------------------ */

  private findFinding(findingId: string): { finding: FindingDetail; sessionId: string } | null {
    for (const [sessionId, findings] of this.sessions.entries()) {
      const found = findings.find((f) => f.finding_id === findingId);
      if (found) return { finding: found, sessionId };
    }
    return null;
  }

  private decideFindings(p: FindingsDecideParams): FindingsDecideResult {
    this.requireConsent();
    const rawIds = Array.isArray(p.finding_ids) ? p.finding_ids.map((id) => String(id).trim()) : [];
    if (rawIds.length === 0 || rawIds.some((id) => id === '')) throw paramError('finding_ids');
    if (rawIds.length > 200) {
      throw mockError('INVALID_PARAMS', 'At most 200 findings can be decided per call.', {
        field: 'finding_ids',
      });
    }
    const ids: string[] = [];
    for (const id of rawIds) if (!ids.includes(id)) ids.push(id);
    const option: FindingDecisionOption | string = String(p.option ?? '');
    if (option !== 'leave' && option !== 'accept_risk') {
      throw mockError('INVALID_PARAMS', "option must be 'leave' or 'accept_risk'", {
        field: 'option',
      });
    }
    const note = typeof p.note === 'string' && p.note.trim() !== '' ? p.note.trim() : null;
    if (note !== null && note.length > 1000) {
      throw mockError('INVALID_PARAMS', 'note must be at most 1000 characters', { field: 'note' });
    }
    const targets = ids.map((id) => {
      const found = this.findFinding(id);
      if (!found) throw mockError('FINDING_NOT_FOUND', `No finding with id ${id}`, { finding_id: id });
      return found;
    });
    const targetStatus =
      option === 'leave' ? 'untouched_user_decision' : 'risk_accepted';
    for (const { finding } of targets) {
      if (finding.status === 'fixed_unverified' || finding.status === 'verified') {
        throw mockError(
          'FINDING_NOT_DECIDABLE',
          `Finding ${finding.finding_id} in status '${finding.status}' does not accept the '${option}' decision.`,
          { finding_id: finding.finding_id, status: finding.status, option },
        );
      }
    }
    const decidedAt = this.nowIso();
    const isBulk = ids.length > 1;
    const affectedSessions = new Set<string>();
    for (const { finding, sessionId } of targets) {
      if (finding.status === targetStatus) continue;
      const statusBefore = finding.status;
      finding.status = targetStatus;
      finding.status_note = null;
      finding.updated_at = decidedAt;
      finding.decision_history.push({
        id: `fdec-${++this.decisionSeq}`,
        option,
        status_before: statusBefore,
        status_after: targetStatus,
        user_note: note,
        outcome: 'not_applicable',
        is_bulk: isBulk,
        decided_by: 'yerel kullanıcı',
        decided_at: decidedAt,
      });
      affectedSessions.add(sessionId);
    }
    for (const sessionId of affectedSessions) {
      const updated: FindingsUpdatedEvent = { session_id: sessionId };
      this.emit(EVENTS.findingsUpdated, updated);
    }
    return { items: targets.map((t) => toFindingListItem(t.finding)) };
  }

  private clearFindingDecision(p: FindingsClearDecisionParams): FindingDetail {
    this.requireConsent();
    const id = String(p.finding_id ?? '').trim();
    if (!id) throw paramError('finding_id');
    const target = this.findFinding(id);
    if (!target) throw mockError('FINDING_NOT_FOUND', `No finding with id ${id}`, { finding_id: id });
    const { finding, sessionId } = target;
    if (
      finding.status !== 'open' &&
      finding.status !== 'untouched_user_decision' &&
      finding.status !== 'risk_accepted'
    ) {
      throw mockError(
        'FINDING_NOT_DECIDABLE',
        `Finding ${id} in status '${finding.status}' does not accept the 'clear_decision' decision.`,
        { finding_id: id, status: finding.status, option: 'clear_decision' },
      );
    }
    if (finding.status === 'open') return finding;
    const decidedAt = this.nowIso();
    const statusBefore = finding.status;
    finding.status = 'open';
    finding.status_note = null;
    finding.updated_at = decidedAt;
    finding.decision_history.push({
      id: `fdec-${++this.decisionSeq}`,
      option: 'clear_decision',
      status_before: statusBefore,
      status_after: 'open',
      user_note: null,
      outcome: 'not_applicable',
      is_bulk: false,
      decided_by: 'yerel kullanıcı',
      decided_at: decidedAt,
    });
    const updated: FindingsUpdatedEvent = { session_id: sessionId };
    this.emit(EVENTS.findingsUpdated, updated);
    return finding;
  }

  /* ------------------------ Round 3: BYOK AI (#07) ----------------------- */

  private keyStatusView(): AiKeyStatusResult {
    if (!this.aiKey) {
      return {
        connected: false,
        provider: null,
        connection_kind: null,
        provider_label: null,
        display_name: null,
        model: null,
        base_url: null,
        masked_hint: null,
        connected_at: null,
        last_used_at: null,
      };
    }
    const key = this.aiKey;
    return {
      connected: true,
      provider:
        key.kind === 'byok' ? (key.provider as AiKeyStatusResult['provider']) : null,
      connection_kind: key.kind,
      provider_label: key.providerLabel,
      display_name: key.providerLabel,
      model: key.model,
      base_url: key.baseUrl,
      masked_hint: key.maskedHint,
      connected_at: key.connectedAt,
      last_used_at: key.lastUsedAt,
    };
  }

  private providersList(): AiProvidersListResult {
    return { providers: AI_PROVIDERS.map((provider) => ({ ...provider })) };
  }

  private aiKeyStatus(): AiKeyStatusResult {
    return this.keyStatusView();
  }

  /** #33 `ai.discover`: allowlisted CLI agents (found flag, not executed) + reachable local endpoints. */
  private aiDiscover(): AiDiscoveryResult {
    const cli_agents: CliAgentInfo[] = CLI_AGENT_ORDER.map((id) => {
      const sample = MOCK_CLI_AGENTS.find((agent) => agent.id === id)!;
      const found = this.discoveryCliFound[id] === true;
      return {
        id,
        display_name: sample.display_name,
        found,
        ...(found && sample.binary_path ? { binary_path: sample.binary_path } : {}),
      };
    });
    const local_endpoints = this.discoveryEndpoints
      .filter((endpoint) => endpoint.models.length > 0)
      .map((endpoint) => ({ ...endpoint, models: [...endpoint.models] }));
    return { cli_agents, local_endpoints };
  }

  /** #33 `ai.connectCli`: allowlisted + found agent; no keyring entry, replaces the active connection. */
  private aiConnectCli(p: AiConnectCliParams): AiKeyStatusResult {
    const agent = String(p.agent_id ?? '');
    if (!(CLI_AGENT_ORDER as ReadonlyArray<string>).includes(agent)) {
      throw mockError('INVALID_PARAMS', `Unknown CLI agent: ${agent}`, { field: 'agent_id' });
    }
    const id = agent as CliAgentId;
    if (this.discoveryCliFound[id] !== true) {
      throw mockError('AI_CLI_NOT_FOUND', `CLI agent ${id} is not on PATH`, {
        agent_id: id,
        retryable: false,
      });
    }
    this.aiKey = {
      kind: 'cli',
      provider: `cli:${id}`,
      providerLabel: cliConnectionLabel(id),
      model: 'cli-default',
      baseUrl: null,
      rawKey: null,
      maskedHint: null,
      connectedAt: this.nowIso(),
      lastUsedAt: null,
      agentId: id,
    };
    // Connection-level event (`ai_call_id: null`, no call attached) — §12.2.
    this.emit(EVENTS.aiUpdated, { ai_call_id: null, status: 'connected' });
    return this.keyStatusView();
  }

  /** #33 `ai.connectLocal`: fixed loopback candidate + model from the endpoint's `/models`; replaces the active connection. */
  private aiConnectLocal(p: AiConnectLocalParams): AiKeyStatusResult {
    const baseUrl = typeof p.base_url === 'string' ? p.base_url.trim() : '';
    const candidate = MOCK_LOCAL_CANDIDATES.find((item) => item.base_url === baseUrl);
    if (!candidate) {
      throw mockError('INVALID_PARAMS', `Unknown local endpoint: ${baseUrl}`, { field: 'base_url' });
    }
    const endpoint = this.discoveryEndpoints.find((item) => item.base_url === candidate.base_url);
    if (!endpoint) {
      throw mockError('AI_LOCAL_UNAVAILABLE', `Local endpoint ${candidate.base_url} is not answering`, {
        base_url: candidate.base_url,
        retryable: true,
      });
    }
    const model = typeof p.model === 'string' ? p.model : '';
    if (model === '' || model.length > 128 || !endpoint.models.includes(model)) {
      throw mockError('AI_MODEL_NOT_FOUND', `Model ${model} is not served by ${endpoint.display_name}`, {
        base_url: candidate.base_url,
        model,
        retryable: false,
      });
    }
    this.aiKey = {
      kind: 'local',
      provider: `local:${candidate.base_url}`,
      providerLabel: localConnectionLabel(endpoint.display_name),
      model,
      baseUrl: candidate.base_url,
      rawKey: null,
      maskedHint: null,
      connectedAt: this.nowIso(),
      lastUsedAt: null,
      endpointName: endpoint.display_name,
    };
    this.emit(EVENTS.aiUpdated, { ai_call_id: null, status: 'connected' });
    return this.keyStatusView();
  }

  private aiKeySet(p: AiKeySetParams): AiKeyStatusResult {
    this.requireConsent();
    const providerId = String(p.provider ?? '');
    const info = providerById(providerId);
    if (!info) {
      throw mockError('INVALID_PARAMS', `Unknown AI provider: ${providerId}`, { field: 'provider' });
    }
    const apiKey = String(p.api_key ?? '').trim();
    if (apiKey.length < 8 || apiKey.length > 512 || !/^[\x21-\x7e]+$/.test(apiKey)) {
      throw mockError('INVALID_PARAMS', 'api_key must be between 8 and 512 printable ASCII characters', {
        field: 'api_key',
      });
    }
    const model = String(p.model ?? '').trim();
    if (!model) throw mockError('INVALID_PARAMS', 'model is required', { field: 'model' });
    const baseUrl = String(p.base_url ?? '').trim();
    if (info.needs_base_url && !baseUrl) {
      throw mockError('INVALID_PARAMS', 'base_url is required for this provider', {
        field: 'base_url',
      });
    }
    if (info.needs_base_url && !/^https?:\/\//.test(baseUrl)) {
      throw mockError('INVALID_PARAMS', 'base_url must be an http(s) URL', { field: 'base_url' });
    }
    if (apiKey.toLowerCase().includes('invalid')) {
      this.emit(EVENTS.aiUpdated, {
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError('AI_AUTH_FAILED', 'Provider rejected the API key (401)', {
        provider_status: 401,
        retryable: false,
      });
    }
    this.aiKey = {
      kind: 'byok',
      provider: providerId,
      providerLabel: info.display_name,
      model,
      baseUrl: info.needs_base_url ? baseUrl : null,
      rawKey: apiKey,
      maskedHint: maskApiKey(apiKey),
      connectedAt: this.nowIso(),
      lastUsedAt: null,
    };
    this.emit(EVENTS.aiUpdated, { status: 'succeeded' } satisfies AiUpdatedEvent);
    return this.keyStatusView();
  }

  private aiKeyRemove(): AiKeyRemoveResult {
    this.requireConsent();
    if (this.aiKey === null) return { removed: false, connected: false };
    this.aiKey = null;
    this.emit(EVENTS.aiUpdated, { status: 'disconnected' } satisfies AiUpdatedEvent);
    return { removed: true, connected: false };
  }

  /** E-13 destination label for the active connection (BYOK catalog name; CLI/local add the fixed disclosure). */
  private aiCallProviderLabel(key: MockAiKey): string {
    if (key.kind === 'cli') return contextDestinationLabel('cli', key.providerLabel);
    if (key.kind === 'local') return contextDestinationLabel('local', key.providerLabel);
    return key.providerLabel;
  }

  private prepareAi(p: FixPrepareAiParams): FixPrepareAiResult {
    this.requireConsent();
    if (!this.aiKey) throw mockError('AI_KEY_MISSING', 'No AI key is connected.', {});
    const findingId = String(p.finding_id ?? '').trim();
    const mode = p.mode ?? 'solve';
    if (mode !== 'solve' && mode !== 'own_proposal') throw paramError('mode');
    // BE #09: `instruction` is required (1..=4000 chars, trimmed) for `own_proposal`.
    const instruction =
      typeof p.instruction === 'string' && p.instruction.trim() !== '' ? p.instruction.trim() : null;
    if (mode === 'own_proposal' && (instruction === null || instruction.length > 4000)) {
      throw mockError(
        'INVALID_PARAMS',
        'instruction must be 1..=4000 characters for own_proposal',
        { field: 'instruction' },
      );
    }
    const target = this.findFinding(findingId);
    if (!target) {
      throw mockError('FINDING_NOT_FOUND', `No finding with id ${findingId}`, {
        finding_id: findingId,
      });
    }
    const { finding } = target;
    if (finding.status !== 'open') {
      throw mockError('FIX_NOT_APPLICABLE', 'The finding is not open; no AI fix is proposed.', {
        finding_id: findingId,
        reason: 'finding_not_open',
      });
    }
    if (!finding.rule_id) {
      throw mockError('FIX_NOT_APPLICABLE', 'The finding has no rule-backed fix.', {
        finding_id: findingId,
        reason: 'no_rule',
      });
    }
    if (!('file' in finding.location)) {
      throw mockError('FIX_NO_FILE_LOCATION', 'The finding has no fixable file location.', {
        finding_id: findingId,
        reason: 'no_file',
      });
    }
    const manifest = buildAiContextManifest(finding);
    // #09: the typed instruction is part of the approved context manifest (E-13).
    if (instruction !== null) {
      manifest.items.unshift({
        key: 'own_instruction',
        label: 'Kullanıcının kendi önerisi',
        kind: 'instruction',
        bytes: utf8Length(instruction),
        sha256: 'f'.repeat(64),
        preview: instruction,
        truncated: false,
      });
    }
    const contextBytes = manifest.items.reduce((sum, item) => sum + item.bytes, 0);
    const call: MockAiCall = {
      ai_call_id: `ai-call-${++this.aiCallSeq}`,
      finding_id: findingId,
      purpose: 'finding_fix',
      provider: this.aiKey.provider,
      model: this.aiKey.model,
      status: 'awaiting_approval',
      fix_id: null,
      context_hash: 'e'.repeat(64),
      context_bytes: contextBytes,
      items: manifest.items,
      not_sent: manifest.not_sent,
      created_at: this.nowIso(),
      decided_at: null,
      instruction,
      target: 'dotnet',
      selection: null,
      generated_test_id: null,
      test_result_id: null,
      update_id: null,
    };
    const key = this.aiKey;
    const providerLabel = this.aiCallProviderLabel(key);
    this.aiCalls.push(call);
    return {
      ai_call_id: call.ai_call_id,
      finding_id: findingId,
      provider: key.kind === 'byok' ? (key.provider as FixPrepareAiResult['provider']) : null,
      connection_kind: key.kind,
      provider_label: providerLabel,
      display_name: providerLabel,
      model: call.model,
      context_hash: call.context_hash,
      context_bytes: call.context_bytes,
      status: call.status,
      items: clone(call.items),
      not_sent: [...call.not_sent],
    };
  }

  private aiDecide(
    p: AiDecideParams,
  ): AiDecideResult & { generated_test_id?: string; test_run_id?: string } {
    this.requireConsent();
    const id = String(p.ai_call_id ?? '');
    const decision = p.decision as AiCallDecision;
    if (decision !== 'approve' && decision !== 'deny') throw paramError('decision');
    const call = this.aiCalls.find((c) => c.ai_call_id === id);
    if (!call) {
      throw mockError('AI_CALL_NOT_FOUND', `No AI call with id ${id}`, { ai_call_id: id });
    }
    if (call.status !== 'awaiting_approval') {
      const effective: AiCallDecision = call.status === 'denied' ? 'deny' : 'approve';
      throw mockError(
        'AI_CALL_ALREADY_DECIDED',
        `AI call ${id} is no longer awaiting a decision (status '${call.status}').`,
        { ai_call_id: id, status: call.status, decision: effective },
      );
    }

    if (decision === 'deny') {
      call.status = 'denied';
      call.decided_at = this.nowIso();
      if (call.instruction !== null && call.finding_id !== null) {
        // Own-proposal deny records the typed text and the rejection in the finding history.
        this.recordOwnProposalRejection(call.finding_id, call.instruction, null, null);
      }
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'denied',
      } satisfies AiUpdatedEvent);
      return { ai_call_id: call.ai_call_id, status: 'denied', decision: 'deny' };
    }

    // approve: BE consumes the single-use approval, sends synchronously and
    // returns the resulting fix (or an error envelope after failing the call).
    if (!this.aiKey) throw mockError('AI_KEY_MISSING', 'No AI key is connected.', {});
    const failureCode = this.aiFailureQueue.shift();
    if (failureCode) {
      call.status = 'failed';
      call.decided_at = this.nowIso();
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError(failureCode, 'The AI provider request failed.', {
        ai_call_id: call.ai_call_id,
        retryable: true,
      });
    }
    if (call.purpose === 'generate_tests') return this.approveGenerateTestsCall(call);
    if (call.purpose === 'test_fix') return this.approveTestFixCall(call);
    if (call.purpose === 'update_fix') return this.approveUpdateFixCall(call);
    const target = call.finding_id !== null ? this.findFinding(call.finding_id) : null;
    if (!target) {
      call.status = 'failed';
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError('FINDING_NOT_FOUND', `No finding with id ${String(call.finding_id)}`, {
        finding_id: call.finding_id,
      });
    }
    const fixId = `fix-${++this.fixSeq}`;
    const ownInstruction = call.instruction;
    const detail = buildFixProposal(target.finding, {
      fixId,
      sessionId: target.sessionId,
      aiCallId: call.ai_call_id,
      createdAt: this.nowIso(),
      testExpectationChange: this.nextFixTestExpectationChange,
      ...(ownInstruction
        ? {
            origin: 'ai_own_proposal' as const,
            ownProposalText: ownInstruction,
            summary: `Kendi öneriniz: ${ownInstruction}`,
          }
        : {}),
    });
    this.nextFixTestExpectationChange = false;
    this.fixes.push({ detail, findingId: target.finding.finding_id, sessionId: target.sessionId });
    call.status = 'succeeded';
    call.fix_id = fixId;
    call.decided_at = this.nowIso();
    if (this.aiKey) this.aiKey.lastUsedAt = this.nowIso();
    this.emit(EVENTS.aiUpdated, {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      fix_id: fixId,
    } satisfies AiUpdatedEvent);
    this.emit(EVENTS.fixUpdated, {
      fix_id: fixId,
      state: 'proposed',
    } satisfies FixUpdatedEvent);
    return {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      decision: 'approve',
      fix_id: fixId,
      guard_result: detail.guard_result,
      summary: detail.summary,
    };
  }

  /* ---------------- Round 8: AI test generation (#14) and failed-test fix (#16) ---------------- */

  private findTestResult(resultId: string): {
    record: MockTestRunRecord;
    result: MockTestResultItem;
    sessionId: string;
  } | null {
    for (const record of this.testRuns) {
      const result = record.results.find((item) => item.id === resultId);
      if (result) return { record, result, sessionId: record.sessionId };
    }
    return null;
  }

  private mountedContextItems(items: Array<Omit<AiContextItem, 'sha256' | 'bytes' | 'truncated'>>): AiContextItem[] {
    return items.map((item) => ({
      ...item,
      bytes: utf8Length(item.preview),
      sha256: mockSha256(item.preview),
      truncated: false,
    }));
  }

  /** #14 `tests.generate.prepare`: validates selection, creates a `generate_tests` AI call awaiting E-13. */
  private testsGeneratePrepare(p: TestsGeneratePrepareParams): TestGeneratePrepareResult {
    this.requireConsent();
    const key = this.aiKey;
    if (!key) throw mockError('AI_KEY_MISSING', 'No AI key is connected.', {});
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    // #17: Angular e2e generation has its own selection (base_url + flows).
    if (p.target === 'angular_e2e') {
      return this.testsGeneratePrepareE2e(p, ws, key);
    }
    if (ws.kind === 'unsupported' || ws.kind === 'angular') {
      throw mockError('TEST_FRAMEWORK_UNSUPPORTED', 'No .NET/C# project was found in this workspace.', {
        target: 'dotnet',
        reason: 'not_detected',
      });
    }
    const config = this.testsConfigForWorkspace(ws);
    const project = config.dotnet;
    if (!project || project.supported === false) {
      throw mockError('TEST_FRAMEWORK_UNSUPPORTED', 'No runnable .NET/C# test project was found in this workspace.', {
        target: 'dotnet',
        reason: 'no_test_projects',
      });
    }
    const selection = p.selection;
    if (typeof selection !== 'object' || selection === null) {
      throw mockError('INVALID_PARAMS', 'selection is required', { field: 'selection' });
    }
    const rawEndpoints = Array.isArray(selection.endpoints) ? selection.endpoints : [];
    const rawModules = Array.isArray(selection.modules) ? selection.modules : [];
    if (rawEndpoints.length === 0 && rawModules.length === 0) {
      throw mockError('INVALID_PARAMS', 'At least one endpoint or module must be selected.', {
        field: 'selection',
      });
    }
    const endpoints: Array<{ method: TestHttpMethod; path: string; description?: string }> = [];
    for (let index = 0; index < rawEndpoints.length; index += 1) {
      const raw = rawEndpoints[index] as unknown;
      if (typeof raw !== 'object' || raw === null) {
        throw mockError('INVALID_PARAMS', 'endpoint must be an object', {
          field: 'selection.endpoints',
          index,
        });
      }
      const record = raw as Record<string, unknown>;
      const method = typeof record.method === 'string' ? record.method.trim().toUpperCase() : '';
      if (!['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'].includes(method)) {
        throw mockError('INVALID_PARAMS', `Unsupported endpoint method: ${method}`, {
          field: 'selection.endpoints',
          index,
          reason: 'method',
        });
      }
      const path = typeof record.path === 'string' ? record.path.trim() : '';
      if (path === '' || !path.startsWith('/') || /\s/.test(path) || path.length > 512) {
        throw mockError('INVALID_PARAMS', 'endpoint path must start with / and contain no spaces', {
          field: 'selection.endpoints',
          index,
          reason: 'path',
        });
      }
      const description =
        typeof record.description === 'string' && record.description.trim() !== ''
          ? record.description.trim()
          : undefined;
      if (description !== undefined && description.length > 500) {
        throw mockError('INVALID_PARAMS', 'endpoint description is too long', {
          field: 'selection.endpoints',
          index,
          reason: 'description',
        });
      }
      endpoints.push({
        method: method as TestHttpMethod,
        path,
        ...(description ? { description } : {}),
      });
    }
    const modules: Array<{ name: string; description?: string }> = [];
    for (let index = 0; index < rawModules.length; index += 1) {
      const raw = rawModules[index] as unknown;
      if (typeof raw !== 'object' || raw === null) {
        throw mockError('INVALID_PARAMS', 'module must be an object', {
          field: 'selection.modules',
          index,
        });
      }
      const record = raw as Record<string, unknown>;
      const name = typeof record.name === 'string' ? record.name.trim() : '';
      if (name === '' || name.length > 256) {
        throw mockError('INVALID_PARAMS', 'module name is required', {
          field: 'selection.modules',
          index,
          reason: 'name',
        });
      }
      const description =
        typeof record.description === 'string' && record.description.trim() !== ''
          ? record.description.trim()
          : undefined;
      modules.push({ name, ...(description ? { description } : {}) });
    }
    const envUrlRaw = typeof selection.test_env_url === 'string' ? selection.test_env_url.trim() : '';
    if (endpoints.length > 0) {
      if (envUrlRaw === '') {
        throw mockError(
          'INVALID_PARAMS',
          'test_env_url is required when API endpoints are selected.',
          { field: 'selection.test_env_url', reason: 'required' },
        );
      }
      let parsed: URL | null = null;
      try {
        parsed = new URL(envUrlRaw);
      } catch {
        parsed = null;
      }
      if (!parsed || (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || parsed.host === '') {
        throw mockError('INVALID_PARAMS', 'test_env_url must be an absolute http(s) URL.', {
          field: 'selection.test_env_url',
          reason: 'invalid_url',
        });
      }
    }
    const normalizedSelection: TestGenerateSelection = {
      ...(endpoints.length > 0 ? { endpoints } : {}),
      ...(modules.length > 0 ? { modules } : {}),
      ...(envUrlRaw !== '' ? { test_env_url: envUrlRaw } : {}),
    };
    const previewLines: string[] = [
      ...endpoints.map(
        (endpoint) => `${endpoint.method} ${endpoint.path}${endpoint.description ? ` — ${endpoint.description}` : ''}`,
      ),
      ...modules.map((module) => `Modül: ${module.name}${module.description ? ` — ${module.description}` : ''}`),
    ];
    const previews: Array<Omit<AiContextItem, 'sha256' | 'bytes' | 'truncated'>> = [
      {
        key: 'selection',
        label: `Seçim: ${endpoints.length} API uç noktası, ${modules.length} modül`,
        kind: 'selection',
        preview: previewLines.join('\n'),
      },
    ];
    if (envUrlRaw !== '') {
      previews.push({
        key: 'test_env',
        label: `Test ortamı adresi: ${envUrlRaw}`,
        kind: 'test_env',
        preview: `${envUrlRaw}\nAPI testleri yalnız bu adrese istek gönderir.`,
      });
    }
    previews.push({
      key: 'project',
      label: `Test projesi: ${project.name} (${project.path})`,
      kind: 'project',
      preview: `Test projesi: ${project.name}\nÇerçeve: .NET/C#\nHedef: ${project.path}`,
    });
    const items = this.mountedContextItems(previews);
    const notSent = [
      'projenin geri kalanı',
      'seçilmeyen dosyalar',
      'seçilmeyen uç noktalar ve modüller',
      'kaynak kod dosyaları (test/proje dosyaları dışında)',
    ];
    const call: MockAiCall = {
      ai_call_id: `ai-call-${++this.aiCallSeq}`,
      finding_id: null,
      purpose: 'generate_tests',
      provider: key.provider,
      model: key.model,
      status: 'awaiting_approval',
      fix_id: null,
      context_hash: mockSha256(previewLines.join('\n')),
      context_bytes: items.reduce((sum, item) => sum + item.bytes, 0),
      items,
      not_sent: notSent,
      created_at: this.nowIso(),
      decided_at: null,
      instruction: null,
      target: 'dotnet',
      selection: normalizedSelection,
      generated_test_id: null,
      test_result_id: null,
      update_id: null,
    };
    this.aiCalls.push(call);
    const providerLabel = this.aiCallProviderLabel(key);
    return {
      ai_call_id: call.ai_call_id,
      provider: key.kind === 'byok' ? (key.provider as TestGeneratePrepareResult['provider']) : null,
      connection_kind: key.kind,
      provider_label: providerLabel,
      display_name: providerLabel,
      model: call.model,
      context_hash: call.context_hash,
      context_bytes: call.context_bytes,
      status: call.status,
      items: clone(items),
      not_sent: [...notSent],
    };
  }

  /**
   * #17 `tests.generate.prepare` for `angular_e2e`: validates the base URL and
   * the user flows, creates a `generate_tests` AI call whose E-13 manifest
   * lists the flows, the base URL and the Angular project.
   */
  private testsGeneratePrepareE2e(
    p: TestsGeneratePrepareParams,
    ws: Workspace,
    key: MockAiKey,
  ): TestGeneratePrepareResult {
    if (ws.kind === 'unsupported' || ws.kind === 'dotnet') {
      throw mockError('TEST_FRAMEWORK_UNSUPPORTED', 'No Angular/TypeScript project was found in this workspace.', {
        target: 'angular_e2e',
        reason: 'not_detected',
      });
    }
    const config = this.testsConfigForWorkspace(ws);
    const project = config.angular;
    if (!project) {
      throw mockError('TEST_FRAMEWORK_UNSUPPORTED', 'No Angular project was found in this workspace.', {
        target: 'angular_e2e',
        reason: 'no_angular_project',
      });
    }
    const selection = p.selection;
    if (typeof selection !== 'object' || selection === null) {
      throw mockError('INVALID_PARAMS', 'selection is required', { field: 'selection' });
    }
    const baseUrlRaw = typeof selection.base_url === 'string' ? selection.base_url.trim() : '';
    if (baseUrlRaw === '') {
      throw mockError('INVALID_PARAMS', 'base_url is required for Angular e2e generation.', {
        field: 'selection.base_url',
        reason: 'required',
      });
    }
    let parsed: URL | null = null;
    try {
      parsed = new URL(baseUrlRaw);
    } catch {
      parsed = null;
    }
    if (!parsed || (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || parsed.host === '') {
      throw mockError('INVALID_PARAMS', 'base_url must be an absolute http(s) URL.', {
        field: 'selection.base_url',
        reason: 'invalid_url',
      });
    }
    const rawFlows = Array.isArray(selection.flows) ? selection.flows : [];
    if (rawFlows.length === 0) {
      throw mockError('INVALID_PARAMS', 'At least one user flow is required.', {
        field: 'selection.flows',
        reason: 'required',
      });
    }
    if (rawFlows.length > 20) {
      throw mockError('INVALID_PARAMS', 'At most 20 user flows can be selected.', {
        field: 'selection.flows',
        reason: 'too_many',
      });
    }
    const flows: TestFlowSelection[] = [];
    for (let index = 0; index < rawFlows.length; index += 1) {
      const raw = rawFlows[index] as unknown;
      if (typeof raw !== 'object' || raw === null) {
        throw mockError('INVALID_PARAMS', 'flow must be an object', {
          field: 'selection.flows',
          index,
        });
      }
      const record = raw as Record<string, unknown>;
      const name = typeof record.name === 'string' ? record.name.trim() : '';
      if (name === '' || name.length > 80) {
        throw mockError('INVALID_PARAMS', 'flow name is required (1..=80 chars).', {
          field: 'selection.flows',
          index,
          reason: 'name',
        });
      }
      const description = typeof record.description === 'string' ? record.description.trim() : '';
      if (description === '' || description.length > 2000) {
        throw mockError('INVALID_PARAMS', 'flow description is required (1..=2000 chars).', {
          field: 'selection.flows',
          index,
          reason: 'description',
        });
      }
      flows.push({ name, description });
    }
    const normalizedSelection: TestGenerateSelection = { base_url: baseUrlRaw, flows };
    const previewLines = flows.map((flow) => `${flow.name} — ${flow.description}`);
    const previews: Array<Omit<AiContextItem, 'sha256' | 'bytes' | 'truncated'>> = [
      {
        key: 'selection',
        label: `Seçim: ${flows.length} kullanıcı akışı`,
        kind: 'selection',
        preview: previewLines.join('\n'),
      },
      {
        key: 'base_url',
        label: `Başlangıç adresi: ${baseUrlRaw}`,
        kind: 'test_env',
        preview: `${baseUrlRaw}\nÜretilen e2e testleri bu başlangıç adresinde çalışır.`,
      },
      {
        key: 'project',
        label: `E2E projesi: ${project.name} (${project.path})`,
        kind: 'project',
        preview: `Proje: ${project.name}\nÇerçeve: Angular/TypeScript — Playwright e2e\nHedef: ${project.path}`,
      },
    ];
    const items = this.mountedContextItems(previews);
    const notSent = [
      'projenin geri kalanı',
      'seçilmeyen dosyalar',
      'kaynak kod dosyaları (test/proje dosyaları dışında)',
      'uygulama verileri ve oturum bilgileri',
    ];
    const call: MockAiCall = {
      ai_call_id: `ai-call-${++this.aiCallSeq}`,
      finding_id: null,
      purpose: 'generate_tests',
      provider: key.provider,
      model: key.model,
      status: 'awaiting_approval',
      fix_id: null,
      context_hash: mockSha256(previews.map((item) => item.preview).join('\n')),
      context_bytes: items.reduce((sum, item) => sum + item.bytes, 0),
      items,
      not_sent: notSent,
      created_at: this.nowIso(),
      decided_at: null,
      instruction: null,
      target: 'angular_e2e',
      selection: normalizedSelection,
      generated_test_id: null,
      test_result_id: null,
      update_id: null,
    };
    this.aiCalls.push(call);
    const providerLabel = this.aiCallProviderLabel(key);
    return {
      ai_call_id: call.ai_call_id,
      provider: key.kind === 'byok' ? (key.provider as TestGeneratePrepareResult['provider']) : null,
      connection_kind: key.kind,
      provider_label: providerLabel,
      display_name: providerLabel,
      model: call.model,
      context_hash: call.context_hash,
      context_bytes: call.context_bytes,
      status: call.status,
      items: clone(items),
      not_sent: [...notSent],
    };
  }

  private testsGenerateGet(p: TestsGenerateGetParams): GeneratedTest {
    this.requireConsent();
    const id = typeof p.generated_test_id === 'string' ? p.generated_test_id.trim() : '';
    const generated = this.generatedTests.find((item) => item.id === id);
    if (!generated) {
      throw mockError('GENERATED_TEST_NOT_FOUND', `No generated test with id ${id}`, {
        generated_test_id: id,
      });
    }
    return this.generatedTestWire(generated);
  }

  /** #14 `tests.generate.prepareWrite`: creates (or returns) the pending `test_write` approval (E-32). */
  private testsGeneratePrepareWrite(
    p: TestsGeneratePrepareWriteParams,
  ): TestGeneratePrepareWriteResult {
    this.requireConsent();
    const id = typeof p.generated_test_id === 'string' ? p.generated_test_id.trim() : '';
    const generated = this.generatedTests.find((item) => item.id === id);
    if (!generated) {
      throw mockError('GENERATED_TEST_NOT_FOUND', `No generated test with id ${id}`, {
        generated_test_id: id,
      });
    }
    const pending = this.approvals.find(
      (a) => a.subject_type === 'generated_test' && a.subject_id === id && a.status === 'pending',
    );
    if (pending) {
      return {
        approval_id: pending.approval_id,
        payload_hash: pending.payload_hash,
        payload: clone(pending.payload) as unknown as TestWriteApprovalPayload,
      };
    }
    if (generated.state !== 'proposed') {
      const latest = [...this.approvals]
        .reverse()
        .find((a) => a.subject_type === 'generated_test' && a.subject_id === id);
      if (latest) {
        throw mockError('APPROVAL_ALREADY_DECIDED', `Approval ${latest.approval_id} is no longer pending.`, {
          approval_id: latest.approval_id,
          generated_test_id: id,
          status: latest.status,
        });
      }
      throw mockError('APPROVAL_CONTEXT_CHANGED', 'The generated test proposal is no longer proposed.', {
        generated_test_id: id,
        state: generated.state,
        reason: 'not_proposed',
      });
    }
    const ws = this.activeWorkspace();
    const config = ws
      ? this.testsConfigForWorkspace(ws)
      : { dotnet: null, angular: null, angularE2e: null };
    const e2e = generated.target === 'angular_e2e';
    const files: TestWriteFile[] = generated.files.map((file) => ({
      path: file.path,
      change_type: file.change_type,
      is_new: file.is_new,
      content_sha256: file.content_sha256,
      content: file.content ?? '',
      diff: file.diff,
    }));
    const newCount = files.filter((file) => file.is_new).length;
    const modifyCount = files.length - newCount;
    const requires = generated.testExpectationChanged ? ['test_expectation_change'] : [];
    const statements = [
      `${newCount} yeni dosya yazılacak; ${modifyCount} mevcut dosya değiştirilecek.`,
      e2e
        ? 'Onaylarsan testler projede Playwright ile çalıştırılacak.'
        : 'Onaylarsan testler projedeki mevcut .NET test kurulumunda çalıştırılacak.',
    ];
    if (generated.testExpectationChanged) {
      statements.push(
        `Test beklentisi değişikliği: ${generated.expectationChangeFiles.join(', ')}. Onaylarsan bu değişiklik raporda ayrı bir kalem olarak gösterilir.`,
      );
    }
    const payload: TestWriteApprovalPayload = {
      kind: 'test_write',
      generated_test_id: id,
      target: generated.target,
      session_id: generated.sessionId,
      test_env_url: e2e
        ? (generated.selection.base_url ?? null)
        : (generated.selection.test_env_url ?? null),
      test_project: e2e
        ? E2E_CONFIG_FILE
        : (config.dotnet?.path ?? generated.selection.project ?? 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj'),
      files,
      run_after_approval: true,
      test_expectation_changed: generated.testExpectationChanged,
      expectation_change_files: [...generated.expectationChangeFiles],
      requires_confirmations: requires,
      statements,
      reversibility:
        'Geri alınabilir: yazmadan önce geri dönüş noktası (snapshot) oluşturulur.',
    };
    const approval: MockApproval = {
      approval_id: `approval-${++this.approvalSeq}`,
      session_id: generated.sessionId,
      kind: 'test_write',
      subject_type: 'generated_test',
      subject_id: id,
      status: 'pending',
      payload: payload as unknown as Record<string, unknown>,
      payload_hash: mockCanonicalHash(payload as unknown as Record<string, unknown>),
      confirmations: null,
      clientRequestId: null,
      requested_at: this.nowIso(),
      decided_at: null,
      decided_by: null,
      executed_at: null,
      invalidated_reason: null,
      result: null,
    };
    this.approvals.push(approval);
    generated.approvalId = approval.approval_id;
    return { approval_id: approval.approval_id, payload_hash: approval.payload_hash, payload: clone(payload) };
  }

  /** #14: `ai.decide approve` on a `generate_tests` call produces the generated test files. */
  private approveGenerateTestsCall(call: MockAiCall): AiDecideResult & { generated_test_id: string } {
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const selection = call.selection ?? {};
    const sessionId = this.ensureActiveSession(ws);
    this.generatedTestSeq += 1;
    const id = `generated-test-${this.generatedTestSeq}`;
    const target: TestGenerationTarget = call.target === 'angular_e2e' ? 'angular_e2e' : 'dotnet';
    const generated: MockGeneratedTest = {
      id,
      sessionId,
      workspaceId: ws.id,
      target,
      selection: clone(selection),
      files:
        target === 'angular_e2e'
          ? buildGeneratedE2eTestFiles(selection)
          : buildGeneratedTestFiles(selection),
      state: 'proposed',
      approvalId: null,
      snapshotId: null,
      aiCallId: call.ai_call_id,
      runId: null,
      testExpectationChanged: false,
      expectationChangeFiles: [],
      createdAt: this.nowIso(),
      writtenAt: null,
    };
    this.generatedTests.push(generated);
    call.status = 'succeeded';
    call.decided_at = this.nowIso();
    call.generated_test_id = id;
    if (this.aiKey) this.aiKey.lastUsedAt = this.nowIso();
    this.emit(EVENTS.aiUpdated, {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
    } satisfies AiUpdatedEvent);
    return {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      decision: 'approve',
      generated_test_id: id,
    };
  }

  /** #16 `tests.fix.prepareAi`: context manifest for explaining and fixing one failed test. */
  private testsFixPrepareAi(p: TestsFixPrepareAiParams): TestFixPrepareAiResult {
    this.requireConsent();
    const key = this.aiKey;
    if (!key) throw mockError('AI_KEY_MISSING', 'No AI key is connected.', {});
    const testResultId = typeof p.test_result_id === 'string' ? p.test_result_id.trim() : '';
    if (testResultId === '') {
      throw mockError('INVALID_PARAMS', 'test_result_id is required', { field: 'test_result_id' });
    }
    const located = this.findTestResult(testResultId);
    if (!located) {
      throw mockError('TEST_RESULT_NOT_FOUND', `No test result with id ${testResultId}`, {
        test_result_id: testResultId,
      });
    }
    if (located.result.status !== 'failed') {
      throw mockError('FIX_NOT_APPLICABLE', 'Only a failed test can be explained and fixed.', {
        test_result_id: testResultId,
        reason: 'test_not_failed',
      });
    }
    if (located.result.framework !== 'dotnet') {
      throw mockError(
        'FIX_NOT_APPLICABLE',
        'AI test-fix proposals are supported for failed .NET tests in this build.',
        { test_result_id: testResultId, reason: 'framework_not_supported' },
      );
    }
    const result = located.result;
    const locationFile = result.location_file ?? 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs';
    const locationLine = result.location_line ?? 48;
    const failure = (result.failure_message ?? '—').split(/\r?\n/).slice(0, 4).join('\n');
    const stack = (result.stack_trace ?? '—').split(/\r?\n/).slice(0, 3).join('\n');
    const previews: Array<Omit<AiContextItem, 'sha256' | 'bytes' | 'truncated'>> = [
      {
        key: 'test_result',
        label: `Başarısız test: ${result.name}`,
        kind: 'test_result',
        preview: [
          `Test: ${result.name}`,
          `Durum: kaldı`,
          `Konum: ${locationFile}:${locationLine}`,
          `Hata: ${failure}`,
          `Yığın izi (özet): ${stack}`,
        ].join('\n'),
      },
      {
        key: 'test_source',
        label: `Test dosyası: ${locationFile} satır ${Math.max(1, locationLine - 10)}–${locationLine + 10}`,
        kind: 'file_section',
        preview: `${locationFile}:${locationLine}\n${TEST_FIX_SOURCE_PREVIEW}`,
      },
    ];
    const items = this.mountedContextItems(previews);
    const notSent = ['projenin geri kalanı', 'diğer dosyalar', 'diğer test sonuçları'];
    const call: MockAiCall = {
      ai_call_id: `ai-call-${++this.aiCallSeq}`,
      finding_id: null,
      purpose: 'test_fix',
      provider: key.provider,
      model: key.model,
      status: 'awaiting_approval',
      fix_id: null,
      context_hash: mockSha256(previews.map((item) => item.preview).join('\n')),
      context_bytes: items.reduce((sum, item) => sum + item.bytes, 0),
      items,
      not_sent: notSent,
      created_at: this.nowIso(),
      decided_at: null,
      instruction: null,
      target: 'dotnet',
      selection: null,
      generated_test_id: null,
      test_result_id: testResultId,
      update_id: null,
    };
    this.aiCalls.push(call);
    const providerLabel = this.aiCallProviderLabel(key);
    return {
      ai_call_id: call.ai_call_id,
      test_result_id: testResultId,
      provider: key.kind === 'byok' ? (key.provider as TestFixPrepareAiResult['provider']) : null,
      connection_kind: key.kind,
      provider_label: providerLabel,
      display_name: providerLabel,
      model: call.model,
      context_hash: call.context_hash,
      context_bytes: call.context_bytes,
      status: call.status,
      items: clone(items),
      not_sent: [...notSent],
    };
  }

  /** #16: `ai.decide approve` on a `test_fix` call creates the proposed `ai_test_fix` row. */
  private approveTestFixCall(call: MockAiCall): AiDecideResult & { fix_id: string } {
    const located = call.test_result_id ? this.findTestResult(call.test_result_id) : null;
    if (!located) {
      call.status = 'failed';
      call.decided_at = this.nowIso();
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError('TEST_RESULT_NOT_FOUND', `No test result with id ${String(call.test_result_id)}`, {
        test_result_id: call.test_result_id,
      });
    }
    if (located.result.status !== 'failed') {
      call.status = 'failed';
      call.decided_at = this.nowIso();
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError('FIX_NOT_APPLICABLE', 'Only a failed test can be fixed.', {
        test_result_id: call.test_result_id,
        reason: 'test_not_failed',
      });
    }
    const guard = this.nextTestFixGuard;
    this.nextTestFixGuard = 'ok';
    this.testFixSeq += 1;
    const fixId = `test-fix-${this.testFixSeq}`;
    const proposal = buildTestFixProposal({
      fixId,
      sessionId: located.sessionId,
      aiCallId: call.ai_call_id,
      testResultId: call.test_result_id ?? located.result.id,
      testName: located.result.name,
      guard,
      createdAt: this.nowIso(),
    });
    this.fixes.push({
      detail: proposal.detail,
      findingId: null,
      sessionId: located.sessionId,
      filePath: proposal.filePath,
      fileBefore: proposal.fileBefore,
      fileAfter: proposal.fileAfter,
      testRerunRunId: null,
    });
    call.status = 'succeeded';
    call.decided_at = this.nowIso();
    call.fix_id = fixId;
    if (this.aiKey) this.aiKey.lastUsedAt = this.nowIso();
    this.emit(EVENTS.aiUpdated, {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      fix_id: fixId,
    } satisfies AiUpdatedEvent);
    this.emit(EVENTS.fixUpdated, {
      fix_id: fixId,
      state: 'proposed',
    } satisfies FixUpdatedEvent);
    if (proposal.detail.guard_result.startsWith('blocked_')) {
      // BE stores the guard-blocked proposal but rejects the decision so the UI
      // can open E-34 in its blocked (not applicable) variant.
      throw mockError('FIX_GUARD_BLOCKED', 'The test guard blocked the proposed fix.', {
        ai_call_id: call.ai_call_id,
        fix_id: fixId,
        guard_result: proposal.detail.guard_result,
      });
    }
    return {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      decision: 'approve',
      fix_id: fixId,
      guard_result: proposal.detail.guard_result,
      summary: proposal.detail.summary,
    };
  }

  /* ------------- Round 10: package inventory/update/fix (#18-#20) ------------- */

  private packageInventoryRecord(inventoryId: string): MockPackageInventoryRecord | null {
    return this.packageInventories.find((item) => item.inventory.id === inventoryId) ?? null;
  }

  private packageUpdateRecord(updateId: string): MockPackageUpdateRecord | null {
    return this.packageUpdateRecords.find((item) => item.update.id === updateId) ?? null;
  }

  private packageInventoryLatest(
    _p: PackagesInventoryLatestParams,
  ): { inventory: PackageInventory | null } {
    this.requireConsent();
    const ws = this.activeWorkspace();
    const wsId = ws?.id ?? null;
    const matching = this.packageInventories.filter(
      (item) => wsId === null || item.workspaceId === wsId,
    );
    const latest = matching[matching.length - 1];
    return latest ? { inventory: clone(latest.inventory) } : { inventory: null };
  }

  private packageInventoryRefresh(
    p: PackagesInventoryRefreshParams,
  ): { inventory: PackageInventory } {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const sessionId =
      typeof p.session_id === 'string' && p.session_id.trim() !== ''
        ? p.session_id.trim()
        : this.ensureActiveSession(ws);
    const inventory = buildPackageInventory({
      inventoryId: `inv-${++this.packageInventorySeq}`,
      sessionId,
      workspaceId: ws.id,
      createdAt: this.nowIso(),
      preset: this.packageInventoryPreset,
    });
    this.packageInventories.push({ inventory, workspaceId: ws.id });
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: inventory.id });
    return { inventory: clone(inventory) };
  }

  private packageInventoryGet(p: PackagesInventoryGetParams): { inventory: PackageInventory } {
    this.requireConsent();
    const id = typeof p.inventory_id === 'string' ? p.inventory_id : '';
    const record = this.packageInventoryRecord(id);
    if (!record) throw mockError('INVENTORY_NOT_FOUND', `No package inventory with id ${id}`, {
      inventory_id: id,
    });
    return { inventory: clone(record.inventory) };
  }

  private packagePrepareUpdate(p: PackagesPrepareUpdateParams): PackageUpdatePrepareResult {
    this.requireConsent();
    const inventoryId = typeof p.inventory_id === 'string' ? p.inventory_id : '';
    const record = this.packageInventoryRecord(inventoryId);
    if (!record) {
      throw mockError('INVENTORY_NOT_FOUND', `No package inventory with id ${inventoryId}`, {
        inventory_id: inventoryId,
      });
    }
    const inventory = record.inventory;
    const rawItems = Array.isArray(p.items) ? p.items : [];
    if (rawItems.length === 0) throw paramError('items');
    const planItems: PackageUpdatePlanItem[] = [];
    const seen = new Set<string>();
    for (const raw of rawItems) {
      const itemId = typeof raw?.inventory_item_id === 'string' ? raw.inventory_item_id : '';
      const toVersion = typeof raw?.to_version === 'string' ? raw.to_version.trim() : '';
      if (itemId === '' || toVersion === '') throw paramError('items');
      if (seen.has(itemId)) continue;
      seen.add(itemId);
      const item = inventory.items.find((entry) => entry.id === itemId);
      if (!item) {
        throw mockError('INVALID_PARAMS', `Unknown inventory item ${itemId}`, {
          field: 'items',
          inventory_item_id: itemId,
        });
      }
      planItems.push({
        inventory_item_id: itemId,
        package: item.name,
        ecosystem: item.ecosystem,
        from_version: item.installed_version ?? '0.0.0',
        to_version: toVersion,
        update_type: item.update_type,
      });
    }
    const ws = this.activeWorkspace();
    const sessionId = inventory.session_id || (ws ? this.ensureActiveSession(ws) : '');
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');

    const updateId = `update-${++this.packageUpdateSeq}`;
    const filesRef = packageUpdateFiles(planItems);
    const hasMajor = planItems.some((item) => item.update_type === 'major');
    const payload = buildPackageApprovalPayload({
      updateId,
      inventoryId,
      items: planItems,
      files: filesRef,
      hasMajor,
    });
    const outcome = this.packageUpdateOutcomeQueue.shift() ?? 'verified';
    const plan = packageOutcomePlan(outcome);
    const files = filesRef.map((file) => ({
      path: file.path,
      change_type: file.change_type,
      before_sha256: fixtureSha(`${file.path}:${planItems.map((i) => i.from_version ?? '').join(',')}`),
      after_sha256: fixtureSha(`${file.path}:${planItems.map((i) => i.to_version).join(',')}`),
    }));
    const update: PackageUpdate = {
      id: updateId,
      inventory_id: inventoryId,
      session_id: sessionId,
      state: 'proposed',
      has_major: hasMajor,
      items: planItems.map((item) => ({
        item_id: item.inventory_item_id,
        package: item.package,
        ecosystem: item.ecosystem,
        from_version: item.from_version,
        to_version: item.to_version,
        update_type: item.update_type,
      })),
      files,
      steps: plan.steps.map((step) => ({
        step: step.step,
        status: 'pending' as PackageUpdateStepStatus,
      })),
      diff: buildPackageUpdateDiff(planItems),
      created_at: this.nowIso(),
    };
    const payloadRecord = payload as unknown as Record<string, unknown>;
    const payloadHash = mockCanonicalHash(payloadRecord);
    const approval: MockApproval = {
      approval_id: `approval-${++this.approvalSeq}`,
      session_id: sessionId,
      kind: 'package_update',
      subject_type: 'package_update',
      subject_id: updateId,
      status: 'pending',
      payload: payloadRecord,
      payload_hash: payloadHash,
      confirmations: null,
      clientRequestId: null,
      requested_at: this.nowIso(),
      decided_at: null,
      decided_by: null,
      executed_at: null,
      invalidated_reason: null,
      result: null,
    };
    this.approvals.push(approval);
    this.packageUpdateRecords.push({
      update,
      sessionId,
      workspaceId: ws.id,
      approvalId: approval.approval_id,
      outcome,
      finalSteps: plan.steps,
      nextIdx: 0,
      fixId: null,
      fixOutcome: null,
      fixFinalSteps: [],
      fixNextIdx: 0,
    });
    return {
      approval_id: approval.approval_id,
      payload_hash: payloadHash,
      payload: clone(payload),
    };
  }

  private packageUpdateGet(p: PackagesUpdateIdParams): PackageUpdate {
    this.requireConsent();
    const id = typeof p.update_id === 'string' ? p.update_id : '';
    const record = this.packageUpdateRecord(id);
    if (!record) throw mockError('UPDATE_NOT_FOUND', `No package update with id ${id}`, {
      update_id: id,
    });
    return clone(record.update);
  }

  private decidePackageUpdateApproval(
    approval: MockApproval,
    decision: 'approve' | 'reject',
    now: string,
  ): ApprovalsDecideResult & { update_id?: string } {
    const record = this.packageUpdateRecord(approval.subject_id);
    if (!record) {
      throw mockError('UPDATE_NOT_FOUND', `No package update with id ${approval.subject_id}`, {
        update_id: approval.subject_id,
      });
    }
    const update = record.update;
    if (decision === 'reject') {
      approval.status = 'rejected';
      approval.decided_at = now;
      approval.decided_by = ACTIVE_ACCEPTED_BY;
      update.state = 'cancelled';
      update.finished_at = now;
      this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
      return { approval: this.approvalWire(approval), update_id: update.id };
    }
    if (this.packageContextChangeQueue.length > 0) {
      this.packageContextChangeQueue.shift();
      approval.status = 'invalidated';
      approval.invalidated_reason = 'file_hash_changed';
      approval.decided_at = now;
      update.state = 'cancelled';
      update.finished_at = now;
      this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
      throw mockError(
        'APPROVAL_CONTEXT_CHANGED',
        'The dependency files changed since the update was prepared.',
        {
          approval_id: approval.approval_id,
          update_id: update.id,
          reason: 'file_hash_changed',
          files: update.files.map((file) => file.path),
          retryable: true,
        },
      );
    }
    const supplied = this.lastDecideConfirmations;
    const majorAck = supplied?.major_ack === true || supplied?.major_risk === true;
    if (update.has_major && !majorAck) {
      throw mockError(
        'APPROVAL_CONFIRMATION_REQUIRED',
        'major_ack confirmation is required for updates with major version changes.',
        { approval_id: approval.approval_id, update_id: update.id, missing: ['major_ack'] },
      );
    }
    approval.status = 'executed';
    approval.decided_at = now;
    approval.decided_by = ACTIVE_ACCEPTED_BY;
    approval.executed_at = now;
    approval.confirmations = supplied
      ? { ...(supplied.major_ack === true || supplied.major_risk === true ? { major_risk: true } : {}) }
      : null;
    const plan = packageOutcomePlan(record.outcome);
    update.state = 'running';
    update.started_at = now;
    update.steps = plan.steps.map((step, index) =>
      index === 0
        ? { step: step.step, status: 'running' as PackageUpdateStepStatus }
        : { step: step.step, status: 'pending' as PackageUpdateStepStatus },
    );
    record.nextIdx = 0;
    record.approvalId = approval.approval_id;
    approval.result = { update_id: update.id };
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
    if (this.autoTick) this.startPackageTimer();
    return { approval: this.approvalWire(approval), update_id: update.id };
  }

  /** Last `confirmations` passed to `approvals.decide` (mock-only handoff for package approvals). */
  private lastDecideConfirmations: ApprovalConfirmations | null = null;

  private startPackageTimer(): void {
    this.clearPackageTimer();
    this.packageTimer = setInterval(() => this.advancePackageUpdate(), this.tickMs);
  }

  private clearPackageTimer(): void {
    if (this.packageTimer) {
      clearInterval(this.packageTimer);
      this.packageTimer = null;
    }
  }

  private finalizePackageUpdate(record: MockPackageUpdateRecord): void {
    const plan = packageOutcomePlan(record.outcome);
    const update = record.update;
    update.steps = plan.steps.map((step) => ({
      step: step.step,
      status: step.status,
      ...(step.message !== undefined ? { message: step.message } : {}),
    }));
    update.state = plan.state;
    if (plan.buildOk === null) delete update.build_ok;
    else update.build_ok = plan.buildOk;
    if (plan.testSummary === null) delete update.test_summary;
    else update.test_summary = plan.testSummary;
    if (plan.errorMessage === null) delete update.error_message;
    else update.error_message = plan.errorMessage;
    if (plan.guidance === null) delete update.guidance;
    else update.guidance = plan.guidance;
    update.finished_at = this.nowIso();
    this.clearPackageTimer();
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
  }

  private packageUpdateRevert(p: PackagesUpdateIdParams): PackageUpdate {
    this.requireConsent();
    const id = typeof p.update_id === 'string' ? p.update_id : '';
    const record = this.packageUpdateRecord(id);
    if (!record) throw mockError('UPDATE_NOT_FOUND', `No package update with id ${id}`, {
      update_id: id,
    });
    const update = record.update;
    if (this.packageRevertConflictQueue.length > 0) {
      this.packageRevertConflictQueue.shift();
      throw mockError(
        'UPDATE_REVERT_CONFLICT',
        'A dependency file changed after the update; revert is not possible.',
        { update_id: id, files: update.files.map((file) => file.path), reason: 'file_hash_changed' },
      );
    }
    if (update.state === 'reverted') return clone(update);
    if (update.state === 'running' || update.state === 'proposed' || update.state === 'approved') {
      throw mockError('UPDATE_INVALID_STATE', `Update ${id} is ${update.state}; revert is not possible.`, {
        update_id: id,
        state: update.state,
        action: 'revert',
      });
    }
    const now = this.nowIso();
    update.state = 'reverted';
    update.reverted_at = now;
    update.finished_at = update.finished_at ?? now;
    if (update.fix_id) {
      const fix = this.fixes.find((item) => item.detail.fix_id === update.fix_id);
      if (fix && fix.detail.state === 'applied') {
        fix.detail.state = 'reverted';
        fix.detail.reverted_at = now;
        if (fix.filePath !== undefined && fix.fileBefore !== undefined) {
          this.fileOverrides.set(fix.filePath, fix.fileBefore);
        }
        this.emit(EVENTS.fixUpdated, {
          fix_id: fix.detail.fix_id,
          state: 'reverted',
          ...(fix.detail.rescan_outcome ? { rescan_outcome: fix.detail.rescan_outcome } : {}),
        } satisfies FixUpdatedEvent);
      }
    }
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
    return clone(update);
  }

  private packageFixPrepareAi(p: PackagesFixPrepareAiParams): UpdateFixPrepareAiResult {
    this.requireConsent();
    const key = this.aiKey;
    if (!key) throw mockError('AI_KEY_MISSING', 'No AI key is connected.', {});
    const updateId = typeof p.update_id === 'string' ? p.update_id.trim() : '';
    if (updateId === '') throw paramError('update_id');
    const record = this.packageUpdateRecord(updateId);
    if (!record) {
      throw mockError('UPDATE_NOT_FOUND', `No package update with id ${updateId}`, {
        update_id: updateId,
      });
    }
    const update = record.update;
    if (update.state !== 'unverified') {
      throw mockError(
        'UPDATE_FIX_NOT_APPLICABLE',
        'AI fixes apply only to updates whose verification failed.',
        { update_id: updateId, state: update.state, reason: 'update_not_unverified' },
      );
    }
    const itemsLine = update.items
      .map((item) =>
        formatUpdateItemChange({
          package: item.package,
          fromVersion: item.from_version ?? null,
          toVersion: item.to_version,
          updateType: item.update_type,
        }),
      )
      .join(', ');
    const previews: Array<Omit<AiContextItem, 'sha256' | 'bytes' | 'truncated'>> = [
      {
        key: 'update_summary',
        label: 'Güncelleme özeti',
        kind: 'update_summary',
        preview: [
          `Güncelleme: ${update.id}`,
          `Paketler: ${itemsLine}`,
          `Dosyalar: ${update.files.map((file) => file.path).join(', ') || '—'}`,
        ].join('\n'),
      },
      {
        key: 'error_output',
        label: 'Derleme/test hata çıktısı',
        kind: 'error_output',
        preview: update.error_message ?? '—',
      },
      {
        key: 'file_section',
        label: `İlgili dosya kesiti: ${PACKAGE_FIX_SERVICE_FILE}`,
        kind: 'file_section',
        preview: `${PACKAGE_FIX_SERVICE_FILE}\n${PACKAGE_FIX_SERVICE_BEFORE}`,
      },
    ];
    const items = this.mountedContextItems(previews);
    const notSent = ['projenin geri kalanı', 'diğer dosyalar', 'diğer güncellemeler'];
    const call: MockAiCall = {
      ai_call_id: `ai-call-${++this.aiCallSeq}`,
      finding_id: null,
      purpose: 'update_fix',
      provider: key.provider,
      model: key.model,
      status: 'awaiting_approval',
      fix_id: null,
      context_hash: mockSha256(previews.map((item) => item.preview).join('\n')),
      context_bytes: items.reduce((sum, item) => sum + item.bytes, 0),
      items,
      not_sent: notSent,
      created_at: this.nowIso(),
      decided_at: null,
      instruction: null,
      target: 'dotnet',
      selection: null,
      generated_test_id: null,
      test_result_id: null,
      update_id: updateId,
    };
    this.aiCalls.push(call);
    const providerLabel = this.aiCallProviderLabel(key);
    return {
      ai_call_id: call.ai_call_id,
      update_id: updateId,
      provider: key.kind === 'byok' ? (key.provider as UpdateFixPrepareAiResult['provider']) : null,
      connection_kind: key.kind,
      provider_label: providerLabel,
      display_name: providerLabel,
      model: call.model,
      context_hash: call.context_hash,
      context_bytes: call.context_bytes,
      status: call.status,
      items: clone(items),
      not_sent: [...notSent],
    };
  }

  private approveUpdateFixCall(call: MockAiCall): AiDecideResult & { fix_id: string } {
    const record = call.update_id ? this.packageUpdateRecord(call.update_id) : null;
    if (!record) {
      call.status = 'failed';
      call.decided_at = this.nowIso();
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError('UPDATE_NOT_FOUND', `No package update with id ${String(call.update_id)}`, {
        update_id: call.update_id,
      });
    }
    if (record.update.state !== 'unverified') {
      call.status = 'failed';
      call.decided_at = this.nowIso();
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError(
        'UPDATE_FIX_NOT_APPLICABLE',
        'AI fixes apply only to updates whose verification failed.',
        { update_id: record.update.id, state: record.update.state, reason: 'update_not_unverified' },
      );
    }
    const guard = this.nextPackageFixGuard;
    this.nextPackageFixGuard = 'ok';
    const fixId = `update-fix-${++this.packageFixSeq}`;
    const proposal = buildPackageFixProposal({
      fixId,
      sessionId: record.sessionId,
      aiCallId: call.ai_call_id,
      updateId: record.update.id,
      createdAt: this.nowIso(),
      guard,
    });
    this.fixes.push({
      detail: { ...proposal.detail, update_id: record.update.id },
      findingId: null,
      sessionId: record.sessionId,
      filePath: proposal.filePath,
      fileBefore: proposal.fileBefore,
      fileAfter: proposal.fileAfter,
      testRerunRunId: null,
      updateId: record.update.id,
    });
    call.status = 'succeeded';
    call.decided_at = this.nowIso();
    call.fix_id = fixId;
    if (this.aiKey) this.aiKey.lastUsedAt = this.nowIso();
    this.emit(EVENTS.aiUpdated, {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      fix_id: fixId,
    } satisfies AiUpdatedEvent);
    this.emit(EVENTS.fixUpdated, {
      fix_id: fixId,
      state: 'proposed',
    } satisfies FixUpdatedEvent);
    if (proposal.detail.guard_result.startsWith('blocked_')) {
      throw mockError('FIX_GUARD_BLOCKED', 'The test guard blocked the proposed update fix.', {
        ai_call_id: call.ai_call_id,
        fix_id: fixId,
        guard_result: proposal.detail.guard_result,
      });
    }
    return {
      ai_call_id: call.ai_call_id,
      status: 'succeeded',
      decision: 'approve',
      fix_id: fixId,
      guard_result: proposal.detail.guard_result,
      summary: proposal.detail.summary,
    };
  }

  private startPackageFixRerun(
    fix: MockFix,
    approval: MockApproval,
    now: string,
    snapshotId: string,
  ): ApprovalsDecideResult & { update_id?: string } {
    const updateId = fix.updateId ?? null;
    const record = updateId ? this.packageUpdateRecord(updateId) : null;
    if (!record) {
      throw mockError('UPDATE_NOT_FOUND', `No package update with id ${String(updateId)}`, {
        update_id: updateId,
      });
    }
    const outcome = this.packageFixOutcomeQueue.shift() ?? 'verified';
    const update = record.update;
    const fixId = fix.detail.fix_id;
    record.fixId = fixId;
    record.fixOutcome = outcome;
    const plan = packageFixPlan(outcome);
    record.fixFinalSteps = plan.steps;
    update.fix_id = fixId;
    update.started_at = update.started_at ?? now;
    update.state = 'running';
    delete update.error_message;
    delete update.guidance;
    // Re-run the same BE steps (snapshot/edit/restore stay done; build + test re-run).
    update.steps = [
      { step: 'snapshot', status: 'done' },
      { step: 'edit', status: 'done' },
      { step: 'restore', status: 'done' },
      { step: 'build', status: 'running' },
      { step: 'test', status: 'pending' },
    ];
    record.fixNextIdx = 3;
    approval.result = {
      fix_id: fixId,
      update_id: update.id,
      snapshot_id: snapshotId,
      rescan_outcome: null,
    };
    this.emit(EVENTS.fixUpdated, {
      fix_id: fixId,
      state: 'applied',
    } satisfies FixUpdatedEvent);
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
    if (this.autoTick) this.startPackageTimer();
    return { approval: this.approvalWire(approval), update_id: update.id };
  }

  private advancePackageFixRecord(record: MockPackageUpdateRecord): void {
    const update = record.update;
    const currentIndex = record.fixNextIdx;
    const current = update.steps[currentIndex];
    const final = current
      ? record.fixFinalSteps.find((step) => step.step === current.step)
      : undefined;
    if (!current || !final) {
      this.finalizePackageFix(record);
      return;
    }
    update.steps = update.steps.map((step, index) => {
      if (index === currentIndex) {
        return {
          step: step.step,
          status: final.status,
          ...(final.message !== undefined ? { message: final.message } : {}),
        };
      }
      if (index === currentIndex + 1) {
        return { step: step.step, status: 'running' as PackageUpdateStepStatus };
      }
      return step;
    });
    record.fixNextIdx = currentIndex + 1;
    if (record.fixNextIdx >= update.steps.length) {
      this.finalizePackageFix(record);
      return;
    }
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
  }

  private finalizePackageFix(record: MockPackageUpdateRecord): void {
    const update = record.update;
    const fixId = record.fixId;
    const fix = fixId ? this.fixes.find((item) => item.detail.fix_id === fixId) : null;
    const outcome = record.fixOutcome ?? 'unverified';
    const plan = packageFixPlan(outcome);
    update.steps = update.steps.map((step) => {
      const final = record.fixFinalSteps.find((entry) => entry.step === step.step);
      return final
        ? {
            step: step.step,
            status: final.status,
            ...(final.message !== undefined ? { message: final.message } : {}),
          }
        : step;
    });
    update.state = plan.state;
    if (plan.buildOk === null) delete update.build_ok;
    else update.build_ok = plan.buildOk;
    if (plan.testSummary === null) delete update.test_summary;
    else update.test_summary = plan.testSummary;
    if (plan.errorMessage === null) delete update.error_message;
    else update.error_message = plan.errorMessage;
    if (plan.guidance === null) delete update.guidance;
    else update.guidance = plan.guidance;
    update.finished_at = this.nowIso();
    if (fix) {
      fix.detail.rescan_outcome = plan.rescanOutcome;
      fix.detail.rerun_note = plan.rerunNote;
      fix.detail.rescan_scan_id = null;
    }
    const approval = this.approvals.find((item) => item.approval_id === record.approvalId);
    if (approval) {
      approval.result = {
        fix_id: fixId,
        update_id: update.id,
        snapshot_id: fix?.detail.snapshot_id ?? null,
        rescan_outcome: plan.rescanOutcome,
        test_expectation_changed: fix?.detail.test_expectation_changed ?? false,
      };
    }
    this.clearPackageTimer();
    if (fix) {
      this.emit(EVENTS.fixUpdated, {
        fix_id: fix.detail.fix_id,
        state: fix.detail.state,
        rescan_outcome: plan.rescanOutcome,
      } satisfies FixUpdatedEvent);
    }
    this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: update.inventory_id });
  }

  /* ------------------ Round 3: fixes / approvals (#08) ------------------ */

  private getFix(p: FixIdParams): FixDetail {
    this.requireConsent();
    const id = String(p.fix_id ?? '');
    const fix = this.fixes.find((f) => f.detail.fix_id === id);
    if (!fix) throw mockError('FIX_NOT_FOUND', `No fix with id ${id}`, { fix_id: id });
    return fix.updateId
      ? ({ ...fix.detail, update_id: fix.updateId } as unknown as FixDetail)
      : fix.detail;
  }

  private prepareApply(p: FixPrepareApplyParams): FixPrepareApplyResult {
    this.requireConsent();
    const fixId = String(p.fix_id ?? '');
    const fix = this.fixes.find((f) => f.detail.fix_id === fixId);
    if (!fix) throw mockError('FIX_NOT_FOUND', `No fix with id ${fixId}`, { fix_id: fixId });
    const clientRequestId =
      typeof p.client_request_id === 'string' && p.client_request_id !== ''
        ? p.client_request_id
        : null;
    if (clientRequestId) {
      const existing = this.approvals.find((a) => a.clientRequestId === clientRequestId);
      if (existing) {
        if (existing.subject_type === 'fix' && existing.subject_id === fixId) {
          if (existing.status === 'pending') return this.prepareApplyWire(existing);
          throw mockError('APPROVAL_ALREADY_DECIDED', 'Approval is no longer pending.', {
            approval_id: existing.approval_id,
            status: existing.status,
          });
        }
        throw mockError('INVALID_PARAMS', 'client_request_id was already used for another approval', {
          field: 'client_request_id',
        });
      }
    }
    const pending = this.approvals.find(
      (a) => a.subject_type === 'fix' && a.subject_id === fixId && a.status === 'pending',
    );
    if (pending) return this.prepareApplyWire(pending);
    if (fix.detail.state !== 'proposed') {
      throw mockError('FIX_INVALID_STATE', `Fix ${fixId} is not proposed (state '${fix.detail.state}').`, {
        fix_id: fixId,
        state: fix.detail.state,
        action: 'prepare_apply',
      });
    }
    if (
      fix.detail.guard_result !== 'ok' &&
      fix.detail.guard_result !== 'expectation_requires_confirm'
    ) {
      throw mockError('FIX_GUARD_BLOCKED', 'The test guard blocked this fix; it cannot be applied.', {
        fix_id: fixId,
        guard_result: fix.detail.guard_result,
      });
    }
    const requires =
      fix.detail.guard_result === 'expectation_requires_confirm'
        ? ['test_expectation_change']
        : [];
    const target = fix.findingId !== null ? this.findFinding(fix.findingId) : null;
    const payload = buildApprovalPayload(fix.detail, target?.finding ?? null, requires);
    if (fix.updateId) payload.update_id = fix.updateId;
    const payloadHash = mockCanonicalHash(payload);
    const confirmations =
      p.confirmations &&
      (p.confirmations.major_risk !== undefined ||
        p.confirmations.test_expectation_change !== undefined)
        ? { ...p.confirmations }
        : null;
    const approval: MockApproval = {
      approval_id: `approval-${++this.approvalSeq}`,
      session_id: fix.sessionId,
      kind: 'fix_apply',
      subject_type: 'fix',
      subject_id: fixId,
      status: 'pending',
      payload,
      payload_hash: payloadHash,
      confirmations,
      clientRequestId,
      requested_at: this.nowIso(),
      decided_at: null,
      decided_by: null,
      executed_at: null,
      invalidated_reason: null,
      result: null,
    };
    this.approvals.push(approval);
    fix.detail.approval_id = approval.approval_id;
    if (confirmations?.test_expectation_change === true) {
      fix.detail.test_expectation_changed = true;
    }
    return this.prepareApplyWire(approval);
  }

  private prepareApplyWire(approval: MockApproval): FixPrepareApplyResult {
    const requires = Array.isArray(approval.payload.requires_confirmations)
      ? (approval.payload.requires_confirmations as unknown[]).filter(
          (v): v is string => typeof v === 'string',
        )
      : [];
    return {
      approval_id: approval.approval_id,
      fix_id: approval.subject_id,
      payload_hash: approval.payload_hash,
      payload: clone(approval.payload),
      requires_confirmations: requires,
    };
  }

  private approvalWire(approval: MockApproval): Approval {
    return {
      approval_id: approval.approval_id,
      session_id: approval.session_id,
      kind: approval.kind,
      subject_type: approval.subject_type,
      subject_id: approval.subject_id,
      status: approval.status,
      payload: clone(approval.payload),
      payload_hash: approval.payload_hash,
      confirmations: approval.confirmations ? { ...approval.confirmations } : null,
      client_request_id: approval.clientRequestId,
      requested_at: approval.requested_at,
      decided_at: approval.decided_at,
      decided_by: approval.decided_by,
      executed_at: approval.executed_at,
      invalidated_reason: approval.invalidated_reason,
      result: approval.result ? clone(approval.result) : null,
    };
  }

  private getApproval(p: ApprovalsGetParams): Approval {
    this.requireConsent();
    const id = String(p.approval_id ?? '');
    const approval = this.approvals.find((a) => a.approval_id === id);
    if (!approval) {
      throw mockError('APPROVAL_NOT_FOUND', `No approval with id ${id}`, { approval_id: id });
    }
    return this.approvalWire(approval);
  }

  private decideApproval(
    p: ApprovalsDecideParams,
  ): ApprovalsDecideResult & { test_run_id?: string; generated_test_id?: string } {
    this.requireConsent();
    const id = String(p.approval_id ?? '');
    const approval = this.approvals.find((a) => a.approval_id === id);
    if (!approval) {
      throw mockError('APPROVAL_NOT_FOUND', `No approval with id ${id}`, { approval_id: id });
    }
    if (approval.status !== 'pending') {
      throw mockError('APPROVAL_ALREADY_DECIDED', `Approval ${id} is no longer pending (status '${approval.status}').`, {
        approval_id: id,
        status: approval.status,
      });
    }
    const decision = p.decision;
    if (decision !== 'approve' && decision !== 'reject') throw paramError('decision');
    const now = this.nowIso();
    // Round 6 (#11/#12): active-test run approvals have their own lifecycle.
    if (approval.kind === 'active_run') {
      return this.decideActiveRunApproval(approval, decision, now);
    }
    // Round 8 (#14): generated test files approval (E-32).
    if (approval.kind === 'test_write') {
      return this.decideTestWriteApproval(approval, decision, now);
    }
    // Round 10 (#19): package update approval (E-27).
    if (approval.kind === 'package_update') {
      this.lastDecideConfirmations = p.confirmations ?? null;
      try {
        return this.decidePackageUpdateApproval(approval, decision, now);
      } finally {
        this.lastDecideConfirmations = null;
      }
    }
    // Round 11 (#21/#22/#23): git branch/commit/push/PR approvals (E-36/37/38 + E-40 steps).
    if (
      approval.kind === 'git_branch_create' ||
      approval.kind === 'git_commit' ||
      approval.kind === 'git_push' ||
      approval.kind === 'git_pr_create'
    ) {
      return this.decideGitApproval(approval, decision, now);
    }
    // S5b: D activation approval (E-43 → E-44 install steps → enabled).
    if (approval.kind === 'd_activate') {
      return this.decideDActivateApproval(approval, decision, now);
    }
    const fix = this.fixes.find((f) => f.detail.fix_id === approval.subject_id);
    if (!fix) {
      throw mockError('FIX_NOT_FOUND', `No fix with id ${approval.subject_id}`, {
        fix_id: approval.subject_id,
      });
    }

    if (decision === 'reject') {
      approval.status = 'rejected';
      approval.decided_at = now;
      approval.decided_by = 'yerel kullanıcı';
      fix.detail.state = 'rejected';
      if (fix.detail.origin !== 'ai_solve' && fix.detail.origin !== 'ai_test_fix') {
        this.recordOwnProposalRejection(
          fix.findingId,
          fix.detail.own_proposal_text ?? null,
          fix.detail.fix_id,
          approval.approval_id,
        );
      }
      this.emit(EVENTS.fixUpdated, {
        fix_id: fix.detail.fix_id,
        state: 'rejected',
      } satisfies FixUpdatedEvent);
      return { approval: this.approvalWire(approval) };
    }

    // Context changed between showing E-20 and approving: invalidate both rows.
    const queuedFile = this.contextChangeQueue.shift();
    if (queuedFile !== undefined) {
      const file = queuedFile ?? fix.detail.files[0]?.path ?? '';
      approval.status = 'invalidated';
      approval.invalidated_reason = 'file_hash_changed';
      approval.decided_at = now;
      fix.detail.state = 'invalidated';
      fix.detail.invalidated_reason = 'file_hash_changed';
      this.emit(EVENTS.fixUpdated, {
        fix_id: fix.detail.fix_id,
        state: 'invalidated',
      } satisfies FixUpdatedEvent);
      throw mockError(
        'APPROVAL_CONTEXT_CHANGED',
        'The workspace files changed since the fix was proposed.',
        {
          approval_id: approval.approval_id,
          fix_id: fix.detail.fix_id,
          reason: 'file_hash_changed',
          files: [file],
          retryable: true,
        },
      );
    }
    if (fix.detail.state !== 'proposed') {
      approval.status = 'invalidated';
      approval.invalidated_reason = 'fix_not_proposed';
      approval.decided_at = now;
      this.emit(EVENTS.fixUpdated, {
        fix_id: fix.detail.fix_id,
        state: 'invalidated',
      } satisfies FixUpdatedEvent);
      throw mockError('APPROVAL_CONTEXT_CHANGED', 'The fix proposal is no longer proposed.', {
        approval_id: approval.approval_id,
        fix_id: fix.detail.fix_id,
        reason: 'fix_not_proposed',
        files: [],
        retryable: false,
      });
    }

    const needsConfirmation =
      fix.detail.guard_result === 'expectation_requires_confirm' ||
      fix.detail.test_expectation_changed;
    const mergedConfirmations: ApprovalConfirmations = {
      ...(approval.confirmations ?? {}),
      ...(p.confirmations ?? {}),
    };
    if (needsConfirmation && mergedConfirmations.test_expectation_change !== true) {
      throw mockError(
        'APPROVAL_CONFIRMATION_REQUIRED',
        'test_expectation_change confirmation is required.',
        {
          approval_id: approval.approval_id,
          fix_id: fix.detail.fix_id,
          missing: ['test_expectation_change'],
        },
      );
    }

    const snapshotId = `snapshot-${++this.snapshotSeq}`;
    const ws = this.activeWorkspace();
    approval.status = 'executed';
    approval.decided_at = now;
    approval.decided_by = 'yerel kullanıcı';
    approval.executed_at = now;
    approval.confirmations =
      mergedConfirmations.major_risk !== undefined ||
      mergedConfirmations.test_expectation_change !== undefined
        ? mergedConfirmations
        : null;
    fix.detail.state = 'applied';
    fix.detail.snapshot_id = snapshotId;
    fix.detail.applied_at = now;
    fix.detail.approval_id = approval.approval_id;
    // Whole-file user edit (#09) and test fixes (#16): apply replaces the mock workspace file.
    if (fix.filePath !== undefined && fix.fileAfter !== undefined) {
      this.fileOverrides.set(fix.filePath, fix.fileAfter);
    }
    // Round 8 (#16): a failed-test fix starts a single-test rerun instead of a rescan.
    if (fix.detail.origin === 'ai_test_fix') {
      return this.startTestFixRerun(fix, approval, now, snapshotId);
    }
    // Round 10 (#20): a post-update fix rebuilds and re-runs the update verification.
    if (fix.detail.origin === 'ai_update_fix') {
      return this.startPackageFixRerun(fix, approval, now, snapshotId);
    }
    const rescanScanId = this.nextScanId();
    fix.detail.rescan_scan_id = rescanScanId;
    approval.result = {
      fix_id: fix.detail.fix_id,
      snapshot_id: snapshotId,
      rescan_scan_id: rescanScanId,
      finding_id: fix.detail.finding_id,
    };
    this.runningRescan = {
      scan_id: rescanScanId,
      fix_id: fix.detail.fix_id,
      session_id: fix.sessionId,
      workspace_id: ws?.id ?? 'mock-ws',
      started_at: now,
      frameIndex: 0,
    };
    this.emit(EVENTS.fixUpdated, {
      fix_id: fix.detail.fix_id,
      state: 'applied',
    } satisfies FixUpdatedEvent);
    this.emit(EVENTS.scanUpdated, {
      scan_id: rescanScanId,
      status: 'running',
    } satisfies ScanUpdatedEvent);
    this.emitProgress(rescanScanId, 'detect', 1, SCAN_TOTAL_STEPS);
    if (this.autoTick) {
      this.clearRescanTimer();
      this.rescanTimer = setInterval(() => this.advanceRescan(), this.tickMs);
    }
    return { approval: this.approvalWire(approval) };
  }

  /** #14: approves/rejects the generated test files approval (E-32) and starts the generated run. */
  private decideTestWriteApproval(
    approval: MockApproval,
    decision: 'approve' | 'reject',
    now: string,
  ): ApprovalsDecideResult & { test_run_id?: string } {
    const generated = this.generatedTests.find((item) => item.id === approval.subject_id);
    if (!generated) {
      throw mockError('GENERATED_TEST_NOT_FOUND', `No generated test with id ${approval.subject_id}`, {
        generated_test_id: approval.subject_id,
      });
    }
    if (decision === 'reject') {
      approval.status = 'rejected';
      approval.decided_at = now;
      approval.decided_by = 'yerel kullanıcı';
      generated.state = 'rejected';
      generated.approvalId = null;
      return { approval: this.approvalWire(approval), generated_test_id: generated.id };
    }
    const contextQueued = this.testWriteContextChangeQueue.shift();
    if (contextQueued !== undefined) {
      const file = contextQueued ?? generated.files[0]?.path ?? '';
      approval.status = 'invalidated';
      approval.invalidated_reason = 'context_changed';
      approval.decided_at = now;
      generated.approvalId = null;
      throw mockError(
        'APPROVAL_CONTEXT_CHANGED',
        'The generated test files changed since the approval was prepared.',
        {
          approval_id: approval.approval_id,
          generated_test_id: generated.id,
          reason: 'context_changed',
          files: [file],
          retryable: true,
        },
      );
    }
    const targetQueued = this.testWriteTargetChangeQueue.shift();
    if (targetQueued !== undefined) {
      const file = targetQueued ?? generated.files[0]?.path ?? '';
      approval.status = 'invalidated';
      approval.invalidated_reason = 'target_file_changed';
      approval.decided_at = now;
      generated.approvalId = null;
      generated.state = 'failed';
      throw mockError(
        'TARGET_FILE_CHANGED',
        'A target file changed on disk before the files were written.',
        {
          approval_id: approval.approval_id,
          generated_test_id: generated.id,
          reason: 'file_hash_changed',
          files: [file],
          retryable: false,
        },
      );
    }
    if (generated.state !== 'proposed') {
      approval.status = 'invalidated';
      approval.invalidated_reason = 'generated_test_not_proposed';
      approval.decided_at = now;
      throw mockError('APPROVAL_CONTEXT_CHANGED', 'The generated test proposal is no longer proposed.', {
        approval_id: approval.approval_id,
        generated_test_id: generated.id,
        reason: 'not_proposed',
        state: generated.state,
        files: [],
        retryable: false,
      });
    }
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const snapshotId = `snapshot-${++this.snapshotSeq}`;
    // Write the approved files into the mock workspace (tests can read them through getMockFile).
    for (const file of generated.files) {
      this.fileOverrides.set(file.path, file.content ?? '');
    }
    generated.state = 'approved_written';
    generated.writtenAt = now;
    generated.snapshotId = snapshotId;
    generated.approvalId = approval.approval_id;
    approval.status = 'executed';
    approval.decided_at = now;
    approval.decided_by = 'yerel kullanıcı';
    approval.executed_at = now;
    // Start the generated test run (live through evt.tests.*, results marked is_generated).
    const config = this.testsConfigForWorkspace(ws);
    const sessionId = generated.sessionId || this.ensureActiveSession(ws);
    const e2e = generated.target === 'angular_e2e';
    this.testRunSeq += 1;
    const runId = `test-run-${this.testRunSeq}`;
    const plan = e2e
      ? buildGeneratedE2eRunPlan(generated.selection, runId)
      : buildGeneratedRunPlan(generated.selection);
    const effectivePlan: MockTestPlanItem[] =
      plan.length > 0
        ? plan
        : [
            {
              test_key: 'Siparis.Api.Tests.Generated.ApiEndpointTests.Get_Kok_Donus_Doner',
              name: 'GET / döner',
              outcome: 'passed',
              duration_ms: 12,
            },
          ];
    const run: TestRun = {
      id: runId,
      session_id: sessionId,
      workspace_id: ws.id,
      framework: e2e ? 'angular_e2e' : 'dotnet',
      ...(e2e
        ? { target: E2E_CONFIG_FILE }
        : config.dotnet
          ? { target: config.dotnet.path }
          : {}),
      trigger: 'generated_tests',
      status: 'running',
      totals_passed: 0,
      totals_failed: 0,
      totals_skipped: 0,
      totals_total: effectivePlan.length,
      started_at: now,
      duration_ms: null,
    };
    const record: MockTestRunRecord = {
      run,
      results: [],
      plan: effectivePlan,
      nextIndex: 0,
      scenario: 'ok',
      sessionId,
      workspaceId: ws.id,
      timer: null,
      generated: true,
    };
    this.testRuns.push(record);
    this.runningTestRunId = run.id;
    if (this.autoTick) this.startTestsTimer();
    generated.runId = runId;
    approval.result = {
      generated_test_id: generated.id,
      snapshot_id: snapshotId,
      test_run_id: runId,
    };
    return {
      approval: this.approvalWire(approval),
      generated_test_id: generated.id,
      test_run_id: runId,
    };
  }

  /**
   * #16: after approving a failed-test fix, runs only the related failed test
   * again. The queued outcome decides the rerun result:
   *  - verified → the test passes; still_open → it fails again; skipped → it is
   *    skipped (never verified); unverified → the rerun cannot complete.
   */
  private startTestFixRerun(
    fix: MockFix,
    approval: MockApproval,
    now: string,
    snapshotId: string,
  ): ApprovalsDecideResult & { test_run_id: string } {
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const outcome = this.testFixRerunQueue.shift() ?? 'verified';
    const located = fix.detail.test_result_id ? this.findTestResult(fix.detail.test_result_id) : null;
    const source = located?.result ?? null;
    const testKey = source?.test_key ?? 'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir';
    const testName = source?.name ?? 'Import_Json_Dosyasi_Siparis_Uretir';
    const failureMessage = source?.failure_message ?? 'Assert.Equal() Failure: Values differ';
    const locationFile = source?.location_file ?? 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs';
    const locationLine = source?.location_line ?? 48;
    const stackTrace = source?.stack_trace;
    const plan: MockTestPlanItem[] =
      outcome === 'unverified'
        ? []
        : [
            {
              test_key: testKey,
              name: testName,
              outcome: outcome === 'verified' ? 'passed' : outcome === 'skipped' ? 'skipped' : 'failed',
              duration_ms: outcome === 'verified' ? 96 : 121,
              ...(outcome === 'still_open'
                ? {
                    failure_message: failureMessage,
                    location_file: locationFile,
                    location_line: locationLine,
                    ...(stackTrace ? { stack_trace: stackTrace } : {}),
                  }
                : {}),
            },
          ];
    const config = this.testsConfigForWorkspace(ws);
    this.testRunSeq += 1;
    const runId = `test-run-${this.testRunSeq}`;
    const run: TestRun = {
      id: runId,
      session_id: fix.sessionId,
      workspace_id: ws.id,
      framework: 'dotnet',
      ...(config.dotnet ? { target: config.dotnet.path } : {}),
      filter: testKey,
      trigger: 'fix_rerun',
      status: 'running',
      totals_passed: 0,
      totals_failed: 0,
      totals_skipped: 0,
      totals_total: plan.length,
      started_at: now,
      duration_ms: null,
    };
    const record: MockTestRunRecord = {
      run,
      results: [],
      plan,
      nextIndex: 0,
      scenario: 'ok',
      sessionId: fix.sessionId,
      workspaceId: ws.id,
      timer: null,
    };
    this.testRuns.push(record);
    this.runningTestRunId = run.id;
    fix.testRerunRunId = runId;
    fix.detail.rerun_run_id = runId;
    fix.detail.rerun_outcome = null;
    approval.result = {
      fix_id: fix.detail.fix_id,
      snapshot_id: snapshotId,
      test_result_id: fix.detail.test_result_id ?? null,
      rerun_run_id: runId,
      test_run_id: runId,
      rerun_outcome: null,
      rerun_note: null,
      rescan_outcome: null,
      test_expectation_changed: fix.detail.test_expectation_changed,
    };
    this.emit(EVENTS.fixUpdated, {
      fix_id: fix.detail.fix_id,
      state: 'applied',
    } satisfies FixUpdatedEvent);
    if (outcome === 'unverified') {
      // The rerun cannot complete: the run fails and the result is never "doğrulandı".
      this.finishTestRun(record, 'failed', 'RUNNER_ERROR');
    } else if (this.autoTick) {
      this.startTestsTimer();
    }
    return {
      approval: this.approvalWire(approval),
      test_run_id: runId,
    };
  }

  /** #16: derives `rerun_outcome` / `rescan_outcome` / note from the finished rerun run. */
  private applyTestFixRerunOutcome(record: MockTestRunRecord, status: TestRunStatus): void {
    const fixing = this.fixes.find((f) => f.testRerunRunId === record.run.id);
    if (!fixing) return;
    const rerunResult = record.results[0] ?? null;
    let rerunOutcome: string | null = null;
    let rescanOutcome: 'verified' | 'still_open' | 'unverified' = 'unverified';
    let note: string | null = 'Yeniden çalıştırma tamamlanamadı.';
    if (status === 'completed' && rerunResult?.status === 'passed') {
      rerunOutcome = 'passed';
      rescanOutcome = 'verified';
      note = null;
    } else if (status === 'completed' && rerunResult?.status === 'failed') {
      rerunOutcome = 'failed';
      rescanOutcome = 'still_open';
      note = 'Test hâlâ başarısız.';
    } else if (status === 'completed' && rerunResult?.status === 'skipped') {
      rerunOutcome = 'skipped';
      rescanOutcome = 'still_open';
      note = 'Test atlandı; geçti sayılmaz ve doğrulanmış sayılmaz.';
    } else if (status !== 'completed') {
      rerunOutcome = null;
      rescanOutcome = 'unverified';
      note = `Yeniden çalıştırma tamamlanamadı (${status}).`;
    }
    fixing.detail.rerun_outcome = rerunOutcome;
    fixing.detail.rescan_outcome = rescanOutcome;
    fixing.detail.rerun_note = note;
    const approval = [...this.approvals]
      .reverse()
      .find((a) => a.kind === 'fix_apply' && a.subject_id === fixing.detail.fix_id);
    if (approval) {
      approval.result = {
        fix_id: fixing.detail.fix_id,
        snapshot_id: fixing.detail.snapshot_id,
        test_result_id: fixing.detail.test_result_id,
        test_run_id: record.run.id,
        rerun_run_id: record.run.id,
        rerun_outcome: rerunOutcome,
        rerun_note: note,
        rescan_outcome: rescanOutcome,
        test_expectation_changed: fixing.detail.test_expectation_changed,
      };
    }
    this.emit(EVENTS.fixUpdated, {
      fix_id: fixing.detail.fix_id,
      state: fixing.detail.state,
      rescan_outcome: rescanOutcome,
    } satisfies FixUpdatedEvent);
  }

  private rejectFix(p: FixIdParams): FixDetail {
    this.requireConsent();
    const id = String(p.fix_id ?? '');
    const fix = this.fixes.find((f) => f.detail.fix_id === id);
    if (!fix) throw mockError('FIX_NOT_FOUND', `No fix with id ${id}`, { fix_id: id });
    if (fix.detail.state === 'rejected') return fix.detail;
    if (fix.detail.state !== 'proposed') {
      throw mockError('FIX_INVALID_STATE', `Fix ${id} cannot be rejected in state '${fix.detail.state}'.`, {
        fix_id: id,
        state: fix.detail.state,
        action: 'reject',
      });
    }
    const now = this.nowIso();
    fix.detail.state = 'rejected';
    for (const approval of this.approvals) {
      if (approval.subject_id === id && approval.status === 'pending') {
        approval.status = 'invalidated';
        approval.invalidated_reason = 'fix_rejected';
        approval.decided_at = now;
      }
    }
    if (fix.detail.origin !== 'ai_solve' && fix.detail.origin !== 'ai_test_fix') {
      this.recordOwnProposalRejection(
        fix.findingId,
        fix.detail.own_proposal_text ?? null,
        fix.detail.fix_id,
        fix.detail.approval_id,
      );
    }
    this.emit(EVENTS.fixUpdated, {
      fix_id: id,
      state: 'rejected',
    } satisfies FixUpdatedEvent);
    return fix.detail;
  }

  private revertFix(p: FixIdParams): FixDetail {
    this.requireConsent();
    const id = String(p.fix_id ?? '');
    const fix = this.fixes.find((f) => f.detail.fix_id === id);
    if (!fix) throw mockError('FIX_NOT_FOUND', `No fix with id ${id}`, { fix_id: id });
    if (fix.detail.state !== 'applied') {
      throw mockError('FIX_INVALID_STATE', `Fix ${id} cannot be reverted in state '${fix.detail.state}'.`, {
        fix_id: id,
        state: fix.detail.state,
        action: 'revert',
      });
    }
    const revertedAt = this.nowIso();
    fix.detail.state = 'reverted';
    fix.detail.reverted_at = revertedAt;
    // Whole-file user edit (#09): revert restores the byte-identical mock file.
    if (fix.filePath !== undefined && fix.fileBefore !== undefined) {
      this.fileOverrides.set(fix.filePath, fix.fileBefore);
    }
    const target = fix.findingId !== null ? this.findFinding(fix.findingId) : null;
    if (target) {
      const statusBefore = target.finding.status;
      target.finding.status = 'open';
      target.finding.status_note = null;
      target.finding.verified_at = null;
      target.finding.fixed_at = null;
      target.finding.updated_at = revertedAt;
      target.finding.decision_history.push({
        id: `fdec-${++this.decisionSeq}`,
        option: decisionOptionForFix(fix?.detail.origin),
        status_before: statusBefore,
        status_after: 'open',
        user_note: null,
        ...(fix?.detail.own_proposal_text ? { own_proposal_text: fix.detail.own_proposal_text } : {}),
        fix_id: fix?.detail.fix_id,
        approval_id: fix?.detail.approval_id ?? undefined,
        rescan_scan_id: fix?.detail.rescan_scan_id ?? undefined,
        outcome: 'reverted',
        is_bulk: false,
        decided_by: 'yerel kullanıcı',
        decided_at: revertedAt,
      });
      const updated: FindingsUpdatedEvent = { session_id: target.sessionId };
      this.emit(EVENTS.findingsUpdated, updated);
    }
    this.emit(EVENTS.fixUpdated, {
      fix_id: id,
      state: 'reverted',
      ...(fix.detail.rescan_outcome ? { rescan_outcome: fix.detail.rescan_outcome } : {}),
    } satisfies FixUpdatedEvent);
    // Round 10 (#20): reverting an update fix keeps the update (unverified) and restores the file.
    if (fix.updateId && fix.updateId !== null) {
      const record = this.packageUpdateRecord(fix.updateId);
      if (record && record.update.state !== 'reverted') {
        record.update.state = 'unverified';
        record.update.finished_at = record.update.finished_at ?? revertedAt;
        this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: record.update.inventory_id });
      }
    }
    return fix.detail;
  }

  /* ---------------- Round 4: user diff (#09) and reports (#10) --------------- */

  /**
   * Own-proposal rejections (deny / fix.reject / approvals.decide reject) are
   * recorded in `finding_decisions` (`option:'apply_own'`,
   * `outcome:'not_applicable'`, typed instruction) like the BE core does.
   * `ai_solve` rejections keep the #08 shape (no row).
   */
  private recordOwnProposalRejection(
    findingId: string | null,
    instruction: string | null,
    fixId: string | null,
    approvalId: string | null,
  ): void {
    if (findingId === null) return;
    const target = this.findFinding(findingId);
    if (!target) return;
    const now = this.nowIso();
    const status = target.finding.status;
    target.finding.decision_history.push({
      id: `fdec-${++this.decisionSeq}`,
      option: 'apply_own',
      status_before: status,
      status_after: status,
      user_note: null,
      ...(instruction ? { own_proposal_text: instruction } : {}),
      ...(fixId ? { fix_id: fixId } : {}),
      ...(approvalId ? { approval_id: approvalId } : {}),
      outcome: 'not_applicable',
      is_bulk: false,
      decided_by: 'yerel kullanıcı',
      decided_at: now,
    });
    this.emit(EVENTS.findingsUpdated, { session_id: target.sessionId } satisfies FindingsUpdatedEvent);
  }

  /**
   * BE `fix.getUserEditBase` (#09, QA-R4-01): complete, unmasked current text
   * of the finding's file for the no-AI editor. Read-only: no rows, no events.
   */
  private getUserEditBase(p: FixUserEditBaseParams): UserEditBase {
    this.requireConsent();
    const raw = p as unknown as Record<string, unknown>;
    if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) throw paramError('params');
    for (const key of Object.keys(raw)) {
      if (key !== 'finding_id') {
        throw mockError('INVALID_PARAMS', `unknown field: ${key}`, { field: key });
      }
    }
    const findingId = typeof p.finding_id === 'string' ? p.finding_id.trim() : '';
    if (!findingId) throw paramError('finding_id');
    const target = this.findFinding(findingId);
    if (!target) {
      throw mockError('FINDING_NOT_FOUND', `No finding with id ${findingId}`, {
        finding_id: findingId,
      });
    }
    const { finding } = target;
    if (!('file' in finding.location)) {
      throw mockError('FIX_NO_FILE_LOCATION', 'The finding has no file location to edit.', {
        finding_id: findingId,
      });
    }
    const filePath = finding.location.file;
    const content = this.currentFileContent(filePath);
    if (content === null) {
      throw mockError('FIX_FILE_UNREADABLE', `The file of finding ${findingId} cannot be read.`, {
        finding_id: findingId,
        file_path: filePath,
        reason: 'not_found',
      });
    }
    if (content.includes('\u0000')) {
      throw mockError('FIX_UNSUPPORTED_FILE', `The file of finding ${findingId} is binary.`, {
        finding_id: findingId,
        file_path: filePath,
        reason: 'binary',
      });
    }
    const byteLen = utf8Length(content);
    if (byteLen > 256 * 1024) {
      throw mockError('FIX_FILE_TOO_LARGE', `The file of finding ${findingId} exceeds 256 KiB.`, {
        finding_id: findingId,
        file_path: filePath,
        max_bytes: 256 * 1024,
      });
    }
    return {
      finding_id: findingId,
      file_path: filePath,
      content,
      sha256: mockSha256(content),
      byte_len: byteLen,
    };
  }

  /**
   * BE `fix.prepareUserDiff` (#09): no AI call; the user's own edited content
   * (the complete new file text) becomes a `user_edited` fix proposal, diffed
   * against the real mock workspace file (never the masked snippet). An
   * optional `instruction` (trimmed 1..=4000) is stored as `own_proposal_text`
   * and carried into the approval payload and decision history. The caller
   * still has to pass `fix.prepareApply` → E-20 → `approvals.decide` before
   * anything is written.
   */
  private prepareUserDiff(p: FixPrepareUserDiffParams): FixDetail {
    this.requireConsent();
    const raw = p as unknown as Record<string, unknown>;
    for (const key of Object.keys(raw)) {
      if (key !== 'finding_id' && key !== 'files' && key !== 'instruction') {
        throw mockError('INVALID_PARAMS', `unknown field: ${key}`, { field: key });
      }
    }
    const findingId = typeof p.finding_id === 'string' ? p.finding_id.trim() : '';
    if (!findingId) throw paramError('finding_id');
    let instruction: string | null = null;
    if (p.instruction !== undefined && p.instruction !== null) {
      if (typeof p.instruction !== 'string') {
        throw mockError('INVALID_PARAMS', 'instruction must be a string', { field: 'instruction' });
      }
      const trimmed = p.instruction.trim();
      if (trimmed === '' || Array.from(trimmed).length > 4000) {
        throw mockError('INVALID_PARAMS', 'instruction must be 1..=4000 characters', {
          field: 'instruction',
        });
      }
      instruction = trimmed;
    }
    const target = this.findFinding(findingId);
    if (!target) {
      throw mockError('FINDING_NOT_FOUND', `No finding with id ${findingId}`, {
        finding_id: findingId,
      });
    }
    const { finding, sessionId } = target;
    if (finding.status !== 'open') {
      throw mockError('FIX_NOT_APPLICABLE', 'The finding is not open; no user diff is prepared.', {
        finding_id: findingId,
        reason: 'finding_not_open',
      });
    }
    if (!('file' in finding.location)) {
      throw mockError('FIX_NOT_APPLICABLE', 'The finding has no editable file location.', {
        finding_id: findingId,
        reason: 'no_file',
      });
    }
    const files = Array.isArray(p.files) ? p.files : [];
    if (files.length !== 1) {
      throw mockError('INVALID_PARAMS', 'exactly one edited file is expected', { field: 'files' });
    }
    const input = files[0]!;
    const path = typeof input.path === 'string' ? input.path.trim() : '';
    const allowedPath = finding.location.file;
    const fileParamError = (reason: string, message: string) =>
      mockError('INVALID_PARAMS', message, { field: 'files', index: 0, reason, path });
    if (
      path === '' ||
      path.includes('\\') ||
      path.startsWith('/') ||
      /^[A-Za-z]:/.test(path) ||
      path.split('/').some((segment) => segment === '..' || segment === '.' || segment === '.git')
    ) {
      throw fileParamError('invalid_path', 'path must be a workspace-relative path');
    }
    if (typeof input === 'object' && input !== null) {
      for (const key of Object.keys(input as Record<string, unknown>)) {
        if (key !== 'path' && key !== 'content_after') {
          throw mockError('INVALID_PARAMS', `unknown field: ${key}`, { field: 'files' });
        }
      }
    }
    if (path !== allowedPath) {
      throw fileParamError(
        'path_not_allowed',
        `only the finding's file (${allowedPath}) can be edited`,
      );
    }
    const contentAfter = typeof input.content_after === 'string' ? input.content_after : null;
    if (contentAfter === null) throw paramError('content_after');
    if (contentAfter.length > 1024 * 1024) {
      throw fileParamError('too_large', 'content_after exceeds the 1 MiB edit limit');
    }
    if (contentAfter.includes('\u0000')) {
      throw fileParamError('not_text', 'content_after is binary');
    }
    const before = this.currentFileContent(allowedPath);
    if (before === null) {
      throw fileParamError('not_found', `file ${allowedPath} is not editable`);
    }
    if (contentAfter === before) {
      throw fileParamError(
        'no_change',
        `new content of ${allowedPath} does not differ from the current file`,
      );
    }
    if (before === '') {
      throw fileParamError(
        'empty_file',
        `file ${allowedPath} is empty and cannot be edited as a whole-file replacement`,
      );
    }
    const guard = classifyUserEditGuard(allowedPath, before, contentAfter);
    if (guard.blocked) {
      throw mockError('FIX_GUARD_BLOCKED', `The test guard blocked the edit (${guard.guardResult}).`, {
        finding_id: findingId,
        path: allowedPath,
        guard_result: guard.guardResult,
        reason: guard.guardResult,
      });
    }
    const diff = lineDiff(before, contentAfter);
    const now = this.nowIso();
    const fixId = `fix-${++this.fixSeq}`;
    const detail: FixDetail = {
      fix_id: fixId,
      session_id: sessionId,
      finding_id: findingId,
      ai_call_id: null,
      approval_id: null,
      origin: 'user_edited',
      state: 'proposed',
      summary: `Kullanıcı düzenlemesi: ${allowedPath}`,
      files: [
        {
          path: allowedPath,
          change_type: 'modify',
          added: diff.added,
          removed: diff.removed,
          is_test_file: guard.touchesTests,
          diff: diff.diff,
        },
      ],
      summary_added: diff.added,
      summary_removed: diff.removed,
      guard_result: guard.guardResult,
      touches_tests: guard.touchesTests,
      test_expectation_changed: false,
      base_manifest: [{ path: allowedPath, sha256: mockSha256(before) }],
      snapshot_id: null,
      rescan_scan_id: null,
      rescan_outcome: null,
      created_at: now,
      applied_at: null,
      reverted_at: null,
      invalidated_reason: null,
      own_proposal_text: instruction,
      root_cause: null,
      test_result_id: null,
      rerun_run_id: null,
      rerun_outcome: null,
      rerun_note: null,
    };
    this.fixes.push({
      detail,
      findingId,
      sessionId,
      filePath: allowedPath,
      fileBefore: before,
      fileAfter: contentAfter,
    });
    this.emit(EVENTS.fixUpdated, {
      fix_id: fixId,
      state: 'proposed',
    } satisfies FixUpdatedEvent);
    return detail;
  }

  private reportsPreview(p: ReportsPreviewParams): ReportPreviewResult {
    this.requireConsent();
    const sessionId = typeof p.session_id === 'string' ? p.session_id.trim() : '';
    if (sessionId === '' || !this.sessions.has(sessionId)) {
      throw mockError('SESSION_NOT_FOUND', `No session with id ${sessionId}`, {
        session_id: sessionId,
      });
    }
    const formats: ReportFormatStatus[] = REPORT_FORMATS.map((option) => {
      const support = this.reportFormatSupport[option.id];
      return {
        format: option.id,
        supported: support.supported,
        ...(support.reasonCode ? { reason_code: support.reasonCode } : {}),
      };
    });
    return { content: this.buildReportContent(sessionId), formats };
  }

  private reportsExport(p: ReportsExportParams): ReportExportResult {
    this.requireConsent();
    const sessionId = typeof p.session_id === 'string' ? p.session_id.trim() : '';
    if (sessionId === '' || !this.sessions.has(sessionId)) {
      throw mockError('SESSION_NOT_FOUND', `No session with id ${sessionId}`, {
        session_id: sessionId,
      });
    }
    const format = p.format;
    if (format !== 'pdf' && format !== 'html' && format !== 'markdown') {
      throw mockError('INVALID_PARAMS', 'format must be pdf, html or markdown', { field: 'format' });
    }
    const support = this.reportFormatSupport[format];
    if (!support.supported) {
      throw mockError('REPORT_FORMAT_UNSUPPORTED', `Report format ${format} is not supported.`, {
        format,
        supported_formats: REPORT_FORMATS.filter((o) => this.reportFormatSupport[o.id].supported).map(
          (o) => o.id,
        ),
        reason: support.reasonCode,
      });
    }
    const targetPath = typeof p.target_path === 'string' ? p.target_path.trim() : '';
    const fileName = fileNameFromPath(targetPath);
    if (
      targetPath === '' ||
      !/^([A-Za-z]:[\\/]|\/)/.test(targetPath) ||
      /[\\/]$/.test(targetPath) ||
      fileName === '' ||
      fileName === '.' ||
      fileName === '..' ||
      /[<>:"|?*]/.test(fileName) ||
      !/\.[A-Za-z0-9]+$/.test(fileName)
    ) {
      throw mockError('REPORT_TARGET_INVALID', 'target_path must be an absolute file path.', {
        target_path: targetPath,
      });
    }
    const key = targetPath.toLowerCase().replace(/\//g, '\\');
    if (this.reportFiles.has(key) && p.overwrite !== true) {
      throw mockError('REPORT_TARGET_EXISTS', 'The target file already exists.', {
        target_path: targetPath,
        file_name: fileName,
      });
    }
    const content = this.buildReportContent(sessionId);
    const rendered = renderMockReport(content, format);
    const bytes = utf8Length(rendered);
    this.reportFiles.set(key, rendered);
    const result: ReportExportResult = {
      report_id: `report-${++this.reportSeq}`,
      session_id: sessionId,
      format,
      file_name: fileName,
      target_path: targetPath,
      bytes,
      sha256: mockSha256(rendered),
      created_at: this.nowIso(),
    };
    this.reportExports.push(result);
    return result;
  }

  /** Builds the single report content model (`ReportContent`) from the session state. */
  private buildReportContent(sessionId: string): ReportContent {
    const findings = this.sessions.get(sessionId) ?? [];
    const sessionScans = this.scans.filter((scan) => scan.session_id === sessionId);
    const orderedAsc = [...sessionScans].sort((a, b) => (a.started_at < b.started_at ? -1 : 1));
    const primaryScan =
      sessionScans.find((scan) => scan.status === 'completed') ?? sessionScans[0] ?? null;
    const workspace =
      this.workspaces.find((w) => w.id === primaryScan?.workspace_id) ??
      this.activeWorkspace() ??
      null;
    const workspaceName = workspace?.name ?? 'Proje';
    const startedAt = orderedAsc[0]?.started_at ?? this.nowIso();
    const sessionTitle = `${workspaceName} — ${formatDateTime(startedAt)}`;
    const sessionFixes = this.fixes.filter((fix) => fix.sessionId === sessionId);
    const rescanScans = orderedAsc.filter((scan) => scan.kind === 'rescan');

    let decisionsTotal = 0;
    for (const finding of findings) decisionsTotal += finding.decision_history.length;
    const appliedChanges = sessionFixes.filter(
      (fix) => fix.detail.state === 'applied' || fix.detail.state === 'reverted',
    ).length;
    let rescansVerified = 0;
    let rescansStillOpen = 0;
    let rescansUnverified = 0;
    for (const fix of sessionFixes) {
      if (fix.detail.rescan_outcome === 'verified') rescansVerified += 1;
      else if (fix.detail.rescan_outcome === 'still_open') rescansStillOpen += 1;
      else if (fix.detail.rescan_outcome === 'unverified') rescansUnverified += 1;
    }

    const sections: ReportSection[] = [];
    const included: string[] = [];
    const omitted: string[] = [];
    const push = (section: ReportSection | null, key: string): void => {
      if (section) {
        sections.push(section);
        included.push(key);
      } else {
        omitted.push(key);
      }
    };

    // 1) summary (always present for an existing session)
    const statusLine = FINDING_STATUS_ORDER.map(
      (status) => `${FINDING_STATUS_LABELS[status]}: ${countStatus(findings, status)}`,
    ).join(' • ');
    push(
      {
        key: 'summary',
        title: 'Özet',
        items: [
          {
            title: 'Oturum özeti',
            fields: [
              field('Oturum', sessionTitle),
              field('Çalışma alanı', workspaceName),
              field('Bulgu sayısı', String(findings.length)),
              field('Durum dağılımı', statusLine),
              field('Karar sayısı', String(decisionsTotal)),
              field('Uygulanan değişiklik', String(appliedChanges)),
              field(
                'Doğrulama sonuçları',
                `${rescansVerified} doğrulandı, ${rescansStillOpen} hâlâ açık, ${rescansUnverified} doğrulanmadı`,
              ),
            ],
          },
        ],
        tables: [],
        groups: [],
      },
      'summary',
    );

    // 2) kb_versions (from the scan snapshot; session exists only through scans)
    push(
      primaryScan
        ? {
            key: 'kb_versions',
            title: 'Bilgi tabanı ve kural sürümleri',
            items: [
              {
                title: 'Tarama sürümleri',
                fields: [
                  field('Bilgi tabanı sürümü', primaryScan.kb_snapshot_version),
                  field('Kural paketleri', packLine(primaryScan.rule_pack_versions)),
                  field('Tarama', formatDateTime(primaryScan.started_at)),
                ],
              },
            ],
            tables: [],
            groups: [],
          }
        : null,
      'kb_versions',
    );

    // 3) findings_decisions (architecture §14.1: family groups + family/Kararlar tables)
    if (findings.length > 0) {
      const buckets = new Map<string, { family: FindingFamily; members: FindingDetail[] }>();
      for (const finding of findings) {
        const family = findingFamily(finding);
        const bucket = buckets.get(family.key);
        if (bucket) bucket.members.push(finding);
        else buckets.set(family.key, { family, members: [finding] });
      }
      const findingGroups: ReportGroup[] = [...buckets.values()].map(({ family, members }) => {
        const sorted = [...members].sort(compareFindings);
        const highest = mockHighestSeverity(sorted);
        return {
          key: family.key,
          title: family.title,
          count: sorted.length,
          ...(highest ? { highest_severity: highest } : {}),
          severity_counts: mockSeverityCounts(sorted),
          status_counts: mockStatusCounts(sorted),
          items: [],
          tables: [
            {
              title: `Bulgular — ${family.title}`,
              columns: ['Önem', 'Durum', 'Bulgu', 'Konum', 'Kural', 'Kanıt (maskeli)'],
              rows: sorted.map((finding) => [
                SEVERITY_LABELS[finding.severity],
                FINDING_STATUS_LABELS[finding.status],
                finding.title,
                formatFindingLocation(finding.location, 'full'),
                finding.rule_id ?? '—',
                finding.snippet_masked ?? '—',
              ]),
            },
          ],
        };
      });
      mockSortGroups(findingGroups);
      const familyRows = findingGroups.map((group) => {
        const members = findings.filter((finding) => findingFamily(finding).key === group.key);
        const cwes = [...new Set(members.map((finding) => finding.cwe_id).filter((c): c is string => !!c))];
        return [
          group.title,
          cwes.length > 0 ? cwes.join(', ') : '—',
          String(group.count),
          String(group.severity_counts.critical),
          String(group.severity_counts.high),
          String(group.severity_counts.medium),
          String(group.severity_counts.low),
          String(group.severity_counts.info),
          String(group.severity_counts.unknown),
          group.highest_severity ? SEVERITY_LABELS[group.highest_severity] : '—',
          mockStatusLine(group.status_counts),
        ];
      });
      const decisionRows: string[][] = [];
      for (const finding of findings) {
        const family = findingFamily(finding);
        for (const decision of finding.decision_history) {
          decisionRows.push([finding.title, family.title, reportDecisionLine(decision)]);
        }
      }
      push(
        {
          key: 'findings_decisions',
          title: 'Bulgular ve kararlar',
          items: [],
          tables: [
            {
              title: 'Bulgu aileleri özeti',
              columns: [
                'Aile',
                'CWE',
                'Bulgu',
                'Kritik',
                'Yüksek',
                'Orta',
                'Düşük',
                'Bilgi',
                'Bilinmiyor',
                'En yüksek',
                'Durum',
              ],
              rows: familyRows,
            },
            { title: 'Kararlar', columns: ['Bulgu', 'Aile', 'Karar'], rows: decisionRows },
          ],
          groups: findingGroups,
        },
        'findings_decisions',
      );
    } else {
      push(null, 'findings_decisions');
    }

    // 4) approvals_changes (fixes with approval state, files and diff)
    push(
      sessionFixes.length > 0
        ? {
            key: 'approvals_changes',
            title: 'Onaylar ve değişiklikler',
            items: sessionFixes.map((fix) => {
              const d = fix.detail;
              const fields: ReportField[] = [
                field('Durum', FIX_STATE_LABELS[d.state as keyof typeof FIX_STATE_LABELS] ?? d.state),
                field('Kaynak', fixOriginLabel(d.origin)),
                field(
                  'Dosyalar',
                  d.files.map((f) => `${f.path} (+${f.added} −${f.removed})`).join(', '),
                ),
              ];
              if (d.own_proposal_text) fields.push(field('Talimat', d.own_proposal_text));
              const approval = this.approvals.find((a) => a.subject_id === d.fix_id);
              if (approval) fields.push(field('Onay', approvalStatusLabel(approval.status)));
              return {
                title: `Düzeltme: ${d.summary}`,
                fields,
                body: d.files.map((f) => f.diff).join('\n\n'),
              };
            }),
            tables: [],
            groups: [],
          }
        : null,
      'approvals_changes',
    );

    // 5) rescans (automatic verification scans)
    push(
      rescanScans.length > 0
        ? {
            key: 'rescans',
            title: 'Yeniden tarama doğrulamaları',
            items: rescanScans.map((scan) => {
              const fix = this.fixes.find((f) => f.detail.rescan_scan_id === scan.scan_id);
              const outcome = fix?.detail.rescan_outcome ?? null;
              return {
                title: `Yeniden tarama: ${formatDateTime(scan.started_at)}`,
                fields: [
                  field('Tarih', formatDateTime(scan.finished_at ?? scan.started_at)),
                  field(
                    'Sonuç',
                    outcome
                      ? fixationOutcomeLabel(outcome as 'verified' | 'still_open' | 'unverified')
                      : rescanStatusLabel(scan.status),
                  ),
                  field('Tarama durumu', rescanStatusLabel(scan.status)),
                ],
              };
            }),
            tables: [],
            groups: [],
          }
        : null,
      'rescans',
    );

    // 6) active_test (#11/#12): written authorization, budget/stop record, evidence + repro steps
    const sessionActiveRuns = this.activeRuns
      .filter((record) => record.sessionId === sessionId)
      .sort((a, b) => (a.run.started_at < b.run.started_at ? -1 : 1));
    if (sessionActiveRuns.length > 0) {
      const activeItems: ReportItem[] = [];
      const activeRows: string[][] = [];
      const activeBuckets = new Map<
        string,
        { family: FindingFamily; findings: ActiveRunFinding[]; items: ReportItem[] }
      >();
      for (const record of sessionActiveRuns) {
        const run = record.run;
        const auth = record.authorization;
        activeItems.push({
          title: `Aktif test: ${formatDateTime(run.started_at)}`,
          fields: [
            field('Yazılı yetki onayı', `${auth.accepted_by} • ${formatDateTime(auth.accepted_at)}`),
            field(
              'Kapsam',
              auth.targets
                .map((target) => `${target.origin} (${target.path_prefix || '/'})`)
                .join(', '),
            ),
            field('Kontrol sınıfları', run.check_classes.map((cls) => activeCheckClassLabel(cls)).join(', ')),
            field('Bütçe kullanımı', `${run.requests_sent}/${run.budget_requests}`),
            field('Durdurma durumu', activeStopReasonLabel(run.stop_reason, run.status)),
          ],
        });
        activeRows.push([
          formatDateTime(run.started_at),
          auth.accepted_by,
          run.check_classes.map((cls) => activeCheckClassLabel(cls)).join(', '),
          `${run.requests_sent}/${run.budget_requests}`,
          activeStopReasonLabel(run.stop_reason, run.status),
        ]);
        for (const finding of record.findings) {
          const family = activeCheckClassFamily(finding.evidence.check_class);
          const bucket = activeBuckets.get(family.key);
          const evidenceItem: ReportItem = {
            title: `Kanıt: ${finding.title}`,
            fields: [
              field('Önem', SEVERITY_LABELS[finding.severity]),
              field('Durum', FINDING_STATUS_LABELS[finding.status]),
              field('Adres', finding.url),
              field('Kontrol', activeCheckClassLabel(finding.evidence.check_class)),
              field('İstek özeti', finding.evidence.request_summary),
              field('Yanıt özeti', finding.evidence.response_summary),
              field('Yeniden üretim adımları', finding.evidence.reproduction_steps.join(' ')),
            ],
          };
          if (bucket) {
            bucket.findings.push(finding);
            bucket.items.push(evidenceItem);
          } else {
            activeBuckets.set(family.key, {
              family,
              findings: [finding],
              items: [evidenceItem],
            });
          }
        }
      }
      const activeGroups: ReportGroup[] = [...activeBuckets.values()].map(({ family, findings, items }) => {
        const highest = mockHighestSeverity(findings);
        return {
          key: family.key,
          title: family.title,
          count: findings.length,
          ...(highest ? { highest_severity: highest } : {}),
          severity_counts: mockSeverityCounts(findings),
          status_counts: mockStatusCounts(findings),
          items,
          tables: [],
        };
      });
      mockSortGroups(activeGroups);
      push(
        {
          key: 'active_test',
          title: 'Aktif test',
          items: activeItems,
          tables: [
            {
              title: 'Aktif test çalıştırmaları',
              columns: ['Tarih', 'Kabul eden', 'Kontrol sınıfları', 'Bütçe', 'Durdurma durumu'],
              rows: activeRows,
            },
          ],
          groups: activeGroups,
        },
        'active_test',
      );
    } else {
      push(null, 'active_test');
    }

    // 7) test_results (#13/#15): run counts, failed tests and the skipped note.
    const sessionTestRuns = this.testRuns
      .filter((record) => record.sessionId === sessionId)
      .sort((a, b) => {
        if (a.run.started_at !== b.run.started_at) return a.run.started_at < b.run.started_at ? -1 : 1;
        return a.run.id < b.run.id ? -1 : 1;
      });
    const sessionGenerated = this.generatedTests.filter(
      (item) => item.sessionId === sessionId && item.state === 'approved_written',
    );
    const sessionTestFixes = sessionFixes.filter((fix) => fix.detail.origin === 'ai_test_fix');
    const testSectionItems: ReportItem[] = [];
    for (const record of sessionTestRuns) {
      const run = record.run;
      const fields: ReportField[] = [
        field('Çerçeve', TEST_FRAMEWORK_LONG[run.framework]),
        field('Durum', testRunStatusLabel(run.status)),
        field('Sonuçlar', testSummaryLine(run.totals_passed, run.totals_failed, run.totals_skipped)),
      ];
      if (run.totals_skipped > 0) fields.push(field('Not', TESTS_SUMMARY_NOTE));
      if (run.error_message) fields.push(field('Açıklama', run.error_message));
      testSectionItems.push({
        title: `Test çalıştırması: ${TEST_FRAMEWORK_LONG[run.framework]} — ${formatDateTime(run.started_at)}`,
        fields,
      });
      for (const item of this.sortedTestResults(record)) {
        if (item.status !== 'failed') continue;
        const failureFields: ReportField[] = [field('Hata mesajı', item.failure_message ?? '—')];
        if (item.location_file) {
          failureFields.push(
            field(
              'Konum',
              item.location_line !== null && item.location_line !== undefined
                ? `${item.location_file}:${item.location_line}`
                : item.location_file,
            ),
          );
        }
        // #17: e2e failures carry the remaining steps and the screenshot reference.
        if (item.remaining_steps && item.remaining_steps.length > 0) {
          failureFields.push(field('Kalan adımlar', item.remaining_steps.join(' ')));
        }
        if (item.screenshot_path) {
          failureFields.push(field('Ekran görüntüsü', item.screenshot_path));
        }
        testSectionItems.push({ title: `Başarısız test: ${item.name}`, fields: failureFields });
      }
    }
    // #14: generated test files that were written, with their auto-run totals.
    for (const generated of sessionGenerated) {
      const run = generated.runId
        ? (this.testRuns.find((record) => record.run.id === generated.runId)?.run ?? null)
        : null;
      const runText = run
        ? `${testRunStatusLabel(run.status)} (geçti ${run.totals_passed}, kaldı ${run.totals_failed}, atlandı ${run.totals_skipped}, toplam ${run.totals_total})`
        : '—';
      const e2e = generated.target === 'angular_e2e';
      const generatedFields: ReportField[] = [
        field('Üretim', generated.id),
        field('Hedef', e2e ? 'Angular e2e (Playwright)' : '.NET/C#'),
        field(
          'Dosyalar',
          generated.files
            .map((file) => `${file.path} (${file.is_new ? 'yeni' : 'değişecek'})`)
            .join(', '),
        ),
      ];
      if (e2e) {
        if (generated.selection.base_url) {
          generatedFields.push(field('Başlangıç adresi', generated.selection.base_url));
        }
        const flows = generated.selection.flows ?? [];
        if (flows.length > 0) {
          generatedFields.push(
            field('Akışlar', flows.map((flow) => `${flow.name} — ${flow.description}`).join(' | ')),
          );
        }
      }
      generatedFields.push(
        field('Koşu', generated.runId ?? '—'),
        field('Sonuç', runText),
        field('Beklenti değişikliği', generated.testExpectationChanged ? 'var' : 'yok'),
        field('Yazılma', generated.writtenAt ? formatDateTime(generated.writtenAt) : '—'),
      );
      testSectionItems.push({
        title: `Üretilen test dosyaları: ${generated.id}`,
        fields: generatedFields,
      });
    }
    // #16: failed-test fixes (root cause, rerun outcome, expectation change, revert).
    for (const fix of sessionTestFixes) {
      const detail = fix.detail;
      const located = detail.test_result_id ? this.findTestResult(detail.test_result_id) : null;
      const testName = located?.result.name ?? detail.summary;
      const resultText = testFixResultText(detail);
      const approval = this.approvals.find((a) => a.subject_id === detail.fix_id);
      const rerunText = detail.rerun_run_id
        ? `${detail.rerun_run_id}${detail.rerun_outcome ? ` (${testRerunOutcomeLabel(detail.rerun_outcome)})` : ''}`
        : '—';
      const fields: ReportField[] = [
        field('Test', testName),
        field('Kaynak', 'AI test düzeltmesi'),
        field('Durum', FIX_STATE_LABELS[detail.state as keyof typeof FIX_STATE_LABELS] ?? detail.state),
        field('Sonuç', resultText),
        field('Kök neden', detail.root_cause ?? '—'),
        field('Özet', detail.summary ?? '—'),
        field(
          'Dosyalar',
          detail.files
            .map(
              (file) =>
                `${file.path} (+${file.added} / -${file.removed})${file.is_test_file ? ' (test dosyası)' : ''}`,
            )
            .join(', ') || '—',
        ),
        field('Guard', detail.guard_result),
        field('Test beklentisi değişikliği', detail.test_expectation_changed ? 'var' : 'yok'),
        field('Yeniden çalıştırma', rerunText),
        field('Yeniden çalıştırma sonucu', testRerunOutcomeLabel(detail.rerun_outcome)),
      ];
      if (detail.rerun_note) fields.push(field('Not', detail.rerun_note));
      fields.push(
        field(
          'Onay',
          approval ? `${approvalStatusLabel(approval.status)} (${approval.approval_id})` : '—',
        ),
        field('Geri dönüş noktası', detail.snapshot_id ?? '—'),
        field('Oluşturma', formatDateTime(detail.created_at)),
        field('Uygulanma', detail.applied_at ? formatDateTime(detail.applied_at) : '—'),
        field('Geri alma', detail.reverted_at ? formatDateTime(detail.reverted_at) : '—'),
      );
      const body = detail.files
        .map((file) => `Dosya: ${file.path}\n${file.diff.trimEnd()}`)
        .join('\n\n');
      testSectionItems.push({
        title: `Test düzeltmesi ${detail.fix_id} — ${resultText}`,
        fields,
        ...(body ? { body } : {}),
      });
      if (detail.test_expectation_changed && (detail.state === 'applied' || detail.state === 'reverted')) {
        const expectationFiles =
          detail.files.filter((file) => file.is_test_file).map((file) => file.path).join(', ') || '—';
        testSectionItems.push({
          title: `Test beklentisi değişikliği: ${expectationFiles}`,
          fields: [
            field('Kaynak', 'AI test düzeltmesi'),
            field('Düzeltme', detail.fix_id),
            field('Test', testName),
            field('Dosyalar', expectationFiles),
            field(
              'Durum',
              detail.state === 'reverted'
                ? 'kullanıcı onayıyla uygulandı (geri alındı)'
                : 'kullanıcı onayıyla uygulandı',
            ),
          ],
        });
      }
      if (detail.state === 'reverted') {
        testSectionItems.push({
          title: `Geri alma — ${detail.fix_id}`,
          fields: [
            field('Kaynak', 'AI test düzeltmesi'),
            field('Düzeltme', detail.fix_id),
            field('Test', testName),
            field('Geri alma zamanı', detail.reverted_at ? formatDateTime(detail.reverted_at) : '—'),
            field(
              'Not',
              'Dosyalar önceki haline döndürüldü; test beklentisi değişikliği kaydı korunur.',
            ),
          ],
        });
      }
    }
    // #14: expectation changes of written generated tests are separate items.
    for (const generated of sessionGenerated) {
      if (!generated.testExpectationChanged) continue;
      const expectationFiles =
        generated.expectationChangeFiles.length > 0
          ? generated.expectationChangeFiles.join(', ')
          : '—';
      testSectionItems.push({
        title: `Test beklentisi değişikliği: ${expectationFiles}`,
        fields: [
          field('Kaynak', 'Üretilen testler'),
          field('Üretim', generated.id),
          field('Dosyalar', expectationFiles),
          field('Durum', 'kullanıcı onayıyla uygulandı'),
        ],
      });
    }
    push(
      testSectionItems.length > 0
        ? {
            key: 'test_results',
            title: 'Test sonuçları',
            items: testSectionItems,
            tables: [],
            groups: [],
          }
        : null,
      'test_results',
    );

    // 8) package_updates (#19/#20): package updates, verification results, AI fixes, reverts.
    const sessionUpdates = this.packageUpdateRecords
      .filter((record) => record.sessionId === sessionId && record.update.state !== 'proposed')
      .sort((a, b) => (a.update.created_at < b.update.created_at ? -1 : 1));
    const packageItems: ReportItem[] = [];
    for (const record of sessionUpdates) {
      const u = record.update;
      const fix = u.fix_id ? (this.fixes.find((f) => f.detail.fix_id === u.fix_id) ?? null) : null;
      const view = toPackageUpdateView(clone(u));
      const fixView = fix
        ? toFixProposalView(clone({ ...fix.detail, update_id: fix.updateId ?? null }))
        : null;
      const copy = view ? packageResultCopy(view, fixView) : null;
      const approval = this.approvals.find((a) => a.approval_id === record.approvalId);
      const ts = u.test_summary ?? null;
      const outcomeHeadline = copy ? copy.headline : u.state;
      const fields: ReportField[] = [
        field(
          'Paketler',
          u.items
            .map((item) =>
              formatUpdateItemChange({
                package: item.package,
                fromVersion: item.from_version ?? null,
                toVersion: item.to_version,
                updateType: item.update_type,
              }),
            )
            .join(', '),
        ),
        field(
          'Tür',
          u.has_major
            ? 'major'
            : [...new Set(u.items.map((item) => item.update_type))].join(', ') || '—',
        ),
        field('Dosyalar', u.files.map((file) => file.path).join(', ') || '—'),
        field('Derleme', u.build_ok === true ? 'başarılı' : u.build_ok === false ? 'başarısız' : '—'),
        field(
          'Test sonuçları',
          ts
            ? `${formatTestSummary(ts)}${ts.skipped > 0 ? ` — ${TESTS_SUMMARY_NOTE}` : ''}`
            : '—',
        ),
        field('Sonuç', outcomeHeadline),
      ];
      if (copy && copy.message && copy.message !== outcomeHeadline) {
        fields.push(field('Açıklama', copy.message));
      }
      if (u.error_message) fields.push(field('Hata', u.error_message));
      if (u.guidance) fields.push(field('Yönlendirme', u.guidance));
      if (approval) {
        fields.push(field('Onay', `${approvalStatusLabel(approval.status)} (${approval.approval_id})`));
      }
      if (u.started_at) fields.push(field('Başlama', formatDateTime(u.started_at)));
      if (u.finished_at) fields.push(field('Bitiş', formatDateTime(u.finished_at)));
      if (u.reverted_at) fields.push(field('Geri alma', formatDateTime(u.reverted_at)));
      packageItems.push({
        title: `Paket güncellemesi: ${u.id} — ${outcomeHeadline}`,
        fields,
        ...(u.diff ? { body: u.diff } : {}),
      });

      if (fix) {
        const f = fix.detail;
        const outText =
          f.state === 'reverted'
            ? 'geri alındı'
            : f.rescan_outcome === 'verified'
              ? 'düzeltildi ve doğrulandı'
              : f.rescan_outcome === 'still_open'
                ? 'hâlâ başarısız'
                : f.rescan_outcome === 'unverified'
                  ? 'yeniden çalıştırma tamamlanamadı'
                  : 'öneri';
        const fixFields: ReportField[] = [
          field('Güncelleme', u.id),
          field('Kaynak', 'AI güncelleme düzeltmesi'),
          field('Durum', FIX_STATE_LABELS[f.state as keyof typeof FIX_STATE_LABELS] ?? f.state),
          field('Sonuç', outText),
          field('Kök neden', f.root_cause ?? '—'),
          field('Özet', f.summary ?? '—'),
          field(
            'Dosyalar',
            f.files
              .map(
                (file) =>
                  `${file.path} (+${file.added} / -${file.removed})${file.is_test_file ? ' (test dosyası)' : ''}`,
              )
              .join(', ') || '—',
          ),
          field('Guard', f.guard_result),
          field('Test beklentisi değişikliği', f.test_expectation_changed ? 'var' : 'yok'),
          field(
            'Yeniden koşu sonucu',
            f.rescan_outcome === 'verified'
              ? 'doğrulandı'
              : f.rescan_outcome === 'still_open'
                ? 'hâlâ başarısız'
                : f.rescan_outcome === 'unverified'
                  ? 'doğrulanamadı'
                  : '—',
          ),
          field(
            'Onay',
            approval ? `${approvalStatusLabel(approval.status)} (${approval.approval_id})` : '—',
          ),
          field('Oluşturma', formatDateTime(f.created_at)),
          field('Uygulanma', f.applied_at ? formatDateTime(f.applied_at) : '—'),
          field('Geri alma', f.reverted_at ? formatDateTime(f.reverted_at) : '—'),
        ];
        if (f.rerun_note) fixFields.push(field('Not', f.rerun_note));
        const fixBody = f.files
          .map((file) => `Dosya: ${file.path}\n${file.diff.trimEnd()}`)
          .join('\n\n');
        packageItems.push({
          title: `Güncelleme düzeltmesi: ${f.fix_id} — ${outText}`,
          fields: fixFields,
          ...(fixBody ? { body: fixBody } : {}),
        });
        if (f.test_expectation_changed && (f.state === 'applied' || f.state === 'reverted')) {
          const expectationFiles =
            f.files
              .filter((file) => file.is_test_file)
              .map((file) => file.path)
              .join(', ') || '—';
          packageItems.push({
            title: `Test beklentisi değişikliği: ${expectationFiles}`,
            fields: [
              field('Kaynak', 'Güncelleme düzeltmesi'),
              field('Düzeltme', f.fix_id),
              field('Güncelleme', u.id),
              field('Dosyalar', expectationFiles),
              field(
                'Durum',
                f.state === 'reverted'
                  ? 'kullanıcı onayıyla uygulandı (geri alındı)'
                  : 'kullanıcı onayıyla uygulandı',
              ),
            ],
          });
        }
        if (f.state === 'reverted') {
          packageItems.push({
            title: `Geri alma — ${f.fix_id}`,
            fields: [
              field('Kaynak', 'Güncelleme düzeltmesi'),
              field('Düzeltme', f.fix_id),
              field('Güncelleme', u.id),
              field('Geri alma zamanı', f.reverted_at ? formatDateTime(f.reverted_at) : '—'),
              field('Not', 'Dosyalar önceki haline döndürüldü; güncelleme duruyor.'),
            ],
          });
        }
      }
      if (u.state === 'reverted') {
        packageItems.push({
          title: `Geri alma — ${u.id}`,
          fields: [
            field('Kaynak', 'Paket güncellemesi'),
            field('Güncelleme', u.id),
            field('Geri alma zamanı', u.reverted_at ? formatDateTime(u.reverted_at) : '—'),
            field('Not', 'Dosyalar ve paketler güncelleme öncesi durumuna döndürüldü.'),
          ],
        });
      }
    }
    push(
      packageItems.length > 0
        ? {
            key: 'package_updates',
            title: 'Paket güncellemeleri',
            items: packageItems,
            tables: [],
            groups: [],
          }
        : null,
      'package_updates',
    );

    // 9) git_ci (#21/#22/#23): mirrors crates/report `git_ci_section` (tables + items).
    const sessionActions = this.gitActions
      .filter((record) => record.sessionId === sessionId)
      .sort((a, b) => (a.action.started_at < b.action.started_at ? -1 : 1));
    const sessionPrs = this.prRecords
      .filter((record) => record.sessionId === sessionId)
      .map((record) => record.pr)
      .sort((a, b) => a.number - b.number);
    const sessionPlans = this.autoPlans.filter((record) => record.sessionId === sessionId);
    const gitItems: ReportItem[] = [];
    const gitTables: ReportTable[] = [];
    const actionErrorText = (action: GitAction): string => {
      if (action.error_code && action.error_message) return `${action.error_code}: ${action.error_message}`;
      return action.error_code ?? action.error_message ?? '-';
    };
    if (sessionActions.length > 0) {
      gitTables.push({
        title: 'Git eylemleri',
        columns: ['Eylem', 'Sonuç', 'Dal', 'Uzak depo', 'Commit', 'PR', 'Çıktı özeti', 'Hata'],
        rows: sessionActions.map((record) => {
          const action = record.action;
          return [
            gitActionKindLabel(action.kind),
            gitActionStatusLabel(action.status),
            action.branch ?? '-',
            action.remote ?? '-',
            action.commit_sha ?? '-',
            reportGitPrRef(action.pr_number, action.pr_url),
            action.output_summary ?? '-',
            actionErrorText(action),
          ];
        }),
      });
      for (const record of sessionActions) {
        const action = record.action;
        gitItems.push({
          title: `Git eylemi - ${gitActionKindLabel(action.kind)} (${gitActionStatusLabel(action.status)})`,
          fields: [
            field('Eylem', `${gitActionKindLabel(action.kind)} (${action.kind})`),
            field('Sonuç', gitActionStatusLabel(action.status)),
            field('Dal', action.branch ?? '-'),
            field('Uzak depo', action.remote ?? '-'),
            field('Dosyalar', action.files && action.files.length > 0 ? action.files.join(', ') : '-'),
            field('Commit', action.commit_sha ?? '-'),
            field('PR', reportGitPrRef(action.pr_number, action.pr_url)),
            field('Çıktı özeti', action.output_summary ?? '-'),
            field('Hata', actionErrorText(action)),
            field('Başlangıç', action.started_at),
            field('Bitiş', action.finished_at ?? '-'),
          ],
        });
      }
    }
    if (sessionPrs.length > 0) {
      const failedStepText = (pr: PullRequestRecord): string => {
        const summary = pr.last_ci_summary ?? null;
        if (!summary || summary.overall !== 'failed') return '-';
        const name = summary.failed_step_name ?? '-';
        if (summary.failed_step_url && summary.failed_step_summary) {
          return `${name} (${summary.failed_step_url}) - ${summary.failed_step_summary}`;
        }
        if (summary.failed_step_url) return `${name} (${summary.failed_step_url})`;
        if (summary.failed_step_summary) return `${name} - ${summary.failed_step_summary}`;
        return name;
      };
      gitTables.push({
        title: 'Pull request ve CI',
        columns: [
          'PR',
          'Başlık',
          'Dallar',
          'Durum',
          'Son CI durumu',
          'Son kontrol',
          'Başarısız adım',
          'Bağlantı',
        ],
        rows: sessionPrs.map((pr) => [
          `#${pr.number}`,
          pr.title,
          `${pr.head_branch} -> ${pr.base_branch}`,
          reportPrStateLabel(pr.state),
          reportCiStatusLabel(pr.last_ci_status),
          pr.last_ci_checked_at ?? '-',
          failedStepText(pr),
          pr.url,
        ]),
      });
      for (const pr of sessionPrs) {
        const fields: ReportField[] = [
          field('PR', `#${pr.number} ${pr.title}`),
          field('Bağlantı', pr.url),
          field('Dallar', `${pr.head_branch} -> ${pr.base_branch}`),
          field('Durum', reportPrStateLabel(pr.state)),
          field('Son CI durumu', reportCiStatusLabel(pr.last_ci_status)),
          field('Son kontrol', pr.last_ci_checked_at ?? '-'),
        ];
        const summary = pr.last_ci_summary ?? null;
        if (summary) {
          if (summary.failed_step_name) fields.push(field('Başarısız adım', summary.failed_step_name));
          if (summary.failed_step_url) fields.push(field('Başarısız adım bağlantısı', summary.failed_step_url));
          if (summary.failed_step_summary) fields.push(field('Başarısız adım özeti', summary.failed_step_summary));
          if (summary.error) fields.push(field('CI hatası', summary.error));
          if (summary.checks.length > 0) {
            fields.push(
              field(
                'Kontroller',
                summary.checks
                  .map((check) => `${check.name} (${check.conclusion ?? check.status ?? '?'})`)
                  .join(', '),
              ),
            );
          }
        }
        gitItems.push({ title: `Pull request #${pr.number} - ${pr.title}`, fields });
      }
    }
    if (sessionPlans.length > 0) {
      const stepRows: string[][] = [];
      for (const record of sessionPlans) {
        const plan = record.plan;
        const planLabel = `${reportAutoPlanStateLabel(plan.state)} (${plan.id})`;
        for (const step of plan.steps) {
          stepRows.push([
            planLabel,
            String(step.ord),
            reportAutoPlanStepKindLabel(step.kind),
            reportAutoPlanStepStateLabel(step.state),
            step.result_summary ?? '-',
            step.error_message ?? '-',
          ]);
        }
      }
      gitTables.push({
        title: 'Otomatik seçim planı adımları',
        columns: ['Plan', 'Sıra', 'Adım', 'Durum', 'Sonuç', 'Hata'],
        rows: stepRows,
      });
      for (const record of sessionPlans) {
        const plan = record.plan;
        gitItems.push({
          title: `Otomatik seçim planı - ${reportAutoPlanStateLabel(plan.state)}`,
          fields: [
            field('Plan', plan.id),
            field('Durum', reportAutoPlanStateLabel(plan.state)),
            field('Temel commit', plan.base_head_sha),
            field('Kapatılma nedeni', plan.close_reason ?? '-'),
            field('Oluşturulma', plan.created_at),
            field('Kapatılma', plan.closed_at ?? '-'),
          ],
        });
      }
    }
    push(
      sessionActions.length > 0 || sessionPrs.length > 0 || sessionPlans.length > 0
        ? { key: 'git_ci', title: GIT_REPORT_SECTION_TITLE, items: gitItems, tables: gitTables, groups: [] }
        : null,
      'git_ci',
    );

    // Later module sections: no data in this build, so never rendered.
    push(null, 'd_events');

    const byStatus: Record<string, number> = {};
    for (const status of FINDING_STATUS_ORDER) byStatus[status] = countStatus(findings, status);

    return {
      session_id: sessionId,
      session_title: sessionTitle,
      workspace_name: workspaceName,
      generated_at: this.nowIso(),
      suggested_file_name: buildReportFileStem(this.now(), workspaceName),
      sections,
      summary: {
        findings_total: findings.length,
        findings_by_status: byStatus,
        decisions_total: decisionsTotal,
        applied_changes: appliedChanges,
        rescans_verified: rescansVerified,
        rescans_still_open: rescansStillOpen,
        rescans_unverified: rescansUnverified,
        included_sections: included,
        omitted_sections: omitted,
      },
    };
  }

  /* ---------------- Round 6: authorized active test (#11/#12) ---------------- */

  private currentAuthorization(workspaceId?: string): Authorization | null {
    const ws = this.activeWorkspace();
    const id = workspaceId ?? ws?.id;
    if (!id) return null;
    return this.authorizations.get(id) ?? null;
  }

  private getAuthorization(p: AuthorizationGetParams): AuthorizationGetResult {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    if (p.workspace_id !== undefined && p.workspace_id !== ws.id) {
      throw mockError('NO_ACTIVE_WORKSPACE', `Workspace ${p.workspace_id} is not active.`, {
        workspace_id: p.workspace_id,
      });
    }
    const authorization = this.authorizations.get(ws.id) ?? null;
    return {
      authorization: authorization ? clone(authorization) : null,
      statement_version: ACTIVE_STATEMENT_VERSION,
    };
  }

  private saveAuthorization(p: AuthorizationSaveParams): Authorization {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const rawTargets = Array.isArray(p.targets) ? p.targets : [];
    if (rawTargets.length === 0) {
      throw mockError('INVALID_PARAMS', 'targets must contain at least one target.', {
        field: 'targets',
      });
    }
    if (rawTargets.length > 50) {
      throw mockError('INVALID_PARAMS', 'At most 50 targets can be authorized.', { field: 'targets' });
    }
    const targets: Authorization['targets'] = [];
    const seen = new Set<string>();
    for (let index = 0; index < rawTargets.length; index += 1) {
      const raw = rawTargets[index] as unknown;
      if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) {
        throw mockError('INVALID_PARAMS', 'Each target must be an object.', {
          field: 'targets',
          index,
        });
      }
      const rec = raw as Record<string, unknown>;
      for (const key of Object.keys(rec)) {
        if (key !== 'origin' && key !== 'path_prefix') {
          throw mockError('INVALID_PARAMS', `Unknown target field: ${key}`, {
            field: 'targets',
            index,
          });
        }
      }
      const originRaw = typeof rec.origin === 'string' ? rec.origin.trim() : '';
      const prefixRaw = typeof rec.path_prefix === 'string' ? rec.path_prefix.trim() : '';
      const pathPrefix = prefixRaw === '' ? '/' : prefixRaw;
      let origin: string | null = null;
      try {
        const url = new URL(originRaw);
        if (
          (url.protocol === 'https:' || url.protocol === 'http:') &&
          url.username === '' &&
          url.password === ''
        ) {
          origin = url.origin;
        }
      } catch {
        origin = null;
      }
      if (origin === null || originRaw !== origin) {
        throw mockError('INVALID_PARAMS', 'Target origin must be a valid http(s) origin URL.', {
          field: 'targets',
          index,
        });
      }
      if (!/^\/[^\s?#]*$/.test(pathPrefix) || pathPrefix.includes('..')) {
        throw mockError('INVALID_PARAMS', 'Target path_prefix must start with "/".', {
          field: 'targets',
          index,
        });
      }
      const key = `${origin}${pathPrefix}`;
      if (seen.has(key)) continue;
      seen.add(key);
      targets.push({ origin, path_prefix: pathPrefix });
    }
    if (targets.length === 0) {
      throw mockError('INVALID_PARAMS', 'targets must contain at least one target.', {
        field: 'targets',
      });
    }
    if (typeof p.statement_version !== 'string' || p.statement_version !== ACTIVE_STATEMENT_VERSION) {
      throw mockError('INVALID_PARAMS', 'statement_version is not the current statement.', {
        field: 'statement_version',
      });
    }
    if (p.confirm_ownership !== true) {
      throw mockError('INVALID_PARAMS', 'confirm_ownership must be true.', {
        field: 'confirm_ownership',
      });
    }
    if (p.confirm_terms !== true) {
      throw mockError('INVALID_PARAMS', 'confirm_terms must be true.', { field: 'confirm_terms' });
    }
    const canonicalTargets = [...targets].sort((a, b) =>
      `${a.origin}${a.path_prefix}` < `${b.origin}${b.path_prefix}` ? -1 : 1,
    );
    const authorization: Authorization = {
      id: `auth-${++this.authorizationSeq}`,
      workspace_id: ws.id,
      targets,
      scope_hash: mockCanonicalHash({ workspace_id: ws.id, targets: canonicalTargets }),
      statement_version: p.statement_version,
      accepted_by: ACTIVE_ACCEPTED_BY,
      accepted_at: this.nowIso(),
    };
    this.authorizations.set(ws.id, authorization);
    return clone(authorization);
  }

  private prepareActiveRun(p: ActiveRunPrepareParams): ActiveRunPrepareResult {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const authorization = this.authorizations.get(ws.id) ?? null;
    if (!authorization) {
      throw mockError('AUTHORIZATION_REQUIRED', 'No written authorization is recorded for this workspace.');
    }
    if (typeof p.authorization_id !== 'string' || p.authorization_id !== authorization.id) {
      throw mockError(
        'AUTHORIZATION_SCOPE_MISMATCH',
        'The authorization no longer matches the current scope; save the scope again.',
        {
          authorization_id: p.authorization_id ?? null,
          current_authorization_id: authorization.id,
        },
      );
    }
    const rawClasses = Array.isArray(p.check_classes) ? p.check_classes : [];
    if (rawClasses.length === 0) {
      throw mockError('INVALID_PARAMS', 'At least one check class must be selected.', {
        field: 'check_classes',
      });
    }
    const knownClasses = ACTIVE_CHECK_CLASSES.map((item) => item.id) as string[];
    const checkClasses: ActiveCheckClass[] = [];
    for (const raw of rawClasses) {
      if (typeof raw !== 'string' || !knownClasses.includes(raw)) {
        throw mockError('INVALID_PARAMS', `Unknown check class: ${String(raw)}`, {
          field: 'check_classes',
        });
      }
      if (!checkClasses.includes(raw as ActiveCheckClass)) checkClasses.push(raw as ActiveCheckClass);
    }
    const budgetRequests = p.budget_requests;
    if (
      typeof budgetRequests !== 'number' ||
      !Number.isInteger(budgetRequests) ||
      budgetRequests < 1 ||
      budgetRequests > 1000
    ) {
      throw mockError('INVALID_PARAMS', 'budget_requests must be between 1 and 1000.', {
        field: 'budget_requests',
      });
    }
    const rateLimitPerSec = p.rate_limit_per_sec;
    if (
      typeof rateLimitPerSec !== 'number' ||
      !Number.isInteger(rateLimitPerSec) ||
      rateLimitPerSec < 1 ||
      rateLimitPerSec > 20
    ) {
      throw mockError('INVALID_PARAMS', 'rate_limit_per_sec must be between 1 and 20.', {
        field: 'rate_limit_per_sec',
      });
    }
    let protectedPaths: string[] = [];
    if (checkClasses.includes('auth_required_probe')) {
      const rawPaths = p.protected_paths;
      if (!Array.isArray(rawPaths) || rawPaths.some((value) => typeof value !== 'string')) {
        throw mockError('INVALID_PARAMS', 'protected_paths is required for auth_required_probe.', {
          field: 'protected_paths',
        });
      }
      protectedPaths = (rawPaths as string[]).map((value) => value.trim());
      if (validateProtectedPaths(protectedPaths) !== null) {
        throw mockError('INVALID_PARAMS', 'protected_paths is invalid or empty.', {
          field: 'protected_paths',
        });
      }
    }
    let reflectionProbes: ActiveReflectionProbe[] = [];
    if (checkClasses.includes('input_reflection_probe')) {
      const rawProbes = p.reflection_probes;
      if (!Array.isArray(rawProbes)) {
        throw mockError('INVALID_PARAMS', 'reflection_probes is required for input_reflection_probe.', {
          field: 'reflection_probes',
        });
      }
      reflectionProbes = rawProbes.map((raw) => {
        if (typeof raw !== 'object' || raw === null) {
          throw mockError('INVALID_PARAMS', 'Each reflection probe needs path and param.', {
            field: 'reflection_probes',
          });
        }
        const rec = raw as Record<string, unknown>;
        return {
          path: typeof rec.path === 'string' ? rec.path.trim() : '',
          param: typeof rec.param === 'string' ? rec.param.trim() : '',
        };
      });
      if (validateReflectionProbes(reflectionProbes) !== null) {
        throw mockError('INVALID_PARAMS', 'reflection_probes is invalid or empty.', {
          field: 'reflection_probes',
        });
      }
    }
    const clientRequestId =
      typeof p.client_request_id === 'string' && p.client_request_id !== ''
        ? p.client_request_id
        : null;
    if (clientRequestId) {
      const existing = this.approvals.find(
        (a) => a.kind === 'active_run' && a.clientRequestId === clientRequestId,
      );
      if (existing) {
        if (existing.status === 'pending') {
          return {
            approval_id: existing.approval_id,
            payload: clone(existing.payload) as unknown as ActiveRunApprovalPayload,
          };
        }
        throw mockError('APPROVAL_ALREADY_DECIDED', 'Approval is no longer pending.', {
          approval_id: existing.approval_id,
          status: existing.status,
        });
      }
    }
    const runId = `active-run-${++this.activeRunSeq}`;
    const payload: ActiveRunApprovalPayload = {
      authorization_id: authorization.id,
      scope_hash: authorization.scope_hash,
      targets: clone(authorization.targets),
      check_classes: [...checkClasses],
      budget_requests: budgetRequests,
      rate_limit_per_sec: rateLimitPerSec,
      protected_paths: protectedPaths,
      reflection_probes: reflectionProbes,
      statement_version: authorization.statement_version,
      accepted_by: authorization.accepted_by,
      accepted_at: authorization.accepted_at,
      statement:
        'Aktif test yalnızca yetkili hedeflere, onaylanan istek bütçesi ve hız sınırı içinde yapılır; yıkıcı veya DoS payload gönderilmez, kapsam dışı hedefe istek yok.',
      destructive_payloads: false,
      out_of_scope_requests: false,
      includes_plain_http_targets: authorization.targets.some((target) =>
        target.origin.startsWith('http://'),
      ),
    };
    const approval: MockApproval = {
      approval_id: `approval-${++this.approvalSeq}`,
      session_id: null,
      kind: 'active_run',
      subject_type: 'active_run',
      subject_id: runId,
      status: 'pending',
      payload: payload as unknown as Record<string, unknown>,
      payload_hash: mockCanonicalHash(payload),
      confirmations: null,
      clientRequestId,
      requested_at: this.nowIso(),
      decided_at: null,
      decided_by: null,
      executed_at: null,
      invalidated_reason: null,
      result: null,
    };
    this.approvals.push(approval);
    const preparation: MockActivePreparation = {
      approval_id: approval.approval_id,
      runId,
      workspaceId: ws.id,
      authorization: clone(authorization),
      checkClasses,
      budgetRequests,
      rateLimitPerSec,
      protectedPaths,
      reflectionProbes,
    };
    this.activePreparations.set(approval.approval_id, preparation);
    return { approval_id: approval.approval_id, payload: clone(payload) };
  }

  private cancelApproval(p: ApprovalsCancelParams): ApprovalsCancelResult {
    this.requireConsent();
    const id = String(p.approval_id ?? '');
    const approval = this.approvals.find((a) => a.approval_id === id);
    if (!approval) {
      throw mockError('APPROVAL_NOT_FOUND', `No approval with id ${id}`, { approval_id: id });
    }
    if (approval.status !== 'pending') {
      throw mockError('APPROVAL_ALREADY_DECIDED', `Approval ${id} is no longer pending (status '${approval.status}').`, {
        approval_id: id,
        status: approval.status,
      });
    }
    approval.status = 'cancelled';
    approval.decided_at = this.nowIso();
    approval.decided_by = ACTIVE_ACCEPTED_BY;
    this.activePreparations.delete(approval.approval_id);
    if (approval.kind === 'test_write') {
      const generated = this.generatedTests.find((item) => item.id === approval.subject_id);
      if (generated && generated.state === 'proposed') {
        generated.state = 'rejected';
        generated.approvalId = null;
      }
    }
    if (approval.kind === 'package_update') {
      const record = this.packageUpdateRecord(approval.subject_id);
      if (record && record.update.state === 'proposed') {
        record.update.state = 'cancelled';
        record.update.finished_at = this.nowIso();
        this.emit(PACKAGES_UPDATED_EVENT, { inventory_id: record.update.inventory_id });
      }
    }
    // Round 11 (#23): cancelling a pending step approval keeps the step awaiting approval.
    if (approval.kind.startsWith('git_') && approval.subject_type === 'auto_plan_step') {
      const found = this.findAutoPlanStep(approval.subject_id);
      if (found && found.step.approval_id === approval.approval_id) {
        found.step.approval_id = undefined;
        this.emit(EVENTS.autoPlanUpdated, { plan_id: found.plan.plan.id });
      }
    }
    return { approval: this.approvalWire(approval) };
  }

  private decideActiveRunApproval(
    approval: MockApproval,
    decision: 'approve' | 'reject',
    now: string,
  ): ApprovalsDecideResult {
    const preparation = this.activePreparations.get(approval.approval_id);
    if (!preparation) {
      throw mockError('APPROVAL_NOT_FOUND', `No prepared active run for approval ${approval.approval_id}`, {
        approval_id: approval.approval_id,
      });
    }
    if (decision === 'reject') {
      approval.status = 'rejected';
      approval.decided_at = now;
      approval.decided_by = ACTIVE_ACCEPTED_BY;
      this.activePreparations.delete(approval.approval_id);
      return { approval: this.approvalWire(approval) };
    }
    // Scope/authorization changed after the approval screen was shown.
    const contextChange = this.activeContextChangeQueue.shift();
    const current = this.authorizations.get(preparation.workspaceId) ?? null;
    const authorizationChanged = !current || current.id !== preparation.authorization.id;
    if (contextChange || authorizationChanged) {
      approval.status = 'invalidated';
      approval.invalidated_reason = authorizationChanged ? 'authorization_changed' : 'scope_changed';
      approval.decided_at = now;
      this.activePreparations.delete(approval.approval_id);
      throw mockError(
        'APPROVAL_CONTEXT_CHANGED',
        'The authorization/scope changed after the run approval was prepared.',
        {
          approval_id: approval.approval_id,
          reason: approval.invalidated_reason,
          retryable: true,
        },
      );
    }
    const ws = this.workspaces.find((w) => w.id === preparation.workspaceId);
    if (!ws || this.activeWorkspaceId !== ws.id) {
      throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    }
    const sessionId = this.ensureActiveSession(ws);
    const run: ActiveRun = {
      id: preparation.runId,
      session_id: sessionId,
      workspace_id: ws.id,
      authorization_id: preparation.authorization.id,
      scope_hash: preparation.authorization.scope_hash,
      check_classes: [...preparation.checkClasses],
      budget_requests: preparation.budgetRequests,
      rate_limit_per_sec: preparation.rateLimitPerSec,
      requests_sent: 0,
      findings_count: 0,
      status: 'running',
      started_at: now,
    };
    approval.status = 'executed';
    approval.decided_at = now;
    approval.decided_by = ACTIVE_ACCEPTED_BY;
    approval.executed_at = now;
    approval.result = { active_run_id: run.id };
    this.activePreparations.delete(approval.approval_id);
    const record: MockActiveRunRecord = {
      run,
      authorization: clone(preparation.authorization),
      findings: [],
      sessionId,
      plan: this.buildActivePlan(preparation),
      nextIndex: 0,
      timer: null,
    };
    this.activeRuns.push(record);
    this.runningActiveRunId = run.id;
    this.emit(EVENTS.activeUpdated, {
      run_id: run.id,
      status: 'running',
    } satisfies ActiveUpdatedEvent);
    if (this.autoTick) {
      this.clearActiveTimer();
      this.activeTimer = setInterval(() => this.advanceActiveRun(), this.tickMs);
    }
    return {
      approval: this.approvalWire(approval),
      active_run_id: run.id,
    };
  }

  private activeRunRecord(runId: string): MockActiveRunRecord | null {
    return this.activeRuns.find((record) => record.run.id === runId) ?? null;
  }

  private runningActiveRunRecord(): MockActiveRunRecord | null {
    if (this.runningActiveRunId === null) return null;
    const record = this.activeRunRecord(this.runningActiveRunId);
    if (!record || record.run.status !== 'running') return null;
    return record;
  }

  private activeRunDetail(record: MockActiveRunRecord): ActiveRunDetail {
    return {
      run: clone(record.run),
      authorization: clone(record.authorization),
      findings: clone(record.findings),
    };
  }

  private getActiveRun(p: ActiveRunIdParams): ActiveRunDetail {
    this.requireConsent();
    const id = typeof p.run_id === 'string' ? p.run_id : '';
    const record = this.activeRunRecord(id);
    if (!record) {
      throw mockError('ACTIVE_RUN_NOT_FOUND', `No active test run with id ${id}`, { run_id: id });
    }
    return this.activeRunDetail(record);
  }

  private listActiveRuns(p: ActiveRunListParams): ActiveRunListResult {
    this.requireConsent();
    const sessionId = typeof p.session_id === 'string' ? p.session_id : '';
    if (sessionId === '') {
      throw mockError('INVALID_PARAMS', 'session_id is required', { field: 'session_id' });
    }
    const records = this.activeRuns
      .filter((record) => record.run.session_id === sessionId)
      .sort((a, b) => {
        if (a.run.started_at === b.run.started_at) return a.run.id < b.run.id ? 1 : -1;
        return a.run.started_at < b.run.started_at ? 1 : -1;
      });
    return { runs: clone(records.map((record) => record.run)) };
  }

  private stopActiveRun(p: ActiveRunIdParams): ActiveRunDetail {
    this.requireConsent();
    const id = typeof p.run_id === 'string' ? p.run_id : '';
    const record = this.activeRunRecord(id);
    if (!record) {
      throw mockError('ACTIVE_RUN_NOT_FOUND', `No active test run with id ${id}`, { run_id: id });
    }
    if (record.run.status === 'running') {
      this.finishActiveRun(record, 'stopped', 'stopped_by_user');
    }
    return this.activeRunDetail(record);
  }

  private finishActiveRun(
    record: MockActiveRunRecord,
    status: ActiveRunStatus,
    stopReason: string | null,
  ): void {
    if (record.timer !== null) {
      clearInterval(record.timer);
      record.timer = null;
    }
    if (this.runningActiveRunId === record.run.id) {
      this.runningActiveRunId = null;
      this.clearActiveTimer();
    }
    record.run.status = status;
    if (stopReason !== null) record.run.stop_reason = stopReason;
    else delete record.run.stop_reason;
    record.run.finished_at = this.nowIso();
    this.emit(EVENTS.activeUpdated, {
      run_id: record.run.id,
      status,
    } satisfies ActiveUpdatedEvent);
  }

  private clearActiveTimer(): void {
    if (this.activeTimer !== null) {
      clearInterval(this.activeTimer);
      this.activeTimer = null;
    }
  }

  private buildActivePlan(preparation: MockActivePreparation): ActivePlanStep[] {
    const steps: ActivePlanStep[] = [];
    const targets = preparation.authorization.targets;
    const selected = preparation.checkClasses;
    let emittedSecurity = false;
    let emittedTls = false;
    for (const checkClass of ACTIVE_CHECK_CLASSES) {
      if (!selected.includes(checkClass.id)) continue;
      for (const target of targets) {
        const clean = isCleanMockTarget(target.origin);
        const basePath = target.path_prefix === '' ? '/' : target.path_prefix;
        if (checkClass.id === 'security_headers_config') {
          const url = joinActiveUrl(target.origin, basePath);
          const rel = relativeActivePath(target.origin, url);
          const finding =
            !emittedSecurity && !clean
              ? {
                  check_class: checkClass.id,
                  rule_id: 'DUY-ACT-001',
                  title: 'Eksik güvenlik başlığı: Content-Security-Policy yok',
                  severity: 'medium' as const,
                  cwe_id: 'CWE-693',
                  cwe_title: 'Koruma mekanizması eksikliği',
                  request_summary: `GET ${rel} HTTP/1.1 • User-Agent: Duyarga-ActiveTest/1.0 • Accept: */*`,
                  response_summary:
                    '200 OK • content-type: text/html; charset=utf-8 • 1.2 KB • eksik başlık: Content-Security-Policy',
                  reproduction_steps: [
                    `1. ${url} adresine kimlik bilgisi olmadan GET gönderin.`,
                    '2. Yanıtta Content-Security-Policy başlığının bulunmadığını gözleyin.',
                  ],
                  fix_guidance: {
                    summary: 'Yanıtlara sıkı bir Content-Security-Policy başlığı ekleyin.',
                    steps: [
                      "default-src 'self' ile başlayan bir CSP politikası tanımlayın.",
                      'Politikayı tüm HTML yanıtlarında gönderin ve satır içi scriptleri kaldırın.',
                    ],
                    safe_example:
                      "Content-Security-Policy: default-src 'self'; object-src 'none'; frame-ancestors 'none'",
                  },
                }
              : null;
          if (finding) emittedSecurity = true;
          steps.push({
            method: 'GET',
            url,
            summary: `GET ${rel} → 200`,
            finding,
          });
        } else if (checkClass.id === 'tls_basics') {
          const url = joinActiveUrl(target.origin, '/');
          const finding =
            !emittedTls && !clean
              ? {
                  check_class: checkClass.id,
                  rule_id: 'DUY-ACT-010',
                  title: 'TLS sertifikası 7 gün içinde bitiyor',
                  severity: 'low' as const,
                  cwe_id: 'CWE-295',
                  cwe_title: 'Yetersiz sertifika doğrulaması',
                  request_summary: 'HEAD / HTTP/1.1 • User-Agent: Duyarga-ActiveTest/1.0',
                  response_summary: 'TLS 1.2 • sertifika geçerliliği 7 gün • 200 OK',
                  reproduction_steps: [
                    `1. ${url} adresine TLS el sıkışması yapın (ör. openssl s_client -connect <host>:443).`,
                    '2. Sertifikanın son kullanma tarihine ve TLS sürümüne bakın.',
                  ],
                  fix_guidance: {
                    summary: 'Sertifikayı süresi dolmadan önce yenileyin.',
                    steps: [
                      'Sertifika yenileme otomasyonunu (ACME/otomatik yenileme) etkinleştirin.',
                      'En az TLS 1.2 kullanın; eski protokolleri kapatın.',
                    ],
                  },
                }
              : null;
          if (finding) emittedTls = true;
          steps.push({ method: 'HEAD', url, summary: 'HEAD / → 200', finding });
        } else if (checkClass.id === 'auth_required_probe') {
          for (const path of preparation.protectedPaths) {
            const url = joinActiveUrl(target.origin, path);
            const finding = !clean
              ? {
                  check_class: checkClass.id,
                  rule_id: 'DUY-ACT-020',
                  title: `Kimlik doğrulaması olmadan erişilebilir: ${path}`,
                  severity: 'high' as const,
                  cwe_id: 'CWE-306',
                  cwe_title: 'Kritik işlevde kimlik doğrulama yok',
                  request_summary: `GET ${path} HTTP/1.1 • User-Agent: Duyarga-ActiveTest/1.0 • kimlik bilgisi yok`,
                  response_summary:
                    '200 OK • content-type: application/json • 812 bayt • oturum çerezi yok',
                  reproduction_steps: [
                    `1. ${url} adresine kimlik bilgisi olmadan GET gönderin.`,
                    '2. Yanıtın 200 döndürdüğünü ve giriş yönlendirmesi olmadığını gözleyin.',
                  ],
                  fix_guidance: {
                    summary: 'Bu yolu kimlik doğrulama ara katmanıyla koruyun.',
                    steps: [
                      'Uç noktaya yetkilendirme ilkesi ekleyin (varsayılan: kimliği doğrulanmamış istekleri reddet).',
                      'Korumalı yolları yalnızca oturumlu kullanıcılara açın.',
                    ],
                  },
                }
              : null;
            steps.push({ method: 'GET', url, summary: `GET ${path} → 200`, finding });
          }
        } else if (checkClass.id === 'input_reflection_probe') {
          for (const probe of preparation.reflectionProbes) {
            const marker = `duyarga-${(0xd00a + steps.length * 0x1f3d).toString(16).padStart(12, '0').slice(-12)}`;
            const url = `${joinActiveUrl(target.origin, probe.path)}?${probe.param}=${marker}`;
            const finding = !clean
              ? {
                  check_class: checkClass.id,
                  rule_id: 'DUY-ACT-030',
                  title: `Yansıtılan girdi kaçışsız: ${probe.param} parametresi`,
                  severity: 'high' as const,
                  cwe_id: 'CWE-79',
                  cwe_title: 'Siteler arası betik çalıştırma (XSS)',
                  request_summary: `GET ${probe.path}?${probe.param}=${marker} HTTP/1.1 • User-Agent: Duyarga-ActiveTest/1.0`,
                  response_summary: `200 OK • content-type: text/html • işaretçi kaçışsız yansıtıldı (${marker})`,
                  reproduction_steps: [
                    `1. ${url} adresine GET gönderin.`,
                    `2. Yanıtta ${marker} işaretçisinin HTML kaçışı olmadan döndüğünü gözleyin.`,
                  ],
                  fix_guidance: {
                    summary: 'Kullanıcı girdisini yanıta yazarken bağlama uygun HTML kaçışı uygulayın.',
                    steps: [
                      'Girdiyi HTML gövdesine yazmadan önce güvenilir bir kodlayıcıyla kaçışlayın.',
                      'Şablon motorunun otomatik kaçışını kapatmayın.',
                    ],
                  },
                }
              : null;
            steps.push({
              method: 'GET',
              url,
              summary: `GET ${probe.path}?${probe.param}=${marker} → 200`,
              finding,
            });
          }
        }
      }
    }
    return steps;
  }

  private recordActiveRunFinding(record: MockActiveRunRecord, step: ActivePlanStep): boolean {
    const findingSpec = step.finding;
    if (!findingSpec) return false;
    const seq = ++this.activeFindingSeq;
    const findingId = `0193b7c4-ac01-7d52-b7c3-2f1e0a9d${String(8000 + seq).padStart(4, '0')}`;
    const timestamp = this.nowIso();
    const evidence: ActiveEvidence = {
      check_class: findingSpec.check_class,
      method: step.method,
      url: step.url,
      request_summary: findingSpec.request_summary,
      response_summary: findingSpec.response_summary,
      reproduction_steps: [...findingSpec.reproduction_steps],
    };
    const activeFinding: ActiveRunFinding = {
      finding_id: findingId,
      rule_id: findingSpec.rule_id,
      title: findingSpec.title,
      severity: findingSpec.severity,
      origin: 'active',
      status: 'open',
      url: step.url,
      evidence,
    };
    record.findings.push(activeFinding);
    record.run.findings_count = record.findings.length;
    const detail: FindingDetail = {
      finding_id: findingId,
      origin: 'active',
      title: findingSpec.title,
      description: `${findingSpec.title}. Adres: ${step.url}`,
      why: `${findingSpec.cwe_id} (${findingSpec.cwe_title}): ${findingSpec.title}. Aktif test isteği kapsam içi hedefe gönderildi ve yanıt kanıt olarak kaydedildi.`,
      cwe_id: findingSpec.cwe_id,
      cwe_title: findingSpec.cwe_title,
      severity: findingSpec.severity,
      severity_source: 'rule',
      confidence: 'high',
      location: activeEvidenceLocation(step.url),
      snippet_masked: null,
      status: 'open',
      status_note: null,
      rule_id: findingSpec.rule_id,
      rule_pack_version: null,
      category: 'active_test',
      fix_guidance: findingSpec.fix_guidance,
      dependency: null,
      decision_history: [],
      fingerprint: `active-${findingSpec.rule_id}-${step.url}`,
      first_seen_at: timestamp,
      last_seen_at: timestamp,
      verified_at: null,
      fixed_at: null,
      first_scan_id: null,
      last_scan_id: null,
      created_at: timestamp,
      updated_at: timestamp,
      active_evidence: evidence,
    };
    const session = this.sessions.get(record.sessionId);
    if (session) session.push(detail);
    else this.sessions.set(record.sessionId, [detail]);
    return true;
  }

  private clearRescanTimer(): void {
    if (this.rescanTimer !== null) {
      clearInterval(this.rescanTimer);
      this.rescanTimer = null;
    }
  }

  /** Finalizes a rescan (completed/failed/cancelled) and updates finding + fix rows. */
  private finishRescan(rescan: RunningRescan, outcome: RescanOutcome, cancelled: boolean): void {
    const finishedAt = this.nowIso();
    const fix = this.fixes.find((f) => f.detail.fix_id === rescan.fix_id);
    const target = fix && fix.findingId !== null ? this.findFinding(fix.findingId) : null;
    if (fix) {
      fix.detail.rescan_outcome = outcome;
    }
    if (target) {
      const statusBefore = target.finding.status;
      if (outcome === 'verified') {
        target.finding.status = 'verified';
        target.finding.verified_at = finishedAt;
        target.finding.fixed_at = finishedAt;
        target.finding.status_note = null;
      } else if (outcome === 'still_open') {
        target.finding.status = 'open';
        target.finding.status_note = 'hâlâ açık';
      } else {
        target.finding.status = 'fixed_unverified';
        target.finding.fixed_at = finishedAt;
        target.finding.status_note = null;
      }
      target.finding.updated_at = finishedAt;
      target.finding.decision_history.push({
        id: `fdec-${++this.decisionSeq}`,
        option: decisionOptionForFix(fix?.detail.origin),
        status_before: statusBefore,
        status_after: target.finding.status,
        user_note: null,
        ...(fix?.detail.own_proposal_text ? { own_proposal_text: fix.detail.own_proposal_text } : {}),
        fix_id: fix?.detail.fix_id ?? undefined,
        approval_id: fix?.detail.approval_id ?? undefined,
        rescan_scan_id: rescan.scan_id,
        outcome,
        is_bulk: false,
        decided_by: 'yerel kullanıcı',
        decided_at: finishedAt,
      });
    }
    const scanStatus: 'completed' | 'cancelled' | 'failed' = cancelled
      ? 'cancelled'
      : outcome === 'unverified'
        ? 'failed'
        : 'completed';
    const summary: ScanSummary = {
      ...buildScanSummary({
        scan_id: rescan.scan_id,
        session_id: rescan.session_id,
        workspace_id: rescan.workspace_id,
        kind: 'rescan',
        status: scanStatus,
        started_at: rescan.started_at,
        finished_at: finishedAt,
        duration_ms: null,
        spec: null,
        findings: [],
        error_code: outcome === 'unverified' ? (cancelled ? 'SCAN_CANCELLED' : 'SCAN_FAILED') : null,
        kbSnapshot: kbSnapshotOf(this.kb),
      }),
      trigger: 'verification',
    };
    this.scans.unshift(summary);
    if (target) {
      const updated: FindingsUpdatedEvent = { session_id: target.sessionId };
      this.emit(EVENTS.findingsUpdated, updated);
    }
    if (fix) {
      this.emit(EVENTS.fixUpdated, {
        fix_id: fix.detail.fix_id,
        state: fix.detail.state,
        rescan_outcome: outcome,
      } satisfies FixUpdatedEvent);
    }
    this.emit(EVENTS.scanUpdated, {
      scan_id: rescan.scan_id,
      status: scanStatus,
    } satisfies ScanUpdatedEvent);
  }

  /* ---------------- Round 7: existing tests (#13/#15) ---------------- */

  /** Discovered test projects for the active workspace under the current scenarios. */
  private testsConfigForWorkspace(ws: Workspace): {
    dotnet: TestProjectInfo | null;
    angular: TestProjectInfo | null;
    angularE2e: TestProjectInfo | null;
  } {
    if (ws.kind === 'unsupported') return { dotnet: null, angular: null, angularE2e: null };
    const spec = MOCK_TEST_PROJECTS[ws.name] ?? null;
    let dotnet: TestProjectInfo | null = null;
    let angular: TestProjectInfo | null = null;
    let angularE2e: TestProjectInfo | null = null;
    if (spec?.dotnet && ws.kind !== 'angular') {
      dotnet = {
        framework: 'dotnet',
        name: spec.dotnet.name,
        path: spec.dotnet.path,
        runner: 'xunit',
        supported: true,
      };
    }
    if (spec?.angular && ws.kind !== 'dotnet') {
      const scenario = this.testsScenario.angular;
      if (scenario === 'karma') {
        angular = {
          framework: 'angular',
          name: spec.angular.name,
          path: spec.angular.path,
          runner: 'karma',
          supported: false,
          reason: 'KARMA_UNSUPPORTED',
        };
      } else {
        angular = {
          framework: 'angular',
          name: spec.angular.name,
          path: spec.angular.path,
          runner: 'vitest',
          supported: true,
        };
      }
      // #17: Angular e2e project info (Playwright). Matches the BE `tests.discover`
      // entry: framework `angular_e2e`, name `e2e`, path = Playwright config
      // (`playwright.config.ts`), runner `playwright`; reasons NO_PLAYWRIGHT /
      // NO_E2E_CONFIG / NO_E2E_TESTS.
      const e2eScenario = this.testsScenario.e2e;
      if (e2eScenario === 'no_playwright') {
        angularE2e = {
          framework: 'angular_e2e',
          name: 'e2e',
          path: E2E_CONFIG_FILE,
          runner: 'playwright',
          supported: false,
          reason: 'NO_PLAYWRIGHT',
        };
      } else if (e2eScenario === 'no_config') {
        angularE2e = {
          framework: 'angular_e2e',
          name: 'e2e',
          path: E2E_CONFIG_FILE,
          runner: 'playwright',
          supported: false,
          reason: 'NO_E2E_CONFIG',
        };
      } else if (e2eScenario === 'no_tests') {
        angularE2e = {
          framework: 'angular_e2e',
          name: 'e2e',
          path: E2E_CONFIG_FILE,
          runner: 'playwright',
          supported: false,
          reason: 'NO_E2E_TESTS',
        };
      } else {
        angularE2e = {
          framework: 'angular_e2e',
          name: 'e2e',
          path: E2E_CONFIG_FILE,
          runner: 'playwright',
          supported: true,
        };
      }
    }
    return { dotnet, angular, angularE2e };
  }

  private discoverTests(p: TestsDiscoverParams): TestDiscoveryResult {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) {
      throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace', {});
    }
    if (ws.kind === 'unsupported') {
      return { supported_frameworks: [], workspace_kind: ws.kind, projects: [] };
    }
    const config = this.testsConfigForWorkspace(ws);
    const requested =
      p.framework === 'dotnet' || p.framework === 'angular' || p.framework === 'angular_e2e'
        ? p.framework
        : null;
    const projects: TestProjectInfo[] = [];
    const supported: TestFramework[] = [];
    for (const framework of ['dotnet', 'angular', 'angular_e2e'] as const) {
      if (requested !== null && requested !== framework) continue;
      const project = framework === 'angular_e2e' ? config.angularE2e : config[framework];
      if (!project) continue;
      projects.push(project);
      // BE `supported_frameworks` is the fixed first set (dotnet, angular):
      // Angular e2e support is reported by its project entry, not this list.
      if (framework !== 'angular_e2e' && project.supported !== false) supported.push(framework);
    }
    return { supported_frameworks: supported, workspace_kind: ws.kind, projects };
  }

  private testRunRecord(runId: string): MockTestRunRecord | null {
    return this.testRuns.find((record) => record.run.id === runId) ?? null;
  }

  private runningTestRunRecord(): MockTestRunRecord | null {
    if (this.runningTestRunId === null) return null;
    const record = this.testRunRecord(this.runningTestRunId);
    if (!record || record.run.status !== 'running') return null;
    return record;
  }

  private startTestRun(p: TestsRunParams): TestRunDetail {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) {
      throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace', {});
    }
    const framework = p.framework;
    if (framework !== 'dotnet' && framework !== 'angular' && framework !== 'angular_e2e') {
      throw mockError('INVALID_PARAMS', 'framework must be dotnet, angular or angular_e2e', {
        field: 'framework',
      });
    }
    if (ws.kind === 'unsupported') {
      throw mockError('TEST_FRAMEWORK_UNSUPPORTED', 'Project language is not supported for tests.', {});
    }
    const config = this.testsConfigForWorkspace(ws);
    const project = framework === 'angular_e2e' ? config.angularE2e : config[framework];
    if (!project) {
      throw mockError(
        'TEST_FRAMEWORK_UNSUPPORTED',
        `No ${framework} test project in this workspace.`,
        { framework },
      );
    }
    if (this.runningTestRunRecord()) {
      throw mockError('TEST_RUN_ALREADY_RUNNING', 'Another test run is already running.', {});
    }
    const sessionId = this.ensureActiveSession(ws);
    const e2eScenario = this.testsScenario.e2e;
    const scenario: MockTestsScenario =
      framework === 'angular_e2e'
        ? e2eScenario === 'empty'
          ? 'empty'
          : e2eScenario === 'runner_missing'
            ? 'runner_missing'
            : e2eScenario === 'crashed'
              ? 'crashed'
              : 'ok'
        : this.testsScenario[framework];
    const plan: MockTestPlanItem[] =
      scenario === 'empty' || scenario === 'karma'
        ? []
        : clone(
            Array.from(
              framework === 'dotnet'
                ? DOTNET_TEST_PLAN
                : framework === 'angular_e2e'
                  ? E2E_TEST_PLAN
                  : ANGULAR_TEST_PLAN,
            ),
          );
    this.testRunSeq += 1;
    const run: TestRun = {
      id: `test-run-${this.testRunSeq}`,
      session_id: sessionId,
      workspace_id: ws.id,
      framework,
      ...(typeof p.target === 'string' && p.target !== ''
        ? { target: p.target }
        : { target: project.path }),
      ...(typeof p.filter === 'string' && p.filter !== '' ? { filter: p.filter } : {}),
      trigger: 'manual',
      status: 'running',
      totals_passed: 0,
      totals_failed: 0,
      totals_skipped: 0,
      totals_total: plan.length,
      started_at: this.nowIso(),
      duration_ms: null,
    };
    const record: MockTestRunRecord = {
      run,
      results: [],
      plan,
      nextIndex: 0,
      scenario,
      sessionId,
      workspaceId: ws.id,
      timer: null,
    };
    this.testRuns.push(record);
    this.runningTestRunId = run.id;
    // Karma / missing Playwright / missing e2e config is refused before any test runs.
    if (project.supported === false) {
      this.finishTestRun(
        record,
        'unsupported',
        project.reason ?? (framework === 'angular_e2e' ? 'NO_PLAYWRIGHT' : 'KARMA_UNSUPPORTED'),
      );
      return { run: clone(record.run), results: [] };
    }
    if (this.autoTick) this.startTestsTimer();
    return { run: clone(record.run), results: [] };
  }

  private cancelTestRun(p: TestsRunIdParams): TestRunCancelResult {
    this.requireConsent();
    const id = typeof p.run_id === 'string' ? p.run_id : '';
    const record = this.testRunRecord(id);
    if (!record) {
      throw mockError('TEST_RUN_NOT_FOUND', `No test run with id ${id}`, { run_id: id });
    }
    let cancelled = false;
    if (record.run.status === 'running') {
      this.finishTestRun(record, 'cancelled');
      cancelled = true;
    }
    return { run_id: record.run.id, cancelled, status: record.run.status };
  }

  private sortedTestResults(record: MockTestRunRecord): TestResultItem[] {
    const rank: Record<TestOutcome, number> = { failed: 0, skipped: 1, passed: 2 };
    return clone(
      [...record.results].sort((a, b) => {
        const diff = rank[a.status] - rank[b.status];
        if (diff !== 0) return diff;
        return a.name.localeCompare(b.name, 'tr');
      }),
    );
  }

  private getTestRun(p: TestsRunIdParams): TestRunDetail {
    this.requireConsent();
    const id = typeof p.run_id === 'string' ? p.run_id : '';
    const record = this.testRunRecord(id);
    if (!record) {
      throw mockError('TEST_RUN_NOT_FOUND', `No test run with id ${id}`, { run_id: id });
    }
    return { run: clone(record.run), results: this.sortedTestResults(record) };
  }

  private listTestResults(p: TestsResultsParams): TestResultsResult {
    this.requireConsent();
    const id = typeof p.run_id === 'string' ? p.run_id : '';
    const record = this.testRunRecord(id);
    if (!record) {
      throw mockError('TEST_RUN_NOT_FOUND', `No test run with id ${id}`, { run_id: id });
    }
    let items = this.sortedTestResults(record);
    const rawFilter = p.filter as unknown;
    let outcomes: TestOutcome[] | null = null;
    if (typeof rawFilter === 'string' && (rawFilter === 'passed' || rawFilter === 'failed' || rawFilter === 'skipped')) {
      outcomes = [rawFilter];
    } else if (typeof rawFilter === 'object' && rawFilter !== null) {
      const value = (rawFilter as { outcome?: unknown }).outcome;
      if (typeof value === 'string' && (value === 'passed' || value === 'failed' || value === 'skipped')) {
        outcomes = [value];
      } else if (Array.isArray(value)) {
        outcomes = value.filter(
          (item): item is TestOutcome => item === 'passed' || item === 'failed' || item === 'skipped',
        );
      }
    }
    if (outcomes && outcomes.length > 0) {
      items = items.filter((item) => outcomes.includes(item.status));
    }
    const limit =
      typeof p.limit === 'number' && Number.isFinite(p.limit)
        ? Math.min(200, Math.max(1, Math.trunc(p.limit)))
        : 50;
    const start = typeof p.cursor === 'string' && p.cursor !== '' ? Number(atob(p.cursor)) || 0 : 0;
    const page = items.slice(start, start + limit);
    const next = start + limit < items.length ? btoa(String(start + limit)) : null;
    return { items: page, next_cursor: next };
  }

  /**
   * #17 `tests.screenshot`: returns the failure-moment screenshot of one test
   * result as a tiny valid PNG data URL. `TEST_SCREENSHOT_NOT_FOUND` when the
   * result has no saved screenshot; `TEST_RESULT_NOT_FOUND` for unknown ids.
   */
  private screenshotTestResult(p: TestsScreenshotParams): TestScreenshotResult {
    this.requireConsent();
    const resultId = typeof p.test_result_id === 'string' ? p.test_result_id.trim() : '';
    if (resultId === '') {
      throw mockError('INVALID_PARAMS', 'test_result_id is required', { field: 'test_result_id' });
    }
    const located = this.findTestResult(resultId);
    if (!located) {
      throw mockError('TEST_RESULT_NOT_FOUND', `No test result with id ${resultId}`, {
        test_result_id: resultId,
      });
    }
    if (!located.result.screenshot_path) {
      throw mockError('TEST_SCREENSHOT_NOT_FOUND', 'No screenshot was saved for this test result.', {
        test_result_id: resultId,
      });
    }
    return {
      test_result_id: resultId,
      mime: MOCK_SCREENSHOT_MIME,
      data_url: MOCK_SCREENSHOT_DATA_URL,
      bytes: MOCK_SCREENSHOT_BYTES,
    };
  }

  private listTestRuns(p: TestsHistoryParams): TestHistoryResult {
    this.requireConsent();
    const ws = this.activeWorkspace();
    if (!ws) return { items: [] };
    const framework =
      p.framework === 'dotnet' || p.framework === 'angular' || p.framework === 'angular_e2e'
        ? p.framework
        : null;
    const limit =
      typeof p.limit === 'number' && Number.isFinite(p.limit)
        ? Math.min(100, Math.max(1, Math.trunc(p.limit)))
        : 20;
    const records = this.testRuns
      .filter((record) => record.workspaceId === ws.id)
      .filter((record) => framework === null || record.run.framework === framework)
      .sort((a, b) => {
        if (a.run.started_at !== b.run.started_at) return a.run.started_at < b.run.started_at ? 1 : -1;
        return a.run.id < b.run.id ? 1 : -1;
      });
    return { items: clone(records.slice(0, limit).map((record) => record.run)) };
  }

  private finishTestRun(
    record: MockTestRunRecord,
    status: TestRunStatus,
    errorCode?: string,
    errorMessageText?: string,
  ): void {
    if (record.timer !== null) {
      clearInterval(record.timer);
      record.timer = null;
    }
    if (this.runningTestRunId === record.run.id) {
      this.runningTestRunId = null;
      this.clearTestsTimer();
    }
    record.run.status = status;
    if (errorCode !== undefined) record.run.error_code = errorCode;
    if (errorMessageText !== undefined) record.run.error_message = errorMessageText;
    const finished = this.now();
    record.run.finished_at = finished.toISOString();
    const start = Date.parse(record.run.started_at);
    record.run.duration_ms = Number.isNaN(start) ? 0 : Math.max(0, finished.getTime() - start);
    this.emit(EVENTS.testsUpdated, {
      run_id: record.run.id,
      status,
    } satisfies TestsUpdatedEvent);
    // #16: a single-test rerun settles the owning test fix outcome.
    this.applyTestFixRerunOutcome(record, status);
  }

  private startTestsTimer(): void {
    if (this.testsTimer !== null) clearInterval(this.testsTimer);
    this.testsTimer = setInterval(() => this.advanceTestRun(), this.tickMs);
  }

  private clearTestsTimer(): void {
    if (this.testsTimer !== null) {
      clearInterval(this.testsTimer);
      this.testsTimer = null;
    }
  }

  private async waitGate(method: string): Promise<void> {
    const list = this.gates.get(method);
    if (!list || list.length === 0) return;
    const promise = list.shift()!;
    if (list.length === 0) this.gates.delete(method);
    await promise;
  }

  /* ---------------- Round 11 (#21/#22/#23): git/CI + auto plan ---------------- */

  private resolveGitWorkspace(workspaceId?: string): { ws: Workspace; state: MockGitWorkspaceState } {
    let ws: Workspace | null = null;
    if (typeof workspaceId === 'string' && workspaceId.trim() !== '') {
      const id = workspaceId.trim();
      ws = this.workspaces.find((item) => item.id === id) ?? null;
      if (!ws) throw mockError('WORKSPACE_NOT_FOUND', `No workspace with id ${id}`, { workspace_id: id });
    } else {
      ws = this.activeWorkspace();
      if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    }
    return { ws, state: this.gitStateFor(ws.id) };
  }

  private gitStateFor(workspaceId: string): MockGitWorkspaceState {
    let state = this.gitStates.get(workspaceId);
    if (!state) {
      state = buildMockGitState(this.gitPreset);
      this.gitStates.set(workspaceId, state);
    }
    return state;
  }

  private gitAuthWire(): GitAuthStatus {
    const auth = this.gitAuthState;
    return {
      connected: auth.connected,
      ...(auth.method ? { method: auth.method } : {}),
      ...(auth.login ? { login: auth.login } : {}),
      app_configured: auth.appConfigured,
    };
  }

  private emitGitUpdated(workspaceId?: string): void {
    const ids = workspaceId ? [workspaceId] : this.workspaces.map((ws) => ws.id);
    if (ids.length === 0) {
      this.emit(EVENTS.gitUpdated, { workspace_id: this.activeWorkspaceId ?? 'mock-ws' });
      return;
    }
    for (const id of ids) this.emit(EVENTS.gitUpdated, { workspace_id: id });
  }

  private gitStatus(p: GitStatusParams): GitStatus {
    this.requireConsent();
    const workspaceId = typeof p.workspace_id === 'string' ? p.workspace_id.trim() : '';
    if (workspaceId === '') throw paramError('workspace_id');
    const ws = this.workspaces.find((item) => item.id === workspaceId) ?? null;
    if (!ws) throw mockError('WORKSPACE_NOT_FOUND', `No workspace with id ${workspaceId}`, { workspace_id: workspaceId });
    const state = this.gitStateFor(workspaceId);
    const connected = this.gitAuthState.connected;
    let blocked: string | undefined;
    if (!state.isRepo) blocked = 'not_a_git_repo';
    else if (state.remote.kind === 'other') blocked = 'unsupported_remote_host';
    else if (state.remote.kind === 'none') blocked = 'no_remote';
    else if (!connected) blocked = 'github_not_connected';
    return {
      is_repo: state.isRepo,
      workspace_id: workspaceId,
      remote: clone(state.remote),
      changes: clone(state.changes),
      github_connected: connected,
      auto_select_enabled: this.settingsValues.auto_select_enabled === true,
      ...(state.branch !== null ? { branch: state.branch } : {}),
      ...(state.defaultBranch !== null ? { default_branch: state.defaultBranch } : {}),
      ...(state.isRepo ? { is_protected_branch: state.isProtected } : {}),
      ...(state.diffSummary ? { diff_summary: clone(state.diffSummary) } : {}),
      ...(state.suggestedMessage ? { suggested_commit_message: state.suggestedMessage } : {}),
      ...(blocked ? { blocked_reason: blocked } : {}),
    };
  }

  /* ---------------------------- GitHub auth ---------------------------- */

  private gitAuthStatus(): GitAuthStatus {
    this.requireConsent();
    return this.gitAuthWire();
  }

  private gitAuthStartDeviceFlow(): DeviceFlowStart {
    this.requireConsent();
    if (!this.gitAuthState.appConfigured) {
      throw mockError('GITHUB_APP_NOT_CONFIGURED', 'GitHub App client id is not configured.');
    }
    if (this.devicePollScript === null) {
      this.devicePollScript = [{ state: 'pending' }, { state: 'authorized', login: 'elif-kaya' }];
    }
    return {
      user_code: 'WDJB-MJHT',
      verification_uri: 'https://github.com/login/device',
      expires_in: 900,
      interval: 1,
    };
  }

  private gitAuthPollDeviceFlow(): DeviceFlowPoll {
    this.requireConsent();
    const script = this.devicePollScript;
    if (!script || script.length === 0) {
      this.devicePollScript = null;
      return { state: 'expired' };
    }
    const poll = script.shift()!;
    if (poll.state === 'authorized') {
      this.gitAuthState.connected = true;
      this.gitAuthState.method = 'app';
      this.gitAuthState.login = poll.login ?? 'elif-kaya';
      this.devicePollScript = null;
      this.emitGitUpdated();
    } else if (poll.state === 'expired' || poll.state === 'denied' || poll.state === 'error') {
      this.devicePollScript = null;
    }
    return clone(poll);
  }

  private gitAuthSetPat(p: GitAuthSetPatParams): GitAuthStatus {
    this.requireConsent();
    const token = typeof p.token === 'string' ? p.token.trim() : '';
    if (token === '') throw paramError('token');
    // The token is validated and dropped: the mock never stores or echoes it.
    if (token.length < 20 || /^invalid/i.test(token) || token.startsWith('ghp_bad')) {
      throw mockError('GITHUB_AUTH_FAILED', 'GitHub rejected the personal access token.', {
        reason: 'invalid_token',
      });
    }
    this.gitAuthState.connected = true;
    this.gitAuthState.method = 'pat';
    this.gitAuthState.login = 'elif-kaya';
    this.emitGitUpdated();
    return this.gitAuthWire();
  }

  private gitAuthSignOut(): GitAuthStatus {
    this.requireConsent();
    this.gitAuthState.connected = false;
    this.gitAuthState.method = null;
    this.gitAuthState.login = null;
    this.devicePollScript = null;
    this.emitGitUpdated();
    return this.gitAuthWire();
  }

  /* ---------------------------- git approvals --------------------------- */

  private pushGitApproval(args: {
    approvalKind: MockGitApprovalKind;
    subjectType: 'git_action' | 'auto_plan_step';
    subjectId: string;
    sessionId: string;
    payload: Record<string, unknown>;
  }): { approvalId: string; payloadHash: string } {
    const payloadHash = mockSha256(JSON.stringify(args.payload));
    const approval: MockApproval = {
      approval_id: `approval-${++this.approvalSeq}`,
      session_id: args.sessionId,
      kind: args.approvalKind,
      subject_type: args.subjectType,
      subject_id: args.subjectId,
      status: 'pending',
      payload: clone(args.payload),
      payload_hash: payloadHash,
      confirmations: null,
      clientRequestId: null,
      requested_at: this.nowIso(),
      decided_at: null,
      decided_by: null,
      executed_at: null,
      invalidated_reason: null,
      result: null,
    };
    this.approvals.push(approval);
    return { approvalId: approval.approval_id, payloadHash };
  }

  private gitPrepareBranch(p: GitPrepareBranchParams): GitPrepareResult {
    this.requireConsent();
    const { ws, state } = this.resolveGitWorkspace(p.workspace_id);
    if (!state.isRepo) throw mockError('NOT_A_GIT_REPO', 'The folder is not a git repository.');
    const name = typeof p.name === 'string' ? p.name.trim() : '';
    const invalid = validateBranchName(name);
    if (invalid !== null) throw mockError('GIT_BRANCH_INVALID', invalid, { field: 'name' });
    if (state.branch === name) {
      throw mockError('GIT_BRANCH_INVALID', 'The branch already exists.', { field: 'name', reason: 'exists' });
    }
    const sessionId = readMockString(p.session_id) ?? this.ensureActiveSession(ws);
    const payload: GitBranchApprovalPayload = {
      kind: 'git_branch_create',
      workspace_id: ws.id,
      workspace_name: ws.name,
      session_id: sessionId,
      name,
      from_branch: state.branch ?? '—',
      remote: clone(state.remote),
      statements: [GIT_STATEMENTS_LINE],
    };
    const created = this.pushGitApproval({
      approvalKind: 'git_branch_create',
      subjectType: 'git_action',
      subjectId: `git-branch-${++this.approvalGitSeq}`,
      sessionId,
      payload: payload as unknown as Record<string, unknown>,
    });
    return { approval_id: created.approvalId, payload_hash: created.payloadHash, payload: clone(payload) };
  }

  private gitPrepareCommit(p: GitPrepareCommitParams): GitPrepareResult {
    this.requireConsent();
    const { ws, state } = this.resolveGitWorkspace(p.workspace_id);
    if (!state.isRepo) throw mockError('NOT_A_GIT_REPO', 'The folder is not a git repository.');
    const files = readMockStringArray(p.files);
    const message = typeof p.message === 'string' ? p.message.trim() : '';
    if (message === '') throw paramError('message');
    if (state.changes.length === 0) {
      throw mockError('GIT_NOTHING_TO_COMMIT', 'The working tree has no changes to commit.', {
        reason: 'working_tree_clean',
      });
    }
    if (files.length === 0) {
      throw mockError('GIT_NOTHING_TO_COMMIT', 'No files were selected for the commit.', {
        reason: 'no_files',
      });
    }
    const available = state.changes.map((change) => change.path);
    for (const file of files) {
      if (!available.includes(file)) {
        throw mockError('INVALID_PARAMS', `File '${file}' is not among the current workspace changes.`, {
          field: 'files',
          reason: 'file_not_changed',
          file,
        });
      }
    }
    const changes = state.changes.filter((change) => files.includes(change.path)).map((change) => clone(change));
    const sessionId = readMockString(p.session_id) ?? this.ensureActiveSession(ws);
    const payload: GitCommitApprovalPayload = {
      kind: 'git_commit',
      workspace_id: ws.id,
      workspace_name: ws.name,
      session_id: sessionId,
      files: [...new Set(files)],
      changes,
      branch: state.branch ?? '—',
      message,
      remote: clone(state.remote),
      diff_summary: mockGitChangesSummary(changes),
      statements: [GIT_STATEMENTS_LINE],
    };
    const created = this.pushGitApproval({
      approvalKind: 'git_commit',
      subjectType: 'git_action',
      subjectId: `git-commit-${++this.approvalGitSeq}`,
      sessionId,
      payload: payload as unknown as Record<string, unknown>,
    });
    return { approval_id: created.approvalId, payload_hash: created.payloadHash, payload: clone(payload) };
  }

  private gitPreparePush(p: GitPreparePushParams): GitPrepareResult {
    this.requireConsent();
    const { ws, state } = this.resolveGitWorkspace(p.workspace_id);
    if (!state.isRepo) throw mockError('NOT_A_GIT_REPO', 'The folder is not a git repository.');
    if (!this.gitAuthState.connected) throw mockError('GITHUB_NOT_CONNECTED', 'GitHub is not connected.');
    if (state.remote.kind !== 'github') throw mockError('GIT_ACTION_FAILED', 'A GitHub remote is required for push.');
    if (state.isProtected || state.branch === state.defaultBranch) {
      throw mockError('GITHUB_PROTECTED_BRANCH', 'The default branch is protected; Duyarga never pushes to it directly.', {
        branch: state.branch ?? '—',
        reason: 'default_branch',
        retryable: false,
      });
    }
    if (!state.lastCommitSha) throw mockError('GIT_ACTION_FAILED', 'There is no local commit to push.');
    const sessionId = readMockString(p.session_id) ?? this.ensureActiveSession(ws);
    const payload: GitPushApprovalPayload = {
      kind: 'git_push',
      workspace_id: ws.id,
      workspace_name: ws.name,
      session_id: sessionId,
      branch: state.branch ?? '—',
      remote: clone(state.remote),
      commit_sha: state.lastCommitSha,
      commit_subject: state.lastCommitSubject ?? '',
      statements: [GIT_STATEMENTS_LINE],
    };
    const created = this.pushGitApproval({
      approvalKind: 'git_push',
      subjectType: 'git_action',
      subjectId: `git-push-${++this.approvalGitSeq}`,
      sessionId,
      payload: payload as unknown as Record<string, unknown>,
    });
    return { approval_id: created.approvalId, payload_hash: created.payloadHash, payload: clone(payload) };
  }

  private gitPreparePr(p: GitPreparePrParams): GitPrepareResult {
    this.requireConsent();
    const { ws, state } = this.resolveGitWorkspace(p.workspace_id);
    if (!state.isRepo) throw mockError('NOT_A_GIT_REPO', 'The folder is not a git repository.');
    if (!this.gitAuthState.connected) throw mockError('GITHUB_NOT_CONNECTED', 'GitHub is not connected.');
    if (state.remote.kind !== 'github') throw mockError('GIT_ACTION_FAILED', 'A GitHub remote is required for a PR.');
    const title = typeof p.title === 'string' ? p.title.trim() : '';
    if (title === '') throw paramError('title');
    const body = typeof p.body === 'string' ? p.body : '';
    if (!state.lastCommitSha) throw mockError('GIT_ACTION_FAILED', 'There is no commit to open a PR from.');
    const files = state.committedFiles.length > 0 ? [...state.committedFiles] : state.changes.map((c) => c.path);
    const includeEvidence = p.include_evidence === true;
    const sessionId = readMockString(p.session_id) ?? this.ensureActiveSession(ws);
    const payload: GitPrApprovalPayload = {
      kind: 'git_pr_create',
      workspace_id: ws.id,
      workspace_name: ws.name,
      session_id: sessionId,
      title,
      body,
      head: state.branch ?? '—',
      base: state.defaultBranch ?? 'main',
      remote: clone(state.remote),
      files,
      commit_sha: state.lastCommitSha,
      include_evidence: includeEvidence,
      ...(includeEvidence ? { evidence_summary: this.evidenceSummary() } : {}),
      statements: [GIT_STATEMENTS_LINE],
    };
    const created = this.pushGitApproval({
      approvalKind: 'git_pr_create',
      subjectType: 'git_action',
      subjectId: `git-pr-${++this.approvalGitSeq}`,
      sessionId,
      payload: payload as unknown as Record<string, unknown>,
    });
    return { approval_id: created.approvalId, payload_hash: created.payloadHash, payload: clone(payload) };
  }

  private evidenceSummary(): string {
    return MOCK_GIT_EVIDENCE_SUMMARY;
  }

  private recordGitAction(action: GitAction, approvalId: string | null, workspaceId: string, sessionId: string): void {
    this.gitActions.push({ action, approvalId, workspaceId, sessionId });
  }

  private decideGitApproval(
    approval: MockApproval,
    decision: 'approve' | 'reject',
    now: string,
  ): ApprovalsDecideResult {
    const isAutoStep = approval.subject_type === 'auto_plan_step';
    const found = isAutoStep ? this.findAutoPlanStep(approval.subject_id) : null;
    const payload = approval.payload;
    const payloadKind = readMockString(payload.kind) ?? approval.kind;
    if (decision === 'reject') {
      approval.status = 'rejected';
      approval.decided_at = now;
      approval.decided_by = ACTIVE_ACCEPTED_BY;
      if (found) {
        // BE: a rejected step becomes `rejected`, later steps `stopped`, and the
        // plan is closed with `close_reason = "step_rejected"`.
        found.step.state = 'rejected';
        found.step.approval_id = undefined;
        this.stopAutoPlanAfter(found.plan, found.step);
        found.plan.plan.state = 'closed';
        found.plan.plan.closed_at = now;
        found.plan.plan.close_reason = 'step_rejected';
        this.emit(EVENTS.autoPlanUpdated, { plan_id: found.plan.plan.id });
        return {
          approval: this.approvalWire(approval),
          plan_id: found.plan.plan.id,
          step_id: found.step.id,
        };
      }
      return { approval: this.approvalWire(approval) };
    }
    const workspaceId =
      readMockString(payload.workspace_id) ?? found?.plan.workspaceId ?? this.activeWorkspaceId ?? '';
    const ws = this.workspaces.find((item) => item.id === workspaceId) ?? null;
    const state = this.gitStateFor(workspaceId);
    const sessionId =
      readMockString(payload.session_id) ??
      found?.plan.sessionId ??
      approval.session_id ??
      (ws ? this.ensureActiveSession(ws) : 'mock-session');
    const actionId = `git-action-${++this.gitActionSeq}`;
    const actionKind: GitActionKind =
      payloadKind === 'git_branch_create'
        ? 'branch_create'
        : payloadKind === 'git_commit'
          ? 'commit'
          : payloadKind === 'git_push'
            ? 'push'
            : 'pr_create';
    const action: GitAction = {
      id: actionId,
      session_id: sessionId,
      kind: actionKind,
      status: 'succeeded',
      started_at: now,
    };
    const payloadFiles = readMockStringArray(payload.files);
    let prId: string | undefined;
    let prNumber: number | undefined;
    let prUrl: string | undefined;
    let commitSha: string | undefined;
    try {
      if (payloadKind === 'git_commit' || payloadKind === 'git_pr_create') {
        const queued = this.gitContextChangeQueue.shift() === true;
        const currentFiles = state.changes.map((change) => change.path);
        // Every file listed in the approval must still be a working-tree change.
        const filesDiffer =
          payloadKind === 'git_commit' &&
          (payloadFiles.length === 0 || payloadFiles.some((file) => !currentFiles.includes(file)));
        if (queued || filesDiffer) {
          approval.status = 'invalidated';
          approval.invalidated_reason = 'files_changed';
          approval.decided_at = now;
          if (found) found.step.approval_id = undefined;
          throw mockError(
            'APPROVAL_CONTEXT_CHANGED',
            'The workspace files changed after the approval was prepared.',
            {
              approval_id: approval.approval_id,
              reason: 'files_changed',
              files: payloadKind === 'git_commit' ? currentFiles : [],
              retryable: true,
            },
          );
        }
      }
      if (payloadKind === 'git_branch_create') {
        const name = readMockString(payload.name) ?? '';
        if (name === '') throw mockError('GIT_BRANCH_INVALID', 'Branch name is empty.', { field: 'name' });
        state.branch = name;
        state.isProtected = name === state.defaultBranch;
        action.branch = name;
        action.output_summary = `Dal oluşturuldu: ${name}`;
      } else if (payloadKind === 'git_commit') {
        action.files = payloadFiles;
        action.branch = readMockString(payload.branch) ?? state.branch ?? '';
        if (state.changes.length === 0) throw mockError('GIT_NOTHING_TO_COMMIT', 'There is nothing to commit.');
        if (this.gitCommitFailureQueue.length > 0) {
          const summary = this.gitCommitFailureQueue.shift() ?? "pre-commit hook reddetti: lint hatası";
          throw mockError('GIT_COMMIT_FAILED', 'git commit failed.', { output_summary: summary });
        }
        const sha = GIT_MOCK_SHAS[this.gitCommitSeq % GIT_MOCK_SHAS.length]!;
        this.gitCommitSeq += 1;
        const selected = state.changes.filter((change) => payloadFiles.includes(change.path));
        const committed =
          selected.length > 0 ? selected.map((change) => change.path) : state.changes.map((change) => change.path);
        action.files = committed;
        state.changes = state.changes.filter((change) => !committed.includes(change.path));
        state.diffSummary = mockGitChangesSummary(state.changes);
        state.lastCommitSha = sha;
        state.lastCommitSubject = readMockString(payload.message) ?? '';
        state.pushed = false;
        state.pushedCommitSha = null;
        state.committedFiles = committed;
        action.commit_sha = sha;
        action.output_summary = `[${action.branch} ${sha}] ${state.lastCommitSubject}`;
        commitSha = sha;
      } else if (payloadKind === 'git_push') {
        if (!this.gitAuthState.connected) throw mockError('GITHUB_NOT_CONNECTED', 'GitHub is not connected.');
        action.branch = readMockString(payload.branch) ?? state.branch ?? '';
        action.remote = readMockString(payload.remote) ?? state.remote.name ?? 'origin';
        action.commit_sha = readMockString(payload.commit_sha) ?? state.lastCommitSha ?? '';
        if (state.isProtected) {
          throw mockError('GITHUB_PROTECTED_BRANCH', 'The target branch is protected.', {
            branch: action.branch,
          });
        }
        if (this.gitPushFailureQueue.length > 0) {
          const summary =
            this.gitPushFailureQueue.shift() ?? "non-fast-forward: uzak depoda yeni commit'ler var.";
          throw mockError('GIT_PUSH_FAILED', 'git push failed.', { output_summary: summary });
        }
        if (!state.lastCommitSha) throw mockError('GIT_ACTION_FAILED', 'There is no local commit to push.');
        state.pushed = true;
        state.pushedCommitSha = state.lastCommitSha;
        action.commit_sha = state.lastCommitSha;
        action.output_summary = `Push tamamlandı: ${action.branch} → ${action.remote}`;
        commitSha = state.lastCommitSha;
      } else if (payloadKind === 'git_pr_create') {
        if (!this.gitAuthState.connected) throw mockError('GITHUB_NOT_CONNECTED', 'GitHub is not connected.');
        if (state.remote.kind !== 'github') {
          throw mockError('GIT_ACTION_FAILED', 'A GitHub remote is required for a PR.');
        }
        const head = readMockString(payload.head) ?? state.branch ?? '';
        action.branch = head;
        action.commit_sha = readMockString(payload.commit_sha) ?? state.lastCommitSha ?? '';
        let existing =
          this.prRecords.find(
            (record) =>
              record.pr.workspace_id === workspaceId &&
              record.pr.head_branch === head &&
              record.pr.state === 'open',
          ) ?? null;
        const forced = this.prExistsQueue.shift() === true;
        if (!existing && forced) {
          // Simulate a PR that already exists on GitHub for this branch (#41).
          existing = {
            pr: this.createPrRecord({
              workspaceId,
              sessionId,
              title: readMockString(payload.title) ?? 'Açık PR',
              head,
              base: readMockString(payload.base) ?? state.defaultBranch ?? 'main',
              commitSha: action.commit_sha,
              numberOverride: 41,
              idOverride: 'pr-existing',
            }),
            sessionId,
          };
        }
        if (existing) {
          const number = existing.pr.number;
          const url = existing.pr.url;
          const existingId = existing.pr.id;
          action.pr_number = number;
          action.pr_url = url;
          throw mockError('GITHUB_PR_EXISTS', 'An open pull request already exists for this branch.', {
            pr_id: existingId,
            pr_number: number,
            pr_url: url,
          });
        }
        const created = this.createPrRecord({
          workspaceId,
          sessionId,
          title: readMockString(payload.title) ?? '',
          head,
          base: readMockString(payload.base) ?? state.defaultBranch ?? 'main',
          commitSha: action.commit_sha,
        });
        action.pr_number = created.number;
        action.pr_url = created.url;
        action.output_summary = `PR açıldı: #${created.number} — ${created.url}`;
        prId = created.id;
        prNumber = created.number;
        prUrl = created.url;
        commitSha = action.commit_sha;
        this.emit(EVENTS.ciUpdated, { pr_id: created.id, last_ci_status: created.last_ci_status });
      } else {
        throw mockError('GIT_ACTION_FAILED', `Unsupported git approval kind: ${payloadKind}`);
      }
      action.finished_at = this.nowIso();
      this.recordGitAction(action, approval.approval_id, workspaceId, sessionId);
      approval.status = 'executed';
      approval.decided_at = now;
      approval.decided_by = ACTIVE_ACCEPTED_BY;
      approval.executed_at = now;
      approval.result = clone(action);
      if (found) {
        found.step.state = 'succeeded';
        found.step.git_action_id = action.id;
        found.step.approval_id = approval.approval_id;
        found.step.error_message = undefined;
        found.step.result_summary = this.autoPlanStepResultSummary(found.step, action);
        this.updateAutoPlanAfterStep(found.plan, found.step, prId);
        this.emit(EVENTS.autoPlanUpdated, { plan_id: found.plan.plan.id });
      }
      this.emit(EVENTS.gitUpdated, { workspace_id: workspaceId });
      return {
        approval: this.approvalWire(approval),
        git_action_id: action.id,
        ...(commitSha ? { commit_sha: commitSha } : {}),
        ...(prId ? { pr_id: prId } : {}),
        ...(prNumber !== undefined ? { pr_number: prNumber } : {}),
        ...(prUrl ? { pr_url: prUrl } : {}),
        ...(found ? { plan_id: found.plan.plan.id, step_id: found.step.id } : {}),
      };
    } catch (error) {
      if (error instanceof MockError && error.code === 'APPROVAL_CONTEXT_CHANGED') throw error;
      if (error instanceof MockError) {
        const text = gitErrorMessage(error);
        action.status =
          error.code === 'GITHUB_PROTECTED_BRANCH' || error.code === 'GITHUB_PR_EXISTS' ? 'blocked' : 'failed';
        action.error_code = error.code;
        action.error_message = text;
        action.finished_at = this.nowIso();
        this.recordGitAction(action, approval.approval_id, workspaceId, sessionId);
        approval.status = 'failed';
        approval.decided_at = now;
        approval.decided_by = ACTIVE_ACCEPTED_BY;
        approval.result = clone(action);
        if (found) {
          found.step.state = 'failed';
          found.step.error_message = text;
          this.stopAutoPlanAfter(found.plan, found.step);
          found.plan.plan.state = 'stopped_failed';
          this.emit(EVENTS.autoPlanUpdated, { plan_id: found.plan.plan.id });
        }
        this.emit(EVENTS.gitUpdated, { workspace_id: workspaceId });
        throw mockError(error.code, error.message, {
          ...(error.details ?? {}),
          approval_id: approval.approval_id,
        });
      }
      throw error;
    }
  }

  /* ------------------------------ PR + CI ------------------------------- */

  private createPrRecord(args: {
    workspaceId: string;
    sessionId: string;
    title: string;
    head: string;
    base: string;
    commitSha: string;
    numberOverride?: number;
    idOverride?: string;
  }): PullRequestRecord {
    const seq = ++this.prSeq;
    const number = args.numberOverride ?? 41 + seq;
    const now = this.nowIso();
    const pr: PullRequestRecord = {
      id: args.idOverride ?? `pr-${seq}`,
      workspace_id: args.workspaceId,
      session_id: args.sessionId,
      number,
      url: `https://github.com/anadolulojistik/siparis-yonetimi/pull/${number}`,
      title: args.title,
      head_branch: args.head,
      base_branch: args.base,
      state: 'open',
      last_ci_status: 'pending',
      last_ci_checked_at: now,
      last_ci_summary: {
        overall: 'pending',
        checks: [
          { name: 'Derleme (.NET)', status: 'in_progress' },
          { name: 'Testleri çalıştır (.NET)', status: 'queued' },
          { name: 'Derleme (Angular)', status: 'in_progress' },
          { name: 'Testleri çalıştır (Angular)', status: 'queued' },
        ],
      },
    };
    this.prRecords.push({ pr, sessionId: args.sessionId });
    return pr;
  }

  private gitPrsList(p: GitPrsListParams): GitPrsListResult {
    this.requireConsent();
    const workspaceId = typeof p.workspace_id === 'string' ? p.workspace_id.trim() : '';
    if (workspaceId === '') throw paramError('workspace_id');
    const ws = this.workspaces.find((item) => item.id === workspaceId) ?? null;
    if (!ws) throw mockError('WORKSPACE_NOT_FOUND', `No workspace with id ${workspaceId}`, { workspace_id: workspaceId });
    const prs = this.prRecords
      .filter((record) => record.pr.workspace_id === workspaceId)
      .map((record) => record.pr)
      .sort((a, b) => b.number - a.number);
    return { prs: clone(prs) };
  }

  private gitPrRefreshCi(p: GitPrRefreshCiParams): PullRequestRecord {
    this.requireConsent();
    const prId = typeof p.pr_id === 'string' ? p.pr_id.trim() : '';
    if (prId === '') throw paramError('pr_id');
    const record = this.prRecords.find((item) => item.pr.id === prId) ?? null;
    if (!record) throw mockError('NOT_FOUND', `No pull request with id ${prId}`, { pr_id: prId });
    const pr = record.pr;
    const outcome = this.ciOutcomeQueue.shift() ?? 'passed';
    const now = this.nowIso();
    if (outcome === 'unknown') {
      // Last known status is kept; the failure is recorded in the summary.
      pr.last_ci_summary = {
        overall: 'unknown',
        checks: pr.last_ci_summary ? clone(pr.last_ci_summary.checks) : [],
        error: 'Bağlantı kurulamadı (ağ hatası).',
      };
    } else if (outcome === 'pending') {
      pr.last_ci_status = 'pending';
      pr.last_ci_checked_at = now;
      pr.last_ci_summary = {
        overall: 'pending',
        checks: [
          { name: 'Derleme (.NET)', status: 'completed', conclusion: 'success' },
          { name: 'Testleri çalıştır (.NET)', status: 'in_progress' },
          { name: 'Derleme (Angular)', status: 'in_progress' },
          { name: 'Testleri çalıştır (Angular)', status: 'queued' },
        ],
      };
    } else if (outcome === 'passed') {
      pr.last_ci_status = 'passed';
      pr.last_ci_checked_at = now;
      pr.last_ci_summary = {
        overall: 'passed',
        checks: [
          { name: 'Derleme (.NET)', status: 'completed', conclusion: 'success' },
          { name: 'Testleri çalıştır (.NET)', status: 'completed', conclusion: 'success' },
          { name: 'Derleme (Angular)', status: 'completed', conclusion: 'success' },
          { name: 'Testleri çalıştır (Angular)', status: 'completed', conclusion: 'success' },
        ],
      };
    } else {
      const failedUrl = `https://github.com/anadolulojistik/siparis-yonetimi/actions/runs/1042/job/67890`;
      pr.last_ci_status = 'failed';
      pr.last_ci_checked_at = now;
      pr.last_ci_summary = {
        overall: 'failed',
        failed_step_name: 'Testleri çalıştır (.NET)',
        failed_step_url: failedUrl,
        failed_step_summary: '1 test kaldı: Import_Json_Dosyasi_Siparis_Uretir',
        checks: [
          { name: 'Derleme (.NET)', status: 'completed', conclusion: 'success' },
          { name: 'Testleri çalıştır (.NET)', status: 'completed', conclusion: 'failure', url: failedUrl },
          { name: 'Derleme (Angular)', status: 'completed', conclusion: 'success' },
          { name: 'Testleri çalıştır (Angular)', status: 'completed', conclusion: 'success' },
        ],
      };
    }
    this.emit(EVENTS.ciUpdated, { pr_id: pr.id, last_ci_status: pr.last_ci_status });
    this.syncAutoPlanCiWatch(pr);
    return clone(pr);
  }

  private syncAutoPlanCiWatch(pr: PullRequestRecord): void {
    if (pr.last_ci_status !== 'passed' && pr.last_ci_status !== 'failed') return;
    for (const record of this.autoPlans) {
      if (record.plan.workspace_id !== pr.workspace_id) continue;
      const step = record.plan.steps.find(
        (item) => item.kind === 'ci_watch' && item.params.pr_id === pr.id,
      );
      if (!step || (step.state !== 'running' && step.state !== 'approved' && step.state !== 'awaiting_approval')) {
        continue;
      }
      step.state = 'succeeded';
      step.error_message = undefined;
      step.result_summary = autoPlanCiResultSummary(pr);
      this.refreshAutoPlanCompletion(record);
      this.emit(EVENTS.autoPlanUpdated, { plan_id: record.plan.id });
    }
  }

  /* -------------------------- auto select plan -------------------------- */

  private autoPlanEnabled(): boolean {
    return this.settingsValues.auto_select_enabled === true;
  }

  private findAutoPlan(planId: string): MockAutoPlanRecord | null {
    return this.autoPlans.find((record) => record.plan.id === planId) ?? null;
  }

  private findAutoPlanStep(stepId: string): { plan: MockAutoPlanRecord; step: AutoPlanStep } | null {
    for (const record of this.autoPlans) {
      const step = record.plan.steps.find((item) => item.id === stepId);
      if (step) return { plan: record, step };
    }
    return null;
  }

  private stopAutoPlanAfter(record: MockAutoPlanRecord, step: AutoPlanStep): void {
    for (const item of record.plan.steps) {
      if (item.ord > step.ord && (item.state === 'awaiting_approval' || item.state === 'approved')) {
        item.state = 'stopped';
        if (item.approval_id) {
          const pending = this.approvals.find((a) => a.approval_id === item.approval_id);
          if (pending && pending.status === 'pending') {
            pending.status = 'cancelled';
            pending.decided_at = this.nowIso();
            pending.decided_by = ACTIVE_ACCEPTED_BY;
          }
          item.approval_id = undefined;
        }
      }
    }
  }

  private refreshAutoPlanCompletion(record: MockAutoPlanRecord): void {
    const plan = record.plan;
    const actionable = plan.steps.filter((step) => step.state !== 'skipped');
    if (actionable.length > 0 && actionable.every((step) => step.state === 'succeeded')) {
      plan.state = 'completed';
    }
  }

  private updateAutoPlanAfterStep(record: MockAutoPlanRecord, step: AutoPlanStep, prId?: string): void {
    const plan = record.plan;
    if (plan.state === 'proposed') plan.state = 'in_progress';
    if (step.kind === 'pr_create' && prId) {
      const ciStep = plan.steps.find((item) => item.kind === 'ci_watch');
      if (
        ciStep &&
        (ciStep.state === 'awaiting_approval' || ciStep.state === 'approved' || ciStep.state === 'running')
      ) {
        ciStep.params = { ...ciStep.params, pr_id: prId };
        ciStep.state = 'running';
      }
    }
    this.refreshAutoPlanCompletion(record);
  }

  private autoPlanStepResultSummary(step: AutoPlanStep, action: GitAction): string {
    switch (step.kind) {
      case 'branch_create':
        return `Dal oluşturuldu: ${step.params.branch ?? action.branch ?? '—'}`;
      case 'commit':
        return `Commit oluşturuldu: ${gitShortSha(action.commit_sha)} (${action.branch ?? step.params.branch ?? '—'})`;
      case 'push':
        return `Push tamamlandı: ${action.branch ?? step.params.branch ?? '—'} → ${action.remote ?? step.params.remote ?? 'origin'}`;
      case 'pr_create':
        return action.pr_number !== undefined
          ? `PR açıldı: #${action.pr_number}${action.pr_url ? ` — ${action.pr_url}` : ''}`
          : 'PR açıldı';
      default:
        return '';
    }
  }

  private cancelPlanApprovals(record: MockAutoPlanRecord): void {
    const now = this.nowIso();
    for (const step of record.plan.steps) {
      if (!step.approval_id) continue;
      const approval = this.approvals.find((a) => a.approval_id === step.approval_id);
      if (approval && approval.status === 'pending') {
        approval.status = 'cancelled';
        approval.decided_at = now;
        approval.decided_by = ACTIVE_ACCEPTED_BY;
      }
    }
  }

  private autoPlanGenerate(p: AutoPlanGenerateParams): AutoPlan {
    this.requireConsent();
    if (!this.autoPlanEnabled()) {
      throw mockError('AUTO_SELECT_DISABLED', '"auto select" mode is disabled.');
    }
    const ws = this.activeWorkspace();
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const state = this.gitStateFor(ws.id);
    if (!state.isRepo) throw mockError('NOT_A_GIT_REPO', 'The folder is not a git repository.');
    const sessionId = readMockString(p.session_id) ?? this.ensureActiveSession(ws);
    const clean = state.changes.length === 0;
    const onFeatureBranch = state.branch !== null && !state.isProtected && state.branch !== state.defaultBranch;
    const headBranch = onFeatureBranch && state.branch !== null ? state.branch : MOCK_GIT_SUGGESTED_BRANCH;
    const suggestedMessage = state.suggestedMessage ?? MOCK_GIT_SUGGESTED_MESSAGE;
    const files = state.changes.map((change) => change.path);
    const base = state.defaultBranch ?? MOCK_GIT_DEFAULT_BRANCH;
    const steps: AutoPlanStep[] = [];
    const addStep = (
      kind: AutoPlanStepKind,
      ord: number,
      stepState: AutoPlanStep['state'],
      params: AutoPlanStepParams,
    ): void => {
      steps.push({
        id: `plan-step-${++this.autoPlanStepSeq}`,
        ord,
        kind,
        params,
        params_edited: false,
        state: stepState,
      });
    };
    // Shapes follow BE `cmd_auto_plan_generate` (machine skip reasons; no branch in commit/pr params).
    // 1) branch_create — skipped when the tree is clean or already on a feature branch.
    if (onFeatureBranch) addStep('branch_create', 1, 'skipped', { reason: 'already_on_feature_branch' });
    else if (clean) addStep('branch_create', 1, 'skipped', { reason: 'working_tree_clean' });
    else
      addStep('branch_create', 1, 'awaiting_approval', {
        branch: MOCK_GIT_SUGGESTED_BRANCH,
      });
    // 2) commit
    if (clean) addStep('commit', 2, 'skipped', { reason: 'working_tree_clean' });
    else addStep('commit', 2, 'awaiting_approval', { files, message: suggestedMessage });
    // 3) push
    if (clean) addStep('push', 3, 'skipped', { reason: 'working_tree_clean' });
    else
      addStep('push', 3, 'awaiting_approval', {
        branch: headBranch,
        remote: state.remote.name ?? 'origin',
      });
    // 4) pr_create
    if (clean) addStep('pr_create', 4, 'skipped', { reason: 'working_tree_clean' });
    else
      addStep('pr_create', 4, 'awaiting_approval', {
        title: suggestedMessage,
        body: `${MOCK_PR_BODY}\n\n- ${files.length} dosya değişti\n- Commit mesajı: ${suggestedMessage}`,
        include_evidence: true,
        base,
      });
    // 5) ci_watch — no approval; starts once the PR exists.
    if (clean) addStep('ci_watch', 5, 'skipped', { reason: 'working_tree_clean' });
    else addStep('ci_watch', 5, 'awaiting_approval', {});
    const nowIso = this.nowIso();
    const plan: AutoPlan = {
      id: `plan-${++this.autoPlanSeq}`,
      session_id: sessionId,
      workspace_id: ws.id,
      state: clean ? 'completed' : 'proposed',
      base_head_sha: state.lastCommitSha ?? 'base-0000000',
      created_at: nowIso,
      ...(clean ? { closed_at: nowIso, close_reason: 'nothing_to_do' } : {}),
      steps,
    };
    this.autoPlans.push({ plan, workspaceId: ws.id, sessionId });
    this.emit(EVENTS.autoPlanUpdated, { plan_id: plan.id });
    return clone(plan);
  }

  private autoPlanGet(p: AutoPlanIdParams): AutoPlan {
    this.requireConsent();
    const planId = typeof p.plan_id === 'string' ? p.plan_id.trim() : '';
    if (planId === '') throw paramError('plan_id');
    const record = this.findAutoPlan(planId);
    if (!record) throw mockError('AUTO_PLAN_NOT_FOUND', `No auto plan with id ${planId}`, { plan_id: planId });
    return clone(record.plan);
  }

  private autoPlanEditStep(p: AutoPlanEditStepParams): AutoPlanStep {
    this.requireConsent();
    const stepId = typeof p.step_id === 'string' ? p.step_id.trim() : '';
    if (stepId === '') throw paramError('step_id');
    const found = this.findAutoPlanStep(stepId);
    if (!found) throw mockError('AUTO_PLAN_NOT_FOUND', `No auto plan step with id ${stepId}`, { step_id: stepId });
    const { plan, step } = found;
    if (plan.plan.state !== 'proposed' && plan.plan.state !== 'in_progress') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'The plan is not active.', {
        plan_id: plan.plan.id,
        state: plan.plan.state,
      });
    }
    if (step.state !== 'awaiting_approval' || step.kind === 'ci_watch') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'The step is not awaiting approval.', {
        step_id: stepId,
        state: step.state,
      });
    }
    const edit = (p.params ?? {}) as AutoPlanStepEditParams;
    const next: AutoPlanStepParams = { ...step.params };
    const gitState = this.gitStateFor(plan.workspaceId);
    if (step.kind === 'branch_create') {
      if (edit.branch !== undefined) {
        const branch = String(edit.branch).trim();
        const invalid = validateBranchName(branch);
        if (invalid !== null || branch === gitState.branch) {
          throw mockError('GIT_BRANCH_INVALID', invalid ?? 'The branch already exists.', { field: 'branch' });
        }
        next.branch = branch;
      }
    } else if (step.kind === 'commit') {
      if (edit.message !== undefined) {
        const message = String(edit.message).trim();
        if (message === '') throw paramError('message');
        if (message.length > 2000) throw mockError('INVALID_PARAMS', 'Commit message is too long.', { field: 'message' });
        next.message = message;
      }
      if (edit.files !== undefined) {
        const files = readMockStringArray(edit.files);
        if (files.length === 0) throw paramError('files');
        const available = gitState.changes.map((change) => change.path);
        if (!files.every((file) => available.includes(file))) {
          throw mockError('INVALID_PARAMS', 'Unknown files for this commit step.', { field: 'files' });
        }
        next.files = [...new Set(files)];
      }
    } else if (step.kind === 'push') {
      if (edit.remote !== undefined) {
        const remote = String(edit.remote).trim();
        if (remote === '') throw paramError('remote');
        next.remote = remote;
      }
    } else if (step.kind === 'pr_create') {
      if (edit.title !== undefined) {
        const title = String(edit.title).trim();
        if (title === '') throw paramError('title');
        next.title = title;
      }
      if (edit.body !== undefined) next.body = String(edit.body);
      if (edit.include_evidence !== undefined) next.include_evidence = edit.include_evidence === true;
    }
    step.params = next;
    step.params_edited = true;
    if (step.approval_id) {
      const pending = this.approvals.find((a) => a.approval_id === step.approval_id);
      if (pending && pending.status === 'pending') {
        pending.status = 'cancelled';
        pending.decided_at = this.nowIso();
        pending.decided_by = ACTIVE_ACCEPTED_BY;
      }
      step.approval_id = undefined;
    }
    this.emit(EVENTS.autoPlanUpdated, { plan_id: plan.plan.id });
    // BE returns the updated step DTO from `autoPlan.editStep`.
    return clone(step);
  }

  private autoPlanPrepareStep(p: AutoPlanStepIdParams): AutoPlanPrepareStepResult {
    this.requireConsent();
    const stepId = typeof p.step_id === 'string' ? p.step_id.trim() : '';
    if (stepId === '') throw paramError('step_id');
    const found = this.findAutoPlanStep(stepId);
    if (!found) throw mockError('AUTO_PLAN_NOT_FOUND', `No auto plan step with id ${stepId}`, { step_id: stepId });
    const { plan, step } = found;
    if (plan.plan.state !== 'proposed' && plan.plan.state !== 'in_progress') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'The plan is not active.', {
        plan_id: plan.plan.id,
        state: plan.plan.state,
      });
    }
    if (step.kind === 'ci_watch' || step.state !== 'awaiting_approval') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'The step cannot be prepared in its current state.', {
        step_id: stepId,
        state: step.state,
      });
    }
    if (
      plan.plan.steps.some(
        (item) => item.ord < step.ord && item.state !== 'succeeded' && item.state !== 'skipped',
      )
    ) {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'A previous step of the plan has not succeeded yet.', {
        step_id: stepId,
        reason: 'previous_step_not_succeeded',
      });
    }
    const ws = this.workspaces.find((item) => item.id === plan.workspaceId) ?? null;
    if (!ws) throw mockError('NO_ACTIVE_WORKSPACE', 'No active workspace is selected.');
    const gitState = this.gitStateFor(plan.workspaceId);
    const params = step.params;
    const approvalKind: MockGitApprovalKind =
      step.kind === 'branch_create'
        ? 'git_branch_create'
        : step.kind === 'commit'
          ? 'git_commit'
          : step.kind === 'push'
            ? 'git_push'
            : 'git_pr_create';
    let payload: Record<string, unknown>;
    if (step.kind === 'branch_create') {
      const branch = params.branch ?? MOCK_GIT_SUGGESTED_BRANCH;
      payload = {
        kind: 'git_branch_create',
        workspace_id: ws.id,
        workspace_name: ws.name,
        session_id: plan.sessionId,
        name: branch,
        from_branch: gitState.branch ?? '—',
        remote: clone(gitState.remote),
        statements: [GIT_STATEMENTS_LINE],
      } satisfies GitBranchApprovalPayload as unknown as Record<string, unknown>;
    } else if (step.kind === 'commit') {
      const files = params.files ?? [];
      if (gitState.changes.length === 0) throw mockError('GIT_NOTHING_TO_COMMIT', 'There is nothing to commit.');
      const currentFiles = gitState.changes.map((change) => change.path);
      if (files.length === 0 || !files.every((file) => currentFiles.includes(file))) {
        throw mockError('APPROVAL_CONTEXT_CHANGED', 'The workspace files changed since the plan was prepared.', {
          step_id: stepId,
          reason: 'files_changed',
          files: currentFiles,
          retryable: true,
        });
      }
      const changes = gitState.changes
        .filter((change) => files.includes(change.path))
        .map((change) => clone(change));
      payload = {
        kind: 'git_commit',
        workspace_id: ws.id,
        workspace_name: ws.name,
        session_id: plan.sessionId,
        files: [...files],
        changes,
        branch: params.branch ?? gitState.branch ?? '—',
        message: params.message ?? MOCK_GIT_SUGGESTED_MESSAGE,
        remote: clone(gitState.remote),
        diff_summary: mockGitChangesSummary(changes),
        statements: [GIT_STATEMENTS_LINE],
      } satisfies GitCommitApprovalPayload as unknown as Record<string, unknown>;
    } else if (step.kind === 'push') {
      if (!gitState.lastCommitSha) {
        throw mockError('GIT_ACTION_FAILED', 'There is no local commit to push; approve the commit step first.');
      }
      payload = {
        kind: 'git_push',
        workspace_id: ws.id,
        workspace_name: ws.name,
        session_id: plan.sessionId,
        branch: params.branch ?? gitState.branch ?? '—',
        remote: clone(gitState.remote),
        commit_sha: gitState.lastCommitSha,
        commit_subject: gitState.lastCommitSubject ?? '',
        statements: [GIT_STATEMENTS_LINE],
      } satisfies GitPushApprovalPayload as unknown as Record<string, unknown>;
    } else {
      const includeEvidence = params.include_evidence !== false;
      payload = {
        kind: 'git_pr_create',
        workspace_id: ws.id,
        workspace_name: ws.name,
        session_id: plan.sessionId,
        title: params.title ?? MOCK_GIT_SUGGESTED_MESSAGE,
        body: params.body ?? '',
        head: params.branch ?? gitState.branch ?? '—',
        base: params.base ?? gitState.defaultBranch ?? MOCK_GIT_DEFAULT_BRANCH,
        remote: clone(gitState.remote),
        files: gitState.committedFiles.length > 0 ? [...gitState.committedFiles] : gitState.changes.map((c) => c.path),
        commit_sha: gitState.lastCommitSha ?? '0000000',
        include_evidence: includeEvidence,
        ...(includeEvidence ? { evidence_summary: this.evidenceSummary() } : {}),
        statements: [GIT_STATEMENTS_LINE],
      } satisfies GitPrApprovalPayload as unknown as Record<string, unknown>;
    }
    if (step.approval_id) {
      const pending = this.approvals.find((a) => a.approval_id === step.approval_id);
      if (pending && pending.status === 'pending') {
        pending.status = 'cancelled';
        pending.decided_at = this.nowIso();
        pending.decided_by = ACTIVE_ACCEPTED_BY;
      }
      step.approval_id = undefined;
    }
    const created = this.pushGitApproval({
      approvalKind,
      subjectType: 'auto_plan_step',
      subjectId: step.id,
      sessionId: plan.sessionId,
      payload,
    });
    step.approval_id = created.approvalId;
    this.emit(EVENTS.autoPlanUpdated, { plan_id: plan.plan.id });
    return {
      approval_id: created.approvalId,
      step_id: step.id,
      plan_id: plan.plan.id,
      kind: step.kind,
      payload_hash: created.payloadHash,
      payload: clone(payload),
    };
  }

  private autoPlanRetryStep(p: AutoPlanStepIdParams): AutoPlanStep {
    this.requireConsent();
    const stepId = typeof p.step_id === 'string' ? p.step_id.trim() : '';
    if (stepId === '') throw paramError('step_id');
    const found = this.findAutoPlanStep(stepId);
    if (!found) throw mockError('AUTO_PLAN_NOT_FOUND', `No auto plan step with id ${stepId}`, { step_id: stepId });
    const { plan, step } = found;
    if (step.state !== 'failed') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'Only a failed step can be retried.', {
        step_id: stepId,
        state: step.state,
      });
    }
    if (plan.plan.state !== 'stopped_failed') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'Only a stopped plan can retry a step.', {
        plan_id: plan.plan.id,
        state: plan.plan.state,
      });
    }
    step.state = 'awaiting_approval';
    step.error_message = undefined;
    step.result_summary = undefined;
    step.approval_id = undefined;
    for (const item of plan.plan.steps) {
      if (item.ord > step.ord && item.state === 'stopped') {
        item.state = 'awaiting_approval';
        item.error_message = undefined;
        item.approval_id = undefined;
      }
    }
    plan.plan.state = 'proposed';
    plan.plan.closed_at = undefined;
    plan.plan.close_reason = undefined;
    this.emit(EVENTS.autoPlanUpdated, { plan_id: plan.plan.id });
    // BE returns the updated step DTO from `autoPlan.retryStep`.
    return clone(step);
  }

  private autoPlanRejectAll(p: AutoPlanIdParams): AutoPlan {
    this.requireConsent();
    const planId = typeof p.plan_id === 'string' ? p.plan_id.trim() : '';
    if (planId === '') throw paramError('plan_id');
    const record = this.findAutoPlan(planId);
    if (!record) throw mockError('AUTO_PLAN_NOT_FOUND', `No auto plan with id ${planId}`, { plan_id: planId });
    const state = record.plan.state;
    if (state !== 'proposed' && state !== 'in_progress' && state !== 'stopped_failed') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'The plan cannot be rejected in its current state.', {
        plan_id: planId,
        state,
      });
    }
    this.cancelPlanApprovals(record);
    for (const step of record.plan.steps) {
      if (step.state === 'awaiting_approval') {
        step.state = 'rejected';
        step.error_message = 'Kullanıcı tüm planı reddetti.';
      } else if (step.state === 'approved' || step.state === 'running' || step.state === 'failed') {
        step.state = 'stopped';
      }
    }
    record.plan.state = 'rejected';
    record.plan.closed_at = this.nowIso();
    record.plan.close_reason = 'rejected_all';
    this.emit(EVENTS.autoPlanUpdated, { plan_id: record.plan.id });
    return clone(record.plan);
  }

  private autoPlanClose(p: AutoPlanIdParams): AutoPlan {
    this.requireConsent();
    const planId = typeof p.plan_id === 'string' ? p.plan_id.trim() : '';
    if (planId === '') throw paramError('plan_id');
    const record = this.findAutoPlan(planId);
    if (!record) throw mockError('AUTO_PLAN_NOT_FOUND', `No auto plan with id ${planId}`, { plan_id: planId });
    // BE close is idempotent on an already closed plan.
    if (record.plan.state === 'closed') return clone(record.plan);
    const state = record.plan.state;
    if (state !== 'proposed' && state !== 'in_progress' && state !== 'stopped_failed') {
      throw mockError('AUTO_PLAN_INVALID_STATE', 'The plan cannot be closed in its current state.', {
        plan_id: planId,
        state,
      });
    }
    this.cancelPlanApprovals(record);
    for (const step of record.plan.steps) {
      if (step.state === 'awaiting_approval' || step.state === 'approved' || step.state === 'running') {
        step.state = 'stopped';
      }
    }
    record.plan.state = 'closed';
    record.plan.closed_at = this.nowIso();
    record.plan.close_reason = 'user_closed';
    this.emit(EVENTS.autoPlanUpdated, { plan_id: record.plan.id });
    return clone(record.plan);
  }
}

/* ----------------------- Round 11 module-level helpers --------------------- */

/** Deterministic commit SHAs for approved mock commits (first commit is `a3f9c21`). */
const GIT_MOCK_SHAS: readonly string[] = ['a3f9c21', 'b7d2e14', 'c9e4a82'];

function readMockString(value: unknown): string | null {
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function readMockStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const out: string[] = [];
  for (const item of value) {
    if (typeof item === 'string' && item.trim() !== '' && !out.includes(item)) out.push(item);
  }
  return out;
}

/* ----------------------- Round 4 module-level helpers ---------------------- */

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** Deterministic 64-hex stand-in hash (mock only). */
function mockSha256(text: string): string {
  let hash = 0x811c9dc5;
  let out = '';
  for (let round = 0; round < 4; round += 1) {
    for (let i = 0; i < text.length + round; i += 1) {
      const code = text.charCodeAt(i % Math.max(text.length, 1)) + round + i;
      hash ^= code & 0xff;
      hash = Math.imul(hash, 0x01000193) >>> 0;
    }
    out += hash.toString(16).padStart(8, '0');
  }
  return out.repeat(2).slice(0, 64);
}

/** Decision history option for a fix row: `solve` (Çöz) vs `apply_own` (Kendi önerimi uygula). */
function decisionOptionForFix(origin: string | undefined): 'solve' | 'apply_own' {
  return origin === 'ai_solve' ? 'solve' : 'apply_own';
}

function field(label: string, value: string): ReportField {
  return { label, value };
}

function packLine(versions: Record<string, string | undefined>): string {
  const parts = Object.keys(versions)
    .sort()
    .map((id) => `${id} ${versions[id]}`);
  return parts.length > 0 ? parts.join(', ') : 'bilinmiyor';
}

function countStatus(findings: readonly FindingDetail[], status: string): number {
  return findings.filter((finding) => finding.status === status).length;
}

const MOCK_SEVERITY_RANK: Record<Severity, number> = {
  critical: 5,
  high: 4,
  medium: 3,
  low: 2,
  info: 1,
  unknown: 0,
};

function mockSeverityCounts(findings: readonly { severity: Severity }[]): Record<Severity, number> {
  const counts = { critical: 0, high: 0, medium: 0, low: 0, info: 0, unknown: 0 } as Record<Severity, number>;
  for (const finding of findings) counts[finding.severity] += 1;
  return counts;
}

function mockStatusCounts(findings: readonly { status: string }[]): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const status of FINDING_STATUS_ORDER) counts[status] = 0;
  for (const finding of findings) counts[finding.status] = (counts[finding.status] ?? 0) + 1;
  return counts;
}

function mockHighestSeverity(findings: readonly { severity: Severity }[]): Severity | null {
  let highest: Severity | null = null;
  for (const finding of findings) {
    if (highest === null || MOCK_SEVERITY_RANK[finding.severity] > MOCK_SEVERITY_RANK[highest]) {
      highest = finding.severity;
    }
  }
  return highest;
}

/** Architecture §14.1 group order: highest severity -> count desc -> title (tr-TR) -> key. */
function mockSortGroups(groups: ReportGroup[]): ReportGroup[] {
  return groups.sort((a, b) => {
    const rankA = a.highest_severity ? MOCK_SEVERITY_RANK[a.highest_severity] : -1;
    const rankB = b.highest_severity ? MOCK_SEVERITY_RANK[b.highest_severity] : -1;
    if (rankB !== rankA) return rankB - rankA;
    if (b.count !== a.count) return b.count - a.count;
    const titleDiff = a.title.localeCompare(b.title, 'tr');
    return titleDiff !== 0 ? titleDiff : a.key.localeCompare(b.key);
  });
}

function mockStatusLine(counts: Record<string, number | undefined> | undefined): string {
  if (!counts) return '—';
  const parts = FINDING_STATUS_ORDER.filter((status) => (counts[status] ?? 0) > 0).map(
    (status) => `${FINDING_STATUS_LABELS[status]} ${counts[status]}`,
  );
  return parts.length > 0 ? parts.join(', ') : '—';
}

function reportDecisionLine(decision: FindingDetail['decision_history'][number]): string {
  const parts = [formatDateTime(decision.decided_at), decision.decided_by, decisionOptionLabel(decision.option)];
  if (decision.own_proposal_text) parts.push(`Talimat: ${decision.own_proposal_text}`);
  if (decision.user_note) parts.push(`Not: ${decision.user_note}`);
  const outcomeLabel =
    decision.outcome === 'verified'
      ? 'doğrulandı'
      : decision.outcome === 'still_open'
        ? 'hâlâ açık'
        : decision.outcome === 'unverified'
          ? 'düzeltildi (doğrulanmadı)'
          : decision.outcome === 'reverted'
            ? 'geri alındı'
            : decision.outcome === 'applied'
              ? 'uygulandı'
              : null;
  if (outcomeLabel) parts.push(outcomeLabel);
  return parts.join(' • ');
}

function fixOriginLabel(origin: string): string {
  const labels: Record<string, string> = {
    ai_solve: "AI düzeltmesi (Çöz)",
    ai_own_proposal: 'Kendi önerimi uygula (AI ile diff)',
    user_edited: 'Kendi önerimi uygula (kullanıcı düzenlemesi)',
    ai_test_fix: 'AI test düzeltmesi',
    ai_update_fix: 'AI güncelleme düzeltmesi',
  };
  return labels[origin] ?? origin;
}

function testRerunOutcomeLabel(outcome: string | null | undefined): string {
  if (outcome === 'passed') return 'geçti';
  if (outcome === 'failed') return 'kaldı';
  if (outcome === 'skipped') return 'atlandı';
  return '—';
}

function testFixResultText(detail: FixDetail): string {
  if (detail.state !== 'applied' && detail.state !== 'reverted') {
    return FIX_STATE_LABELS[detail.state as keyof typeof FIX_STATE_LABELS] ?? detail.state;
  }
  if (detail.rescan_outcome === 'verified') return 'düzeltildi ve doğrulandı';
  if (detail.rescan_outcome === 'still_open') {
    return detail.rerun_outcome === 'skipped'
      ? 'hâlâ başarısız (test atlandı; doğrulanmış sayılmaz)'
      : 'hâlâ başarısız';
  }
  if (detail.rescan_outcome === 'unverified') return 'doğrulanamadı';
  return '—';
}

function approvalStatusLabel(status: string): string {
  const labels: Record<string, string> = {
    pending: 'onay bekliyor',
    approved: 'onaylandı',
    rejected: 'reddedildi',
    invalidated: 'geçersiz',
    executed: 'onaylandı ve uygulandı',
    failed: 'başarısız',
    cancelled: 'iptal edildi',
  };
  return labels[status] ?? status;
}

function rescanStatusLabel(status: string): string {
  const labels: Record<string, string> = {
    completed: 'tamamlandı',
    failed: 'tamamlanamadı',
    cancelled: 'iptal edildi',
  };
  return labels[status] ?? status;
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

/** Deterministic stand-in document text for a report export (mock only, never written to disk). */
function renderMockReport(content: ReportContent, format: ReportFormat): string {
  if (format === 'markdown') {
    const lines: string[] = [
      `# Kanıt raporu — ${content.session_title}`,
      '',
      `Oluşturulma: ${content.generated_at}`,
      '',
    ];
    for (const section of content.sections) {
      lines.push(`## ${section.title}`, '');
      for (const item of section.items) {
        lines.push(`### ${item.title}`, '');
        for (const f of item.fields) lines.push(`- **${f.label}:** ${f.value}`);
        if (item.body) lines.push('', '```', item.body, '```');
        lines.push('');
      }
      for (const group of section.groups) {
        lines.push(`### ${group.title} — ${group.count} bulgu`, '');
        lines.push(
          `_${formatGroupSummary({
            highestSeverity: group.highest_severity ?? null,
            severityCounts: group.severity_counts,
            statusCounts: group.status_counts ?? null,
          })}_`,
          '',
        );
        for (const table of group.tables) {
          lines.push(`#### ${table.title}`, '');
          lines.push(`| ${table.columns.join(' | ')} |`);
          lines.push(`| ${table.columns.map(() => '---').join(' | ')} |`);
          for (const row of table.rows) lines.push(`| ${row.join(' | ')} |`);
          lines.push('');
        }
      }
    }
    return lines.join('\n');
  }
  const label = reportFormatLabel(format);
  const sectionsHtml = content.sections
    .map(
      (section) =>
        `<section><h2>${escapeHtml(section.title)}</h2>${section.items
          .map(
            (item) =>
              `<article><h3>${escapeHtml(item.title)}</h3><dl>${item.fields
                .map((f) => `<dt>${escapeHtml(f.label)}</dt><dd>${escapeHtml(f.value)}</dd>`)
                .join('')}</dl></article>`,
          )
          .join('')}${section.tables
          .map(
            (table) =>
              `<h3>${escapeHtml(table.title)}</h3><table><thead><tr>${table.columns
                .map((column) => `<th>${escapeHtml(column)}</th>`)
                .join('')}</tr></thead><tbody>${table.rows
                .map(
                  (row) =>
                    `<tr>${row.map((cell) => `<td>${escapeHtml(cell)}</td>`).join('')}</tr>`,
                )
                .join('')}</tbody></table>`,
          )
          .join('')}${section.groups
          .map(
            (group) =>
              `<section class="group" id="grup-${escapeHtml(group.key)}"><h3>${escapeHtml(
                group.title,
              )} — ${group.count} bulgu</h3><p class="note">${escapeHtml(
                formatGroupSummary({
                  highestSeverity: group.highest_severity ?? null,
                  severityCounts: group.severity_counts,
                  statusCounts: group.status_counts ?? null,
                }),
              )}</p>${group.tables
                .map(
                  (table) =>
                    `<div class="table-wrap"><table><caption>${escapeHtml(
                      table.title,
                    )}</caption><thead><tr>${table.columns
                      .map((column) => `<th>${escapeHtml(column)}</th>`)
                      .join('')}</tr></thead><tbody>${table.rows
                      .map(
                        (row) =>
                          `<tr>${row.map((cell) => `<td>${escapeHtml(cell)}</td>`).join('')}</tr>`,
                      )
                      .join('')}</tbody></table></div>`,
                )
                .join('')}</section>`,
          )
          .join('')}</section>`,
    )
    .join('');
  return `<!doctype html><html lang="tr"><head><meta charset="utf-8"><title>Kanıt raporu — ${escapeHtml(
    content.session_title,
  )}</title></head><body><h1>Kanıt raporu — ${escapeHtml(content.session_title)} (${label})</h1>${sectionsHtml}</body></html>`;
}

const TEST_MARKER_RE = /\[Fact\]|\[Theory\]|\[Test\]|\bit\(|\btest\(|\bdescribe\(/g;
const TEST_SKIP_RE = /\.skip\b|\bxit\(|\bxdescribe\(|\bit\.todo\(|\[Ignore\]|Skip\s*=|\btest\.skip\b/g;
const TEST_ONLY_RE = /\.only\b|\bfit\(|\bfdescribe\(/g;

function countMatches(text: string, re: RegExp): number {
  const matches = text.match(re);
  return matches ? matches.length : 0;
}

/** Heuristic test-file detection mirroring the BE guard patterns (architecture §6.4). */
function isTestFileContent(path: string, before: string, after: string): boolean {
  const lower = path.toLowerCase();
  if (/\.(spec|test)\.(ts|tsx|js|jsx)$/.test(lower)) return true;
  if (/(^|\/)(e2e|tests)\//.test(lower)) return true;
  if (/(^|\/)[^/]*tests?\.cs$/.test(lower)) return true;
  if (lower.endsWith('playwright.config.ts')) return true;
  const text = `${before}\n${after}`;
  return (
    countMatches(text, TEST_MARKER_RE) > 0 ||
    countMatches(text, TEST_SKIP_RE) > 0 ||
    countMatches(text, TEST_ONLY_RE) > 0
  );
}

interface UserEditGuard {
  blocked: boolean;
  guardResult:
    | 'ok'
    | 'expectation_requires_confirm'
    | 'blocked_test_removal_or_skip'
    | 'blocked_only_directive'
    | 'blocked_binary';
  touchesTests: boolean;
}

/** Deterministic mock of `wsops::guard` for user edits (#09). */
function classifyUserEditGuard(path: string, before: string, after: string): UserEditGuard {
  const touchesTests = isTestFileContent(path, before, after);
  if (!touchesTests) return { blocked: false, guardResult: 'ok', touchesTests: false };
  if (countMatches(after, TEST_ONLY_RE) > countMatches(before, TEST_ONLY_RE)) {
    return { blocked: true, guardResult: 'blocked_only_directive', touchesTests: true };
  }
  if (countMatches(after, TEST_SKIP_RE) > countMatches(before, TEST_SKIP_RE)) {
    return { blocked: true, guardResult: 'blocked_test_removal_or_skip', touchesTests: true };
  }
  if (countMatches(after, TEST_MARKER_RE) < countMatches(before, TEST_MARKER_RE)) {
    return { blocked: true, guardResult: 'blocked_test_removal_or_skip', touchesTests: true };
  }
  const expectationRe = /Assert\.|expect\(|\[InlineData/;
  const beforeExp = before.split(/\r?\n/).filter((line) => expectationRe.test(line));
  const afterExp = after.split(/\r?\n/).filter((line) => expectationRe.test(line));
  const changed =
    beforeExp.some((line) => !afterExp.includes(line)) ||
    afterExp.some((line) => !beforeExp.includes(line));
  if (changed) {
    return { blocked: false, guardResult: 'expectation_requires_confirm', touchesTests: true };
  }
  return { blocked: false, guardResult: 'ok', touchesTests: true };
}

/** Line-based LCS diff producing unified text lines (`+`/`-`/space markers), deterministic. */
function lineDiff(before: string, after: string): { diff: string; added: number; removed: number } {
  const a = before === '' ? [] : before.split(/\r?\n/);
  const b = after === '' ? [] : after.split(/\r?\n/);
  const limit = 400;
  if (a.length > limit || b.length > limit) {
    return {
      diff: [...a.map((line) => `-${line}`), ...b.map((line) => `+${line}`)].join('\n'),
      added: b.length,
      removed: a.length,
    };
  }
  const n = a.length;
  const m = b.length;
  const dp: number[][] = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0));
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      dp[i]![j] = a[i] === b[j] ? dp[i + 1]![j + 1]! + 1 : Math.max(dp[i + 1]![j]!, dp[i]![j + 1]!);
    }
  }
  const out: string[] = [];
  let added = 0;
  let removed = 0;
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      out.push(` ${a[i]}`);
      i += 1;
      j += 1;
    } else if (dp[i + 1]![j]! >= dp[i]![j + 1]!) {
      out.push(`-${a[i]}`);
      removed += 1;
      i += 1;
    } else {
      out.push(`+${b[j]}`);
      added += 1;
      j += 1;
    }
  }
  while (i < n) {
    out.push(`-${a[i]}`);
    removed += 1;
    i += 1;
  }
  while (j < m) {
    out.push(`+${b[j]}`);
    added += 1;
    j += 1;
  }
  return { diff: out.join('\n'), added, removed };
}

/* ----------------------- Round 10 module-level helpers -------------------- */

const PACKAGE_UPDATE_BUILD_ERROR =
  "OrderService.cs(41): 'JObject' türünde 'ToObject' üyesi bulunamadı.\nOrderService.cs(58): 'JObject' türünde 'Parse' üyesi bulunamadı.";
const PACKAGE_UPDATE_TEST_ERROR =
  '2 test kaldı: Import_Json_Dosyasi_Siparis_Uretir, OrderImport_Yetkisiz_Kullanici_Reddedilir.';
const PACKAGE_UPDATE_BUILD_GUIDANCE =
  "Newtonsoft.Json 13.x, JObject.ToObject<T>() uzantı metotlarını kaldırdı. JSON ayrıştırmayı System.Text.Json'a taşıyın veya paketi 12.x sürümüne geri alın.";
const PACKAGE_UPDATE_TEST_GUIDANCE =
  'Derleme başarılı; kalan testler güncelleme sonrası davranış değişikliğinden kaynaklanabilir. Geri dönün veya AI ile hatayı çözün.';
const PACKAGE_UPDATE_SKIPPED_GUIDANCE =
  'Atlanan testler geçti sayılmaz; güncelleme doğrulanmadı olarak işaretlendi. Atlanan testlerin neden atlandığını inceleyip yeniden çalıştırın.';
const PACKAGE_UPDATE_FAILED_GUIDANCE =
  'İnternet bağlantınızı kontrol edip envanterden yeniden deneyin; dosyalar güncelleme öncesi durumuna geri döndürüldü.';

function packageStep(
  step: string,
  status: PackageUpdateStepStatus,
  message?: string,
): PackageUpdateStep {
  return message === undefined ? { step, status } : { step, status, message };
}

function packageOutcomePlan(outcome: MockPackageUpdateOutcome): {
  state: 'verified' | 'unverified' | 'failed' | 'cancelled';
  steps: PackageUpdateStep[];
  buildOk: boolean | null;
  testSummary: PackageUpdateTestSummary | null;
  errorMessage: string | null;
  guidance: string | null;
} {
  switch (outcome) {
    case 'verified':
      return {
        state: 'verified',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'done'),
          packageStep('restore', 'done'),
          packageStep('build', 'done'),
          packageStep('test', 'done', '38 geçti, 0 kaldı, 0 atlandı'),
        ],
        buildOk: true,
        testSummary: { passed: 38, failed: 0, skipped: 0, total: 38 },
        errorMessage: null,
        guidance: null,
      };
    case 'verified_no_tests':
      return {
        state: 'verified',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'done'),
          packageStep('restore', 'done'),
          packageStep('build', 'done'),
          packageStep('test', 'skipped', 'Bu projede test bulunamadı.'),
        ],
        buildOk: true,
        testSummary: { passed: 0, failed: 0, skipped: 0, total: 0 },
        errorMessage: null,
        guidance: null,
      };
    case 'unverified_build':
      return {
        state: 'unverified',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'done'),
          packageStep('restore', 'done'),
          packageStep('build', 'failed', 'Derleme başarısız: 2 hata'),
          packageStep('test', 'skipped', 'Derleme başarısız olduğu için testler çalıştırılmadı.'),
        ],
        buildOk: false,
        testSummary: null,
        errorMessage: PACKAGE_UPDATE_BUILD_ERROR,
        guidance: PACKAGE_UPDATE_BUILD_GUIDANCE,
      };
    case 'unverified_test':
      return {
        state: 'unverified',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'done'),
          packageStep('restore', 'done'),
          packageStep('build', 'done'),
          packageStep('test', 'failed', '2 test kaldı'),
        ],
        buildOk: true,
        testSummary: { passed: 36, failed: 2, skipped: 0, total: 38 },
        errorMessage: PACKAGE_UPDATE_TEST_ERROR,
        guidance: PACKAGE_UPDATE_TEST_GUIDANCE,
      };
    case 'unverified_skipped':
      return {
        state: 'unverified',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'done'),
          packageStep('restore', 'done'),
          packageStep('build', 'done'),
          packageStep('test', 'done', '38 geçti, 0 kaldı, 2 atlandı'),
        ],
        buildOk: true,
        testSummary: { passed: 38, failed: 0, skipped: 2, total: 40 },
        errorMessage: null,
        guidance: PACKAGE_UPDATE_SKIPPED_GUIDANCE,
      };
    case 'failed':
      return {
        state: 'failed',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'done'),
          packageStep('restore', 'failed', 'Paketler geri yüklenemedi (paket kaynağına ulaşılamadı).'),
          packageStep('build', 'skipped'),
          packageStep('test', 'skipped'),
        ],
        buildOk: null,
        testSummary: null,
        errorMessage: 'Paketler geri yüklenemedi (paket kaynağına ulaşılamadı).',
        guidance: PACKAGE_UPDATE_FAILED_GUIDANCE,
      };
    case 'cancelled':
      return {
        state: 'cancelled',
        steps: [
          packageStep('snapshot', 'done'),
          packageStep('edit', 'skipped'),
          packageStep('restore', 'skipped'),
          packageStep('build', 'skipped'),
          packageStep('test', 'skipped'),
        ],
        buildOk: null,
        testSummary: null,
        errorMessage: null,
        guidance: null,
      };
  }
}

function packageFixPlan(outcome: 'verified' | 'still_open' | 'unverified'): {
  steps: PackageUpdateStep[];
  rescanOutcome: 'verified' | 'still_open' | 'unverified';
  state: 'verified' | 'unverified';
  buildOk: boolean | null;
  testSummary: PackageUpdateTestSummary | null;
  errorMessage: string | null;
  guidance: string | null;
  rerunNote: string | null;
} {
  if (outcome === 'verified') {
    return {
      steps: [
        packageStep('build', 'done'),
        packageStep('test', 'done', '38 geçti, 0 kaldı, 0 atlandı'),
      ],
      rescanOutcome: 'verified',
      state: 'verified',
      buildOk: true,
      testSummary: { passed: 38, failed: 0, skipped: 0, total: 38 },
      errorMessage: null,
      guidance: null,
      rerunNote: null,
    };
  }
  if (outcome === 'still_open') {
    return {
      steps: [packageStep('build', 'done'), packageStep('test', 'failed', '2 test kaldı')],
      rescanOutcome: 'still_open',
      state: 'unverified',
      buildOk: true,
      testSummary: { passed: 36, failed: 2, skipped: 0, total: 38 },
      errorMessage: PACKAGE_UPDATE_TEST_ERROR,
      guidance: PACKAGE_UPDATE_TEST_GUIDANCE,
      rerunNote: 'Düzeltme sonrası testler yine kaldı.',
    };
  }
  return {
    steps: [
      packageStep('build', 'failed', 'Derleme çalıştırılamadı.'),
      packageStep('test', 'skipped'),
    ],
    rescanOutcome: 'unverified',
    state: 'unverified',
    buildOk: null,
    testSummary: null,
    errorMessage: 'Derleme ve testler yeniden çalıştırılamadı (koşucu kapandı).',
    guidance: PACKAGE_UPDATE_TEST_GUIDANCE,
    rerunNote: 'Yeniden çalıştırma tamamlanamadı; düzeltme doğrulanmadı.',
  };
}

class MockError extends Error {
  readonly code: string;
  readonly details?: Record<string, unknown>;
  constructor(code: string, message: string, details?: Record<string, unknown>) {
    super(message);
    this.code = code;
    this.details = details;
  }
}

function mockError(code: string, message: string, details?: Record<string, unknown>): MockError {
  return new MockError(code, message, details);
}

/** Deterministic stand-in for the BE RFC 8785 canonical payload hash (mock only). */
function mockCanonicalHash(value: unknown): string {
  const text = JSON.stringify(value);
  let hash = 0n;
  for (let i = 0; i < text.length; i += 1) {
    hash = (hash * 31n + BigInt(text.charCodeAt(i))) % 0xffffffffffffffffn;
  }
  return hash.toString(16).padStart(16, '0').repeat(4);
}

function paramError(field: string): MockError {
  return new MockError('INVALID_PARAMS', `Invalid or missing parameter: ${field}`, { field });
}

/* ----------------------- Round 6 module-level helpers -------------------- */

/** Mock targets whose hostname contains clean/temiz/guvenli never yield findings. */
function isCleanMockTarget(origin: string): boolean {
  try {
    const host = new URL(origin).hostname.toLowerCase();
    return /(^|[.-])(clean|temiz|guvenli)([.-]|$)/.test(host);
  } catch {
    return false;
  }
}

function joinActiveUrl(origin: string, path: string): string {
  const safe = path.startsWith('/') ? path : `/${path}`;
  return `${origin}${safe}`;
}

function relativeActivePath(origin: string, url: string): string {
  return url.startsWith(origin) ? url.slice(origin.length) || '/' : url;
}

/** Active findings carry the tested URL + host as their location (#11 additive `Location` variant). */
function activeEvidenceLocation(url: string): Location {
  let host = url;
  try {
    host = new URL(url).host;
  } catch {
    /* keep the raw value */
  }
  return { url, host };
}

