/**
 * Cross-layer request-shape fixture for round 3 (#06/#07/#08), FE side.
 *
 * Drives the real UI against the BE-shaped MockTransport wrapped in a
 * recording Transport and compares every round-3 request shape (method +
 * params) with the fixture declared in this file. Runtime ids are replaced by
 * placeholders so the shapes are reproducible across runs; the same fixture
 * can be replayed against the Rust core by a later QA cross-layer test.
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
} from './domain/decisions';
import { createMock, seedReady, setRoute } from './test/renderApp';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';

/** Fixture: the exact round-3 request shapes the UI must emit. */
const STEPS: Step[] = [
  { step: 'ai-providers-list', method: 'ai.providers.list', params: {} },
  { step: 'ai-key-status', method: 'ai.keyStatus', params: {} },
  {
    step: 'ai-key-set',
    method: 'ai.keySet',
    params: { provider: 'openai', api_key: '<API_KEY>', model: 'gpt-4o-mini' },
  },
  {
    step: 'fix-prepare-ai',
    method: 'fix.prepareAi',
    params: { finding_id: '<FINDING_ID>', mode: 'solve' },
  },
  {
    step: 'ai-decide-deny',
    method: 'ai.decide',
    params: { ai_call_id: '<AI_CALL_ID>', decision: 'deny' },
  },
  {
    step: 'ai-decide-approve',
    method: 'ai.decide',
    params: { ai_call_id: '<AI_CALL_ID>', decision: 'approve' },
  },
  { step: 'fix-get', method: 'fix.get', params: { fix_id: '<FIX_ID>' } },
  { step: 'fix-prepare-apply', method: 'fix.prepareApply', params: { fix_id: '<FIX_ID>' } },
  { step: 'fix-reject', method: 'fix.reject', params: { fix_id: '<FIX_ID>' } },
  {
    step: 'approvals-decide',
    method: 'approvals.decide',
    params: {
      approval_id: '<APPROVAL_ID>',
      decision: 'approve',
      client_request_id: 'approve-<APPROVAL_ID>',
    },
  },
  { step: 'scan-cancel-rescan', method: 'scan.cancel', params: { scan_id: '<SCAN_ID>' } },
  { step: 'fix-revert', method: 'fix.revert', params: { fix_id: '<FIX_ID>' } },
  {
    step: 'findings-decide-leave',
    method: 'findings.decide',
    params: { finding_ids: ['<FINDING_ID>'], option: 'leave' },
  },
  {
    step: 'findings-clear-decision',
    method: 'findings.clearDecision',
    params: { finding_id: '<FINDING_ID>' },
  },
  { step: 'ai-key-remove', method: 'ai.keyRemove', params: {} },
];

const ROUND3_METHODS = new Set([
  'ai.providers.list',
  'ai.keyStatus',
  'ai.keySet',
  'ai.keyRemove',
  'ai.decide',
  'findings.decide',
  'findings.clearDecision',
  'fix.prepareAi',
  'fix.get',
  'fix.prepareApply',
  'fix.reject',
  'fix.revert',
  'approvals.get',
  'approvals.decide',
  'scan.cancel',
]);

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
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  if (Array.isArray(params.finding_ids)) {
    params.finding_ids = params.finding_ids.map(() => '<FINDING_ID>');
  }
  for (const key of ['finding_id', 'ai_call_id', 'fix_id', 'approval_id', 'scan_id', 'session_id']) {
    if (typeof params[key] === 'string') {
      params[key] = {
        finding_id: '<FINDING_ID>',
        ai_call_id: '<AI_CALL_ID>',
        fix_id: '<FIX_ID>',
        approval_id: '<APPROVAL_ID>',
        scan_id: '<SCAN_ID>',
        session_id: '<SESSION_ID>',
      }[key]!;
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

describe('round 3 request shapes match the cross-layer fixture (#06/#07/#08)', () => {
  it('emits exactly the fixture shapes for decisions, AI key, fix flow, revert and remove', async () => {
    setRoute('/settings/ai');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-07: connect a key (OpenAI, default model).
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    await waitFor(() => expect(screen.getByLabelText('Sağlayıcı')).toHaveValue('openai'));
    await user.type(screen.getByLabelText('API anahtarı'), 'sk-fixture-0000-7kQ2');
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    await screen.findByTestId('ai-key-status');

    // Open E-17.
    await user.click(screen.getByRole('link', { name: 'Güvenlik' }));
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await user.click(await screen.findByRole('button', { name: 'İnteraktif raporu aç' }));
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
    await screen.findByRole('article', { name: CRITICAL });

    // (a) Çöz → E-13 → Vazgeç (deny).
    await user.click(within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: 'Çöz' }));
    const ctx1 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(ctx1).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (b) Çöz → approve → E-20 → Vazgeç (fix.reject).
    await user.click(within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: 'Çöz' }));
    const ctx2 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(ctx2).getByRole('button', { name: 'Onayla ve gönder' }));
    const diff1 = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(diff1).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (c) Çöz → approve → E-20 → apply → cancel rescan (unverified) → revert.
    await user.click(within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: 'Çöz' }));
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

    // (d) findings.decide leave + findings.clearDecision.
    const article = await screen.findByRole('article', { name: CRITICAL });
    await user.click(within(article).getByRole('button', { name: 'Öyle kalsın / Dokunma' }));
    await waitFor(() =>
      expect(within(screen.getByRole('article', { name: CRITICAL })).getByText('dokunulmadı (kullanıcı kararı)')).toBeInTheDocument(),
    );
    await user.click(
      within(screen.getByRole('article', { name: CRITICAL })).getByRole('button', { name: 'Kararı geri al' }),
    );
    await waitFor(() =>
      expect(within(screen.getByRole('article', { name: CRITICAL })).getByText('açık')).toBeInTheDocument(),
    );

    // (e) E-07 remove key.
    await user.click(screen.getByRole('link', { name: 'Ayarlar' }));
    await screen.findByRole('heading', { level: 1, name: 'Gizlilik' });
    await user.click(screen.getByRole('link', { name: 'AI' }));
    await screen.findByTestId('ai-key-status');
    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: 'AI bağlantısı kesilsin mi?' });
    await user.click(within(dialog).getByRole('button', { name: 'Bağlantıyı kes' }));
    await screen.findByText(/AI anahtarı bağlı değil\. Tarama, aktif test/);

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND3_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    expect([...observed].filter((shape) => !expected.has(shape))).toEqual([]);
    expect([...expected].filter((shape) => !observed.has(shape))).toEqual([]);
  });
});
