/**
 * Cross-layer request-shape fixture for round 9 (#17 Angular e2e test
 * generation/run + failure screenshot).
 *
 * Drives the real UI (E-30 Angular -> E2E kind -> E-31 form -> E-13 ->
 * E-32 -> generated e2e run -> E-33 failure detail with `tests.screenshot`
 * -> manual e2e run -> cancel) against the BE-shaped MockTransport wrapped in
 * a recording Transport, and compares every round-9 request shape (method +
 * params) with the shared fixture `fixtures/qa-contract/fe-r9-requests.json`.
 * Runtime ids are replaced by placeholders so the shapes are reproducible.
 */
import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import {
  CONTEXT_APPROVE,
  CONTEXT_DIALOG_TITLE,
} from './domain/decisions';
import {
  TEST_GEN_E2E_ADD_FLOW,
  TEST_GEN_E2E_TITLE,
  TEST_GEN_SUBMIT,
  TEST_WRITE_APPROVE,
  TEST_WRITE_TITLE,
} from './domain/testAi';
import { TESTS_RUN_E2E } from './domain/tests';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r9-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const ROUND9_METHODS = new Set(STEPS.map((step) => step.method));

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
    if (
      key in PLACEHOLDER_BY_KEY &&
      typeof params[key] === 'string' &&
      (params[key] as string).length > 0
    ) {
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

describe('round 9 request shapes match the cross-layer fixture (#17)', () => {
  it('emits exactly the fixture shapes for Angular e2e generation, generated run, screenshot and manual run/cancel', async () => {
    setRoute('/tests?framework=angular&kind=e2e');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-30 Angular -> E2E: discovery + e2e run action.
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await screen.findByTestId('tests-angular-kind');
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent(TESTS_RUN_E2E);

    // E-31 Angular e2e form -> E-13 context approval -> E-32 approval.
    await user.click(screen.getByTestId('tests-generate-button'));
    const form = await screen.findByRole('dialog', { name: TEST_GEN_E2E_TITLE });
    fireEvent.change(within(form).getByLabelText('Başlangıç adresi (URL)'), {
      target: { value: 'http://localhost:4200' },
    });
    // #38 UX-22: flow fields live inside per-flow fieldsets; labels are not numbered.
    fireEvent.change(within(form).getAllByLabelText('Akış adı')[0]!, {
      target: { value: 'Giriş yapıp sipariş listesini açar' },
    });
    fireEvent.change(within(form).getAllByLabelText('Adımlar (serbest metin)')[0]!, {
      target: {
        value: 'Kullanıcı giriş yapar, Siparişler menüsüne gider, liste yüklenir',
      },
    });
    await user.click(within(form).getByRole('button', { name: TEST_GEN_E2E_ADD_FLOW }));
    fireEvent.change(within(form).getAllByLabelText('Akış adı')[1]!, {
      target: { value: 'Sipariş formu doğrular' },
    });
    fireEvent.change(within(form).getAllByLabelText('Adımlar (serbest metin)')[1]!, {
      target: { value: 'Form açılır, zorunlu alanlar doğrulanır' },
    });
    await user.click(within(form).getByRole('button', { name: TEST_GEN_SUBMIT }));

    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const write = await screen.findByRole('dialog', { name: TEST_WRITE_TITLE });
    await user.click(within(write).getByRole('button', { name: TEST_WRITE_APPROVE }));

    // Generated e2e run: live progress then failed/passed results.
    await screen.findByTestId('test-running-line');
    mock.advanceTestRunAll();
    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 1 · Kaldı 1 · Atlandı 0');

    // Open the failed generated e2e result -> E-33 loads its failure screenshot.
    const results = await screen.findByTestId('test-results');
    await user.click(within(within(results).getAllByRole('listitem')[0]!).getByRole('button'));
    await screen.findByRole('heading', { name: 'Sipariş formu doğrular' });
    const image = await screen.findByTestId('test-screenshot-image');
    expect(image).toHaveAttribute(
      'alt',
      'Hata anı ekran görüntüsü: Sipariş formu doğrular',
    );

    // Back to E-30 (e2e view), manual e2e run then cancel mid-run.
    await user.click(screen.getAllByTestId('test-detail-back')[0]!);
    await screen.findByTestId('tests-angular-kind');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    mock.advanceTestRun();
    await user.click(await screen.findByTestId('test-cancel-button'));
    await waitFor(() => expect(screen.getByTestId('test-run-state')).toHaveTextContent('iptal'));

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND9_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'FE sent round-9 request shapes missing from the fixture').toEqual([]);
    expect(notEmitted, 'fixture declares round-9 shapes the FE flow never emitted').toEqual([]);

    // Writes happened only after approval; the screenshot was read; the manual run was cancelled.
    expect(mock.getMockFile('e2e/giris-yapip-siparis-listesini-acar.spec.ts')).toContain(
      'test.describe',
    );
    expect(mock.getMockFile('playwright.config.ts')).toContain(
      "baseURL: 'http://localhost:4200'",
    );
    expect(mock.getState().generatedTests[0]!.state).toBe('approved_written');
    expect(mock.getState().testRuns.map((r) => `${r.framework}:${r.trigger}:${r.status}`)).toEqual([
      'angular_e2e:generated_tests:completed',
      'angular_e2e:manual:cancelled',
    ]);
  });
});
