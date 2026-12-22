// Generated TypeScript wire types for the UI <-> core contract.
// Owner: backend (crates/contract). Do not edit any file in this directory by hand.
// Regenerate with: cargo test -p duyarga-contract   (ts-rs writes *.ts here via TS_RS_EXPORT_DIR).
// index.ts is the BE-maintained barrel over the ts-rs output (one file per Rust type).

export const CONTRACT_VERSION = 1;
export const PRIVACY_TEXT_ID = 'privacy.v1';
export const PRIVACY_TEXT_VERSION = '1.0';

// Event names emitted by the core on the Tauri event channel `duyarga://event`
// as { name, payload }; payload types are ScanProgressEvent / ScanUpdatedEvent / FindingsUpdatedEvent / KbUpdatedEvent.
export const EVENT_NAMES = {
  scanProgress: 'evt.scan.progress',
  scanUpdated: 'evt.scan.updated',
  findingsUpdated: 'evt.findings.updated',
  kbUpdated: 'evt.kb.updated',
} as const;

// Tauri command + event channel names used by the desktop shell (crates/app).
export const TAURI_IPC_COMMAND = 'ipc';
export const TAURI_EVENT_CHANNEL = 'duyarga://event';

export type { AiSummary } from './AiSummary';
export type { AngularDetection } from './AngularDetection';
export type { ApiError } from './ApiError';
export type { AppBootstrap } from './AppBootstrap';
export type { AppInfo } from './AppInfo';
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
export type { FindingDetail } from './FindingDetail';
export type { FindingListItem } from './FindingListItem';
export type { FindingsCounts } from './FindingsCounts';
export type { FindingsCountsParams } from './FindingsCountsParams';
export type { FindingsFilter } from './FindingsFilter';
export type { FindingsGetParams } from './FindingsGetParams';
export type { FindingsListParams } from './FindingsListParams';
export type { FindingsListResult } from './FindingsListResult';
export type { FindingStatus } from './FindingStatus';
export type { FindingsUpdatedEvent } from './FindingsUpdatedEvent';
export type { FixGuidance } from './FixGuidance';
export type { KbCheckResult } from './KbCheckResult';
export type { KbCounts } from './KbCounts';
export type { KbHistoryParams } from './KbHistoryParams';
export type { KbHistoryResult } from './KbHistoryResult';
export type { KbStatus } from './KbStatus';
export type { KbUpdatedEvent } from './KbUpdatedEvent';
export type { KbUpdateResult } from './KbUpdateResult';
export type { Location } from './Location';
export type { ModuleCard } from './ModuleCard';
export type { ModulesAvailability } from './ModulesAvailability';
export type { ModuleStatus } from './ModuleStatus';
export type { NoParams } from './NoParams';
export type { Origin } from './Origin';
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
export type { SettingsGetParams } from './SettingsGetParams';
export type { SettingsGetResult } from './SettingsGetResult';
export type { SettingsSetManyParams } from './SettingsSetManyParams';
export type { SettingsSetManyResult } from './SettingsSetManyResult';
export type { SettingsSetParams } from './SettingsSetParams';
export type { SettingsSetResult } from './SettingsSetResult';
export type { Severity } from './Severity';
export type { SkippedFile } from './SkippedFile';
export type { UnsupportedGroup } from './UnsupportedGroup';
export type { UpdateRunItem } from './UpdateRunItem';
export type { Workspace } from './Workspace';
export type { WorkspaceChooseResult } from './WorkspaceChooseResult';
export type { WorkspaceDetection } from './WorkspaceDetection';
export type { WorkspaceGetActiveResult } from './WorkspaceGetActiveResult';
export type { WorkspaceKind } from './WorkspaceKind';
export type { WorkspacePathParams } from './WorkspacePathParams';
export type { WorkspaceSetActiveParams } from './WorkspaceSetActiveParams';
