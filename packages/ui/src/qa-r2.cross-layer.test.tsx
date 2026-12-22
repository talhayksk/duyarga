/**
 * Cross-layer contract check for ticket #05 (E-08 Bilgi tabanı), FE side.
 *
 * Drives the real E-08 screen against the BE-shaped MockTransport wrapped in a
 * recording Transport: boot, toggle `auto_update_kb` off/on (settings.set),
 * [Denetle] (kb.checkNow), [Şimdi güncelle] (kb.updateNow) and the refetches
 * (kb.status / kb.history). Every recorded request shape is compared with
 * `fixtures/qa-contract/fe-kb-requests.json`; the same fixture is replayed
 * against the real Rust core by `crates/core/tests/qa_r2_cross_layer.rs`.
 */
import { describe, expect, it } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import { KB_UPDATING_MESSAGE } from './ipc/adapters';
import { KB_UPDATED_VERSION } from './ipc/mock/fixtures';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-kb-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];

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

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(request.params).sort()) sorted[key] = request.params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('E-08 KB requests match the shared cross-layer fixture (#05)', () => {
  it('emits exactly the fixture request shapes for the toggle / check / update flow', async () => {
    setRoute('/settings/kb');
    const mock = createMock();
    await seedReady(mock);
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    await screen.findByRole('heading', { level: 1, name: 'Bilgi tabanı ve kural paketleri' });

    // Auto-update toggle off -> on (settings.set with a boolean value).
    await user.click(screen.getByLabelText('Otomatik güncelleme'));
    await screen.findByText('Otomatik güncelleme kapalı.');
    await user.click(screen.getByLabelText('Otomatik güncelleme'));
    await screen.findByText('Otomatik güncelleme açık.');

    // [Denetle] -> kb.checkNow.
    await user.click(screen.getByRole('button', { name: 'Denetle' }));
    await screen.findByText(`Güncelleme var: ${KB_UPDATED_VERSION}`);

    // [Şimdi güncelle] -> kb.updateNow (staged updating state) -> success.
    await user.click(screen.getByRole('button', { name: 'Şimdi güncelle' }));
    expect(await screen.findByText(KB_UPDATING_MESSAGE)).toBeInTheDocument();
    await act(async () => {
      mock.advanceKbUpdate();
    });
    await screen.findByText(`Bilgi tabanı güncellendi: ${KB_UPDATED_VERSION}`);

    // The update invalidates the KB status/history queries (refetch shapes).
    await waitFor(() =>
      expect(recording.requests.filter((request) => request.method === 'kb.history').length).toBeGreaterThanOrEqual(2),
    );
    await waitFor(() =>
      expect(recording.requests.filter((request) => request.method === 'kb.status').length).toBeGreaterThanOrEqual(2),
    );

    const expected = new Set(STEPS.map((step) => canonical(step)));
    const observed = new Set(recording.requests.map((request) => canonical(request)));

    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'E-08 UI sent request shapes missing from the cross-layer fixture').toEqual([]);
    expect(notEmitted, 'fixture declares request shapes the E-08 flow never emitted').toEqual([]);
  });
});
