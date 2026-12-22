/**
 * Approved AI fix flow (#08) state machine: E-13 context approval → E-20 diff
 * approval → E-21 applying/rescan result → revert. Shared by the E-17 report
 * screen (renders the dialogs) and its event listener hook.
 *
 * Events that drive the flow:
 *  - `evt.ai.updated {ai_call_id, status, fix_id?}` (waiting → fix proposal)
 *  - `evt.scan.progress {scan_id, step, current, total}` (rescan counter)
 *  - `evt.scan.updated {scan_id, status}` (rescan terminal)
 *  - `evt.fix.updated {fix_id, state, rescan_outcome?}` (rescan outcome / revert)
 */
import { create } from 'zustand';
import type { QueryClient } from '@tanstack/react-query';
import type { IpcClient } from '../ipc/client';
import type { RescanOutcome } from '../ipc/contract';
import {
  errorCode,
  errorMessage,
  mergeApprovalIntoFix,
  ownEditErrorMessage,
  toAiCallView,
  toAiUpdatedEvent,
  toApprovalDecisionView,
  toApprovalView,
  toFixProposalView,
  toFixUpdatedEvent,
  type AiCallView,
  type FixProposalView,
} from '../ipc/adapters';
import {
  CONTEXT_DENIED_TOAST,
  FIX_CONFIRMATION_HINT,
  FIX_ERROR_TITLE,
  FIX_REJECTED_TOAST,
  fixContextChangedMessage,
} from '../domain/decisions';
import { useAppStore } from './appStore';

export type FixFlowStep =
  | 'idle'
  | 'preparing_ai'
  | 'context'
  | 'preparing_fix'
  | 'diff'
  | 'apply'
  | 'rescan'
  | 'result'
  | 'error';

export type ContextPhase = 'approval' | 'waiting' | 'error';

/** Which entry point started the flow (#08 Çöz, #09 AI own proposal, #09 user diff). */
export type FixFlowMode = 'solve' | 'own_proposal' | 'user_diff';

export interface FixFlowState {
  step: FixFlowStep;
  mode: FixFlowMode | null;
  findingId: string | null;
  /** Typed instruction of the "Kendi önerimi uygula" flow (shown in E-13/E-20/E-21). */
  ownProposalText: string | null;
  aiCall: AiCallView | null;
  contextPhase: ContextPhase;
  contextError: string | null;
  contextBusy: boolean;
  fix: FixProposalView | null;
  approvalId: string | null;
  contextChangedMessage: string | null;
  diffError: string | null;
  snapshotId: string | null;
  rescanScanId: string | null;
  rescanProgress: { current: number; total: number } | null;
  outcome: RescanOutcome | null;
  applying: boolean;
  reverting: boolean;
  reverted: boolean;
  resultError: string | null;
  error: string | null;
  errorTitle: string | null;
}

export const INITIAL_FIX_FLOW: FixFlowState = {
  step: 'idle',
  mode: null,
  findingId: null,
  ownProposalText: null,
  aiCall: null,
  contextPhase: 'approval',
  contextError: null,
  contextBusy: false,
  fix: null,
  approvalId: null,
  contextChangedMessage: null,
  diffError: null,
  snapshotId: null,
  rescanScanId: null,
  rescanProgress: null,
  outcome: null,
  applying: false,
  reverting: false,
  reverted: false,
  resultError: null,
  error: null,
  errorTitle: null,
};

export const useFixFlowStore = create<FixFlowState>(() => ({ ...INITIAL_FIX_FLOW }));

/**
 * Monotonic token: incremented on every reset/close so a late response from a
 * cancelled `fix.prepareAi` call cannot re-open the dialog.
 */
let flowGeneration = 0;

export function resetFixFlowStore(): void {
  flowGeneration += 1;
  useFixFlowStore.setState({ ...INITIAL_FIX_FLOW });
}

export function closeFixFlow(): void {
  resetFixFlowStore();
}

function patch(partial: Partial<FixFlowState>): void {
  useFixFlowStore.setState(partial);
}

function announce(text: string): void {
  useAppStore.getState().setAnnouncement(text);
}

async function refreshFindings(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['findings'] }),
    queryClient.invalidateQueries({ queryKey: ['finding-counts'] }),
    queryClient.invalidateQueries({ queryKey: ['finding'] }),
    queryClient.invalidateQueries({ queryKey: ['shell'] }),
  ]);
}

function errorDetails(error: unknown): Record<string, unknown> {
  if (typeof error === 'object' && error !== null && 'details' in error) {
    const details = (error as { details?: unknown }).details;
    if (typeof details === 'object' && details !== null) return details as Record<string, unknown>;
  }
  return {};
}

/* ------------------------------ Entry points ----------------------------- */

/** E-18/E-17 [Çöz] with AI connected: `fix.prepareAi` → E-13 context approval. */
export async function startSolveFlow(
  client: IpcClient,
  queryClient: QueryClient,
  findingId: string,
): Promise<void> {
  await startAiFixFlow(client, queryClient, findingId, 'solve', null);
}

/**
 * #09 AI path: [Diff'e çevir] → `fix.prepareAi({mode:'own_proposal', instruction})`
 * → E-13 (the instruction is part of the approved manifest; mock/BE include it)
 * → E-20 → E-21, identical to the #08 solve flow.
 */
export async function startOwnProposalFlow(
  client: IpcClient,
  queryClient: QueryClient,
  findingId: string,
  instruction: string,
): Promise<void> {
  await startAiFixFlow(client, queryClient, findingId, 'own_proposal', instruction.trim());
}

async function startAiFixFlow(
  client: IpcClient,
  queryClient: QueryClient,
  findingId: string,
  mode: 'solve' | 'own_proposal',
  instruction: string | null,
): Promise<void> {
  resetFixFlowStore();
  const generation = flowGeneration;
  patch({
    step: 'preparing_ai',
    findingId,
    mode,
    ownProposalText: instruction,
  });
  try {
    const raw = await client.request(
      'fix.prepareAi',
      mode === 'own_proposal'
        ? { finding_id: findingId, mode, instruction: instruction ?? '' }
        : { finding_id: findingId, mode },
    );
    const call = toAiCallView(raw);
    if (generation !== flowGeneration) {
      // Cancelled while in flight: consume the just-created call as a denial.
      if (call) {
        try {
          await client.request('ai.decide', { ai_call_id: call.aiCallId, decision: 'deny' });
        } catch {
          /* already decided or expired */
        }
      }
      return;
    }
    if (!call) {
      patch({
        step: 'error',
        error: errorMessage({ code: 'AI_BAD_RESPONSE' }),
        errorTitle: FIX_ERROR_TITLE,
      });
      return;
    }
    patch({ step: 'context', aiCall: call, contextPhase: 'approval', contextBusy: false });
  } catch (error) {
    if (generation !== flowGeneration) return;
    patch({ step: 'error', error: errorMessage(error), errorTitle: FIX_ERROR_TITLE });
    await refreshFindings(queryClient);
  }
}

/**
 * #09 no-AI path (B-03 diff editor): `fix.prepareUserDiff({finding_id, files,
 * instruction?})` creates a `user_edited` fix proposal from the complete new
 * file text; then `fix.get` + `fix.prepareApply` open the same E-20 approval
 * as the AI flow. The trimmed E-19 instruction is sent when present (stored as
 * the fix's own-proposal text and carried into history/approval). Guard/path
 * errors are returned so the editor can show them inline and stay open.
 */
export async function startUserDiffFlow(
  client: IpcClient,
  queryClient: QueryClient,
  findingId: string,
  file: { path: string; content_after: string },
  instruction?: string | null,
): Promise<{ ok: true } | { ok: false; message: string }> {
  resetFixFlowStore();
  const generation = flowGeneration;
  const trimmedInstruction = instruction?.trim() ?? '';
  try {
    const raw = await client.request('fix.prepareUserDiff', {
      finding_id: findingId,
      files: [{ path: file.path, content_after: file.content_after }],
      ...(trimmedInstruction !== '' ? { instruction: trimmedInstruction } : {}),
    });
    const view = toFixProposalView(raw);
    if (!view) {
      return { ok: false, message: errorMessage({ code: 'FIX_BAD_RESPONSE' }) };
    }
    if (generation !== flowGeneration) return { ok: true };
    patch({
      step: 'preparing_fix',
      mode: 'user_diff',
      findingId,
      ownProposalText: instruction ?? null,
      fix: view,
    });
    await loadFixProposal(client, queryClient, view.fixId);
    return { ok: true };
  } catch (error) {
    return { ok: false, message: ownEditErrorMessage(error) };
  }
}

/** E-13 [Onayla ve gönder]: `ai.decide approve`; waits for the synchronous result or `evt.ai.updated`. */
export async function approveContext(client: IpcClient, queryClient: QueryClient): Promise<void> {
  const state = useFixFlowStore.getState();
  const call = state.aiCall;
  if (!call || state.contextBusy) return;
  patch({ contextBusy: true, contextError: null, contextPhase: 'waiting' });
  try {
    const result = await client.request('ai.decide', {
      ai_call_id: call.aiCallId,
      decision: 'approve',
    });
    const current = useFixFlowStore.getState();
    // The user cancelled / closed while the provider call was in flight.
    if (current.step !== 'context' || !current.aiCall || current.aiCall.aiCallId !== call.aiCallId) {
      return;
    }
    if (result.fix_id) {
      await loadFixProposal(client, queryClient, result.fix_id);
      return;
    }
    if (result.status === 'succeeded') {
      patch({ contextBusy: false, contextPhase: 'error', contextError: errorMessage({ code: 'FIX_BAD_RESPONSE' }) });
      return;
    }
    patch({ contextBusy: false, contextPhase: 'waiting' });
  } catch (error) {
    const current = useFixFlowStore.getState();
    if (current.step !== 'context') return;
    if (!current.aiCall || current.aiCall.aiCallId !== call.aiCallId) return;
    patch({
      contextBusy: false,
      contextPhase: 'error',
      contextError: errorMessage(error),
    });
  }
}

/** E-13 [Vazgeç] / waiting [İptal] / Esc: records a denial, no context is sent. */
export async function denyContext(
  client: IpcClient,
  queryClient: QueryClient,
  options: { announce?: boolean } = {},
): Promise<void> {
  const call = useFixFlowStore.getState().aiCall;
  if (call) {
    try {
      await client.request('ai.decide', { ai_call_id: call.aiCallId, decision: 'deny' });
    } catch {
      /* already failed/decided: closing is still valid */
    }
  }
  resetFixFlowStore();
  if (options.announce !== false) announce(CONTEXT_DENIED_TOAST);
  await refreshFindings(queryClient);
}

/** Closes an error state (no denial request when the call already failed). */
export function closeFlowError(): void {
  resetFixFlowStore();
}

function contextFileFromError(error: unknown, fallback: string): string {
  const details = errorDetails(error);
  if (typeof details.file === 'string' && details.file.length > 0) return details.file;
  if (Array.isArray(details.files)) {
    const first = details.files.find((file): file is string => typeof file === 'string');
    if (first) return first;
  }
  return fallback;
}

/** Loads `fix.get` + `fix.prepareApply` and shows E-20 with the merged payload. */
async function loadFixProposal(
  client: IpcClient,
  queryClient: QueryClient,
  fixId: string,
  keepContextChange: boolean = false,
): Promise<void> {
  if (!keepContextChange) patch({ step: 'preparing_fix' });
  try {
    const rawFix = await client.request('fix.get', { fix_id: fixId });
    const fix = toFixProposalView(rawFix);
    if (!fix) {
      patch({
        step: 'error',
        error: errorMessage({ code: 'FIX_BAD_RESPONSE' }),
        errorTitle: FIX_ERROR_TITLE,
      });
      return;
    }
    let merged = fix;
    let approvalId: string | null = fix.approvalId;
    try {
      const approvalRaw = await client.request('fix.prepareApply', { fix_id: fixId });
      const approval = toApprovalView(approvalRaw);
      if (approval) {
        approvalId = approval.approvalId;
        merged = mergeApprovalIntoFix(fix, approval.payload);
      }
    } catch (error) {
      const code = errorCode(error);
      if (
        code === 'APPROVAL_CONTEXT_CHANGED' ||
        (keepContextChange && code === 'FIX_INVALID_STATE')
      ) {
        if (keepContextChange) {
          // The approval was invalidated; keep the refreshed content and the
          // "not applicable anymore" message shown on E-20.
          patch({ step: 'diff', fix: merged, approvalId: null });
        } else {
          const file = contextFileFromError(error, merged.files[0]?.path ?? '');
          patch({
            step: 'diff',
            fix: merged,
            approvalId: null,
            diffError: null,
            contextChangedMessage: fixContextChangedMessage(file),
          });
        }
        await refreshFindings(queryClient);
        return;
      }
      throw error;
    }
    patch({
      step: 'diff',
      fix: merged,
      approvalId,
      diffError: null,
      ...(keepContextChange ? {} : { contextChangedMessage: null }),
    });
  } catch (error) {
    patch({ step: 'error', error: errorMessage(error), errorTitle: FIX_ERROR_TITLE });
    await refreshFindings(queryClient);
  }
}

/** E-20 [Vazgeç] / Esc: `fix.reject`; no file changes. */
export async function rejectFixFlow(client: IpcClient, queryClient: QueryClient): Promise<void> {
  const fixId = useFixFlowStore.getState().fix?.fixId;
  if (fixId) {
    try {
      await client.request('fix.reject', { fix_id: fixId });
    } catch {
      /* invalidated/rejected already: closing is still valid */
    }
  }
  resetFixFlowStore();
  announce(FIX_REJECTED_TOAST);
  await refreshFindings(queryClient);
}

/** E-20 [Onayla ve uygula]: `approvals.decide approve` → E-21 driven by events. */
export async function approveFixFlow(
  client: IpcClient,
  queryClient: QueryClient,
  confirmations?: Record<string, boolean>,
): Promise<void> {
  const state = useFixFlowStore.getState();
  const fix = state.fix;
  const approvalId = state.approvalId;
  if (!fix || !approvalId || state.applying) return;
  patch({
    step: 'apply',
    applying: true,
    diffError: null,
    resultError: null,
    snapshotId: null,
    rescanScanId: null,
    rescanProgress: null,
    outcome: null,
    reverted: false,
    contextChangedMessage: state.contextChangedMessage,
  });
  try {
    const result = await client.request('approvals.decide', {
      approval_id: approvalId,
      decision: 'approve',
      ...(confirmations ? { confirmations } : {}),
      client_request_id: `approve-${approvalId}`,
    });
    const decision = toApprovalDecisionView(result);
    const current = useFixFlowStore.getState();
    const responseOutcome = decision?.rescanOutcome ?? null;
    const outcome = current.outcome ?? responseOutcome;
    patch({
      applying: false,
      snapshotId: decision?.snapshotId ?? current.snapshotId,
      rescanScanId: decision?.rescanScanId ?? current.rescanScanId,
      ...(outcome ? { outcome } : {}),
      step: outcome ? 'result' : 'rescan',
      ...(outcome
        ? {
            fix: current.fix
              ? { ...current.fix, state: 'applied', rescanOutcome: outcome }
              : null,
          }
        : {}),
    });
    if (responseOutcome) {
      await applyOutcomeFromFix(client, queryClient, fix.fixId, responseOutcome);
    }
  } catch (error) {
    const code = errorCode(error);
    if (code === 'APPROVAL_CONTEXT_CHANGED') {
      const file = contextFileFromError(error, fix.files[0]?.path ?? '');
      patch({
        step: 'diff',
        applying: false,
        rescanScanId: null,
        snapshotId: null,
        diffError: null,
        contextChangedMessage: fixContextChangedMessage(file),
      });
      await loadFixProposal(client, queryClient, fix.fixId, true);
      return;
    }
    if (code === 'APPROVAL_ALREADY_DECIDED') {
      // Idempotent: never show this as an error; refresh the finding state.
      resetFixFlowStore();
      await refreshFindings(queryClient);
      return;
    }
    if (code === 'APPROVAL_CONFIRMATION_REQUIRED') {
      patch({ step: 'diff', applying: false, diffError: FIX_CONFIRMATION_HINT });
      return;
    }
    patch({ step: 'diff', applying: false, diffError: errorMessage(error) });
  }
}

/** After APPROVAL_CONTEXT_CHANGED: [Yeni öneri iste] → new AI call (E-13 again). */
export async function requestNewProposal(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = useFixFlowStore.getState();
  const findingId = state.findingId;
  if (!findingId) {
    resetFixFlowStore();
    return;
  }
  // #09: own proposal re-runs with the same typed instruction; user edits have no AI call.
  if (state.mode === 'own_proposal' && state.ownProposalText) {
    await startOwnProposalFlow(client, queryClient, findingId, state.ownProposalText);
    return;
  }
  if (state.mode === 'user_diff') {
    await rejectFixFlow(client, queryClient);
    return;
  }
  await startSolveFlow(client, queryClient, findingId);
}

/** E-21 [Yeniden taramayı iptal et]: `scan.cancel` on the rescan → unverified. */
export async function cancelRescanFlow(client: IpcClient): Promise<void> {
  const scanId = useFixFlowStore.getState().rescanScanId;
  if (!scanId) return;
  try {
    await client.request('scan.cancel', { scan_id: scanId });
  } catch (error) {
    patch({ resultError: errorMessage(error) });
  }
}

/** E-21 [Geri al]: `fix.revert` (no approval; reverts files, finding back to open). */
export async function revertFixFlow(client: IpcClient, queryClient: QueryClient): Promise<void> {
  const state = useFixFlowStore.getState();
  const fixId = state.fix?.fixId;
  if (!fixId || state.reverting || state.reverted) return;
  patch({ reverting: true, resultError: null });
  try {
    await client.request('fix.revert', { fix_id: fixId });
    const current = useFixFlowStore.getState();
    patch({
      reverting: false,
      reverted: true,
      fix: current.fix ? { ...current.fix, state: 'reverted' } : null,
    });
    await refreshFindings(queryClient);
  } catch (error) {
    patch({ reverting: false, resultError: errorMessage(error) });
  }
}

/* ------------------------------ Event inputs ----------------------------- */

export async function handleAiUpdatedEvent(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toAiUpdatedEvent(payload);
  if (!event || event.aiCallId === null) return;
  const state = useFixFlowStore.getState();
  if (!state.aiCall || state.aiCall.aiCallId !== event.aiCallId) return;
  if (event.status === 'succeeded') {
    // The synchronous ai.decide response may already have started loading the fix.
    if (event.fixId && (state.step === 'context' || state.step === 'preparing_ai')) {
      await loadFixProposal(client, queryClient, event.fixId);
    }
    return;
  }
  if (event.status === 'failed' && state.step === 'context') {
    patch({
      step: 'context',
      contextBusy: false,
      contextPhase: 'error',
      contextError: errorMessage({ code: 'AI_BAD_RESPONSE' }),
    });
  }
}

export function handleRescanProgressEvent(payload: unknown): void {
  if (typeof payload !== 'object' || payload === null) return;
  const p = payload as Record<string, unknown>;
  const scanId = typeof p.scan_id === 'string' ? p.scan_id : null;
  if (!scanId) return;
  const state = useFixFlowStore.getState();
  if (state.step !== 'apply' && state.step !== 'rescan') return;
  if (state.rescanScanId !== null && state.rescanScanId !== scanId) return;
  if (state.rescanScanId === null && state.step !== 'apply') return;
  const current = typeof p.current === 'number' ? p.current : 0;
  const total = typeof p.total === 'number' ? p.total : 0;
  patch({
    rescanScanId: state.rescanScanId ?? scanId,
    rescanProgress: { current, total },
  });
}

async function applyOutcomeFromFix(
  client: IpcClient,
  queryClient: QueryClient,
  fixId: string,
  fallbackOutcome: RescanOutcome,
): Promise<void> {
  let outcome = fallbackOutcome;
  let rescanFinishedAt: string | null = null;
  let rescanNote: string | null = null;
  let fixState: FixProposalView['state'] | null = null;
  let rescanScanId: string | null = null;
  try {
    const raw = await client.request('fix.get', { fix_id: fixId });
    const view = toFixProposalView(raw);
    if (view) {
      if (view.rescanOutcome) outcome = view.rescanOutcome;
      rescanFinishedAt = view.rescanFinishedAt;
      rescanNote = view.rescanNote;
      fixState = view.state;
      rescanScanId = view.rescanScanId;
    }
  } catch {
    /* keep the event outcome */
  }
  // The BE FixDetail carries no rescan timestamp: the rescan scan summary does.
  const scanId = rescanScanId ?? useFixFlowStore.getState().rescanScanId;
  if (rescanFinishedAt === null && scanId) {
    try {
      const scan = await client.request('scan.get', { scan_id: scanId });
      rescanFinishedAt = scan.finished_at ?? scan.started_at ?? null;
    } catch {
      /* date falls back to applied_at / created_at */
    }
  }
  const state = useFixFlowStore.getState();
  if (!state.fix || state.fix.fixId !== fixId) return;
  patch({
    step: 'result',
    applying: false,
    outcome,
    rescanScanId: scanId ?? state.rescanScanId,
    fix: {
      ...state.fix,
      state: fixState ?? state.fix.state,
      rescanOutcome: outcome,
      rescanFinishedAt: rescanFinishedAt ?? state.fix.rescanFinishedAt,
      rescanNote: rescanNote ?? state.fix.rescanNote,
    },
  });
  await refreshFindings(queryClient);
}

export async function handleFixUpdatedEvent(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toFixUpdatedEvent(payload);
  if (!event) return;
  const state = useFixFlowStore.getState();
  if (!state.fix || state.fix.fixId !== event.fixId) return;
  if (event.state === 'reverted') return;
  if (!event.rescanOutcome) return;
  if (state.step === 'result' && state.outcome === event.rescanOutcome) return;
  await applyOutcomeFromFix(client, queryClient, event.fixId, event.rescanOutcome);
}

export async function handleRescanScanUpdatedEvent(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  if (typeof payload !== 'object' || payload === null) return;
  const p = payload as Record<string, unknown>;
  const scanId = typeof p.scan_id === 'string' ? p.scan_id : null;
  const status = typeof p.status === 'string' ? p.status : null;
  if (!scanId || !status || (status !== 'completed' && status !== 'cancelled' && status !== 'failed'))
    return;
  const state = useFixFlowStore.getState();
  if (!state.fix || state.rescanScanId !== scanId) return;
  if (state.step !== 'rescan' && state.step !== 'apply') return;
  // Refresh the fix row; fall back to the scan status if fix.updated is late.
  try {
    const raw = await client.request('fix.get', { fix_id: state.fix.fixId });
    const view = toFixProposalView(raw);
    if (view?.rescanOutcome) {
      await applyOutcomeFromFix(client, queryClient, state.fix.fixId, view.rescanOutcome);
    }
  } catch {
    /* fix.updated will carry the outcome */
  }
}
