/**
 * Cross-layer request-shape fixture for round 11 (#21/#22/#23 Git/CI
 * changes, approved branch/commit/push/PR, CI refresh and the auto-select
 * plan).
 *
 * Scenario A drives the manual E-35 → E-36 → E-37 → E-38 → E-39 flow;
 * Scenario B drives the E-40 plan on the protected main branch (generate,
 * reload recovery via autoPlan.get, edit step, prepare + approve branch →
 * commit → push → PR steps, then the automatic ci_watch refresh). Every
 * round-11 request shape (method + params) observed across both scenarios is
 * compared with `fixtures/qa-contract/fe-r11-requests.json`.
 */
import { describe, expect, it } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from './app/App';
import type { EventListener, IpcRequest, Transport } from './ipc/contract';
import {
  GIT_COMMIT_APPROVE,
  GIT_GO_COMMIT,
  GIT_GO_PR,
  GIT_GO_PUSH,
  GIT_PR_APPROVE,
  GIT_PUSH_APPROVE,
} from './domain/git';
import { createMock, seedReady, setRoute } from './test/renderApp';
import fixture from '../../../fixtures/qa-contract/fe-r11-requests.json';

interface Step {
  step: string;
  method: string;
  params: Record<string, unknown>;
  expectKeys: string[];
}

const STEPS = fixture.steps as Step[];
const ROUND11_METHODS = new Set(STEPS.map((step) => step.method));

type Recorded = { method: string; params: Record<string, unknown> };

class RecordingTransport implements Transport {
  constructor(
    private readonly inner: Transport,
    private readonly sink: Recorded[],
  ) {}
  call(request: IpcRequest): Promise<unknown> {
    this.sink.push(
      JSON.parse(JSON.stringify({ method: request.method, params: request.params })) as Recorded,
    );
    return this.inner.call(request);
  }
  subscribe(listener: EventListener): () => void {
    return this.inner.subscribe(listener);
  }
}

const PLACEHOLDER_BY_KEY: Record<string, string> = {
  workspace_id: '<WORKSPACE_ID>',
  approval_id: '<APPROVAL_ID>',
  step_id: '<STEP_ID>',
  plan_id: '<PLAN_ID>',
  pr_id: '<PR_ID>',
};

function canonical(request: Recorded): string {
  const params: Record<string, unknown> = JSON.parse(JSON.stringify(request.params));
  for (const key of Object.keys(params)) {
    if (key in PLACEHOLDER_BY_KEY && typeof params[key] === 'string' && (params[key] as string) !== '') {
      params[key] = PLACEHOLDER_BY_KEY[key];
    }
    if (
      key === 'client_request_id' &&
      typeof params[key] === 'string' &&
      /^(git-commit-|git-push-|git-pr-|git-branch-|auto-step-)/.test(params[key] as string)
    ) {
      params[key] = '<CLIENT_REQUEST_ID>';
    }
  }
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(params).sort()) sorted[key] = params[key];
  return JSON.stringify({ method: request.method, params: sorted });
}

describe('round 11 request shapes match the cross-layer fixture (#21/#22/#23)', () => {
  it('emits exactly the fixture shapes for manual commit/push/PR + CI refresh and the auto plan steps', async () => {
    const observed: Recorded[] = [];

    // ---------- Scenario A: manual E-35 → E-36 → E-37 → E-38 → E-39 ----------
    {
      const mock = createMock();
      await seedReady(mock);
      mock.setGitPreset('github_changes');
      mock.connectGitHub();
      const recording = new RecordingTransport(mock, observed);
      const user = userEvent.setup();
      setRoute('/git');
      const view = render(<App transport={recording} />);

      await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
      await screen.findByTestId('git-changes-list');

      await user.click(screen.getByRole('button', { name: GIT_GO_COMMIT }));
      const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
      await within(commitDialog).findByTestId('git-payload-commit');
      await user.click(within(commitDialog).getByRole('button', { name: GIT_COMMIT_APPROVE }));
      await within(commitDialog).findByTestId('git-commit-result');

      await user.click(within(commitDialog).getByRole('button', { name: GIT_GO_PUSH }));
      const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
      await within(pushDialog).findByTestId('git-payload-push');
      await user.click(within(pushDialog).getByRole('button', { name: GIT_PUSH_APPROVE }));
      await within(pushDialog).findByTestId('git-push-result');

      await user.click(within(pushDialog).getByRole('button', { name: GIT_GO_PR }));
      const prDialog = await screen.findByRole('dialog', { name: 'Bu PR açılsın mı?' });
      await user.click(within(prDialog).getByRole('button', { name: GIT_PR_APPROVE }));
      await within(prDialog).findByTestId('git-payload-pr');
      await user.click(within(prDialog).getByRole('button', { name: GIT_PR_APPROVE }));

      await screen.findByRole('heading', { level: 1, name: 'PR #42' });
      await screen.findByTestId('ci-status-chip');
      await user.click(screen.getByRole('button', { name: 'Durumu yenile' }));
      await waitFor(() => expect(screen.getByTestId('ci-status-chip')).toHaveTextContent('Geçti'));
      view.unmount();
    }

    // ---------- Scenario B: E-40 auto plan on the protected main branch ----------
    {
      const mock = createMock();
      await seedReady(mock);
      mock.setGitPreset('on_main');
      mock.connectGitHub();
      const created = await mock.call({
        id: 'seed-setting',
        method: 'settings.set',
        params: { key: 'auto_select_enabled', value: true },
      });
      expect('result' in created).toBe(true);
      const recording = new RecordingTransport(mock, observed);
      const user = userEvent.setup();

      setRoute('/git');
      const first = render(<App transport={recording} />);
      await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
      const panel = await screen.findByTestId('auto-plan-panel');
      await user.click(within(panel).getByRole('button', { name: 'Planı hazırla' }));
      await screen.findByTestId('plan-step-1');
      first.unmount();

      // Reload recovery: the plan is restored via autoPlan.get.
      setRoute('/git');
      render(<App transport={recording} />);
      await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
      await screen.findByTestId('plan-step-1');

      // 1) Dal oluştur: prepareStep → payload → decide.
      await user.click(screen.getByRole('button', { name: '1. Dal oluştur adımını onayla' }));
      const branchDialog = await screen.findByRole('dialog', { name: 'Yeni dal oluşturulsun mu?' });
      await within(branchDialog).findByTestId('git-payload-branch');
      await user.click(within(branchDialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      await waitFor(() =>
        expect(screen.getByTestId('plan-step-state-1')).toHaveTextContent('Tamamlandı'),
      );

      // 2) Commit: edit (message) then prepareStep → decide.
      await user.click(screen.getByRole('button', { name: '2. Commit adımını düzenle' }));
      const editDialog = await screen.findByRole('dialog', { name: 'Adımı düzenle' });
      const messageField = within(editDialog).getByLabelText('Commit mesajı');
      const editedMessage = 'fix(guvenlik): plan adimi duzenlendi (CWE-502)';
      await user.clear(messageField);
      await user.type(messageField, editedMessage);
      await user.click(within(editDialog).getByRole('button', { name: 'Kaydet' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      await waitFor(() => expect(screen.getByTestId('plan-step-2')).toHaveTextContent(editedMessage));

      await user.click(screen.getByRole('button', { name: '2. Commit adımını onayla' }));
      const commitDialog = await screen.findByRole('dialog', { name: 'Bu commit oluşturulsun mu?' });
      await within(commitDialog).findByTestId('git-payload-commit');
      await user.click(within(commitDialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
      await waitFor(() =>
        expect(screen.getByTestId('plan-step-state-2')).toHaveTextContent('Tamamlandı'),
      );

      // 3) Push.
      await user.click(screen.getByRole('button', { name: '3. Push adımını onayla' }));
      const pushDialog = await screen.findByRole('dialog', { name: 'Bu dal uzak depoya gönderilsin mi?' });
      await within(pushDialog).findByTestId('git-payload-push');
      await user.click(within(pushDialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
      await waitFor(() =>
        expect(screen.getByTestId('plan-step-state-3')).toHaveTextContent('Tamamlandı'),
      );

      // 4) PR → ci_watch auto refresh completes the plan.
      await user.click(screen.getByRole('button', { name: '4. PR adımını onayla' }));
      const prDialog = await screen.findByRole('dialog', { name: 'Bu PR açılsın mı?' });
      await within(prDialog).findByTestId('git-payload-pr');
      await user.click(within(prDialog).getByRole('button', { name: 'Onayla ve çalıştır' }));
      await waitFor(
        () => expect(screen.getByTestId('plan-step-state-5')).toHaveTextContent('Tamamlandı'),
        { timeout: 5000 },
      );
      await waitFor(() =>
        expect(screen.getByTestId('auto-plan-state')).toHaveTextContent('Tamamlandı'),
      );
    }

    const expected = new Set(STEPS.map((step) => canonical({ method: step.method, params: step.params })));
    const observedRound11 = new Set(
      observed.filter((request) => ROUND11_METHODS.has(request.method)).map((request) => canonical(request)),
    );
    const undeclared = [...observedRound11].filter((shape) => !expected.has(shape));
    const notEmitted = [...expected].filter((shape) => !observedRound11.has(shape));
    expect(undeclared.join('\n'), 'FE sent round-11 request shapes missing from the fixture').toBe('');
    expect(notEmitted.join('\n'), 'fixture declares round-11 shapes the FE flow never emitted').toBe('');
  });
});
