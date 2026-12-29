/**
 * E-04 shell test-run indicator (#13/#15): "Testler çalışıyor: N/M" + [Durdur]
 * (single action → `tests.cancel`), live updates from `evt.tests.progress`,
 * reload recovery through `tests.history`, no extra history call when no run
 * was started, coexistence with the active-test indicator, and the
 * Ctrl+Shift+X shortcut.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import type { ActiveRun, Authorization, TestRun } from '../../ipc/contract';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import { activeTopbarLabel } from '../../domain/activeTest';
import { createMock, renderApp, seedReady } from '../../test/renderApp';
import { forgetActiveRunSession, rememberActiveRunSession } from '../../state/activeRunHint';
import { forgetTestRunStarted, recallTestRunStarted, rememberTestRunStarted } from '../../state/testRunHint';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';

async function startActiveRun(mock: ReturnType<typeof createMock>): Promise<{ runId: string; sessionId: string }> {
  const saved = await mock.call({
    id: 'auth-save',
    method: 'authorization.save',
    params: {
      targets: [{ origin: TARGET, path_prefix: '/' }],
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    },
  });
  if ('error' in saved) throw new Error(saved.error.code);
  const authorization = saved.result as Authorization;
  const prepared = await mock.call({
    id: 'run-prepare',
    method: 'run.prepare',
    params: {
      authorization_id: authorization.id,
      check_classes: ['security_headers_config'],
      budget_requests: 200,
      rate_limit_per_sec: 5,
    },
  });
  if ('error' in prepared) throw new Error(prepared.error.code);
  const approvalId = (prepared.result as { approval_id: string }).approval_id;
  const decided = await mock.call({
    id: 'approve',
    method: 'approvals.decide',
    params: { approval_id: approvalId, decision: 'approve' },
  });
  if ('error' in decided) throw new Error(decided.error.code);
  const runId = (decided.result as { active_run_id: string }).active_run_id;
  const detail = await mock.call({ id: 'run-get', method: 'run.get', params: { run_id: runId } });
  if ('error' in detail) throw new Error(detail.error.code);
  return { runId, sessionId: (detail.result as { run: ActiveRun }).run.session_id };
}

async function startTestRun(mock: ReturnType<typeof createMock>, framework: 'dotnet' | 'angular' = 'dotnet') {
  const started = await mock.call({ id: 'seed-run', method: 'tests.run', params: { framework } });
  if ('error' in started) throw new Error(started.error.code);
  return (started.result as { run: TestRun }).run;
}

beforeEach(() => {
  forgetActiveRunSession();
  forgetTestRunStarted();
});

describe('E-04 shell test-run indicator', () => {
  it('shows "Testler çalışıyor: N/M" with [Durdur] while running, updates live and cancels from the top bar', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');

    const indicator = await screen.findByTestId('test-run-indicator');
    expect(indicator).toHaveTextContent('Testler çalışıyor: 0/5');
    const status = within(indicator).getByRole('status');
    expect(status).toHaveTextContent('Testler çalışıyor: 0/5');

    await act(async () => {
      mock.advanceTestRun();
    });
    await waitFor(() => expect(indicator).toHaveTextContent('Testler çalışıyor: 1/5'));

    const stop = within(indicator).getByRole('button', { name: 'Durdur' });
    expect(stop).toHaveAttribute('aria-keyshortcuts', 'Control+Shift+X Meta+Shift+X');
    await user.click(stop);
    await waitFor(() =>
      expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument(),
    );
    const run = mock.getState().testRuns[0]!;
    expect(run.status).toBe('cancelled');
    expect(run.totals_passed).toBe(1);
    expect(await screen.findByTestId('test-run-state')).toHaveTextContent(
      'Test çalıştırması iptal edildi — 1 test tamamlandı; kalan sonuçlar yok.',
    );
    expect(recallTestRunStarted()).toBe(false);
  });

  it('recovers a running test run after a reload via tests.history and cancels it from the top bar', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const seen: Array<{ method: string; params: Record<string, unknown> }> = [];
    const originalCall = mock.call.bind(mock);
    mock.call = (request) => {
      seen.push({ method: request.method, params: request.params });
      return originalCall(request);
    };
    const run = await startTestRun(mock, 'dotnet');
    // Simulate a page reload: no in-memory run, only the session hint survives.
    rememberTestRunStarted();
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const indicator = await screen.findByTestId('test-run-indicator');
    expect(indicator).toHaveTextContent('Testler çalışıyor: 0/5');
    const historyCalls = seen.filter((call) => call.method === 'tests.history');
    expect(historyCalls.length).toBeGreaterThanOrEqual(1);
    expect(historyCalls[0]!.params).toEqual({ limit: 20 });

    await act(async () => {
      mock.advanceTestRun();
    });
    await waitFor(() => expect(indicator).toHaveTextContent('Testler çalışıyor: 1/5'));

    await user.click(within(indicator).getByRole('button', { name: 'Durdur' }));
    await waitFor(() =>
      expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument(),
    );
    expect(mock.getState().testRuns.find((item) => item.id === run.id)!.status).toBe('cancelled');
    expect(recallTestRunStarted()).toBe(false);
  });

  it('does not call tests.history when no test run was ever started', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const seen: string[] = [];
    const originalCall = mock.call.bind(mock);
    mock.call = (request) => {
      seen.push(request.method);
      return originalCall(request);
    };
    renderApp(mock, '/security');
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    // The shell itself never calls tests.history for the top-bar recovery
    // when no test run was started (the dashboard B card owns its own read).
    expect(seen).not.toContain('tests.history');
    expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument();
  });

  it('shows the active-test and test-run indicators together and stops them independently', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { sessionId } = await startActiveRun(mock);
    await startTestRun(mock, 'dotnet');
    rememberActiveRunSession(sessionId);
    rememberTestRunStarted();
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const activeIndicator = await screen.findByTestId('active-run-indicator');
    const testIndicator = await screen.findByTestId('test-run-indicator');
    expect(activeIndicator).toHaveTextContent(activeTopbarLabel(0, 200));
    expect(testIndicator).toHaveTextContent('Testler çalışıyor: 0/5');

    await user.click(within(testIndicator).getByRole('button', { name: 'Durdur' }));
    await waitFor(() =>
      expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument(),
    );
    expect(screen.getByTestId('active-run-indicator')).toHaveTextContent(activeTopbarLabel(0, 200));
    expect(mock.getState().activeRuns[0]!.status).toBe('running');
    expect(mock.getState().testRuns[0]!.status).toBe('cancelled');

    await user.click(
      within(screen.getByTestId('active-run-indicator')).getByRole('button', { name: 'Durdur' }),
    );
    await waitFor(() =>
      expect(screen.queryByTestId('active-run-indicator')).not.toBeInTheDocument(),
    );
  });

  it('cancels a running test run with the global Ctrl+Shift+X shortcut', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await screen.findByTestId('test-run-indicator');

    await user.keyboard('{Control>}{Shift>}x{/Shift}{/Control}');
    await waitFor(() =>
      expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument(),
    );
    expect(mock.getState().testRuns[0]!.status).toBe('cancelled');
  });
});
