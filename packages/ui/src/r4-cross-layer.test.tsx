/**
 * Cross-layer request-shape fixture for round 4 (#09/#10), FE side.
 *
 * Drives the real UI against the BE-shaped MockTransport wrapped in a
 * recording Transport and compares every round-4 request shape (method +
 * params) with the shared fixture `fixtures/qa-contract/fe-r4-requests.json`
 * (the same file can be replayed against the Rust core by a later QA
 * cross-layer test). Runtime ids/instruction/content are replaced by
 * placeholders so the shapes are reproducible across runs.
 *
 * Flows: E-19 no-AI editor → fix.prepareUserDiff → E-20 reject; E-19 AI path →
 * fix.prepareAi({mode:'own_proposal', instruction}) → E-13 deny; E-12 preview
 * (reports.preview) → export (reports.export).
 */
import { describe, expect, it } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import { EVENTS } from './ipc/contract';
import {
  CONTEXT_DIALOG_TITLE,
  FIX_APPROVAL_TITLE,
  FIX_REJECT,
  OWN_EDITOR_AFTER_LABEL,
  OWN_EDITOR_SUBMIT,
  OWN_EDITOR_TITLE,
  OWN_PROPOSAL_LABEL,
  OWN_PROPOSAL_SUBMIT_AI,
  OWN_PROPOSAL_SUBMIT_EDIT,
  OWN_PROPOSAL_TITLE,
} from './domain/decisions';
import { REPORT_SCREEN_TITLE } from './domain/report';
import { MOCK_WORKSPACE_FILES } from './ipc/mock/fixtures';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r4-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
}

const STEPS = fixture.steps as Step[];
const ROUND4_METHODS = new Set(STEPS.map((step) => step.method));
const CRITICAL = 'Güvenli olmayan deserialization (BinaryFormatter)';
const CRITICAL_SNIPPET = 'var obj = new BinaryFormatter().Deserialize(stream);';
const CRITICAL_SOURCE =
  MOCK_WORKSPACE_FILES['src/Siparis.Api/Services/OrderImportService.cs']!;
const INSTRUCTION =
  'BinaryFormatter yerine System.Text.Json kullan ve içe aktarılan türleri beyaz listeye al.';
const CONTENT_AFTER = 'var siparis = await JsonSerializer.DeserializeAsync<Siparis>(stream);';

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
  session_id: '<SESSION_ID>',
};

function canonical(request: { method: string; params: Record<string, unknown> }): string {
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  for (const key of Object.keys(PLACEHOLDER_BY_KEY)) {
    if (typeof params[key] === 'string') params[key] = PLACEHOLDER_BY_KEY[key];
  }
  if (typeof params.instruction === 'string') params.instruction = '<INSTRUCTION>';
  // Round-4 fix (QA-R4-01): `fix.prepareUserDiff` gained an optional `instruction`
  // (#09). The shared QA fixture predates that additive field and stays untouched
  // for the Rust replay, so the instruction is dropped from the shape comparison
  // here and asserted explicitly below.
  if (request.method === 'fix.prepareUserDiff') delete params.instruction;
  if (Array.isArray(params.files)) {
    params.files = (params.files as Array<Record<string, unknown>>).map((file) => ({
      ...file,
      content_after: '<CONTENT_AFTER>',
    }));
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 4 request shapes match the cross-layer fixture (#09/#10)', () => {
  it('emits exactly the fixture shapes for user diff, own-proposal AI, report preview and export', async () => {
    setRoute('/security/report');
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);
    await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' });
    await screen.findByRole('article', { name: CRITICAL });
    const card = () => screen.getByRole('article', { name: CRITICAL });

    // (a) #09 no-AI: E-19 → editor → fix.prepareUserDiff → E-20 → Vazgeç (reject).
    await user.click(within(card()).getByRole('button', { name: 'Kendi önerimi uygula' }));
    const own = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    fireEvent.change(within(own).getByLabelText(OWN_PROPOSAL_LABEL), {
      target: { value: INSTRUCTION },
    });
    await user.click(within(own).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_EDIT }));
    const editor = await screen.findByRole('dialog', { name: OWN_EDITOR_TITLE });
    const after = within(editor).getByLabelText(OWN_EDITOR_AFTER_LABEL);
    await waitFor(() => expect(after).toHaveValue(CRITICAL_SOURCE));
    expect(CRITICAL_SOURCE).not.toBe(CRITICAL_SNIPPET);
    fireEvent.change(after, { target: { value: CONTENT_AFTER } });
    await user.click(within(editor).getByRole('button', { name: OWN_EDITOR_SUBMIT }));
    const approval = await screen.findByRole('dialog', { name: FIX_APPROVAL_TITLE });
    await user.click(within(approval).getByRole('button', { name: FIX_REJECT }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (b) #09 AI: connect key (mock-side) → shell refresh → E-19 → fix.prepareAi own_proposal → E-13 → Vazgeç.
    mock.connectAi({ provider: 'openai', apiKey: 'sk-fixture-0000-7kQ2' });
    await act(async () => {
      mock.emit(EVENTS.aiUpdated, { status: 'succeeded' });
    });
    await waitFor(() =>
      expect(screen.queryByText(/AI anahtarı bağlı değil\. Tespit/)).not.toBeInTheDocument(),
    );
    await user.click(within(card()).getByRole('button', { name: 'Kendi önerimi uygula' }));
    const own2 = await screen.findByRole('dialog', { name: OWN_PROPOSAL_TITLE });
    fireEvent.change(within(own2).getByLabelText(OWN_PROPOSAL_LABEL), {
      target: { value: INSTRUCTION },
    });
    await user.click(within(own2).getByRole('button', { name: OWN_PROPOSAL_SUBMIT_AI }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // (c) #10: E-12 preview (navigation) → reports.preview; [Dışa aktar] → reports.export.
    await user.click(screen.getByRole('link', { name: 'Kanıt Raporu' }));
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });
    await screen.findByRole('heading', { level: 2, name: 'Özet' });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    await screen.findByTestId('report-saved');

    // The trimmed E-19 instruction is sent with the user diff (#09).
    const userDiffRequest = recording.requests.find((r) => r.method === 'fix.prepareUserDiff');
    expect(userDiffRequest?.params.instruction).toBe(INSTRUCTION);

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND4_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    expect([...observed].filter((shape) => !expected.has(shape))).toEqual([]);
    expect([...expected].filter((shape) => !observed.has(shape))).toEqual([]);
  });
});
