// Generated TypeScript wire types for the UI <-> core contract.
// Owner: backend (crates/contract). Do not edit any file in this directory by hand.
// Regenerate with: cargo test -p duyarga-contract   (ts-rs writes *.ts here via TS_RS_EXPORT_DIR).
// index.ts is the BE-maintained barrel over the ts-rs output (one file per Rust type).

export const CONTRACT_VERSION = 1;
export const PRIVACY_TEXT_ID = 'privacy.v1';
export const PRIVACY_TEXT_VERSION = '1.0';
// Active-test written authorization statement version accepted by `authorization.save` (#11).
export const ACTIVE_STATEMENT_VERSION = 'duyarga-active-terms-v1';

// Event names emitted by the core on the Tauri event channel `duyarga://event`
// as { name, payload }; payload types are ScanProgressEvent / ScanUpdatedEvent / FindingsUpdatedEvent / KbUpdatedEvent /
// AiUpdatedEvent / FixUpdatedEvent / ActiveProgressEvent / ActiveUpdatedEvent / TestsProgressEvent / TestsUpdatedEvent /
// PackagesUpdatedEvent / PackagesProgressEvent.
export const EVENT_NAMES = {
  scanProgress: 'evt.scan.progress',
  scanUpdated: 'evt.scan.updated',
  findingsUpdated: 'evt.findings.updated',
  kbUpdated: 'evt.kb.updated',
  aiUpdated: 'evt.ai.updated',
  fixUpdated: 'evt.fix.updated',
  activeProgress: 'evt.active.progress',
  activeUpdated: 'evt.active.updated',
  testsProgress: 'evt.tests.progress',
  testsUpdated: 'evt.tests.updated',
  packagesUpdated: 'evt.packages.updated',
  packagesProgress: 'evt.packages.progress',
} as const;

// Tauri command + event channel names used by the desktop shell (crates/app).
export const TAURI_IPC_COMMAND = 'ipc';
export const TAURI_EVENT_CHANNEL = 'duyarga://event';

export type { ActiveCheckClass } from './ActiveCheckClass';
export type { ActiveEvidence } from './ActiveEvidence';
export type { ActiveProgressEvent } from './ActiveProgressEvent';
export type { ActiveReflectionProbe } from './ActiveReflectionProbe';
export type { ActiveRun } from './ActiveRun';
export type { ActiveRunApprovalPayload } from './ActiveRunApprovalPayload';
export type { ActiveRunDetail } from './ActiveRunDetail';
export type { ActiveRunFinding } from './ActiveRunFinding';
export type { ActiveRunIdParams } from './ActiveRunIdParams';
export type { ActiveRunListParams } from './ActiveRunListParams';
export type { ActiveRunListResult } from './ActiveRunListResult';
export type { ActiveRunPrepareParams } from './ActiveRunPrepareParams';
export type { ActiveRunPrepareResult } from './ActiveRunPrepareResult';
export type { ActiveRunStatus } from './ActiveRunStatus';
export type { ActiveTarget } from './ActiveTarget';
export type { ActiveUpdatedEvent } from './ActiveUpdatedEvent';
export type { AiCallDecision } from './AiCallDecision';
export type { AiConnectCliParams } from './AiConnectCliParams';
export type { AiConnectLocalParams } from './AiConnectLocalParams';
export type { AiConnectionKind } from './AiConnectionKind';
export type { AiContextItem } from './AiContextItem';
export type { AiDecideParams } from './AiDecideParams';
export type { AiDecideResult } from './AiDecideResult';
export type { AiDiscoveryResult } from './AiDiscoveryResult';
export type { AiKeyRemoveResult } from './AiKeyRemoveResult';
export type { AiKeySetParams } from './AiKeySetParams';
export type { AiKeyStatusResult } from './AiKeyStatusResult';
export type { AiProvider } from './AiProvider';
export type { AiProviderInfo } from './AiProviderInfo';
export type { AiProvidersListResult } from './AiProvidersListResult';
export type { AiSummary } from './AiSummary';
export type { AiUpdatedEvent } from './AiUpdatedEvent';
export type { AngularDetection } from './AngularDetection';
export type { ApiError } from './ApiError';
export type { AppBootstrap } from './AppBootstrap';
export type { AppInfo } from './AppInfo';
export type { Approval } from './Approval';
export type { ApprovalConfirmations } from './ApprovalConfirmations';
export type { ApprovalDecision } from './ApprovalDecision';
export type { ApprovalsCancelParams } from './ApprovalsCancelParams';
export type { ApprovalsCancelResult } from './ApprovalsCancelResult';
export type { ApprovalsDecideParams } from './ApprovalsDecideParams';
export type { ApprovalsDecideResult } from './ApprovalsDecideResult';
export type { ApprovalsGetParams } from './ApprovalsGetParams';
export type { ApprovalsListParams } from './ApprovalsListParams';
export type { ApprovalsListResult } from './ApprovalsListResult';
export type { Authorization } from './Authorization';
export type { AuthorizationGetParams } from './AuthorizationGetParams';
export type { AuthorizationGetResult } from './AuthorizationGetResult';
export type { AuthorizationSaveParams } from './AuthorizationSaveParams';
export type { CliAgentId } from './CliAgentId';
export type { CliAgentInfo } from './CliAgentInfo';
export type { ComposeUserEditResult } from './ComposeUserEditResult';
export type { Confidence } from './Confidence';
export type { Consent } from './Consent';
export type { ConsentGrantParams } from './ConsentGrantParams';
export type { ConsentKind } from './ConsentKind';
export type { ConsentRevokeParams } from './ConsentRevokeParams';
export type { ConsentsListResult } from './ConsentsListResult';
export type { DecisionRecord } from './DecisionRecord';
export type { DependencyInfo } from './DependencyInfo';
export type { DetectionNote } from './DetectionNote';
export type { DotnetDetection } from './DotnetDetection';
export type { DSummary } from './DSummary';
export type { ErrorCode } from './ErrorCode';
export type { FileCounts } from './FileCounts';
export type { FindingDecisionOption } from './FindingDecisionOption';
export type { FindingDetail } from './FindingDetail';
export type { FindingListItem } from './FindingListItem';
export type { FindingsClearDecisionParams } from './FindingsClearDecisionParams';
export type { FindingsCounts } from './FindingsCounts';
export type { FindingsCountsParams } from './FindingsCountsParams';
export type { FindingsDecideParams } from './FindingsDecideParams';
export type { FindingsDecideResult } from './FindingsDecideResult';
export type { FindingsFilter } from './FindingsFilter';
export type { FindingsGetParams } from './FindingsGetParams';
export type { FindingsListParams } from './FindingsListParams';
export type { FindingsListResult } from './FindingsListResult';
export type { FindingStatus } from './FindingStatus';
export type { FindingsUpdatedEvent } from './FindingsUpdatedEvent';
export type { FixBaseFile } from './FixBaseFile';
export type { FixDetail } from './FixDetail';
export type { FixFileItem } from './FixFileItem';
export type { FixGuidance } from './FixGuidance';
export type { FixIdParams } from './FixIdParams';
export type { FixPrepareAiParams } from './FixPrepareAiParams';
export type { FixPrepareAiResult } from './FixPrepareAiResult';
export type { FixPrepareApplyParams } from './FixPrepareApplyParams';
export type { FixPrepareApplyResult } from './FixPrepareApplyResult';
export type { FixPrepareMode } from './FixPrepareMode';
export type { FixPrepareUserDiffParams } from './FixPrepareUserDiffParams';
export type { FixUpdatedEvent } from './FixUpdatedEvent';
export type { FixUserEditBaseParams } from './FixUserEditBaseParams';
export type { FixUserFileInput } from './FixUserFileInput';
export type { GeneratedTest } from './GeneratedTest';
export type { GeneratedTestFile } from './GeneratedTestFile';
export type { InventoryGetResult } from './InventoryGetResult';
export type { InventoryItem } from './InventoryItem';
export type { InventoryLatestResult } from './InventoryLatestResult';
export type { InventoryRefreshResult } from './InventoryRefreshResult';
export type { KbCheckResult } from './KbCheckResult';
export type { KbCounts } from './KbCounts';
export type { KbHistoryParams } from './KbHistoryParams';
export type { KbHistoryResult } from './KbHistoryResult';
export type { KbStatus } from './KbStatus';
export type { KbUpdatedEvent } from './KbUpdatedEvent';
export type { KbUpdateResult } from './KbUpdateResult';
export type { Location } from './Location';
export type { LocalEndpointInfo } from './LocalEndpointInfo';
export type { ModuleCard } from './ModuleCard';
export type { ModulesAvailability } from './ModulesAvailability';
export type { ModuleStatus } from './ModuleStatus';
export type { NoParams } from './NoParams';
export type { Origin } from './Origin';
export type { PackageAdvisory } from './PackageAdvisory';
export type { PackageDotnetSdk } from './PackageDotnetSdk';
export type { PackageInventory } from './PackageInventory';
export type { PackageInventorySummary } from './PackageInventorySummary';
export type { PackagesFixPrepareAiParams } from './PackagesFixPrepareAiParams';
export type { PackagesInventoryGetParams } from './PackagesInventoryGetParams';
export type { PackagesInventoryLatestParams } from './PackagesInventoryLatestParams';
export type { PackagesInventoryRefreshParams } from './PackagesInventoryRefreshParams';
export type { PackagesPrepareUpdateParams } from './PackagesPrepareUpdateParams';
export type { PackagesProgressEvent } from './PackagesProgressEvent';
export type { PackagesUpdatedEvent } from './PackagesUpdatedEvent';
export type { PackagesUpdateIdParams } from './PackagesUpdateIdParams';
export type { PackageTfms } from './PackageTfms';
export type { PackageUpdate } from './PackageUpdate';
export type { PackageUpdateApprovalPayload } from './PackageUpdateApprovalPayload';
export type { PackageUpdateFile } from './PackageUpdateFile';
export type { PackageUpdateItem } from './PackageUpdateItem';
export type { PackageUpdatePlanFile } from './PackageUpdatePlanFile';
export type { PackageUpdatePlanItem } from './PackageUpdatePlanItem';
export type { PackageUpdatePrepareResult } from './PackageUpdatePrepareResult';
export type { PackageUpdateRequestItem } from './PackageUpdateRequestItem';
export type { PackageUpdateStep } from './PackageUpdateStep';
export type { PackageUpdateTestSummary } from './PackageUpdateTestSummary';
export type { ReportContent } from './ReportContent';
export type { ReportExportResult } from './ReportExportResult';
export type { ReportField } from './ReportField';
export type { ReportFormat } from './ReportFormat';
export type { ReportFormatStatus } from './ReportFormatStatus';
export type { ReportItem } from './ReportItem';
export type { ReportPreviewResult } from './ReportPreviewResult';
export type { ReportSection } from './ReportSection';
export type { ReportsExportParams } from './ReportsExportParams';
export type { ReportsPreviewParams } from './ReportsPreviewParams';
export type { ReportSummary } from './ReportSummary';
export type { ReportTable } from './ReportTable';
export type { Request } from './Request';
export type { Response } from './Response';
export type { RulePackStatus } from './RulePackStatus';
export type { RuntimeStopAllResult } from './RuntimeStopAllResult';
export type { ScanCancelResult } from './ScanCancelResult';
export type { ScanIdParams } from './ScanIdParams';
export type { ScanKind } from './ScanKind';
export type { ScanListParams } from './ScanListParams';
export type { ScanListResult } from './ScanListResult';
export type { ScanProgressEvent } from './ScanProgressEvent';
export type { ScanStartParams } from './ScanStartParams';
export type { ScanStartResult } from './ScanStartResult';
export type { ScanStatus } from './ScanStatus';
export type { ScanStep } from './ScanStep';
export type { ScanSummary } from './ScanSummary';
export type { ScanTrigger } from './ScanTrigger';
export type { ScanUpdatedEvent } from './ScanUpdatedEvent';
export type { SessionStatus } from './SessionStatus';
export type { SdkGuidance } from './SdkGuidance';
export type { SettingsGetParams } from './SettingsGetParams';
export type { SettingsGetResult } from './SettingsGetResult';
export type { SettingsSetManyParams } from './SettingsSetManyParams';
export type { SettingsSetManyResult } from './SettingsSetManyResult';
export type { SettingsSetParams } from './SettingsSetParams';
export type { SettingsSetResult } from './SettingsSetResult';
export type { Severity } from './Severity';
export type { SkippedFile } from './SkippedFile';
export type { TestDiscoveryResult } from './TestDiscoveryResult';
export type { TestEndpointSelection } from './TestEndpointSelection';
export type { TestFixPrepareAiResult } from './TestFixPrepareAiResult';
export type { TestFlowSelection } from './TestFlowSelection';
export type { TestFramework } from './TestFramework';
export type { TestGeneratePrepareResult } from './TestGeneratePrepareResult';
export type { TestGeneratePrepareWriteResult } from './TestGeneratePrepareWriteResult';
export type { TestGenerateSelection } from './TestGenerateSelection';
export type { TestGenerationTarget } from './TestGenerationTarget';
export type { TestHistoryResult } from './TestHistoryResult';
export type { TestHttpMethod } from './TestHttpMethod';
export type { TestModuleSelection } from './TestModuleSelection';
export type { TestOutcome } from './TestOutcome';
export type { TestProjectInfo } from './TestProjectInfo';
export type { TestResultItem } from './TestResultItem';
export type { TestResultsResult } from './TestResultsResult';
export type { TestRun } from './TestRun';
export type { TestRunCancelResult } from './TestRunCancelResult';
export type { TestRunDetail } from './TestRunDetail';
export type { TestRunner } from './TestRunner';
export type { TestRunStatus } from './TestRunStatus';
export type { TestScreenshotResult } from './TestScreenshotResult';
export type { TestsDiscoverParams } from './TestsDiscoverParams';
export type { TestsFixPrepareAiParams } from './TestsFixPrepareAiParams';
export type { TestsGenerateGetParams } from './TestsGenerateGetParams';
export type { TestsGeneratePrepareParams } from './TestsGeneratePrepareParams';
export type { TestsGeneratePrepareWriteParams } from './TestsGeneratePrepareWriteParams';
export type { TestsHistoryParams } from './TestsHistoryParams';
export type { TestsProgressEvent } from './TestsProgressEvent';
export type { TestsResultsFilter } from './TestsResultsFilter';
export type { TestsResultsParams } from './TestsResultsParams';
export type { TestsRunIdParams } from './TestsRunIdParams';
export type { TestsRunParams } from './TestsRunParams';
export type { TestsScreenshotParams } from './TestsScreenshotParams';
export type { TestsUpdatedEvent } from './TestsUpdatedEvent';
export type { TestWriteApprovalPayload } from './TestWriteApprovalPayload';
export type { TestWriteFile } from './TestWriteFile';
export type { UnsupportedGroup } from './UnsupportedGroup';
export type { UpdateFixPrepareAiResult } from './UpdateFixPrepareAiResult';
export type { UpdateRunItem } from './UpdateRunItem';
export type { UserEditBase } from './UserEditBase';
export type { UserEditFile } from './UserEditFile';
export type { Workspace } from './Workspace';
export type { WorkspaceChooseResult } from './WorkspaceChooseResult';
export type { WorkspaceDetection } from './WorkspaceDetection';
export type { WorkspaceGetActiveResult } from './WorkspaceGetActiveResult';
export type { WorkspaceKind } from './WorkspaceKind';
export type { WorkspacePathParams } from './WorkspacePathParams';
export type { WorkspaceSetActiveParams } from './WorkspaceSetActiveParams';
