/**
 * Cross-layer request-shape fixture for round 6 (#11/#12 authorized active test).
 *
 * Drives the real UI (E-14 active tab → E-22 scope + written authorization →
 * E-23 approval → E-24 stop → E-25; then a second E-23 attempt that fails
 * offline and is cancelled with [Vazgeç]) against the BE-shaped MockTransport
 * wrapped in a recording Transport, and compares every round-6 request shape
 * (method + params) with the shared fixture `fixtures/qa-contract/fe-r6-requests.json`.
 * Runtime ids are replaced by placeholders so the shapes are reproducible.
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import {
  ACTIVE_PREPARE_OFFLINE,
  ACTIVE_SCOPE_CONFIRM_OWNERSHIP,
  ACTIVE_SCOPE_CONFIRM_TERMS,
  ACTIVE_SCOPE_SAVE,
  activeAuthorizationSavedMessage,
} from './domain/activeTest';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r6-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const ROUND6_METHODS = new Set(STEPS.map((step) => step.method));
const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';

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
  workspace_id: '<WORKSPACE_ID>',
  authorization_id: '<AUTHORIZATION_ID>',
  approval_id: '<APPROVAL_ID>',
  run_id: '<RUN_ID>',
  session_id: '<SESSION_ID>',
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

describe('round 6 request shapes match the cross-layer fixture (#11/#12)', () => {
  it('emits exactly the fixture shapes for authorization, run prepare/get/list/stop and approvals decide/cancel', async () => {
    setRoute('/security?tab=active');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-14 active tab → E-22 scope + written authorization.
    await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' });
    await user.type(screen.getByLabelText('Hedef adresi (origin) 1'), TARGET);
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP));
    await user.click(screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_TERMS));
    await user.click(screen.getByRole('button', { name: ACTIVE_SCOPE_SAVE }));

    // E-23 approval (defaults: security_headers_config, 200 requests, 5 rps).
    await screen.findByRole('heading', { level: 1, name: 'Çalıştırma onayı' });
    expect(
      await screen.findByText(
        activeAuthorizationSavedMessage('yerel kullanıcı', '2026-12-21T11:05:00.000Z', 1),
      ),
    ).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: 'Onayla ve başlat' }));

    // E-24 running → [Durdur] (run.stop) → E-25.
    await screen.findByRole('heading', { level: 1, name: 'Aktif test çalışıyor' });
    const stop = await screen.findByTestId('active-stop-button');
    await waitFor(() => expect(stop).toBeEnabled());
    await user.click(stop);
    await screen.findByRole('heading', { level: 1, name: 'Aktif test sonucu' });

    // Second attempt: approvals.decide fails offline, the prepared approval is cancelled via [Vazgeç].
    await user.click(await screen.findByRole('button', { name: 'Yeni çalıştırma' }));
    await screen.findByRole('heading', { level: 1, name: 'Çalıştırma onayı' });
    const submit = await screen.findByRole('button', { name: 'Onayla ve başlat' });
    mock.failNext('approvals.decide', { code: 'OFFLINE', message: 'offline' });
    await user.click(submit);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(ACTIVE_PREPARE_OFFLINE);
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' });

    const expected = new Set(
      STEPS.map((step) => canonical({ method: step.method, params: step.params })),
    );
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND6_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'FE sent request shapes missing from the shared round-6 fixture').toEqual([]);
    expect(notEmitted, 'fixture declares request shapes the FE flow never emitted').toEqual([]);

    // Both decide outcomes are recorded: one approve with active_run_id and one rejected by OFFLINE.
    const decideCalls = recording.requests.filter((r) => r.method === 'approvals.decide');
    expect(decideCalls.length).toBeGreaterThanOrEqual(2);
    expect(mock.getState().activeRuns).toHaveLength(1);
    expect(mock.getState().approvals.filter((a) => a.status === 'cancelled')).toHaveLength(1);
    expect(mock.getState().approvals.filter((a) => a.status === 'executed')).toHaveLength(1);
    // The second error notice is cleared when leaving E-23.
    expect(within(document.body).queryByText(ACTIVE_PREPARE_OFFLINE)).not.toBeInTheDocument();
  });
});
