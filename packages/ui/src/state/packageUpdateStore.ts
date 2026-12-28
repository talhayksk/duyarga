/**
 * #20 — post-update AI error analysis and fix flow (E-28 → E-13 → E-34-like
 * approval → re-verification outcome → revert).
 *
 * State machine shared by the E-28 screen and the E-29 dialogs:
 *  - `packages.fix.prepareAi({update_id})` → E-13 context approval;
 *  - `ai.decide approve` → fix proposal (`fix.get` + `fix.prepareApply`);
 *  - [Onayla ve düzelt] → `approvals.decide approve` → the update re-runs build
 *    and tests (polled via `packages.update.get` / `fix.get` + events);
 *  - outcome: verified ("Düzeltildi ve doğrulandı") / still_open ("Hâlâ
 *    başarısız") / unverified ("Yeniden çalıştırma tamamlanamadı");
 *  - two separate revert actions: [Düzeltmeyi geri al] (`fix.revert`, keeps the
 *    update) and [Güncellemeyi geri al] (`packages.update.revert`).
 */
import { create } from 'zustand';
import type { QueryClient } from '@tanstack/react-query';
import type { IpcClient } from '../ipc/client';
import {
  errorCode,
  errorMessage,
  mergeApprovalIntoFix,
  packageFixErrorMessage,
  toAiCallView,
  toAiUpdatedEvent,
  toApprovalView,
  toFixProposalView,
  toFixUpdatedEvent,
  toPackageUpdateView,
  type AiCallView,
  type FixProposalView,
} from '../ipc/adapters';
import { CONTEXT_DENIED_TOAST } from '../domain/decisions';
import {
  PKG_CONFIRMATION_HINT,
  PKG_CONTEXT_CHANGED,
  PKG_FIX_REJECTED_TOAST,
  packageFixOutcome,
  type PackageFixOutcome,
} from '../domain/packages';
import { useAppStore } from './appStore';

export type PackageFixStep =
  | 'idle'
  | 'preparing_ai'
  | 'context'
  | 'preparing_fix'
  | 'approval'
  | 'applying'
  | 'result'
  | 'error';

export type PackageFixContextPhase = 'approval' | 'waiting' | 'error';

export interface PackageFixState {
  step: PackageFixStep;
  updateId: string | null;
  aiCall: AiCallView | null;
  contextPhase: PackageFixContextPhase;
  contextError: string | null;
  contextBusy: boolean;
  fix: FixProposalView | null;
  approvalId: string | null;
  contextChangedMessage: string | null;
  diffError: string | null;
  applying: boolean;
  outcome: PackageFixOutcome | null;
  revertingFix: boolean;
  fixReverted: boolean;
  revertingUpdate: boolean;
  updateReverted: boolean;
  actionError: string | null;
  error: string | null;
}

export const INITIAL_PACKAGE_FIX_STATE: PackageFixState = {
  step: 'idle',
  updateId: null,
  aiCall: null,
  contextPhase: 'approval',
  contextError: null,
  contextBusy: false,
  fix: null,
  approvalId: null,
  contextChangedMessage: null,
  diffError: null,
  applying: false,
  outcome: null,
  revertingFix: false,
  fixReverted: false,
  revertingUpdate: false,
  updateReverted: false,
  actionError: null,
  error: null,
};

export const usePackageFixStore = create<PackageFixState>(() => ({
  ...INITIAL_PACKAGE_FIX_STATE,
}));

let packageFixGeneration = 0;

export function resetPackageFixStore(): void {
  packageFixGeneration += 1;
  usePackageFixStore.setState({ ...INITIAL_PACKAGE_FIX_STATE });
}

function patch(partial: Partial<PackageFixState>): void {
  usePackageFixStore.setState(partial);
}

function announce(text: string): void {
  useAppStore.getState().setAnnouncement(text);
}

async function invalidatePackageQueries(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['package-update'] }),
    queryClient.invalidateQueries({ queryKey: ['package-update-fix'] }),
    queryClient.invalidateQueries({ queryKey: ['package-inventory'] }),
    queryClient.invalidateQueries({ queryKey: ['report-preview'] }),
  ]);
}

function errorDetails(error: unknown): Record<string, unknown> {
  if (typeof error === 'object' && error !== null && 'details' in error) {
    const details = (error as { details?: unknown }).details;
    if (typeof details === 'object' && details !== null) return details as Record<string, unknown>;
  }
  return {};
}

/** E-28 [AI ile hatayı çöz]: `packages.fix.prepareAi({update_id})` → E-13. */
export async function startPackageFix(
  client: IpcClient,
  queryClient: QueryClient,
  updateId: string,
): Promise<void> {
  resetPackageFixStore();
  const generation = packageFixGeneration;
  patch({ step: 'preparing_ai', updateId });
  try {
    const raw = await client.request('packages.fix.prepareAi', { update_id: updateId });
    const call = toAiCallView(raw);
    if (generation !== packageFixGeneration) {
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
        error: packageFixErrorMessage({ code: 'UPDATE_FIX_BAD_RESPONSE' }),
      });
      return;
    }
    patch({ step: 'context', aiCall: call, contextPhase: 'approval', contextBusy: false });
  } catch (error) {
    if (generation !== packageFixGeneration) return;
    patch({ step: 'error', error: packageFixErrorMessage(error) });
    await invalidatePackageQueries(queryClient);
  }
}

/** E-13 [Onayla ve gönder]: `ai.decide approve` → fix proposal → approval dialog. */
export async function approvePackageFixContext(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = usePackageFixStore.getState();
  const call = state.aiCall;
  if (!call || state.contextBusy) return;
  patch({ contextBusy: true, contextError: null, contextPhase: 'waiting' });
  try {
    const result = await client.request('ai.decide', {
      ai_call_id: call.aiCallId,
      decision: 'approve',
    });
    const current = usePackageFixStore.getState();
    if (current.step !== 'context' || !current.aiCall || current.aiCall.aiCallId !== call.aiCallId) {
      return;
    }
    if (result.fix_id) {
      await loadPackageFixProposal(client, queryClient, result.fix_id);
      return;
    }
    if (result.status === 'succeeded') {
      patch({
        contextBusy: false,
        contextPhase: 'error',
        contextError: packageFixErrorMessage({ code: 'UPDATE_FIX_BAD_RESPONSE' }),
      });
      return;
    }
    patch({ contextBusy: false, contextPhase: 'waiting' });
  } catch (error) {
    const current = usePackageFixStore.getState();
    if (current.step !== 'context') return;
    if (!current.aiCall || current.aiCall.aiCallId !== call.aiCallId) return;
    if (errorCode(error) === 'FIX_GUARD_BLOCKED') {
      const details = errorDetails(error);
      const fixId = typeof details.fix_id === 'string' ? details.fix_id : null;
      if (fixId) {
        patch({ contextBusy: false, contextPhase: 'approval' });
        await loadPackageFixProposal(client, queryClient, fixId);
        return;
      }
    }
    patch({
      contextBusy: false,
      contextPhase: 'error',
      contextError: packageFixErrorMessage(error),
    });
  }
}

/** E-13 [Vazgeç] / waiting [İptal] / Esc: records a denial, no file changes. */
export async function denyPackageFixContext(
  client: IpcClient,
  queryClient: QueryClient,
  options: { announce?: boolean } = {},
): Promise<void> {
  const call = usePackageFixStore.getState().aiCall;
  if (call) {
    try {
      await client.request('ai.decide', { ai_call_id: call.aiCallId, decision: 'deny' });
    } catch {
      /* already failed/decided: closing is still valid */
    }
  }
  resetPackageFixStore();
  if (options.announce !== false) announce(CONTEXT_DENIED_TOAST);
  await invalidatePackageQueries(queryClient);
}

export function closePackageFixError(): void {
  resetPackageFixStore();
}

/** Loads `fix.get` + `fix.prepareApply` and shows the E-34-like approval dialog. */
async function loadPackageFixProposal(
  client: IpcClient,
  queryClient: QueryClient,
  fixId: string,
  keepContextChange = false,
): Promise<void> {
  if (!keepContextChange) patch({ step: 'preparing_fix' });
  try {
    const rawFix = await client.request('fix.get', { fix_id: fixId });
    const fix = toFixProposalView(rawFix);
    if (!fix) {
      patch({ step: 'error', error: packageFixErrorMessage({ code: 'UPDATE_FIX_BAD_RESPONSE' }) });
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
      if (code === 'FIX_GUARD_BLOCKED') {
        const details = errorDetails(error);
        const guard =
          typeof details.guard_result === 'string' ? details.guard_result : merged.guardResult;
        patch({
          step: 'approval',
          fix: {
            ...merged,
            guardResult: guard ?? 'blocked_test_removal_or_skip',
            guardBlocked: true,
          },
          approvalId: null,
          diffError: null,
        });
        return;
      }
      if (
        code === 'APPROVAL_CONTEXT_CHANGED' ||
        (keepContextChange && code === 'FIX_INVALID_STATE')
      ) {
        patch({
          step: 'approval',
          fix: merged,
          approvalId: null,
          diffError: null,
          ...(keepContextChange ? {} : { contextChangedMessage: PKG_CONTEXT_CHANGED }),
        });
        await invalidatePackageQueries(queryClient);
        return;
      }
      throw error;
    }
    patch({
      step: 'approval',
      fix: merged,
      approvalId,
      diffError: null,
      ...(keepContextChange ? {} : { contextChangedMessage: null }),
    });
  } catch (error) {
    patch({ step: 'error', error: packageFixErrorMessage(error) });
    await invalidatePackageQueries(queryClient);
  }
}

/** E-34-like [Vazgeç] / Esc: `fix.reject`; no file changes. */
export async function rejectPackageFix(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const fixId = usePackageFixStore.getState().fix?.fixId;
  if (fixId) {
    try {
      await client.request('fix.reject', { fix_id: fixId });
    } catch {
      /* invalidated/rejected already: closing is still valid */
    }
  }
  resetPackageFixStore();
  announce(PKG_FIX_REJECTED_TOAST);
  await invalidatePackageQueries(queryClient);
}

/**
 * [Onayla ve düzelt]: `fix.prepareApply({fix_id, confirmations?})` →
 * `approvals.decide approve` → build + tests re-run → outcome.
 */
export async function approvePackageFix(
  client: IpcClient,
  queryClient: QueryClient,
  confirmations?: Record<string, boolean>,
): Promise<void> {
  const state = usePackageFixStore.getState();
  const fix = state.fix;
  if (!fix || state.applying) return;
  patch({
    step: 'applying',
    applying: true,
    diffError: null,
    actionError: null,
    outcome: null,
    fixReverted: false,
    updateReverted: false,
  });
  try {
    let approvalId = state.approvalId;
    if (!approvalId || confirmations) {
      const approvalRaw = await client.request('fix.prepareApply', {
        fix_id: fix.fixId,
        ...(confirmations ? { confirmations } : {}),
      });
      const approval = toApprovalView(approvalRaw);
      if (approval) approvalId = approval.approvalId;
    }
    if (!approvalId) {
      patch({
        step: 'approval',
        applying: false,
        diffError: errorMessage({ code: 'FIX_INVALID_STATE' }),
      });
      return;
    }
    await client.request('approvals.decide', {
      approval_id: approvalId,
      decision: 'approve',
      ...(confirmations ? { confirmations } : {}),
      client_request_id: `pkg-fix-${approvalId}`,
    });
    await invalidatePackageQueries(queryClient);
    await syncPackageFixOutcome(client, queryClient);
  } catch (error) {
    const code = errorCode(error);
    if (code === 'APPROVAL_CONTEXT_CHANGED') {
      patch({ applying: false, contextChangedMessage: PKG_CONTEXT_CHANGED });
      await loadPackageFixProposal(client, queryClient, fix.fixId, true);
      return;
    }
    if (code === 'APPROVAL_CONFIRMATION_REQUIRED') {
      patch({ step: 'approval', applying: false, diffError: PKG_CONFIRMATION_HINT });
      return;
    }
    if (code === 'FIX_GUARD_BLOCKED') {
      const details = errorDetails(error);
      const guard =
        typeof details.guard_result === 'string'
          ? details.guard_result
          : 'blocked_test_removal_or_skip';
      patch({
        step: 'approval',
        applying: false,
        fix: { ...fix, guardResult: guard, guardBlocked: true },
        diffError: null,
      });
      return;
    }
    if (code === 'APPROVAL_ALREADY_DECIDED') {
      resetPackageFixStore();
      await invalidatePackageQueries(queryClient);
      return;
    }
    patch({ step: 'approval', applying: false, diffError: packageFixErrorMessage(error) });
  }
}

/**
 * Reads `packages.update.get` (+ `fix.get` when the update carries a fix) and
 * settles the E-29 outcome once the re-verification has finished.
 */
export async function syncPackageFixOutcome(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = usePackageFixStore.getState();
  const updateId = state.updateId;
  if (!updateId) return;
  if (state.step !== 'applying' && state.step !== 'result') return;
  const generation = packageFixGeneration;
  try {
    const update = toPackageUpdateView(
      await client.request('packages.update.get', { update_id: updateId }),
    );
    if (generation !== packageFixGeneration || !update) return;
    const current = usePackageFixStore.getState();
    if (current.step !== 'applying' && current.step !== 'result') return;
    if (update.state === 'reverted') {
      patch({
        step: 'result',
        applying: false,
        updateReverted: true,
        outcome: null,
        fixReverted: false,
        actionError: null,
      });
      await invalidatePackageQueries(queryClient);
      return;
    }
    let fixView = current.fix;
    if (update.fixId) {
      try {
        fixView = toFixProposalView(
          await client.request('fix.get', { fix_id: update.fixId }),
        );
      } catch {
        /* keep the current proposal view */
      }
    }
    const stillRunning =
      update.state === 'running' ||
      update.state === 'applied' ||
      update.state === 'approved' ||
      update.state === 'proposed';
    if (stillRunning) {
      if (fixView) patch({ fix: fixView });
      return;
    }
    if (fixView?.state === 'reverted') {
      patch({
        step: 'result',
        applying: false,
        outcome: null,
        fix: fixView,
        fixReverted: true,
        actionError: null,
      });
      await invalidatePackageQueries(queryClient);
      return;
    }
    const outcome = packageFixOutcome(fixView);
    if (outcome !== null) {
      patch({
        step: 'result',
        applying: false,
        outcome,
        fix: fixView ?? current.fix,
        fixReverted: false,
        actionError: null,
      });
      await invalidatePackageQueries(queryClient);
    } else if (fixView) {
      patch({ fix: fixView });
    }
  } catch {
    /* transient read failure: polling/events will retry */
  }
}

/** [Düzeltmeyi geri al]: `fix.revert` (no approval; keeps the update). */
export async function revertPackageFix(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = usePackageFixStore.getState();
  const fixId = state.fix?.fixId;
  if (!fixId || state.revertingFix || state.fixReverted) return;
  patch({ revertingFix: true, actionError: null });
  try {
    const raw = await client.request('fix.revert', { fix_id: fixId });
    const fixView = toFixProposalView(raw);
    const current = usePackageFixStore.getState();
    patch({
      revertingFix: false,
      fixReverted: true,
      outcome: null,
      fix: fixView ?? current.fix,
      step: current.step === 'result' ? 'result' : current.step,
    });
    await invalidatePackageQueries(queryClient);
  } catch (error) {
    patch({ revertingFix: false, actionError: errorMessage(error) });
  }
}

/** [Güncellemeyi geri al]: `packages.update.revert` (back to before the update). */
export async function revertPackageUpdateFromFix(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = usePackageFixStore.getState();
  const updateId = state.updateId;
  if (!updateId || state.revertingUpdate || state.updateReverted) return;
  patch({ revertingUpdate: true, actionError: null });
  try {
    await client.request('packages.update.revert', { update_id: updateId });
    patch({
      revertingUpdate: false,
      updateReverted: true,
      outcome: null,
      fixReverted: false,
    });
    await invalidatePackageQueries(queryClient);
  } catch (error) {
    patch({ revertingUpdate: false, actionError: errorMessage(error) });
  }
}

export function closePackageFix(): void {
  resetPackageFixStore();
}

/* ------------------------------ Event inputs ----------------------------- */

export async function handlePackageFixAiUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toAiUpdatedEvent(payload);
  if (!event || event.aiCallId === null) return;
  const state = usePackageFixStore.getState();
  if (!state.aiCall || state.aiCall.aiCallId !== event.aiCallId) return;
  if (event.status === 'succeeded') {
    if (event.fixId && (state.step === 'context' || state.step === 'preparing_ai')) {
      await loadPackageFixProposal(client, queryClient, event.fixId);
    }
    return;
  }
  if (event.status === 'failed' && state.step === 'context') {
    patch({
      step: 'context',
      contextBusy: false,
      contextPhase: 'error',
      contextError: packageFixErrorMessage({ code: 'UPDATE_FIX_BAD_RESPONSE' }),
    });
  }
}

export async function handlePackageFixFixUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toFixUpdatedEvent(payload);
  if (!event) return;
  const state = usePackageFixStore.getState();
  const fixId = state.fix?.fixId ?? null;
  if (fixId !== null && event.fixId !== fixId) return;
  await invalidatePackageQueries(queryClient);
  if (state.step === 'applying' || state.step === 'result') {
    await syncPackageFixOutcome(client, queryClient);
  }
}

export async function handlePackageFixPackagesUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  _payload: unknown,
): Promise<void> {
  const state = usePackageFixStore.getState();
  await invalidatePackageQueries(queryClient);
  if (state.step === 'applying' || state.step === 'result') {
    await syncPackageFixOutcome(client, queryClient);
  }
}
