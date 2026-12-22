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
  AiCallDecision,
  AiContextItem,
  AiDecideParams,
  AiDecideResult,
  AiKeyRemoveResult,
  AiKeySetParams,
  AiKeyStatusResult,
  AiProvidersListResult,
  AiUpdatedEvent,
  AppBootstrap,
  Approval,
  ApprovalConfirmations,
  ApprovalsDecideParams,
  ApprovalsDecideResult,
  ApprovalsGetParams,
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
  FixUpdatedEvent,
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
  Workspace,
  WorkspaceChooseResult,
  WorkspaceDetection,
  WorkspaceGetActiveResult,
  WorkspacePathParams,
  WorkspaceSetActiveParams,
} from '../contract';
import { EVENTS, PRIVACY_TEXT_ID, PRIVACY_TEXT_VERSION } from '../contract';
import { SCAN_TOTAL_STEPS, type ScanStepKey } from '../../domain/scanProgress';
import {
  compareFindings,
  countFindingsByOrigin,
  countFindingsBySeverity,
  countFindingsByStatus,
} from '../../domain/findings';
import {
  AI_PROVIDERS,
  DEFAULT_SETTINGS,
  FIRST_SCAN_ID,
  FIRST_SESSION_ID,
  MOCK_PATHS,
  SAMPLE_FINDING_DETAILS,
  SCAN_DURATION_MS,
  KB_UPDATED_VERSION,
  appInfo,
  buildAiContextManifest,
  buildApprovalPayload,
  buildFixProposal,
  buildScanSummary,
  detectionFromSpec,
  folderSpecFor,
  kbSnapshotOf,
  kbStatus,
  maskApiKey,
  normalizeMockPath,
  packVersionsLabel,
  providerById,
  toFindingListItem,
  updatedKbStatus,
  workspaceFromDetection,
  type FolderSpec,
} from './fixtures';

export interface MockTransportOptions {
  /** Clock used for timestamps; inject a fixed clock in tests. */
  now?: () => Date;
  /** Artificial response delay in ms (keep 0 in tests). */
  latencyMs?: number;
  /** When true, a running scan advances itself on a timer (browser preview). */
  autoTick?: boolean;
  /** Interval between automatic scan progress frames in ms. */
  tickMs?: number;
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
  provider: string;
  model: string;
  baseUrl: string | null;
  /** Never leaves the mock; responses only carry `maskedHint`. */
  rawKey: string;
  maskedHint: string;
  connectedAt: string;
  lastUsedAt: string | null;
}

interface MockAiCall {
  ai_call_id: string;
  finding_id: string;
  purpose: 'finding_fix';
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
}

interface MockFix {
  detail: FixDetail;
  findingId: string;
  sessionId: string;
}

type MockApprovalStatus =
  | 'pending'
  | 'approved'
  | 'rejected'
  | 'invalidated'
  | 'executed'
  | 'failed'
  | 'cancelled';

interface MockApproval {
  approval_id: string;
  session_id: string | null;
  kind: 'fix_apply';
  subject_type: 'fix';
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

  private readonly gates = new Map<string, Array<Promise<void>>>();
  private readonly failures = new Map<string, IpcErrorPayload[]>();

  constructor(options: MockTransportOptions = {}) {
    this.now = options.now ?? (() => new Date());
    this.latencyMs = options.latencyMs ?? 0;
    this.autoTick = options.autoTick ?? false;
    this.tickMs = options.tickMs ?? 400;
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

  emit(event: string, payload: unknown): void {
    for (const listener of this.listeners) listener(event, payload);
  }

  dispose(): void {
    this.clearTimer();
    this.clearKbTimer();
    this.clearRescanTimer();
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
  connectAi(options: { provider?: string; apiKey?: string; model?: string; baseUrl?: string } = {}): void {
    const provider = options.provider ?? 'openai';
    const info = providerById(provider);
    const apiKey = options.apiKey ?? 'sk-demo-1234567890abcd';
    this.aiKey = {
      provider,
      model: options.model ?? info?.default_model ?? 'gpt-4o-mini',
      baseUrl: options.baseUrl ?? null,
      rawKey: apiKey,
      maskedHint: maskApiKey(apiKey),
      connectedAt: this.nowIso(),
      lastUsedAt: null,
    };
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

  /** Current persisted status of one finding (tests). */
  getFindingStatus(findingId: string): string | null {
    for (const findings of this.sessions.values()) {
      const found = findings.find((f) => f.finding_id === findingId);
      if (found) return found.status;
    }
    return null;
  }

  /** Seeds a prior completed scan/session (tests and preview deep links). */
  seedCompletedScan(
    args: { workspacePath?: string; findingSet?: 'default' | 'none' } = {},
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
      provider: string;
      maskedKey: string;
      model: string;
      lastUsedAt: string | null;
    } | null;
    aiCalls: Array<{ ai_call_id: string; status: string; fix_id: string | null }>;
    fixes: FixDetail[];
    approvals: Array<{ approval_id: string; status: string; fix_id: string }>;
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
            provider: this.aiKey.provider,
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
      case 'approvals.get':
        return this.getApproval(params as unknown as ApprovalsGetParams);
      case 'approvals.decide':
        return this.decideApproval(params as unknown as ApprovalsDecideParams);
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
      d: { state: 'disabled', available: false, reason_code: 'device_level_disabled_by_default' },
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
    const id = seq === 0 ? FIRST_SESSION_ID : `0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a${20 + seq}`;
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
    return SAMPLE_FINDING_DETAILS.map((base) => {
      const finding = clone(base);
      if (generation > 0) {
        finding.finding_id = `${base.finding_id}-s${generation + 1}`;
        finding.fingerprint = `${base.fingerprint}-s${generation + 1}`;
      }
      finding.first_seen_at = startedAt;
      finding.last_seen_at = finishedAt;
      finding.created_at = finishedAt;
      finding.updated_at = finishedAt;
      finding.first_scan_id = scanId;
      finding.last_scan_id = scanId;
      return finding;
    });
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
    return { cancelled_scan_ids: id ? [id] : [] };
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
        display_name: null,
        model: null,
        base_url: null,
        masked_hint: null,
        connected_at: null,
        last_used_at: null,
      };
    }
    return {
      connected: true,
      provider: this.aiKey.provider as AiKeyStatusResult['provider'],
      display_name: providerById(this.aiKey.provider)?.display_name ?? this.aiKey.provider,
      model: this.aiKey.model,
      base_url: this.aiKey.baseUrl,
      masked_hint: this.aiKey.maskedHint,
      connected_at: this.aiKey.connectedAt,
      last_used_at: this.aiKey.lastUsedAt,
    };
  }

  private providersList(): AiProvidersListResult {
    return { providers: AI_PROVIDERS.map((provider) => ({ ...provider })) };
  }

  private aiKeyStatus(): AiKeyStatusResult {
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
      provider: providerId,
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
    this.aiKey = null;
    this.emit(EVENTS.aiUpdated, { status: 'disconnected' } satisfies AiUpdatedEvent);
    return { removed: true, connected: false };
  }

  private prepareAi(p: FixPrepareAiParams): FixPrepareAiResult {
    this.requireConsent();
    if (!this.aiKey) throw mockError('AI_KEY_MISSING', 'No AI key is connected.', {});
    const findingId = String(p.finding_id ?? '').trim();
    const mode = p.mode ?? 'solve';
    if (mode !== 'solve' && mode !== 'own_proposal') throw paramError('mode');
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
    if (!finding.rule_id || !('file' in finding.location)) {
      throw mockError('FIX_NOT_APPLICABLE', 'The finding has no fixable file location.', {
        finding_id: findingId,
        reason: 'no_file',
      });
    }
    const manifest = buildAiContextManifest(finding);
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
    };
    this.aiCalls.push(call);
    return {
      ai_call_id: call.ai_call_id,
      finding_id: findingId,
      provider: call.provider as FixPrepareAiResult['provider'],
      display_name: providerById(call.provider)?.display_name ?? call.provider,
      model: call.model,
      context_hash: call.context_hash,
      context_bytes: call.context_bytes,
      status: call.status,
      items: clone(call.items),
      not_sent: [...call.not_sent],
    };
  }

  private aiDecide(p: AiDecideParams): AiDecideResult {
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
    const target = this.findFinding(call.finding_id);
    if (!target) {
      call.status = 'failed';
      this.emit(EVENTS.aiUpdated, {
        ai_call_id: call.ai_call_id,
        status: 'failed',
      } satisfies AiUpdatedEvent);
      throw mockError('FINDING_NOT_FOUND', `No finding with id ${call.finding_id}`, {
        finding_id: call.finding_id,
      });
    }
    const fixId = `fix-${++this.fixSeq}`;
    const detail = buildFixProposal(target.finding, {
      fixId,
      sessionId: target.sessionId,
      aiCallId: call.ai_call_id,
      createdAt: this.nowIso(),
      testExpectationChange: this.nextFixTestExpectationChange,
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

  /* ------------------ Round 3: fixes / approvals (#08) ------------------ */

  private getFix(p: FixIdParams): FixDetail {
    this.requireConsent();
    const id = String(p.fix_id ?? '');
    const fix = this.fixes.find((f) => f.detail.fix_id === id);
    if (!fix) throw mockError('FIX_NOT_FOUND', `No fix with id ${id}`, { fix_id: id });
    return fix.detail;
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
    const target = this.findFinding(fix.findingId);
    const payload = buildApprovalPayload(fix.detail, target?.finding ?? null, requires);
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

  private decideApproval(p: ApprovalsDecideParams): ApprovalsDecideResult {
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
    const fix = this.fixes.find((f) => f.detail.fix_id === approval.subject_id);
    if (!fix) {
      throw mockError('FIX_NOT_FOUND', `No fix with id ${approval.subject_id}`, {
        fix_id: approval.subject_id,
      });
    }
    const now = this.nowIso();

    if (decision === 'reject') {
      approval.status = 'rejected';
      approval.decided_at = now;
      approval.decided_by = 'yerel kullanıcı';
      fix.detail.state = 'rejected';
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
    const rescanScanId = this.nextScanId();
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
    fix.detail.rescan_scan_id = rescanScanId;
    fix.detail.approval_id = approval.approval_id;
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
    const target = this.findFinding(fix.findingId);
    if (target) {
      const statusBefore = target.finding.status;
      target.finding.status = 'open';
      target.finding.status_note = null;
      target.finding.verified_at = null;
      target.finding.fixed_at = null;
      target.finding.updated_at = revertedAt;
      target.finding.decision_history.push({
        id: `fdec-${++this.decisionSeq}`,
        option: 'solve',
        status_before: statusBefore,
        status_after: 'open',
        user_note: null,
        fix_id: fix.detail.fix_id,
        approval_id: fix.detail.approval_id ?? undefined,
        rescan_scan_id: fix.detail.rescan_scan_id ?? undefined,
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
    return fix.detail;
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
    const target = fix ? this.findFinding(fix.findingId) : null;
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
        option: 'solve',
        status_before: statusBefore,
        status_after: target.finding.status,
        user_note: null,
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

  private async waitGate(method: string): Promise<void> {
    const list = this.gates.get(method);
    if (!list || list.length === 0) return;
    const promise = list.shift()!;
    if (list.length === 0) this.gates.delete(method);
    await promise;
  }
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

