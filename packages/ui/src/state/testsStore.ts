/**
 * Ephemeral test-run flow state (Zustand, #13/#15): the tracked run with its
 * live counters (from `evt.tests.progress`) and terminal status (from
 * `evt.tests.updated`). Server state (discovery, history, run detail) lives in
 * TanStack Query; events funnel into this store through the App event bridge.
 */
import { create } from 'zustand';
import type { TestRun, TestsProgressEvent, TestsUpdatedEvent } from '../ipc/contract';
import { isTestRunRunning } from '../domain/tests';
import { forgetTestRunStarted, rememberTestRunStarted } from './testRunHint';

function isTerminalStatus(status: string): boolean {
  return !isTestRunRunning(status);
}

/** Merges two snapshots of the same run without losing live counters. */
export function mergeTestRun(current: TestRun, incoming: TestRun): TestRun {
  const currentTerminal = isTerminalStatus(current.status);
  const incomingTerminal = isTerminalStatus(incoming.status);
  const primary = currentTerminal ? current : incomingTerminal ? incoming : incoming;
  const secondary = primary === current ? incoming : current;
  return {
    ...secondary,
    ...primary,
    status: currentTerminal ? current.status : incoming.status,
    totals_passed: Math.max(current.totals_passed, incoming.totals_passed),
    totals_failed: Math.max(current.totals_failed, incoming.totals_failed),
    totals_skipped: Math.max(current.totals_skipped, incoming.totals_skipped),
    totals_total: Math.max(current.totals_total, incoming.totals_total),
    finished_at: primary.finished_at ?? secondary.finished_at,
    duration_ms: primary.duration_ms ?? secondary.duration_ms,
    error_code: primary.error_code ?? secondary.error_code,
    error_message: primary.error_message ?? secondary.error_message,
  };
}

interface TestsStore {
  /** Tracked test run (live counters + terminal state). */
  run: TestRun | null;
  adoptRun: (run: TestRun) => void;
  applyProgress: (event: TestsProgressEvent) => void;
  applyUpdated: (event: TestsUpdatedEvent) => void;
  clearRun: () => void;
  reset: () => void;
}

export const useTestsStore = create<TestsStore>((set) => ({
  run: null,

  adoptRun: (incoming) =>
    set((state) => {
      const current = state.run;
      if (!current || current.id !== incoming.id) {
        // Never let a stale running row override a different tracked run.
        if (current && isTestRunRunning(current.status)) return state;
        if (isTestRunRunning(incoming.status)) rememberTestRunStarted();
        else forgetTestRunStarted();
        return { run: incoming };
      }
      const merged = mergeTestRun(current, incoming);
      if (isTestRunRunning(merged.status)) rememberTestRunStarted();
      else forgetTestRunStarted();
      return { run: merged };
    }),

  applyProgress: (event) =>
    set((state) => {
      const run = state.run;
      if (!run || run.id !== event.run_id) return state;
      const terminal = isTerminalStatus(run.status);
      return {
        run: {
          ...run,
          status: terminal ? run.status : 'running',
          totals_passed: Math.max(run.totals_passed, event.passed),
          totals_failed: Math.max(run.totals_failed, event.failed),
          totals_skipped: Math.max(run.totals_skipped, event.skipped),
          totals_total: Math.max(run.totals_total, event.total),
        },
      };
    }),

  applyUpdated: (event) =>
    set((state) => {
      const run = state.run;
      if (!run || run.id !== event.run_id) return state;
      const terminal = isTerminalStatus(event.status);
      if (terminal) forgetTestRunStarted();
      return {
        run: {
          ...run,
          status: event.status,
          finished_at: terminal ? (run.finished_at ?? new Date().toISOString()) : run.finished_at,
        },
      };
    }),

  clearRun: () => set({ run: null }),
  reset: () => set({ run: null }),
}));

/** Resets test-run flow state between tests / app instances (keeps the session hint). */
export function resetTestsStore(): void {
  useTestsStore.getState().reset();
}
