/**
 * #14 — .NET test generation flow (E-31 form → E-13 context approval →
 * E-32 generated files approval → generated test run). State machine shared by
 * the E-30 screen (renders the dialogs) and its event hook.
 *
 * Events that drive the flow:
 *  - `evt.ai.updated {ai_call_id, status, generated_test_id?}` (waiting → proposal)
 *  - `evt.tests.progress/updated` (generated run; handled by testsStore/E-30)
 */
import { create } from 'zustand';
import type { QueryClient } from '@tanstack/react-query';
import type { IpcClient } from '../ipc/client';
import type { TestGenerationTarget, TestGenerateSelection, TestRun } from '../ipc/contract';
import {
  errorCode,
  errorMessage,
  readGeneratedTestIdFromDecision,
  readTestRunIdFromDecision,
  readTestRunWire,
  testGenerationErrorMessage,
  toAiCallView,
  toAiUpdatedEvent,
  toGeneratedTestView,
  toTestWriteApprovalView,
  type AiCallView,
  type GeneratedTestView,
  type TestWritePayloadView,
} from '../ipc/adapters';
import { CONTEXT_DENIED_TOAST } from '../domain/decisions';
import {
  TEST_GEN_ERROR_TITLE,
  TEST_WRITE_CANCELLED_TOAST,
  TEST_WRITE_CONTEXT_CHANGED,
  TEST_WRITE_TARGET_CHANGED,
} from '../domain/testAi';
import { useAppStore } from './appStore';
import { useTestsStore } from './testsStore';

export type TestGenStep =
  | 'idle'
  | 'form'
  | 'preparing'
  | 'context'
  | 'loading_proposal'
  | 'approval'
  | 'error';

export type TestGenContextPhase = 'approval' | 'waiting' | 'error';

export interface TestGenState {
  step: TestGenStep;
  /** Generation target of the open flow (`dotnet` E-31 or `angular_e2e` E-31 Angular, #17). */
  target: TestGenerationTarget;
  selection: TestGenerateSelection | null;
  aiCall: AiCallView | null;
  contextPhase: TestGenContextPhase;
  contextError: string | null;
  contextBusy: boolean;
  generatedTestId: string | null;
  generatedTest: GeneratedTestView | null;
  approvalId: string | null;
  payload: TestWritePayloadView | null;
  contextChangedMessage: string | null;
  targetChangedMessage: string | null;
  writing: boolean;
  writeError: string | null;
  error: string | null;
  errorTitle: string | null;
}

export const INITIAL_TEST_GEN_STATE: TestGenState = {
  step: 'idle',
  target: 'dotnet',
  selection: null,
  aiCall: null,
  contextPhase: 'approval',
  contextError: null,
  contextBusy: false,
  generatedTestId: null,
  generatedTest: null,
  approvalId: null,
  payload: null,
  contextChangedMessage: null,
  targetChangedMessage: null,
  writing: false,
  writeError: null,
  error: null,
  errorTitle: null,
};

export const useTestGenStore = create<TestGenState>(() => ({ ...INITIAL_TEST_GEN_STATE }));

let genGeneration = 0;

export function resetTestGenStore(): void {
  genGeneration += 1;
  useTestGenStore.setState({ ...INITIAL_TEST_GEN_STATE });
}

function patch(partial: Partial<TestGenState>): void {
  useTestGenStore.setState(partial);
}

function announce(text: string): void {
  useAppStore.getState().setAnnouncement(text);
}

async function invalidateTestQueries(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['tests-history'] }),
    queryClient.invalidateQueries({ queryKey: ['test-run'] }),
    queryClient.invalidateQueries({ queryKey: ['tests-discovery'] }),
    queryClient.invalidateQueries({ queryKey: ['report-preview'] }),
  ]);
}

/**
 * E-30 [Test üret] (AI connected): opens the E-31 form for the target
 * (`dotnet` .NET form or `angular_e2e` Angular e2e form, #17).
 */
export function openTestGenForm(target: TestGenerationTarget = 'dotnet'): void {
  resetTestGenStore();
  patch({ step: 'form', target });
}

export function closeTestGenForm(): void {
  resetTestGenStore();
}

function payloadFromGenerated(generated: GeneratedTestView): TestWritePayloadView {
  const e2e = generated.target === 'angular_e2e';
  return {
    kind: 'test_write',
    generatedTestId: generated.id,
    target: generated.target,
    sessionId: generated.sessionId,
    testEnvUrl:
      generated.selection.test_env_url ?? generated.selection.base_url ?? null,
    testProject:
      generated.selection.project ?? (e2e ? 'playwright.config.ts' : ''),
    files: generated.files,
    runAfterApproval: true,
    testExpectationChanged: generated.testExpectationChanged,
    expectationChangeFiles: generated.expectationChangeFiles,
    requiresConfirmations: generated.testExpectationChanged ? ['test_expectation_change'] : [],
    statements: [],
    reversibility: '',
  };
}

/** E-31 [Test üret]: `tests.generate.prepare({target, selection})` → E-13 (dotnet or angular_e2e, #17). */
export async function submitTestGen(
  client: IpcClient,
  queryClient: QueryClient,
  selection: TestGenerateSelection,
  target: TestGenerationTarget = 'dotnet',
): Promise<void> {
  resetTestGenStore();
  const generation = genGeneration;
  patch({ step: 'preparing', target, selection });
  try {
    const raw = await client.request('tests.generate.prepare', { target, selection });
    const call = toAiCallView(raw);
    if (generation !== genGeneration) {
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
        error: errorMessage({ code: 'TEST_GENERATION_BAD_RESPONSE' }),
        errorTitle: TEST_GEN_ERROR_TITLE,
      });
      return;
    }
    patch({ step: 'context', aiCall: call, contextPhase: 'approval', contextBusy: false });
  } catch (error) {
    if (generation !== genGeneration) return;
    patch({ step: 'error', error: testGenerationErrorMessage(error), errorTitle: TEST_GEN_ERROR_TITLE });
    await invalidateTestQueries(queryClient);
  }
}

/** E-13 [Onayla ve gönder]: `ai.decide approve` → generated test proposal → E-32. */
export async function approveTestGenContext(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const state = useTestGenStore.getState();
  const call = state.aiCall;
  if (!call || state.contextBusy) return;
  patch({ contextBusy: true, contextError: null, contextPhase: 'waiting' });
  try {
    const result = await client.request('ai.decide', {
      ai_call_id: call.aiCallId,
      decision: 'approve',
    });
    const current = useTestGenStore.getState();
    if (current.step !== 'context' || !current.aiCall || current.aiCall.aiCallId !== call.aiCallId) {
      return;
    }
    const generatedTestId = readGeneratedTestIdFromDecision(result);
    if (generatedTestId) {
      await loadGeneratedProposal(client, queryClient, generatedTestId);
      return;
    }
    if (result.status === 'succeeded') {
      patch({
        contextBusy: false,
        contextPhase: 'error',
        contextError: errorMessage({ code: 'TEST_GENERATION_BAD_RESPONSE' }),
      });
      return;
    }
    patch({ contextBusy: false, contextPhase: 'waiting' });
  } catch (error) {
    const current = useTestGenStore.getState();
    if (current.step !== 'context') return;
    if (!current.aiCall || current.aiCall.aiCallId !== call.aiCallId) return;
    patch({
      contextBusy: false,
      contextPhase: 'error',
      contextError: testGenerationErrorMessage(error),
    });
  }
}

/** E-13 [Vazgeç] / waiting [İptal] / Esc: records a denial, nothing is generated. */
export async function denyTestGenContext(
  client: IpcClient,
  queryClient: QueryClient,
  options: { announce?: boolean } = {},
): Promise<void> {
  const call = useTestGenStore.getState().aiCall;
  if (call) {
    try {
      await client.request('ai.decide', { ai_call_id: call.aiCallId, decision: 'deny' });
    } catch {
      /* already failed/decided: closing is still valid */
    }
  }
  resetTestGenStore();
  if (options.announce !== false) announce(CONTEXT_DENIED_TOAST);
  await invalidateTestQueries(queryClient);
}

export function closeTestGenError(): void {
  resetTestGenStore();
}

/**
 * Loads `tests.generate.get` + `tests.generate.prepareWrite` and shows E-32
 * with the approval payload (the exact data shown is the data approved).
 */
async function loadGeneratedProposal(
  client: IpcClient,
  queryClient: QueryClient,
  generatedTestId: string,
  options: { contextChanged?: boolean } = {},
): Promise<void> {
  patch({
    step: 'loading_proposal',
    generatedTestId,
    contextChangedMessage: options.contextChanged ? TEST_WRITE_CONTEXT_CHANGED : null,
    targetChangedMessage: null,
    writeError: null,
  });
  try {
    const rawGenerated = await client.request('tests.generate.get', {
      generated_test_id: generatedTestId,
    });
    const generated = toGeneratedTestView(rawGenerated);
    if (!generated) {
      patch({
        step: 'error',
        error: errorMessage({ code: 'GENERATED_TEST_NOT_FOUND' }),
        errorTitle: TEST_GEN_ERROR_TITLE,
      });
      return;
    }
    patch({ generatedTest: generated });
    try {
      const rawApproval = await client.request('tests.generate.prepareWrite', {
        generated_test_id: generatedTestId,
      });
      const approval = toTestWriteApprovalView(rawApproval);
      if (!approval || !approval.payload) {
        patch({
          step: 'error',
          error: errorMessage({ code: 'TEST_GENERATION_BAD_RESPONSE' }),
          errorTitle: TEST_GEN_ERROR_TITLE,
        });
        return;
      }
      patch({
        step: 'approval',
        approvalId: approval.approvalId,
        payload: approval.payload,
        contextChangedMessage: options.contextChanged ? TEST_WRITE_CONTEXT_CHANGED : null,
        targetChangedMessage: null,
        writeError: null,
      });
    } catch (error) {
      const code = errorCode(error);
      if (code === 'TARGET_FILE_CHANGED') {
        patch({
          step: 'approval',
          approvalId: null,
          payload: payloadFromGenerated(generated),
          targetChangedMessage: TEST_WRITE_TARGET_CHANGED,
        });
        return;
      }
      if (code === 'APPROVAL_CONTEXT_CHANGED') {
        if (generated.state !== 'proposed') {
          patch({
            step: 'approval',
            approvalId: null,
            payload: payloadFromGenerated(generated),
            targetChangedMessage: TEST_WRITE_TARGET_CHANGED,
          });
          return;
        }
        if (!options.contextChanged) {
          await loadGeneratedProposal(client, queryClient, generatedTestId, { contextChanged: true });
          return;
        }
      }
      throw error;
    }
  } catch (error) {
    patch({
      step: 'error',
      error: testGenerationErrorMessage(error),
      errorTitle: TEST_GEN_ERROR_TITLE,
    });
    await invalidateTestQueries(queryClient);
  }
}

/**
 * After APPROVAL_CONTEXT_CHANGED: re-prepares a new `test_write` approval when
 * the proposal is still `proposed`; otherwise the proposal can no longer be
 * approved and E-32 offers [Vazgeç] / [Yeni öneri iste].
 */
async function refreshAfterContextChange(
  client: IpcClient,
  queryClient: QueryClient,
  generatedTestId: string,
): Promise<void> {
  let generated: GeneratedTestView | null = null;
  try {
    generated = toGeneratedTestView(
      await client.request('tests.generate.get', { generated_test_id: generatedTestId }),
    );
  } catch {
    generated = useTestGenStore.getState().generatedTest;
  }
  if (generated && generated.state === 'proposed') {
    await loadGeneratedProposal(client, queryClient, generatedTestId, { contextChanged: true });
    return;
  }
  const current = useTestGenStore.getState();
  patch({
    step: 'approval',
    writing: false,
    approvalId: null,
    generatedTest: generated ?? current.generatedTest,
    payload: generated ? payloadFromGenerated(generated) : current.payload,
    targetChangedMessage: TEST_WRITE_TARGET_CHANGED,
    writeError: null,
  });
}

/** E-32 [Onayla, yaz ve çalıştır]: `approvals.decide approve` → generated run id (+ its target). */
export async function approveTestWrite(
  client: IpcClient,
  queryClient: QueryClient,
  confirmations?: Record<string, boolean>,
): Promise<{ runId: string | null; target: TestGenerationTarget }> {
  const state = useTestGenStore.getState();
  const approvalId = state.approvalId;
  const target = state.target;
  if (!approvalId || state.step !== 'approval' || state.writing) return { runId: null, target };
  patch({ writing: true, writeError: null });
  try {
    const result = await client.request('approvals.decide', {
      approval_id: approvalId,
      decision: 'approve',
      ...(confirmations ? { confirmations } : {}),
      client_request_id: `test-write-${approvalId}`,
    });
    const runId = readTestRunIdFromDecision(result);
    await invalidateTestQueries(queryClient);
    if (runId) {
      try {
        const detail = await client.request('tests.get', { run_id: runId });
        const wire = readTestRunWire(detail);
        if (wire) useTestsStore.getState().adoptRun(wire as unknown as TestRun);
      } catch {
        /* E-30 fetches the run through the run param */
      }
    }
    resetTestGenStore();
    return { runId, target };
  } catch (error) {
    const code = errorCode(error);
    if (code === 'TARGET_FILE_CHANGED') {
      patch({
        writing: false,
        approvalId: null,
        targetChangedMessage: TEST_WRITE_TARGET_CHANGED,
      });
      return { runId: null, target };
    }
    if (code === 'APPROVAL_CONTEXT_CHANGED') {
      patch({ writing: false });
      const generatedTestId = state.generatedTestId;
      if (generatedTestId) {
        await refreshAfterContextChange(client, queryClient, generatedTestId);
      }
      return { runId: null, target };
    }
    if (code === 'APPROVAL_ALREADY_DECIDED') {
      resetTestGenStore();
      await invalidateTestQueries(queryClient);
      return { runId: null, target };
    }
    patch({ writing: false, writeError: errorMessage(error) });
    return { runId: null, target };
  }
}

/** E-32 [Vazgeç] / Esc: cancels the pending approval; no file is written. */
export async function cancelTestWrite(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const approvalId = useTestGenStore.getState().approvalId;
  if (approvalId) {
    try {
      await client.request('approvals.cancel', { approval_id: approvalId });
    } catch {
      /* already decided/invalidated: closing is still valid */
    }
  }
  resetTestGenStore();
  announce(TEST_WRITE_CANCELLED_TOAST);
  await invalidateTestQueries(queryClient);
}

/** E-32 [Yeni öneri iste] after a target/context change: re-runs generation with the same selection. */
export async function requestNewGeneration(
  client: IpcClient,
  queryClient: QueryClient,
): Promise<void> {
  const { selection, target } = useTestGenStore.getState();
  if (!selection) {
    resetTestGenStore();
    return;
  }
  await submitTestGen(client, queryClient, selection, target);
}

/** `evt.ai.updated` for the generation call: proposal ready or failed. */
export async function handleTestGenAiUpdated(
  client: IpcClient,
  queryClient: QueryClient,
  payload: unknown,
): Promise<void> {
  const event = toAiUpdatedEvent(payload);
  if (!event || event.aiCallId === null) return;
  const state = useTestGenStore.getState();
  if (!state.aiCall || state.aiCall.aiCallId !== event.aiCallId) return;
  if (event.status === 'succeeded') {
    if (event.generatedTestId && (state.step === 'context' || state.step === 'preparing')) {
      await loadGeneratedProposal(client, queryClient, event.generatedTestId);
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
