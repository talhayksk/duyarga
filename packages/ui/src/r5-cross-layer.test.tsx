/**
 * Cross-layer request-shape fixture for round 5 (#33 local AI discovery), FE side.
 *
 * Drives the real UI against the BE-shaped MockTransport wrapped in a
 * recording Transport and compares every round-5 request shape (method +
 * params) with the shared fixture `fixtures/qa-contract/fe-r5-requests.json`
 * (the same file can be replayed against the Rust core by a later QA
 * cross-layer test). Runtime ids are replaced by placeholders so the shapes
 * are reproducible across runs.
 *
 * Flow: E-07 auto discovery → connect opencode CLI (ai.connectCli) → E-17 Çöz
 * under the CLI connection (fix.prepareAi → E-13 CLI label → deny) → back to
 * E-07 → switch to Ollama (ai.connectLocal) → disconnect (ai.keyRemove).
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import { AI_DISCOVER_GROUP_CLI, CONTEXT_DIALOG_TITLE } from './domain/decisions';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r5-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const ROUND5_METHODS = new Set(STEPS.map((step) => step.method));
const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';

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
  finding_id: '<FINDING_ID>',
  ai_call_id: '<AI_CALL_ID>',
};

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  for (const key of Object.keys(PLACEHOLDER_BY_KEY)) {
    if (typeof params[key] === 'string') params[key] = PLACEHOLDER_BY_KEY[key];
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 5 request shapes match the cross-layer fixture (#33)', () => {
  it('emits exactly the fixture shapes for discover, connectCli, prepareAi under CLI, connectLocal, keyStatus and keyRemove', async () => {
    setRoute('/settings/ai');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    const region = await screen.findByRole('region', { name: 'Sistemde bulunanlar' });
    // Discovery auto-runs on open: opencode + claude CLI rows and the Ollama local row.
    await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_CLI });
    expect(mock.getState().aiKey).toBeNull();

    // (a) Connect opencode via ai.connectCli.
    await user.click(within(region).getByRole('button', { name: 'Bağlan: opencode CLI' }));
    const status = await screen.findByTestId('ai-key-status');
    expect(status).toHaveTextContent('Bağlı: CLI: opencode (kendi oturumu)');

    // (b) Çöz under the CLI connection → fix.prepareAi → E-13 (CLI label + note) → Vazgeç (ai.decide deny).
    await user.click(screen.getByRole('link', { name: 'Güvenlik' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await user.click(await screen.findByRole('button', { name: 'İnteraktif raporu aç' }));
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
    await screen.findByRole('article', { name: CRITICAL });
    await user.click(
      within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: 'Çöz' }),
    );
    const ctx = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(
      within(ctx).getByText(
        /CLI: opencode \(kendi oturumu — opencode'un yapılandırdığı sağlayıcı\) üzerinden gönderilecek/,
      ),
    ).toBeInTheDocument();
    expect(
      within(ctx).getByText(
        "Bu çağrı opencode CLI'si ile yapılır; yalnız onayladığınız içerik opencode'a verilir, opencode kendi yapılandırdığınız sağlayıcıyı kullanır.",
      ),
    ).toBeInTheDocument();
    await user.click(within(ctx).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (c) Back to Ayarlar → AI: switch to Ollama (confirm) → ai.connectLocal.
    await user.click(screen.getByRole('link', { name: 'Ayarlar' }));
    await screen.findByRole('heading', { level: 1, name: 'Gizlilik' });
    await user.click(screen.getByRole('link', { name: 'AI' }));
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    const region2 = await screen.findByRole('region', { name: 'Sistemde bulunanlar' });
    await user.click(
      await within(region2).findByRole('button', { name: 'Bağlan: Ollama (llama3.2)' }),
    );
    const switchDialog = await screen.findByRole('dialog', {
      name: 'AI bağlantısı değiştirilsin mi?',
    });
    expect(
      within(switchDialog).getByText(/Şu anki bağlantı: CLI: opencode \(kendi oturumu\)\./),
    ).toBeInTheDocument();
    await user.click(within(switchDialog).getByRole('button', { name: 'Bağlan' }));
    await waitFor(() =>
      expect(screen.getByTestId('ai-key-status')).toHaveTextContent('Bağlı: Yerel model — Ollama'),
    );

    // (d) Disconnect → ai.keyRemove.
    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const disconnect = await screen.findByRole('dialog', { name: 'AI bağlantısı kesilsin mi?' });
    await user.click(within(disconnect).getByRole('button', { name: 'Bağlantıyı kes' }));
    await screen.findByText(/AI anahtarı bağlı değil\. Tarama, aktif test/);

    const expected = new Set(
      STEPS.map((step) => canonical({ method: step.method, params: step.params })),
    );
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND5_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'FE sent request shapes missing from the shared round-5 fixture').toEqual([]);
    expect(notEmitted, 'fixture declares request shapes the FE flow never emitted').toEqual([]);
  });
});
