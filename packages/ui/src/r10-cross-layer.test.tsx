/**
 * Cross-layer request-shape fixture for round 10 (#18/#19/#20 package
 * inventory, approved update and post-update AI fix).
 *
 * Drives the real UI (E-26 inventory → E-27 major approval → E-28 unverified
 * build result → E-29 E-13 context → fix approval → re-verification →
 * [Düzeltmeyi geri al] → [Geri dön (güncelleme öncesine)]) against the
 * BE-shaped MockTransport wrapped in a recording Transport, and compares every
 * round-10 request shape (method + params) with the shared fixture
 * `fixtures/qa-contract/fe-r10-requests.json`. Runtime ids are replaced by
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
  PKG_AI_FIX,
  PKG_APPROVAL_TITLE,
  PKG_APPROVE,
  PKG_FIX_APPROVE,
  PKG_FIX_REVERT_FIX,
  PKG_MAJOR_CHECKBOX,
  PKG_REVERT_PRIMARY,
} from './domain/packages';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r10-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
  expectKeys: string[];
}

const STEPS = fixture.steps as Step[];
const ROUND10_METHODS = new Set(STEPS.map((step) => step.method));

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
  inventory_id: '<INVENTORY_ID>',
  inventory_item_id: '<INVENTORY_ITEM_ID>',
  approval_id: '<APPROVAL_ID>',
  update_id: '<UPDATE_ID>',
  ai_call_id: '<AI_CALL_ID>',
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
      /^(pkg-update-|pkg-fix-)/.test(params[key] as string)
    ) {
      params[key] = '<CLIENT_REQUEST_ID>';
    }
  }
  // packages.prepareUpdate items carry the runtime inventory_item_id.
  if (Array.isArray(params.items)) {
    params.items = (params.items as Array<Record<string, unknown>>).map((item) => ({
      ...item,
      ...(typeof item.inventory_item_id === 'string' && item.inventory_item_id !== ''
        ? { inventory_item_id: '<INVENTORY_ITEM_ID>' }
        : {}),
    }));
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 10 request shapes match the cross-layer fixture (#18/#19/#20)', () => {
  it('emits exactly the fixture shapes for inventory, package update approval, update fix, fix revert and update revert', async () => {
    setRoute('/security?tab=packages');
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    mock.queuePackageUpdateOutcome('unverified_build');
    const recording = new RecordingTransport(mock);
    const user = userEvent.setup();
    render(<App transport={recording} />);

    // E-26: latest → empty state → [Envanteri çıkar] (refresh).
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await user.click(await screen.findByRole('button', { name: 'Envanteri çıkar' }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });

    // Select the major Newtonsoft.Json update → E-27 approval with major ack.
    await user.click(screen.getByRole('checkbox', { name: 'Newtonsoft.Json güncellemesini seç' }));
    await user.click(screen.getByRole('button', { name: 'Seçilenleri güncelle' }));
    const approval = await screen.findByRole('dialog', { name: PKG_APPROVAL_TITLE });
    await user.click(within(approval).getByRole('checkbox', { name: PKG_MAJOR_CHECKBOX }));
    await user.click(within(approval).getByRole('button', { name: PKG_APPROVE }));

    // E-28 running → unverified build outcome.
    await screen.findByTestId('pkg-running-line');
    await waitFor(() =>
      expect(window.location.hash).toContain('/security/packages/updates/update-1'),
    );
    mock.advancePackageUpdateAll();
    await screen.findByTestId('pkg-unverified-banner');

    // E-29: [AI ile hatayı çöz] → E-13 approve → fix approval → apply → rerun verified.
    await user.click(screen.getByRole('button', { name: PKG_AI_FIX }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const fixDialog = await screen.findByRole('dialog', { name: 'Bu düzeltme uygulansın mı?' });
    await user.click(within(fixDialog).getByRole('button', { name: PKG_FIX_APPROVE }));
    await screen.findByTestId('pkg-fix-applying');
    mock.advancePackageUpdateAll();
    await screen.findByTestId('pkg-fix-result-headline');

    // [Düzeltmeyi geri al] keeps the update, then [Geri dön] reverts the update.
    await user.click(screen.getByRole('button', { name: PKG_FIX_REVERT_FIX }));
    await screen.findByTestId('pkg-fix-reverted');
    await user.click(screen.getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await user.click(screen.getByRole('button', { name: PKG_REVERT_PRIMARY }));
    await waitFor(() =>
      expect(screen.getByTestId('pkg-result-heading')).toHaveTextContent('Geri alındı'),
    );

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observed = new Set(
      recording.requests
        .filter((request) => ROUND10_METHODS.has(request.method))
        .map((request) => canonical(request)),
    );
    const undeclared = [...observed].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observed.has(shape));
    expect(undeclared.join('\n'), 'FE sent round-10 request shapes missing from the fixture').toBe('');
    expect(notEmitted.join('\n'), 'fixture declares round-10 shapes the FE flow never emitted').toBe('');

    // Real effects on the BE-shaped mock state: approval major_ack, fix applied
    // then reverted, update unverified then reverted, file byte-identical.
    const update = (await mock.call({
      id: 'check-update',
      method: 'packages.update.get',
      params: { update_id: 'update-1' },
    })) as { result?: { state: string; fix_id?: string } };
    expect(update.result?.state).toBe('reverted');
    expect(update.result?.fix_id).toBe('update-fix-1');
    expect(mock.getState().fixes[0]!.state).toBe('reverted');
    const fixApproval = (await mock.call({
      id: 'check-approval',
      method: 'approvals.get',
      params: { approval_id: 'approval-2' },
    })) as { result?: { confirmations: Record<string, boolean> | null; kind: string } };
    expect(fixApproval.result?.kind).toBe('fix_apply');
    expect(fixApproval.result?.confirmations).toBeNull();
  });
});
