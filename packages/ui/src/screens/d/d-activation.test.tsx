/**
 * E-42 / E-43 - activation information, two consents, platform guide and the
 * activation approval path (cancel / approve / D_ALREADY_ENABLED).
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { DActivation } from './DActivation';
import {
  D_ACTIVATION_BLOCKS,
  D_ACTIVATION_CONSENTS_HEADING,
  D_ACTIVATION_GRANT_ERROR_TITLE,
  D_ACTIVATION_HEADING,
  D_ACTIVATION_READ,
  D_ACTIVATION_REQUIRED_NOTE,
  D_ACTIVATION_SUBMIT,
  D_ACTIVATION_TEXT_ID,
  D_ACTIVATION_TEXT_SHA256,
  D_ACTIVATION_TEXT_VERSION,
  D_ALREADY_ENABLED_BODY,
  D_ALREADY_ENABLED_TITLE,
  D_APPROVAL_CANCELLED_NOTICE,
  D_APPROVAL_STATEMENTS,
  D_APPROVAL_SUBMIT,
  D_APPROVAL_TITLE,
  D_CONSENT_DEVICE,
  D_CONSENT_SERVICE,
  D_INSTITUTION_TEXT_ID,
  D_INSTITUTION_TEXT_SHA256,
  D_INSTITUTION_TEXT_VERSION,
  D_PLATFORM_GUIDE_TITLE,
  D_PLATFORM_GUIDES,
  D_REFRESH_STATUS,
} from './dCopy';
import { createDFake, makeEnabledStatus, renderD } from './dTestKit';

function renderActivation(
  fake: ReturnType<typeof createDFake>,
  overrides: Partial<Parameters<typeof DActivation>[0]> = {},
) {
  const onStartDeciding = vi.fn();
  const onDecided = vi.fn();
  const onCancel = vi.fn();
  const onRefresh = vi.fn();
  const view = renderD(
    <DActivation
      transport={fake.transport}
      platform="windows"
      onStartDeciding={onStartDeciding}
      onDecided={onDecided}
      onCancel={onCancel}
      onRefresh={onRefresh}
      {...overrides}
    />,
  );
  return { ...view, onStartDeciding, onDecided, onCancel, onRefresh };
}

async function reachConsents(user: ReturnType<typeof renderD>['user']): Promise<void> {
  await user.click(screen.getByRole('button', { name: D_ACTIVATION_READ }));
  await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING });
}

describe('E-42 activation information', () => {
  it('shows the six written blocks and stays inactive until "Okudum, devam et"', async () => {
    const fake = createDFake();
    const { user, onCancel } = renderActivation(fake);
    expect(
      screen.getByRole('heading', { level: 2, name: D_ACTIVATION_HEADING }),
    ).toBeInTheDocument();
    expect(D_ACTIVATION_BLOCKS).toHaveLength(6);
    for (const block of D_ACTIVATION_BLOCKS) {
      expect(screen.getByRole('heading', { level: 3, name: block.title })).toBeInTheDocument();
      expect(screen.getByText(block.body)).toBeInTheDocument();
    }
    // No calls happen while reading.
    expect(fake.calls).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(onCancel).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: D_ACTIVATION_READ }));
    expect(
      await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING }),
    ).toBeInTheDocument();
  });
});

describe('E-43 consents and platform guide', () => {
  it('keeps [Etkinleştir] disabled with a visible reason until both checkboxes are ticked', async () => {
    const fake = createDFake();
    const { user } = renderActivation(fake);
    await reachConsents(user);

    const guide = D_PLATFORM_GUIDES.windows;
    expect(
      screen.getByRole('heading', {
        level: 3,
        name: `${D_PLATFORM_GUIDE_TITLE} - ${guide.name}`,
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(guide.permission)).toBeInTheDocument();
    expect(screen.getByText(guide.reason)).toBeInTheDocument();

    const device = screen.getByLabelText(D_CONSENT_DEVICE);
    const service = screen.getByLabelText(D_CONSENT_SERVICE);
    expect(device).not.toBeChecked();
    expect(service).not.toBeChecked();

    const submit = screen.getByRole('button', { name: D_ACTIVATION_SUBMIT });
    expect(submit).toBeDisabled();
    expect(submit).toHaveAccessibleDescription(D_ACTIVATION_REQUIRED_NOTE);

    await user.click(device);
    expect(submit).toBeDisabled();
    await user.click(service);
    expect(submit).toBeEnabled();
    expect(screen.queryByText(D_ACTIVATION_REQUIRED_NOTE)).not.toBeInTheDocument();
    expect(fake.calls).toHaveLength(0);
  });

  it('uses the platform-specific guide block (macOS / Linux)', async () => {
    for (const platform of ['macos', 'linux'] as const) {
      const fake = createDFake();
      const { unmount } = renderActivation(fake, {
        platform,
        initialStage: 'consents',
      });
      const guide = D_PLATFORM_GUIDES[platform];
      expect(screen.getByText(guide.reason)).toBeInTheDocument();
      expect(screen.getByText(guide.permission)).toBeInTheDocument();
      unmount();
    }
  });

  it('records both consents (text id/version/sha256) and prepares the activation approval', async () => {
    const fake = createDFake();
    const { user } = renderActivation(fake);
    await reachConsents(user);
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));

    expect(await screen.findByRole('heading', { level: 2, name: D_APPROVAL_TITLE })).toBeInTheDocument();

    const grants = fake.callsOf('consents.grant');
    expect(grants).toHaveLength(2);
    expect(grants[0]).toMatchObject({
      kind: 'd_institution_statement',
      text_id: D_INSTITUTION_TEXT_ID,
      text_version: D_INSTITUTION_TEXT_VERSION,
      text_sha256: D_INSTITUTION_TEXT_SHA256,
      subject_label: 'yerel kullanıcı',
    });
    expect(grants[1]).toMatchObject({
      kind: 'd_activation',
      text_id: D_ACTIVATION_TEXT_ID,
      text_version: D_ACTIVATION_TEXT_VERSION,
      text_sha256: D_ACTIVATION_TEXT_SHA256,
    });

    expect(fake.state.consents).toHaveLength(2);
    const prepares = fake.callsOf('d.prepareActivate');
    expect(prepares).toHaveLength(1);
    expect(prepares[0]!.consent_ids).toEqual([
      fake.state.consents[1]!.id,
      fake.state.consents[0]!.id,
    ]);

    // Approval frame: fixed statements, no hidden action, no request sent yet.
    for (const statement of D_APPROVAL_STATEMENTS) {
      expect(screen.getByText(statement)).toBeInTheDocument();
    }
    expect(fake.callsOf('approvals.decide')).toHaveLength(0);
    const approval = [...fake.state.approvals.values()][0]!;
    expect(approval.kind).toBe('d_activate');
    expect(approval.status).toBe('pending');
  });

  it('[Vazgeç] in the approval dialog cancels the prepared approval and returns to E-43', async () => {
    const fake = createDFake();
    const { user } = renderActivation(fake);
    await reachConsents(user);
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    await screen.findByRole('heading', { level: 2, name: D_APPROVAL_TITLE });

    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));

    await waitFor(() => {
      expect(screen.queryByRole('heading', { level: 2, name: D_APPROVAL_TITLE })).not.toBeInTheDocument();
    });
    expect(
      await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING }),
    ).toBeInTheDocument();
    expect(screen.getByText(D_APPROVAL_CANCELLED_NOTICE)).toBeInTheDocument();
    expect(fake.callsOf('approvals.cancel')).toHaveLength(1);
    expect(fake.callsOf('approvals.decide')).toHaveLength(0);
    const approval = [...fake.state.approvals.values()][0]!;
    expect(approval.status).toBe('cancelled');
  });

  it('[Onayla ve etkinleştir] starts deciding before the decide call and reports the result', async () => {
    const fake = createDFake();
    const order: string[] = [];
    const onStartDeciding = vi.fn(() => {
      order.push('start');
      // The decide call must not have been sent yet.
      expect(fake.callsOf('approvals.decide')).toHaveLength(0);
    });
    let decidedOutcome: unknown;
    const onDecided = vi.fn((outcome: unknown) => {
      decidedOutcome = outcome;
      order.push('decided');
    });
    const { user } = renderActivation(fake, { onStartDeciding, onDecided });
    await reachConsents(user);
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    await screen.findByRole('heading', { level: 2, name: D_APPROVAL_TITLE });

    await user.click(screen.getByRole('button', { name: D_APPROVAL_SUBMIT }));

    await waitFor(() => expect(onDecided).toHaveBeenCalledTimes(1));
    expect(onStartDeciding).toHaveBeenCalledTimes(1);
    expect(order).toEqual(['start', 'decided']);
    const decideCalls = fake.callsOf('approvals.decide');
    expect(decideCalls).toHaveLength(1);
    expect(decideCalls[0]).toMatchObject({ decision: 'approve' });
    const outcome = decidedOutcome as {
      decided?: { d_status?: { state: string } };
      error?: unknown;
    };
    expect(outcome.error).toBeUndefined();
    expect(outcome.decided?.d_status?.state).toBe('enabled');
  });

  it('D_ALREADY_ENABLED from prepareActivate shows an honest state card with [Durumu yenile]', async () => {
    const fake = createDFake({ status: makeEnabledStatus() });
    const { user, onRefresh, onCancel } = renderActivation(fake, {
      initialStage: 'consents',
    });
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(D_ALREADY_ENABLED_TITLE);
    expect(alert).toHaveTextContent(D_ALREADY_ENABLED_BODY);
    await user.click(screen.getByRole('button', { name: D_REFRESH_STATUS }));
    expect(onRefresh).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('shows a grant failure without sending prepareActivate', async () => {
    const fake = createDFake();
    fake.failNext('consents.grant', { code: 'DB_WRITE_FAILED', message: 'disk' });
    const { user } = renderActivation(fake, { initialStage: 'consents' });
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(D_ACTIVATION_GRANT_ERROR_TITLE);
    expect(alert).toHaveTextContent('Kayıt yazılamadı');
    expect(fake.callsOf('d.prepareActivate')).toHaveLength(0);
    // The submit button is usable again for a retry.
    expect(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT })).toBeEnabled();
  });

  it('cancel while the approval is pending cancels the approval on unmount', async () => {
    const fake = createDFake();
    const { user, unmount } = renderActivation(fake);
    await reachConsents(user);
    await user.click(screen.getByLabelText(D_CONSENT_DEVICE));
    await user.click(screen.getByLabelText(D_CONSENT_SERVICE));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    await screen.findByRole('heading', { level: 2, name: D_APPROVAL_TITLE });
    unmount();
    await waitFor(() => {
      const approval = [...fake.state.approvals.values()][0]!;
      expect(approval.status).toBe('cancelled');
    });
    expect(fake.callsOf('approvals.decide')).toHaveLength(0);
  });
});
