/**
 * Cross-layer request-shape fixture for round 8 (#14 .NET AI test generation,
 * #16 failed-test AI explanation/fix).
 *
 * Drives the real UI (E-31 → E-13 → E-32 → generated run → existing run →
 * E-33 → E-13 → E-34 → single-test rerun → revert) against the BE-shaped
 * MockTransport wrapped in a recording Transport, and compares every
 * round-8 request shape (method + params) with the shared fixture
 * `fixtures/qa-contract/fe-r8-requests.json`. Runtime ids are replaced by
 * placeholders so the shapes are reproducible.
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import {
  CONTEXT_APPROVE,
  CONTEXT_DIALOG_TITLE,
} from './domain/decisions';
import {
  TEST_FIX_APPROVE,
  TEST_FIX_REVERT,
  TEST_FIX_TITLE,
  TEST_GEN_SUBMIT,
  TEST_GEN_TITLE,
  TEST_WRITE_APPROVE,
  TEST_WRITE_TITLE,
} from './domain/testAi';
import { TESTS_NOT_RUN_YET } from './domain/tests';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r8-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const ROUND8_METHODS = new Set(STEPS.map((step) => step.method));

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
  ai_call_id: '<AI_CALL_ID>',
  generated_test_id: '<GENERATED_TEST_ID>',
  approval_id: '<APPROVAL_ID>',
  run_id: '<RUN_ID>',
  test_result_id: '<TEST_RESULT_ID>',
  fix_id: '<FIX_ID>',
};

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  for (const key of Object.keys(params)) {
    if (key in PLACEHOLDER_BY_KEY && typeof params[key] === 'string' && (params[key] as string).length > 0) {
      params[key] = PLACEHOLDER_BY_KEY[key];
    }
    if (
      key === 'client_request_id' &&
      typeof params[key] === 'string' &&
      /^(test-write-|test-fix-)/.test(params[key] as string)
    ) {
      params[key] = '<CLIENT_REQUEST_ID>';
    }
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 8 request shapes match the cross-layer fixture (#14/#16)', () => {
  it('emits exactly the fixture shapes for generation and failed-test fix flows', async () => {
    setRoute('/tests');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-31 form → E-13 context approval → E-32 approval → generated run.
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await screen.findByText(TESTS_NOT_RUN_YET);
    await user.click(screen.getByTestId('tests-generate-button'));
    const form = await screen.findByRole('dialog', { name: TEST_GEN_TITLE });
    await user.selectOptions(within(form).getByLabelText('HTTP yöntemi 1'), 'POST');
    await user.type(within(form).getByLabelText('Yol 1'), '/api/siparisler');
    await user.type(within(form).getByLabelText('Test ortamı adresi'), 'http://localhost:5000');
    await user.click(within(form).getByRole('button', { name: TEST_GEN_SUBMIT }));

    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const write = await screen.findByRole('dialog', { name: TEST_WRITE_TITLE });
    await user.click(within(write).getByRole('button', { name: TEST_WRITE_APPROVE }));
    await screen.findByTestId('test-running-line');
    mock.advanceTestRunAll();
    await screen.findByTestId('test-summary');

    // Existing tests run → E-33 failed detail → E-13 → E-34 → rerun → revert.
    await user.click(screen.getByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    mock.advanceTestRunAll();
    await waitFor(() =>
      expect(screen.getByTestId('test-summary')).toHaveTextContent('Geçti 3 · Kaldı 1 · Atlandı 1'),
    );
    const results = await screen.findByTestId('test-results');
    await user.click(within(within(results).getAllByRole('listitem')[0]!).getByRole('button'));
    await screen.findByRole('heading', { level: 1, name: 'Başarısız test ayrıntısı' });
    await user.click(screen.getByTestId('test-fix-button'));
    const fixContext = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(fixContext).getByRole('button', { name: CONTEXT_APPROVE }));
    const approval = await screen.findByRole('dialog', { name: TEST_FIX_TITLE });
    await user.click(within(approval).getByRole('button', { name: TEST_FIX_APPROVE }));
    await screen.findByTestId('test-fix-rerun-running');
    mock.advanceTestRunAll();
    const result = await screen.findByRole('dialog', { name: 'Düzeltildi ve doğrulandı' });
    await user.click(within(result).getByRole('button', { name: TEST_FIX_REVERT }));
    await screen.findByRole('dialog', { name: 'Geri alındı' });

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND8_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'FE sent round-8 request shapes missing from the fixture').toEqual([]);
    expect(notEmitted, 'fixture declares round-8 shapes the FE flow never emitted').toEqual([]);

    // The generated run wrote the files and marked results as generated; the
    // test-fix rerun ran and the revert restored the file.
    expect(mock.getMockFile('tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs')).toContain(
      'class ApiEndpointTests',
    );
    expect(mock.getState().testRuns[0]!.trigger).toBe('generated_tests');
    const rerun = mock.getState().testRuns[2]!;
    expect(rerun.trigger).toBe('fix_rerun');
    expect(mock.getMockFile('src/Siparis.Api/Services/OrderImportStatusMapper.cs')).toContain(
      'StatusCode(500)',
    );
    expect(mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!.state).toBe('reverted');
  });
});
