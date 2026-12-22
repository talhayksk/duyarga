/**
 * QA round 3 cross-layer contract check (#06/#07/#08), FE side.
 *
 * Drives the real UI flows against the BE-shaped MockTransport wrapped in a
 * recording Transport and compares every recorded request shape with the
 * shared fixture `fixtures/qa-contract/fe-r3-requests.json` (the same file is
 * replayed against the real Rust core by
 * `crates/core/tests/qa_r3_cross_layer.rs`).
 *
 * Flows: E-07 connect key -> E-17 leave + undo, risk accept with note + undo,
 * E-13 deny, E-13 approve -> E-20 reject, E-13 approve -> E-20 apply ->
 * rescan cancel (unverified) -> revert, E-07 disconnect.
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import {
  CONTEXT_DIALOG_TITLE,
  E21_REVERTED_MESSAGE,
  E21_UNVERIFIED_MESSAGE,
  FIX_APPROVAL_TITLE,
  FIX_APPROVE,
  FIX_REJECT,
  RISK_ACCEPT_NOTE_LABEL,
  RISK_ACCEPT_TITLE,
} from './domain/decisions';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r3-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const FIXTURE_METHODS = new Set(STEPS.map((step) => step.method));
const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const QA_KEY = 'qa-dummy-not-real-key-7kQ2';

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
  fix_id: '<FIX_ID>',
  approval_id: '<APPROVAL_ID>',
  scan_id: '<SCAN_ID>',
  session_id: '<SESSION_ID>',
};

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  if (Array.isArray(params.finding_ids)) {
    params.finding_ids = params.finding_ids.map(() => '<FINDING_ID>');
  }
  for (const key of Object.keys(PLACEHOLDER_BY_KEY)) {
    if (typeof params[key] === 'string') {
      params[key] = PLACEHOLDER_BY_KEY[key];
    }
  }
  if (typeof params.api_key === 'string') params.api_key = '<API_KEY>';
  if (typeof params.client_request_id === 'string' && typeof params.approval_id === 'string') {
    params.client_request_id = 'approve-<APPROVAL_ID>';
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 3 QA cross-layer fixture (#06/#07/#08)', () => {
  it('emits exactly the shared fixture request shapes across decisions, AI key and the fix flow', async () => {
    setRoute('/settings/ai');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-07: connect a (dummy, non-secret) key.
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    await waitFor(() => expect(screen.getByLabelText('Sağlayıcı')).toHaveValue('openai'));
    await user.type(screen.getByLabelText('API anahtarı'), QA_KEY);
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    await screen.findByTestId('ai-key-status');
    expect(document.body.textContent).not.toContain(QA_KEY);

    // Open E-17.
    await user.click(screen.getByRole('link', { name: 'Güvenlik' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await user.click(await screen.findByRole('button', { name: 'İnteraktif raporu aç' }));
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
    await screen.findByRole('article', { name: CRITICAL });

    const article = () => screen.getByRole('article', { name: CRITICAL });

    // (0) Leave + undo, then accept_risk with a note + undo.
    await user.click(within(article()).getByRole('button', { name: 'Öyle kalsın / Dokunma' }));
    await waitFor(() =>
      expect(within(article()).getByText('dokunulmadı (kullanıcı kararı)')).toBeInTheDocument(),
    );
    await user.click(within(article()).getByRole('button', { name: 'Kararı geri al' }));
    await waitFor(() => expect(within(article()).getByText('açık')).toBeInTheDocument());

    await user.click(within(article()).getByRole('button', { name: 'Risk kabul edildi olarak işaretle' }));
    const riskDialog = await screen.findByRole('dialog', { name: RISK_ACCEPT_TITLE });
    await user.type(within(riskDialog).getByLabelText(RISK_ACCEPT_NOTE_LABEL), 'QA notu');
    await user.click(within(riskDialog).getByRole('button', { name: 'İşaretle' }));
    await waitFor(() => expect(within(article()).getByText('risk kabul edildi')).toBeInTheDocument());
    await user.click(within(article()).getByRole('button', { name: 'Kararı geri al' }));
    await waitFor(() => expect(within(article()).getByText('açık')).toBeInTheDocument());

    // (a) Çöz → E-13 → Vazgeç (deny).
    await user.click(within(article()).getByRole('button', { name: 'Çöz' }));
    const ctx1 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(ctx1).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (b) Çöz → approve → E-20 → Vazgeç (fix.reject).
    await user.click(within(article()).getByRole('button', { name: 'Çöz' }));
    const ctx2 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(ctx2).getByRole('button', { name: 'Onayla ve gönder' }));
    const diff1 = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(diff1).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (c) Çöz → approve → E-20 → apply → cancel rescan (unverified) → revert.
    await user.click(within(article()).getByRole('button', { name: 'Çöz' }));
    const ctx3 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(ctx3).getByRole('button', { name: 'Onayla ve gönder' }));
    const diff2 = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(diff2).getByRole('button', { name: FIX_APPROVE }));
    await screen.findByRole('dialog', { name: 'Düzeltme uygulanıyor' });
    await screen.findByText(/Yeniden taranıyor \(1\/6\)/);
    const cancelRescan = screen.getByRole('button', { name: 'Yeniden taramayı iptal et' });
    await waitFor(() => expect(cancelRescan).toBeEnabled());
    await user.click(cancelRescan);
    await screen.findByRole('heading', { level: 3, name: E21_UNVERIFIED_MESSAGE });
    await user.click(screen.getByRole('button', { name: 'Geri al' }));
    await screen.findByText(E21_REVERTED_MESSAGE);
    await user.click(screen.getByRole('button', { name: 'Rapora dön' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (d) E-07 disconnect.
    await user.click(screen.getByRole('link', { name: 'Ayarlar' }));
    await screen.findByRole('heading', { level: 1, name: 'Gizlilik' });
    await user.click(screen.getByRole('link', { name: 'AI' }));
    await screen.findByTestId('ai-key-status');
    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: 'AI bağlantısı kesilsin mi?' });
    await user.click(within(dialog).getByRole('button', { name: 'Bağlantıyı kes' }));
    await screen.findByText(/AI anahtarı bağlı değil\. Tarama, aktif test/);

    const expected = new Set(STEPS.map((step) => canonical(step)));
    const observed = new Set(
      recording.requests
        .filter((request) => FIXTURE_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared, 'FE sent request shapes missing from the shared round-3 fixture').toEqual([]);
    expect(notEmitted, 'fixture declares request shapes the FE flow never emitted').toEqual([]);

    // The dummy key never appears in any recorded request except ai.keySet's api_key field.
    const otherRequests = recording.requests.filter((request) => request.method !== 'ai.keySet');
    expect(JSON.stringify(otherRequests)).not.toContain(QA_KEY);
  });
});
