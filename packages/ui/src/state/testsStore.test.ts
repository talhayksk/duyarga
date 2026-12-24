import { beforeEach, describe, expect, it } from 'vitest';
import type { TestRun } from '../ipc/contract';
import { mergeTestRun, resetTestsStore, useTestsStore } from './testsStore';
import { forgetTestRunStarted, recallTestRunStarted, rememberTestRunStarted } from './testRunHint';

function run(partial: Partial<TestRun> = {}): TestRun {
  return {
    id: 'run-1',
    session_id: 's1',
    workspace_id: 'w1',
    framework: 'dotnet',
    status: 'running',
    totals_passed: 0,
    totals_failed: 0,
    totals_skipped: 0,
    totals_total: 5,
    started_at: '2026-12-21T11:05:00.000Z',
    duration_ms: null,
    ...partial,
  };
}

beforeEach(() => {
  resetTestsStore();
  forgetTestRunStarted();
});

describe('testsStore (#13/#15)', () => {
  it('adopts a running run and remembers the reload-recovery hint', () => {
    useTestsStore.getState().adoptRun(run());
    expect(useTestsStore.getState().run?.id).toBe('run-1');
    expect(recallTestRunStarted()).toBe(true);
  });

  it('applies live progress counters without folding skipped into passed', () => {
    useTestsStore.getState().adoptRun(run());
    useTestsStore.getState().applyProgress({
      run_id: 'run-1',
      passed: 1,
      failed: 1,
      skipped: 1,
      completed: 3,
      total: 5,
    });
    const live = useTestsStore.getState().run!;
    expect(live.totals_passed).toBe(1);
    expect(live.totals_failed).toBe(1);
    expect(live.totals_skipped).toBe(1);
    expect(live.totals_total).toBe(5);
    expect(live.status).toBe('running');
  });

  it('ignores progress and status events for another run', () => {
    useTestsStore.getState().adoptRun(run());
    useTestsStore.getState().applyProgress({
      run_id: 'other',
      passed: 4,
      failed: 0,
      skipped: 0,
      completed: 4,
      total: 5,
    });
    useTestsStore.getState().applyUpdated({ run_id: 'other', status: 'completed' });
    expect(useTestsStore.getState().run).toMatchObject({ status: 'running', totals_passed: 0 });
  });

  it('marks terminal status, stamps finished_at, clears the hint and ignores late progress', () => {
    useTestsStore.getState().adoptRun(run());
    useTestsStore.getState().applyUpdated({ run_id: 'run-1', status: 'cancelled' });
    const terminal = useTestsStore.getState().run!;
    expect(terminal.status).toBe('cancelled');
    expect(terminal.finished_at).toBeTruthy();
    expect(recallTestRunStarted()).toBe(false);

    useTestsStore.getState().applyProgress({
      run_id: 'run-1',
      passed: 2,
      failed: 0,
      skipped: 0,
      completed: 2,
      total: 5,
    });
    const after = useTestsStore.getState().run!;
    expect(after.status).toBe('cancelled');
    expect(after.totals_passed).toBe(2);
  });

  it('mergeTestRun keeps live counters over a stale server snapshot and lets terminal win', () => {
    const merged = mergeTestRun(
      run({ totals_passed: 2, totals_failed: 1, totals_total: 5 }),
      run({ totals_passed: 0, totals_failed: 0, totals_total: 5 }),
    );
    expect(merged.totals_passed).toBe(2);
    expect(merged.totals_failed).toBe(1);
    expect(merged.status).toBe('running');

    const cancelled = mergeTestRun(
      run({ status: 'cancelled', totals_passed: 2, finished_at: '2026-12-21T11:05:05.000Z' }),
      run({ status: 'running', totals_passed: 2 }),
    );
    expect(cancelled.status).toBe('cancelled');
    expect(cancelled.finished_at).toBe('2026-12-21T11:05:05.000Z');
  });

  it('does not let a stale running list row replace another tracked running run', () => {
    useTestsStore.getState().adoptRun(run({ id: 'run-new' }));
    useTestsStore.getState().adoptRun(run({ id: 'run-old', started_at: '2026-12-20T10:00:00.000Z' }));
    expect(useTestsStore.getState().run?.id).toBe('run-new');
  });

  it('adopting a terminal run clears the hint; reset keeps the hint for reload simulation', () => {
    rememberTestRunStarted();
    useTestsStore.getState().adoptRun(run({ status: 'completed' }));
    expect(recallTestRunStarted()).toBe(false);
    rememberTestRunStarted();
    resetTestsStore();
    expect(useTestsStore.getState().run).toBeNull();
    expect(recallTestRunStarted()).toBe(true);
  });
});
