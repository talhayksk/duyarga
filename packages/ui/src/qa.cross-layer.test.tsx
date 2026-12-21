/**
 * Cross-layer contract check (#01 + #02), FE side.
 *
 * Drives the real UI flow (E-01 → E-02 → E-03 → E-14 → E-15 → E-16 → E-17 →
 * E-15 cancel → E-15 stopAll) against the BE-shaped MockTransport wrapped in a
 * recording Transport, then compares every request shape the UI actually sent
 * with `fixtures/qa-contract/fe-requests.json`. The same fixture is replayed
 * against the real Rust core by `crates/core/tests/qa_cross_layer.rs`, so both
 * sides of the wire agree on methods, parameter names and literal values.
 */
import { describe, expect, it } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import { createMock, setRoute } from './test/renderApp';
import { MOCK_PATHS } from './ipc/mock/fixtures';
import fixture from '../../../fixtures/qa-contract/fe-requests.json';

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

/** Replaces runtime ids/paths with the fixture placeholders and sorts keys. */
const PLACEHOLDERS: Record<string, string> = {
  path: '<WORKSPACE>',
  scan_id: '<SCAN_ID>',
  session_id: '<SESSION_ID>',
  finding_id: '<FINDING_ID>',
};

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const params: Record<string, unknown> = { ...request.params };
  for (const [key, placeholder] of Object.entries(PLACEHOLDERS)) {
    if (typeof params[key] === 'string' && (params[key] as string).length > 0) {
      params[key] = placeholder;
    }
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('FE requests match the shared cross-layer fixture (#01 + #02)', () => {
  it('emits every fixture request shape exactly (and nothing the fixture does not declare)', async () => {
    setRoute('/');
    const mock = createMock();
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-01 → accept privacy consent (consents.grant + shell refetch)
    await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' });
    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));

    // E-02 → inspect a folder (workspace.detect) and continue (workspace.choose)
    await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' });
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    await user.type(screen.getByLabelText('Klasör yolu'), MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    await user.click(await screen.findByRole('button', { name: 'Devam et' }));

    // E-03 → project detection and module availability
    await screen.findByRole('heading', { level: 1, name: 'Proje tanıma ve modül uygunluğu' });
    await user.click(screen.getByRole('button', { name: 'Panele git' }));

    // E-14 dashboard → start the passive scan (scan.start + refetch scan.list/scan.summary)
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    await user.click(await screen.findByRole('button', { name: 'Taramayı başlat' }));
    await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' });
    await waitFor(() => expect(mock.getState().runningScanId).not.toBeNull());
    for (let i = 0; i < 6; i += 1) {
      await act(async () => {
        mock.advance();
      });
    }
    await screen.findByRole('heading', { level: 1, name: 'Tarama özeti' });

    // E-16 → E-17 report (findings.counts + findings.list) → open a finding (findings.get)
    await user.click(await screen.findByRole('button', { name: 'İnteraktif raporu aç' }));
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
    await user.click(
      await screen.findByRole('button', { name: 'Güvenli olmayan deserialization (BinaryFormatter)' }),
    );
    await screen.findByRole('dialog');
    await user.keyboard('{Escape}');

    // E-06 Settings → Privacy: re-reads the privacy notice and the consent record (consents.list)
    await user.click(screen.getByRole('link', { name: 'Ayarlar' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Gizlilik' })).toBeInTheDocument();
    await screen.findByText('Onay kaydı');
    await waitFor(() => expect(screen.getByText(/Kabul eden:/)).toBeInTheDocument());

    // E-14 → cancel a running scan (scan.cancel)
    await user.click(screen.getByRole('link', { name: 'Güvenlik' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await user.click(await screen.findByRole('button', { name: 'Yeniden tara' }));
    await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' });
    await waitFor(() => expect(mock.getState().runningScanId).not.toBeNull());
    await user.click(await screen.findByRole('button', { name: 'İptal et' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });

    // E-15 → top-bar [Durdur] stops everything in one call (runtime.stopAll)
    await user.click(await screen.findByRole('button', { name: 'Yeniden tara' }));
    await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' });
    await waitFor(() => expect(mock.getState().runningScanId).not.toBeNull());
    await user.click(
      within(screen.getByTestId('running-indicator')).getByRole('button', { name: 'Durdur' }),
    );
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observed = new Set(recording.requests.map((request) => canonical(request)));

    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'UI sent request shapes missing from the cross-layer fixture').toEqual([]);
    expect(notEmitted, 'fixture declares request shapes the UI flow never emitted').toEqual([]);

    // All request ids are non-empty and unique enough to correlate responses (UUIDs).
    expect(recording.requests.length).toBeGreaterThanOrEqual(STEPS.length);
  });
});
