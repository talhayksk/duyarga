/**
 * UI <-> core IPC contract glue.
 *
 * CANONICAL WIRE TYPES: `crates/contract` (Rust), exported by ts-rs into
 * `src/generated/*.ts` (BE-owned, read-only — never edit that directory).
 * This module re-exports the generated types and adds only the UI-side glue:
 *  - the typed method map used by IpcClient (method -> params/result),
 *  - the Transport seam (Tauri invoke bridge in the desktop shell, in-memory
 *    mock in browser preview and tests),
 *  - event names + payload types (`evt.scan.progress`, `evt.scan.updated`,
 *    `evt.findings.updated`, `evt.kb.updated`).
 *
 * KB update wire types (KbStatus runtime fields, KbUpdateResult, KbCheckResult,
 * KbHistoryResult/UpdateRunItem, KbUpdatedEvent) come from the generated barrel
 * added for ticket #05.
 *
 * UI view-model transformations built on top of these wire shapes live in
 * `src/ipc/adapters.ts`; components consume those view models.
 */
import {
  EVENT_NAMES,
  type ActiveRunDetail,
  type ActiveRunIdParams,
  type ActiveRunListParams,
  type ActiveRunListResult,
  type ActiveRunPrepareParams,
  type ActiveRunPrepareResult,
  type Authorization,
  type AuthorizationGetParams,
  type AuthorizationGetResult,
  type AuthorizationSaveParams,
  type AiConnectCliParams,
  type AiConnectLocalParams,
  type AiDiscoveryResult,
  type AppBootstrap,
  type AppInfo,
  type ApiError,
  type Consent,
  type ConsentGrantParams,
  type ConsentRevokeParams,
  type ConsentsListResult,
  type FindingDetail,
  type GeneratedTest,
  type FindingsCounts,
  type FindingsCountsParams,
  type FindingsGetParams,
  type FindingsListParams,
  type FindingsListResult,
  type KbCheckResult,
  type KbHistoryParams,
  type KbHistoryResult,
  type KbStatus,
  type KbUpdateResult,
  type NoParams,
  type RuntimeStopAllResult,
  type ScanCancelResult,
  type ScanIdParams,
  type ScanListParams,
  type ScanListResult,
  type ScanStartParams,
  type ScanStartResult,
  type ScanSummary,
  type SettingsGetParams,
  type SettingsGetResult,
  type SettingsSetParams,
  type SettingsSetResult,
  type UpdateRunItem,
  type Workspace,
  type WorkspaceChooseResult,
  type WorkspaceDetection,
  type WorkspaceGetActiveResult,
  type AiDecideParams,
  type AiDecideResult,
  type AiKeyRemoveResult,
  type AiKeySetParams,
  type AiKeyStatusResult,
  type AiProvidersListResult,
  type Approval,
  type ApprovalsCancelParams,
  type ApprovalsCancelResult,
  type ApprovalsDecideParams,
  type ApprovalsDecideResult,
  type ApprovalsGetParams,
  type FindingsClearDecisionParams,
  type FindingsDecideParams,
  type FindingsDecideResult,
  type FixDetail,
  type FixIdParams,
  type FixPrepareAiParams,
  type FixPrepareAiResult,
  type FixPrepareApplyParams,
  type FixPrepareApplyResult,
  type FixPrepareUserDiffParams,
  type FixUserEditBaseParams,
  type UserEditBase,
  type ReportExportResult,
  type ReportPreviewResult,
  type ReportsExportParams,
  type ReportsPreviewParams,
  type WorkspacePathParams,
  type WorkspaceSetActiveParams,
  type TestFixPrepareAiResult,
  type TestGeneratePrepareResult,
  type TestGeneratePrepareWriteResult,
  type TestResultsResult,
  type TestRunCancelResult,
  type TestsDiscoverParams,
  type TestsFixPrepareAiParams,
  type TestsGenerateGetParams,
  type TestsGeneratePrepareWriteParams,
  type TestsResultsParams,
  type TestsRunIdParams,
  type TestDiscoveryResult,
  type TestHistoryResult,
  type TestRunDetail,
  type TestScreenshotResult,
  type TestsGeneratePrepareParams,
  type TestsHistoryParams,
  type TestsRunParams,
  type TestsScreenshotParams,
} from '../generated';
export type * from '../generated';
export type { DiffLineKind, FixState, RescanOutcome } from './round3Contract';
export {
  ACTIVE_STATEMENT_VERSION,
  CONTRACT_VERSION,
  EVENT_NAMES,
  PRIVACY_TEXT_ID,
  PRIVACY_TEXT_VERSION,
  TAURI_EVENT_CHANNEL,
  TAURI_IPC_COMMAND,
} from '../generated';

/** UI-friendly aliases over the generated vocabulary names. */
export type { Origin as FindingOrigin, Location as FindingLocation } from '../generated';
/** One `update_runs` row (kb.history item) — BE name is UpdateRunItem. */
export type KbUpdateRun = UpdateRunItem;

/* ------------------------------------------------------------------ */
/* Envelope (architecture §5.1)                                        */
/* ------------------------------------------------------------------ */

export type RequestId = string;

export interface IpcRequest<P = Record<string, unknown>> {
  id: RequestId;
  method: string;
  params: P;
}

export type IpcErrorPayload = ApiError;

export interface IpcSuccess<R = unknown> {
  id: RequestId;
  result: R;
}

export interface IpcFailure {
  id: RequestId;
  error: ApiError;
}

export type IpcResponse<R = unknown> = IpcSuccess<R> | IpcFailure;

/* ------------------------------------------------------------------ */
/* Transport seam and events                                           */
/* ------------------------------------------------------------------ */

export type EventListener = (event: string, payload: unknown) => void;

/**
 * Transport seam between the UI and the core.
 *  - `TauriTransport` sends the envelope through Tauri `invoke(TAURI_IPC_COMMAND, { request })`
 *    and receives `{name, payload}` events on `TAURI_EVENT_CHANNEL`.
 *  - `MockTransport` is the in-memory BE-shaped stand-in for browser preview and tests.
 * Both return identical generated wire payloads.
 */
export interface Transport {
  /** Sends the request envelope and resolves the raw response envelope (or rejects with an ApiError-shaped value). */
  call(request: IpcRequest): Promise<unknown>;
  /** Subscribes to core -> UI events; returns an unsubscribe function. */
  subscribe(listener: EventListener): () => void;
}

/** Core -> UI event names (from the generated barrel, incl. active-test and test-run events). */
export const EVENTS = EVENT_NAMES;

/* ------------------------------------------------------------------ */
/* Method registry (compile-time map used by IpcClient)                */
/* ------------------------------------------------------------------ */

export interface MethodMap {
  'app.info': { params: NoParams; result: AppInfo };
  'app.bootstrap': { params: NoParams; result: AppBootstrap };
  'consents.list': { params: NoParams; result: ConsentsListResult };
  'consents.grant': { params: ConsentGrantParams; result: Consent };
  'consents.revoke': { params: ConsentRevokeParams; result: Consent };
  'workspace.detect': { params: WorkspacePathParams; result: WorkspaceDetection };
  'workspace.choose': { params: WorkspacePathParams; result: WorkspaceChooseResult };
  'workspace.setActive': { params: WorkspaceSetActiveParams; result: Workspace };
  'workspace.getActive': { params: NoParams; result: WorkspaceGetActiveResult };
  'settings.get': { params: SettingsGetParams; result: SettingsGetResult };
  'settings.set': { params: SettingsSetParams; result: SettingsSetResult };
  'kb.status': { params: NoParams; result: KbStatus };
  'kb.checkNow': { params: NoParams; result: KbCheckResult };
  'kb.updateNow': { params: NoParams; result: KbUpdateResult };
  'kb.history': { params: KbHistoryParams; result: KbHistoryResult };
  'scan.start': { params: ScanStartParams; result: ScanStartResult };
  'scan.cancel': { params: ScanIdParams; result: ScanCancelResult };
  'scan.get': { params: ScanIdParams; result: ScanSummary };
  'scan.summary': { params: ScanIdParams; result: ScanSummary };
  'scan.list': { params: ScanListParams; result: ScanListResult };
  'findings.list': { params: FindingsListParams; result: FindingsListResult };
  'findings.get': { params: FindingsGetParams; result: FindingDetail };
  'findings.counts': { params: FindingsCountsParams; result: FindingsCounts };
  'findings.decide': { params: FindingsDecideParams; result: FindingsDecideResult };
  'findings.clearDecision': { params: FindingsClearDecisionParams; result: FindingDetail };
  'ai.providers.list': { params: NoParams; result: AiProvidersListResult };
  'ai.discover': { params: NoParams; result: AiDiscoveryResult };
  'ai.connectCli': { params: AiConnectCliParams; result: AiKeyStatusResult };
  'ai.connectLocal': { params: AiConnectLocalParams; result: AiKeyStatusResult };
  'ai.keyStatus': { params: NoParams; result: AiKeyStatusResult };
  'ai.keySet': { params: AiKeySetParams; result: AiKeyStatusResult };
  'ai.keyRemove': { params: NoParams; result: AiKeyRemoveResult };
  'ai.decide': { params: AiDecideParams; result: AiDecideResult };
  'fix.prepareAi': { params: FixPrepareAiParams; result: FixPrepareAiResult };
  'fix.get': { params: FixIdParams; result: FixDetail };
  'fix.prepareApply': { params: FixPrepareApplyParams; result: FixPrepareApplyResult };
  'fix.reject': { params: FixIdParams; result: FixDetail };
  'fix.revert': { params: FixIdParams; result: FixDetail };
  'fix.prepareUserDiff': { params: FixPrepareUserDiffParams; result: FixDetail };
  'fix.getUserEditBase': { params: FixUserEditBaseParams; result: UserEditBase };
  'reports.preview': { params: ReportsPreviewParams; result: ReportPreviewResult };
  'reports.export': { params: ReportsExportParams; result: ReportExportResult };
  'approvals.get': { params: ApprovalsGetParams; result: Approval };
  'approvals.decide': { params: ApprovalsDecideParams; result: ApprovalsDecideResult };
  'approvals.cancel': { params: ApprovalsCancelParams; result: ApprovalsCancelResult };
  'authorization.save': { params: AuthorizationSaveParams; result: Authorization };
  'authorization.get': { params: AuthorizationGetParams; result: AuthorizationGetResult };
  'run.prepare': { params: ActiveRunPrepareParams; result: ActiveRunPrepareResult };
  'run.get': { params: ActiveRunIdParams; result: ActiveRunDetail };
  'run.list': { params: ActiveRunListParams; result: ActiveRunListResult };
  'run.stop': { params: ActiveRunIdParams; result: ActiveRunDetail };
  'tests.discover': { params: TestsDiscoverParams; result: TestDiscoveryResult };
  'tests.run': { params: TestsRunParams; result: TestRunDetail };
  'tests.cancel': { params: TestsRunIdParams; result: TestRunCancelResult };
  'tests.get': { params: TestsRunIdParams; result: TestRunDetail };
  'tests.results': { params: TestsResultsParams; result: TestResultsResult };
  'tests.history': { params: TestsHistoryParams; result: TestHistoryResult };
  'tests.screenshot': { params: TestsScreenshotParams; result: TestScreenshotResult };
  'tests.generate.prepare': { params: TestsGeneratePrepareParams; result: TestGeneratePrepareResult };
  'tests.generate.prepareWrite': {
    params: TestsGeneratePrepareWriteParams;
    result: TestGeneratePrepareWriteResult;
  };
  'tests.generate.get': { params: TestsGenerateGetParams; result: GeneratedTest };
  'tests.fix.prepareAi': { params: TestsFixPrepareAiParams; result: TestFixPrepareAiResult };
  'runtime.stopAll': { params: NoParams; result: RuntimeStopAllResult };
}
