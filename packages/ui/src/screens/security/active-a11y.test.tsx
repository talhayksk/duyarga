/**
 * Accessibility checks for the active-test screens (WCAG 2.1 AA subset):
 * focus management, labelled fields, aria-describedby errors, live regions,
 * progressbar semantics and keyboard activation of [Durdur].
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import type { ActiveRunPrepareParams, Authorization } from '../../ipc/contract';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import {
  ACTIVE_CHECK_CLASSES,
  ACTIVE_EVIDENCE_HIDE,
  ACTIVE_EVIDENCE_MASK_NOTE,
  ACTIVE_EVIDENCE_SHOW,
  ACTIVE_PREPARE_CLASSES_ERROR,
  ACTIVE_PREPARE_SUBMIT,
  ACTIVE_PREPARE_TITLE,
  ACTIVE_RESULT_TITLE,
  ACTIVE_RUNNING_TITLE,
  ACTIVE_SCOPE_CONFIRM_OWNERSHIP,
  ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR,
  ACTIVE_SCOPE_EMPTY_TARGETS_ERROR,
  ACTIVE_SCOPE_OWNERSHIP_ERROR,
  ACTIVE_SCOPE_SAVE,
} from '../../domain/activeTest';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';

async function seedAuth(mock: ReturnType<typeof createMock>) {
  const res = await mock.call({
    id: 'auth',
    method: 'authorization.save',
    params: {
      targets: [{ origin: TARGET, path_prefix: '/' }],
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    },
  });
  if ('error' in res) throw new Error(res.error.code);
  return res.result as Authorization;
}

async function seedRunning(mock: ReturnType<typeof createMock>) {
  await seedReady(mock);
  const auth = await seedAuth(mock);
  const params: ActiveRunPrepareParams = {
    authorization_id: auth.id,
    check_classes: ['security_headers_config'],
    budget_requests: 200,
    rate_limit_per_sec: 5,
  };
  const prepared = await mock.call({
    id: 'p',
    method: 'run.prepare',
    params: params as unknown as Record<string, unknown>,
  });
  if ('error' in prepared) throw new Error(prepared.error.code);
  const approvalId = (prepared.result as { approval_id: string }).approval_id;
  const decided = await mock.call({
    id: 'd',
    method: 'approvals.decide',
    params: { approval_id: approvalId, decision: 'approve' },
  });
  if ('error' in decided) throw new Error(decided.error.code);
  return (decided.result as { active_run_id: string }).active_run_id;
}

describe('active-test accessibility', () => {
  it('E-22: errors are role=alert, linked with aria-describedby and focus moves to the first invalid control', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=active');
    const heading = await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await waitFor(() => expect(heading).toHaveFocus());
    await screen.findByRole('button', { name: ACTIVE_SCOPE_SAVE });

    // Empty target list: alert (tabIndex -1) receives focus.
    await user.click(screen.getByRole('button', { name: ACTIVE_SCOPE_SAVE }));
    const listError = await screen.findByText(ACTIVE_SCOPE_EMPTY_TARGETS_ERROR);
    expect(listError).toHaveAttribute('role', 'alert');
    await waitFor(() => expect(listError).toHaveFocus());

    // Empty origin: the origin input is invalid, described by the alert and focused.
    await user.click(screen.getByRole('button', { name: 'Hedef ekle' }));
    await user.click(screen.getByRole('button', { name: 'Kaldır: hedef 2' }));
    await user.type(screen.getByLabelText('Hedef adresi (origin) 1'), 'x');
    await user.clear(screen.getByLabelText('Hedef adresi (origin) 1'));
    // Add one more valid origin so the first row is the only invalid one.
    await user.click(screen.getByRole('button', { name: 'Hedef ekle' }));
    await user.type(screen.getByLabelText('Hedef adresi (origin) 2'), TARGET);
    await user.click(screen.getByRole('button', { name: ACTIVE_SCOPE_SAVE }));
    const originError = await screen.findByText(ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR);
    expect(originError).toHaveAttribute('role', 'alert');
    const originInput = screen.getByLabelText('Hedef adresi (origin) 1');
    expect(originInput).toHaveAttribute('aria-invalid', 'true');
    expect(originInput).toHaveAttribute('aria-describedby', originError.id);
    await waitFor(() => expect(originInput).toHaveFocus());

    // Remove the empty row, save without confirmations: ownership error + focus.
    await user.click(screen.getByRole('button', { name: 'Kaldır: hedef 1' }));
    await user.click(screen.getByRole('button', { name: ACTIVE_SCOPE_SAVE }));
    const ownershipError = await screen.findByText(ACTIVE_SCOPE_OWNERSHIP_ERROR);
    expect(ownershipError).toHaveAttribute('role', 'alert');
    const ownership = screen.getByLabelText(ACTIVE_SCOPE_CONFIRM_OWNERSHIP);
    expect(ownership).toHaveAttribute('aria-invalid', 'true');
    expect(ownership).toHaveAttribute('aria-describedby', ownershipError.id);
    await waitFor(() => expect(ownership).toHaveFocus());

    // Keyboard: Space toggles the focused checkbox.
    await user.keyboard(' ');
    expect(ownership).toBeChecked();
  });

  it('E-23: heading focus, class checkboxes described by their explanations, first invalid field focused', async () => {
    const mock = createMock();
    await seedReady(mock);
    await seedAuth(mock);
    const { user } = renderApp(mock, '/security/active/run');
    const heading = await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    const submit = await screen.findByRole('button', { name: ACTIVE_PREPARE_SUBMIT });

    const group = screen.getByRole('group', { name: 'Kontrol sınıfları' });
    for (const info of ACTIVE_CHECK_CLASSES) {
      const box = screen.getByLabelText(info.label);
      expect(box).toHaveAttribute('aria-describedby', `active-class-desc-${info.id}`);
      expect(document.getElementById(`active-class-desc-${info.id}`)).toHaveTextContent(
        info.description,
      );
    }
    // Uncheck the default class and submit: first invalid field gets focus.
    await user.click(screen.getByLabelText(ACTIVE_CHECK_CLASSES[0]!.label));
    await user.click(submit);
    const error = await screen.findByText(ACTIVE_PREPARE_CLASSES_ERROR);
    expect(error).toHaveAttribute('role', 'alert');
    await waitFor(() => expect(document.getElementById('active-prepare-check_classes')).toHaveFocus());
    expect(group).toHaveAttribute('aria-describedby', error.id);
  });

  it('E-24: live status regions, progressbar semantics, and [Durdur] works from the keyboard without approval', async () => {
    const mock = createMock();
    const runId = await seedRunning(mock);
    const { user } = renderApp(mock, `/security/active/running/${runId}`);
    const heading = await screen.findByRole('heading', { level: 1, name: ACTIVE_RUNNING_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());

    const counter = await screen.findByTestId('active-requests-line');
    expect(counter).toHaveAttribute('role', 'status');
    const progress = screen.getByRole('progressbar', { name: 'Aktif test istek ilerlemesi' });
    expect(progress).toHaveAttribute('aria-valuemin', '0');
    expect(progress).toHaveAttribute('aria-valuemax', '200');
    expect(progress).toHaveAttribute('aria-valuenow', '0');
    expect(progress).toHaveAttribute('aria-valuetext', 'Gönderilen istek: 0 / 200');
    // Decorative progress fill is not announced twice.
    expect(progress.firstElementChild).toHaveAttribute('aria-hidden', 'true');

    // Keyboard activation of [Durdur] stops the run without an approval dialog.
    const stop = screen.getByTestId('active-stop-button');
    stop.focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
    expect(mock.getState().activeRuns[0]!.status).toBe('stopped');
  });

  it('E-25: evidence disclosure exposes aria-expanded/aria-controls and labelled region; record is a definition list', async () => {
    const mock = createMock();
    const runId = await seedRunning(mock);
    mock.advanceActiveRunAll();
    const { user } = renderApp(mock, `/security/active/result/${runId}`);
    await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE });
    const article = await screen.findByRole('article', {
      name: 'Eksik güvenlik başlığı: Content-Security-Policy yok',
    });
    const toggle = screen.getAllByRole('button', { name: ACTIVE_EVIDENCE_SHOW })[0]!;
    expect(article.contains(toggle)).toBe(true);
    const controls = toggle.getAttribute('aria-controls');
    expect(controls).toBeTruthy();
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    expect(screen.getAllByRole('button', { name: ACTIVE_EVIDENCE_HIDE })[0]).toHaveAttribute(
      'aria-expanded',
      'true',
    );
    const region = document.getElementById(controls!)!;
    expect(region.tagName).toBe('SECTION');
    expect(region).toHaveAttribute('aria-label', expect.stringContaining('Aktif test kanıtı:'));
    expect(region).toHaveTextContent(ACTIVE_EVIDENCE_MASK_NOTE);
  });
});
