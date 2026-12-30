/**
 * Cross-layer request-shape fixture for round 7 (#13/#15 existing tests).
 *
 * Drives the real UI (E-30: discovery → [Testleri çalıştır] → [İptal] →
 * [Testleri yeniden çalıştır] → completed results → E-33 detail → back) against
 * the BE-shaped MockTransport wrapped in a recording Transport, and compares
 * every round-7 request shape (method + params) with the shared fixture
 * `fixtures/qa-contract/fe-r7-requests.json`. Runtime run ids are replaced by
 * placeholders so the shapes are reproducible.
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import { TESTS_NOT_RUN_YET, TESTS_SUMMARY_NOTE } from './domain/tests';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r7-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const ROUND7_METHODS = new Set(STEPS.map((step) => step.method));

class RecordingTransport implements Transport {
  readonly requests: Array<{ method: string; params: Record<string, unknown> }> = [];

  constructor(private readonly inner: Transport) {}

  call(request: IpcRequest): Promise<unknown> {
    this.requests.push(
      JSON.parse(JSON.stringify({ method: request.method, params: request.params })) as {
        method: string;
        params: Record<string, unknown>;
      },
    );
    return this.inner.call(request);
  }

  subscribe(listener: EventListener): () => void {
    return this.inner.subscribe(listener);
  }
}

const PLACEHOLDER_BY_KEY: Record<string, string> = {
  run_id: '<RUN_ID>',
};

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  for (const key of Object.keys(PLACEHOLDER_BY_KEY)) {
    if (typeof params[key] === 'string' && (params[key] as string).length > 0) {
      params[key] = PLACEHOLDER_BY_KEY[key];
    }
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 7 request shapes match the cross-layer fixture (#13/#15)', () => {
  it('emits exactly the fixture shapes for tests.discover/run/get/cancel/history', async () => {
    setRoute('/tests');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-30 empty state → [Testleri çalıştır] → running → one progress frame → [İptal].
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await screen.findByText(TESTS_NOT_RUN_YET);
    await user.click(screen.getByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    mock.advanceTestRun();
    await waitFor(() =>
      expect(screen.getByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 1/5'),
    );
    await user.click(screen.getByTestId('test-cancel-button'));
    const cancelledState = await screen.findByTestId('test-run-state');
    expect(cancelledState).toHaveTextContent(
      'Test çalıştırması iptal edildi — 1 test tamamlandı; kalan sonuçlar yok.',
    );
    const cancelledList = await screen.findByRole('list', { name: 'Test sonuçları' });
    expect(within(cancelledList).getAllByRole('listitem')).toHaveLength(1);

    // [Testleri yeniden çalıştır] → completes → results → E-33 → back.
    await user.click(screen.getByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    mock.advanceTestRunAll();
    // Summary race hardened (#34): wait for the completed run's totals, then open
    // the first failed row inside the grouped results container.
    await waitFor(() =>
      expect(screen.getByTestId('test-summary')).toHaveTextContent('Geçti 3 · Kaldı 1 · Atlandı 1'),
    );
    const summary = screen.getByTestId('test-summary');
    expect(within(summary).getByText(TESTS_SUMMARY_NOTE)).toBeInTheDocument();
    const grouped = await screen.findByTestId('test-results');
    await user.click(within(within(grouped).getAllByRole('listitem')[0]!).getByRole('button'));
    await screen.findByRole('heading', { level: 1, name: 'Başarısız test ayrıntısı' });
    await user.click(screen.getByTestId('test-detail-back'));
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await screen.findByTestId('test-summary');

    const expected = new Set(
      STEPS.map((step) => canonical({ method: step.method, params: step.params })),
    );
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND7_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'FE sent request shapes missing from the shared round-7 fixture').toEqual([]);
    expect(notEmitted, 'fixture declares request shapes the FE flow never emitted').toEqual([]);

    // Two runs: one cancelled with 1 preserved result, one completed with 5 results.
    const runs = mock.getState().testRuns;
    expect(runs).toHaveLength(2);
    expect(runs[0]!.status).toBe('cancelled');
    expect(runs[1]!.status).toBe('completed');
    expect(mock.getState().testResults[runs[0]!.id]).toHaveLength(1);
    expect(mock.getState().testResults[runs[1]!.id]).toHaveLength(5);
    // No AI/fix call was made by the round-7 flow.
    expect(
      recording.requests.some((request) => request.method.startsWith('ai.') || request.method.startsWith('fix.')),
    ).toBe(false);
    expect(recording.requests.filter((request) => request.method === 'tests.run')).toHaveLength(2);
  });
});
