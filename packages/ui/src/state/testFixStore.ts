/**
 * #16 — failed .NET test explanation and fix flow (E-33 → E-13 → E-34 →
 * single-test rerun outcome → revert). State machine shared by the E-33 screen
 * (renders the dialogs) and its event hook.
 *
 * Events that drive the flow:
 *  - `evt.ai.updated {ai_call_id, status, fix_id?}` (waiting → fix proposal)
 *  - `evt.tests.updated {run_id, status}` (single-test rerun terminal)
 *  - `evt.fix.updated {fix_id, state, rescan_outcome?}` (rerun outcome / revert)
 */
import { create } from 'zustand';
import type { QueryClient } from '@tanstack/react-query';
import type { IpcClient } from '../ipc/client';
import type { RescanOutcome } from '../ipc/contract';

import {
  errorCode,
  errorMessage,
  mergeApprovalIntoFix,
  readTestRunIdFromDecision,
  testFixErrorMessage,
  toAiCallView,
  toAiUpdatedEvent,
  toApprovalDecisionView,
  toApprovalView,
  toFixProposalView,
  toFixUpdatedEvent,
  toTestRunDetailView,
  type AiCallView,
  type FixProposalView,
} from '../ipc/adapters';
import {
  CONTEXT_DENIED_TOAST,
  FIX_CONFIRMATION_HINT,
} from '../domain/decisions';
import {
  TEST_FIX_CONTEXT_CHANGED,
  TEST_FIX_ERROR_TITLE,
  TEST_FIX_REJECTED_TOAST,
  testFixOutcomeFromRun,
  type TestFixOutcome,
} from '../domain/testAi';
import type { TestResultView, TestRunView } from '../domain/tests';
import { useAppStore } from './appStore';

export type TestFixStep =
  | 'idle'
  | 'preparing_ai'
  | 'context'
  | 'preparing_fix'
  | 'approval'
  | 'applying'
  | 'rerun'
  | 'result'
  | 'error';

export type TestFixContextPhase = 'approval' | 'waiting' | 'error';

export interface TestFixState {
  step: TestFixStep;
  testResultId: string | null;
  testKey: string | null;
  testName: string | null;
  /** Original failed run id (for "Testlere dön"). */
  runId: string | null;
  aiCall: AiCallView | null;
  contextPhase: TestFixContextPhase;
  contextError: string | null;
  contextBusy: boolean;
  fix: FixProposalView | null;
  approvalId: string | null;
  contextChangedMessage: string | null;
  diffError: string | null;
  applying: boolean;
  rerunRunId: string | null;
  rerunOutcome: TestFixOutcome | null;
  rerunResult: TestResultView | null;
  rerunRun: TestRunView | null;
  reverting: boolean;
  reverted: boolean;
  resultError: string | null;
  error: string | null;
  errorTitle: string | null;
}

export const INITIAL_TEST_FIX_STATE: TestFixState = {
  step: 'idle',
  testResultId: null,
  testKey: null,
  testName: null,
  runId: null,
  aiCall: null,
  contextPhase: 'approval',
  contextError: null,
  contextBusy: false,
  fix: null,
  approvalId: null,
  contextChangedMessage: null,
  diffError: null,
  applying: false,
  rerunRunId: null,
  rerunOutcome: null,
  rerunResult: null,
  rerunRun: null,
  reverting: false,
  reverted: false,
  resultError: null,
  error: null,
  errorTitle: null,
};

export const useTestFixStore = create<TestFixState>(() => ({ ...INITIAL_TEST_FIX_STATE }));

let fixGeneration = 0;

export function resetTestFixStore(): void {
  fixGeneration += 1;
  useTestFixStore.setState({ ...INITIAL_TEST_FIX_STATE });
}

function patch(partial: Partial<TestFixState>): void {
  useTestFixStore.setState(partial);
}

function announce(text: string): void {
  useAppStore.getState().setAnnouncement(text);
}

async function invalidateTestQueries(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['test-run'] }),
    queryClient.invalidateQueries({ queryKey: ['tests-history'] }),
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

function rescanOutcomeToFixOutcome(outcome: RescanOutcome | null): TestFixOutcome | null {
  if (outcome === 'verified') return 'verified';
  if (outcome === 'still_open') return 'still_open';
  if (outcome === 'unverified') return 'unverified';
  return null;
}

export interface StartTestFixArgs {
  testResultId: string;
  testKey: string;
  testName: string;
  runId: string;
}

/** E-33 [Kök nedeni açıkla ve düzeltme öner]: `tests.fix.prepareAi({test_result_id})` → E-13. */
export async function startTestFix(
  client: IpcClient,
  queryClient: QueryClient,
  args: StartTestFixArgs,
): Promise<void> {
  resetTestFixStore();
  const generation = fixGeneration;
  patch({
    step: 'preparing_ai',
    testResultId: args.testResultId,
    testKey: args.testKey,
    testName: args.testName,
    runId: args.runId,
  });
  try {
    const raw = await client.request('tests.fix.prepareAi', {
      test_result_id: args.testResultId,
    });
    const call = toAiCallView(raw);
    if (generation !== fixGeneration) {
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
        error: errorMessage({ code: 'FIX_BAD_RESPONSE' }),
        errorTitle: TEST_FIX_ERROR_TITLE,
      });
      return;
    }
    patch({ step: 'context', aiCall: call, contextPhase: 'approval', contextBusy: false });
  } catch (error) {
    if (generation !== fixGeneration) return;
    patch({ step: 'error', error: testFixErrorMessage(error), errorTitle: TEST_FIX_ERROR_TITLE });
    await invalidateTestQueries(queryClient);
  }
}

/** E-13 [Onayla ve gönder]: `ai.decide approve` → fix proposal → E-34. */
export async function approveTestFixContext(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = useTestFixStore.getState();
  const call = state.aiCall;
  if (!call || state.contextBusy) return;
  patch({ contextBusy: true, contextError: null, contextPhase: 'waiting' });
  try {
    const result = await client.request('ai.decide', {
      ai_call_id: call.aiCallId,
      decision: 'approve',
    });
    const current = useTestFixStore.getState();
    if (current.step !== 'context' || !current.aiCall || current.aiCall.aiCallId !== call.aiCallId) {
      return;
    }
    if (result.fix_id) {
      await loadTestFixProposal(client, queryClient, result.fix_id);
      return;
    }
    if (result.status === 'succeeded') {
      patch({
        contextBusy: false,
        contextPhase: 'error',
        contextError: errorMessage({ code: 'FIX_BAD_RESPONSE' }),
      });
      return;
    }
    patch({ contextBusy: false, contextPhase: 'waiting' });
  } catch (error) {
    const current = useTestFixStore.getState();
    if (current.step !== 'context') return;
    if (!current.aiCall || current.aiCall.aiCallId !== call.aiCallId) return;
    // #16: a guard-blocked fix is still stored by the core (proposed) so E-34 can
    // show the block; load it instead of showing a context error.
    if (errorCode(error) === 'FIX_GUARD_BLOCKED') {
      const details = errorDetails(error);
      const fixId = typeof details.fix_id === 'string' ? details.fix_id : null;
      if (fixId) {
        patch({ contextBusy: false, contextPhase: 'approval' });
        await loadTestFixProposal(client, queryClient, fixId);
        return;
      }
    }
    patch({
      contextBusy: false,
      contextPhase: 'error',
      contextError: testFixErrorMessage(error),
    });
  }
}

/** E-13 [Vazgeç] / waiting [İptal] / Esc: records a denial, no file changes. */
export async function denyTestFixContext(
  client: IpcClient,
  queryClient: QueryClient,
  options: { announce?: boolean } = {},
): Promise<void> {
  const call = useTestFixStore.getState().aiCall;
  if (call) {
    try {
      await client.request('ai.decide', { ai_call_id: call.aiCallId, decision: 'deny' });
    } catch {
      /* already failed/decided: closing is still valid */
    }
  }
  resetTestFixStore();
  if (options.announce !== false) announce(CONTEXT_DENIED_TOAST);
  await invalidateTestQueries(queryClient);
}

export function closeTestFixError(): void {
  resetTestFixStore();
}

/** Loads `fix.get` + `fix.prepareApply` and shows E-34 with the merged payload. */
async function loadTestFixProposal(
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
      patch({
        step: 'error',
        error: errorMessage({ code: 'FIX_BAD_RESPONSE' }),
        errorTitle: TEST_FIX_ERROR_TITLE,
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
      if (code === 'FIX_GUARD_BLOCKED') {
        const details = errorDetails(error);
        const guard =
          typeof details.guard_result === 'string' ? details.guard_result : merged.guardResult;
        patch({
          step: 'approval',
          fix: { ...merged, guardResult: guard ?? 'blocked_test_removal_or_skip', guardBlocked: true },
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
          ...(keepContextChange ? {} : { contextChangedMessage: TEST_FIX_CONTEXT_CHANGED }),
        });
        await invalidateTestQueries(queryClient);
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
    patch({ step: 'error', error: testFixErrorMessage(error), errorTitle: TEST_FIX_ERROR_TITLE });
    await invalidateTestQueries(queryClient);
  }
}

/** E-34 [Vazgeç] / Esc: `fix.reject`; no file changes. */
export async function rejectTestFix(client: IpcClient, queryClient: QueryClient): Promise<void> {
  const fixId = useTestFixStore.getState().fix?.fixId;
  if (fixId) {
    try {
      await client.request('fix.reject', { fix_id: fixId });
    } catch {
      /* invalidated/rejected already: closing is still valid */
    }
  }
  resetTestFixStore();
  announce(TEST_FIX_REJECTED_TOAST);
  await invalidateTestQueries(queryClient);
}

/**
 * E-34 [Onayla ve düzelt]: `fix.prepareApply({fix_id, confirmations?})` →
 * `approvals.decide approve` → single-test rerun → outcome.
 */
export async function approveTestFix(
  client: IpcClient,
  queryClient: QueryClient,
  confirmations?: Record<string, boolean>,
): Promise<void> {
  const state = useTestFixStore.getState();
  const fix = state.fix;
  if (!fix || state.applying) return;
  patch({
    step: 'applying',
    applying: true,
    diffError: null,
    resultError: null,
    rerunRunId: null,
    rerunOutcome: null,
    rerunResult: null,
    rerunRun: null,
    reverted: false,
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
    const result = await client.request('approvals.decide', {
      approval_id: approvalId,
      decision: 'approve',
      ...(confirmations ? { confirmations } : {}),
      client_request_id: `test-fix-${approvalId}`,
    });
    const decision = toApprovalDecisionView(result);
    const runId = readTestRunIdFromDecision(result) ?? decision?.testRunId ?? null;
    if (runId) {
      patch({ step: 'rerun', applying: false, rerunRunId: runId });
      await finalizeTestFixOutcome(client, queryClient, runId);
      return;
    }
    // No run id in the decision result: read the fix row for rerun info.
    let fixView: FixProposalView | null = null;
    try {
      fixView = toFixProposalView(await client.request('fix.get', { fix_id: fix.fixId }));
    } catch {
      /* fall through to unverified */
    }
    if (fixView?.rerunRunId) {
      patch({ step: 'rerun', applying: false, rerunRunId: fixView.rerunRunId });
      await finalizeTestFixOutcome(client, queryClient, fixView.rerunRunId);
      return;
    }
    const outcome = rescanOutcomeToFixOutcome(fixView?.rescanOutcome ?? null);
    patch({
      step: 'result',
      applying: false,
      rerunOutcome: outcome ?? 'unverified',
      fix: fixView
        ? { ...fixView, state: fixView.state === 'proposed' ? 'applied' : fixView.state }
        : { ...fix, state: 'applied' },
    });
    await invalidateTestQueries(queryClient);
  } catch (error) {
    const code = errorCode(error);
    if (code === 'APPROVAL_CONTEXT_CHANGED') {
      patch({
        applying: false,
        contextChangedMessage: TEST_FIX_CONTEXT_CHANGED,
      });
      await loadTestFixProposal(client, queryClient, fix.fixId, true);
      return;
    }
    if (code === 'APPROVAL_CONFIRMATION_REQUIRED') {
      patch({ step: 'approval', applying: false, diffError: FIX_CONFIRMATION_HINT });
      return;
    }
    if (code === 'FIX_GUARD_BLOCKED') {
      const details = errorDetails(error);
      const guard =
        typeof details.guard_result === 'string' ? details.guard_result : 'blocked_test_removal_or_skip';
      patch({
        step: 'approval',
        applying: false,
        fix: { ...fix, guardResult: guard, guardBlocked: true },
        diffError: null,
      });
      return;
    }
    if (code === 'APPROVAL_ALREADY_DECIDED') {
      resetTestFixStore();
      await invalidateTestQueries(queryClient);
      return;
    }
    patch({ step: 'approval', applying: false, diffError: testFixErrorMessage(error) });
  }
}

/** Reads the single-test rerun run and settles the E-34 outcome honestly. */
async function finalizeTestFixOutcome(
  client: IpcClient,
  queryClient: QueryClient,
  runId: string,
): Promise<void> {
  const state = useTestFixStore.getState();
  let detail: ReturnType<typeof toTestRunDetailView> = null;
  try {
    detail = toTestRunDetailView(await client.request('tests.get', { run_id: runId }));
  } catch {
    detail = null;
  }
  if (!detail) {
    patch({
      step: 'result',
      applying: false,
      rerunRunId: runId,
      rerunOutcome: 'unverified',
      rerunResult: null,
      rerunRun: null,
    });
    await invalidateTestQueries(queryClient);
    return;
  }
  if (detail.run.status === 'running') {
    patch({ step: 'rerun', applying: false, rerunRunId: runId, rerunRun: detail.run });
    return;
  }
  const result = state.testKey
    ? (detail.results.find((item) => item.testKey === state.testKey) ?? null)
    : (detail.results[0] ?? null);
  const outcome = testFixOutcomeFromRun(detail.run, result);
  let fixView: FixProposalView | null = null;
  const fixId = state.fix?.fixId;
  if (fixId) {
    try {
      fixView = toFixProposalView(await client.request('fix.get', { fix_id: fixId }));
    } catch {
      /* keep the run-derived outcome */
    }
  }
  patch({
    step: 'result',
    applying: false,
    rerunRunId: runId,
    rerunOutcome: outcome,
    rerunResult: result,
    rerunRun: detail.run,
    fix: fixView
      ? { ...fixView, state: fixView.state === 'proposed' ? 'applied' : fixView.state }
      : state.fix
        ? {
            ...state.fix,
            state: 'applied',
            rescanOutcome:
              outcome === 'verified' ? 'verified' : outcome === 'unverified' ? 'unverified' : 'still_open',
            rerunOutcome:
              outcome === 'verified'
                ? 'passed'
                : outcome === 'skipped'
                  ? 'skipped'
                  : outcome === 'still_open'
                    ? 'failed'
                    : state.fix.rerunOutcome,
          }
        : null,
  });
  await invalidateTestQueries(queryClient);
}

/** E-34 [Geri al]: `fix.revert` (no approval; restores the file content). */
export async function revertTestFix(client: IpcClient, queryClient: QueryClient): Promise<void> {
  const state = useTestFixStore.getState();
  const fixId = state.fix?.fixId;
  if (!fixId || state.reverting || state.reverted) return;
  patch({ reverting: true, resultError: null });
  try {
    await client.request('fix.revert', { fix_id: fixId });
    const current = useTestFixStore.getState();
    patch({
      reverting: false,
      reverted: true,
      fix: current.fix ? { ...current.fix, state: 'reverted' } : null,
    });
    await invalidateTestQueries(queryClient);
  } catch (error) {
    patch({ reverting: false, resultError: errorMessage(error) });
  }
}

/** E-34 [Yeni öneri iste]: starts a fresh AI call for the same failed test (E-13 again). */
export async function requestNewTestFixProposal(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = useTestFixStore.getState();
  if (!state.testResultId || !state.testKey || !state.testName || !state.runId) {
    resetTestFixStore();
    return;
  }
  await startTestFix(client, queryClient, {
    testResultId: state.testResultId,
    testKey: state.testKey,
    testName: state.testName,
    runId: state.runId,
  });
}

export function closeTestFix(): void {
  resetTestFixStore();
}

/* ------------------------------ Event inputs ----------------------------- */

export async function handleTestFixAiUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toAiUpdatedEvent(payload);
  if (!event || event.aiCallId === null) return;
  const state = useTestFixStore.getState();
  if (!state.aiCall || state.aiCall.aiCallId !== event.aiCallId) return;
  if (event.status === 'succeeded') {
    if (event.fixId && (state.step === 'context' || state.step === 'preparing_ai')) {
      await loadTestFixProposal(client, queryClient, event.fixId);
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

export async function handleTestFixTestsUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  if (typeof payload !== 'object' || payload === null) return;
  const p = payload as Record<string, unknown>;
  const runId = typeof p.run_id === 'string' ? p.run_id : null;
  const status = typeof p.status === 'string' ? p.status : null;
  if (!runId || !status || status === 'running') return;
  const state = useTestFixStore.getState();
  if (state.step !== 'rerun' || state.rerunRunId !== runId) return;
  await finalizeTestFixOutcome(client, queryClient, runId);
}

export async function handleTestFixUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toFixUpdatedEvent(payload);
  if (!event) return;
  const state = useTestFixStore.getState();
  if (!state.fix || state.fix.fixId !== event.fixId) return;
  if (event.state === 'reverted') return;
  if (!event.rescanOutcome) return;
  if (state.step !== 'rerun') return;
  if (state.rerunRunId) {
    await finalizeTestFixOutcome(client, queryClient, state.rerunRunId);
    return;
  }
  const outcome = rescanOutcomeToFixOutcome(event.rescanOutcome) ?? 'unverified';
  patch({
    step: 'result',
    applying: false,
    rerunOutcome: outcome,
    fix: { ...state.fix, state: 'applied', rescanOutcome: event.rescanOutcome },
  });
  await invalidateTestQueries(queryClient);
}
