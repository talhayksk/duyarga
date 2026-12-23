/**
 * E-23 — Çalıştırma onayı (her çalıştırmada; UX F4, #11/#12).
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import type { Authorization } from '../../ipc/contract';
import {
  ACTIVE_CHECK_CLASSES,
  ACTIVE_PREPARE_BUDGET_ERROR,
  ACTIVE_PREPARE_CANCEL,
  ACTIVE_PREPARE_CANCELLING,
  ACTIVE_PREPARE_CLASSES_ERROR,
  ACTIVE_PREPARE_CONTEXT_CHANGED,
  ACTIVE_PREPARE_GO_SCOPE,
  ACTIVE_PREPARE_NO_APPROVAL_NOTE,
  ACTIVE_PREPARE_NO_DESTRUCTIVE,
  ACTIVE_PREPARE_OFFLINE,
  ACTIVE_PREPARE_PROTECTED_ERROR,
  ACTIVE_PREPARE_RATE_ERROR,
  ACTIVE_PREPARE_REFLECTION_ERROR,
  ACTIVE_PREPARE_REQUIRED_ERROR,
  ACTIVE_PREPARE_SCOPE_ONLY,
  ACTIVE_PREPARE_SUBMIT,
  ACTIVE_PREPARE_SUBMITTING,
  ACTIVE_PREPARE_TITLE,
  ACTIVE_SCOPE_OWNERSHIP_ERROR,
  activeRateLine,
} from '../../domain/activeTest';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';

async function seedAuthorization(
  mock: ReturnType<typeof createMock>,
  targets = [{ origin: TARGET, path_prefix: '/' }],
): Promise<Authorization> {
  const res = await mock.call({
    id: 'seed-auth',
    method: 'authorization.save',
    params: {
      targets,
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    },
  });
  if ('error' in res) throw new Error(res.error.code);
  return res.result as Authorization;
}

async function renderApproval(withAuthorization = true) {
  const mock = createMock();
  await seedReady(mock);
  const auth = withAuthorization ? await seedAuthorization(mock) : null;
  const view = renderApp(mock, '/security/active/run');
  await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
  if (withAuthorization) {
    await screen.findByRole('button', { name: ACTIVE_PREPARE_SUBMIT });
  } else {
    await screen.findByRole('alert');
  }
  return { mock, auth, ...view };
}

describe('E-23 Çalıştırma onayı', () => {
  it('without a written authorization it explains why a run cannot start and links to E-22', async () => {
    const { mock, user } = await renderApproval(false);
    expect(
      await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE }),
    ).toBeInTheDocument();
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(ACTIVE_PREPARE_REQUIRED_ERROR);
    expect(screen.queryByRole('button', { name: ACTIVE_PREPARE_SUBMIT })).not.toBeInTheDocument();
    await user.click(within(alert).getByRole('button', { name: ACTIVE_PREPARE_GO_SCOPE }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' })).toBeInTheDocument();
    expect(mock.getState().approvals).toEqual([]);
    expect(mock.getState().activeRuns).toEqual([]);
  });

  it('shows targets, the four closed control classes with descriptions, defaults 200/5 and fixed no-destructive lines', async () => {
    const { auth } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    expect(await screen.findByText(TARGET)).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_PREPARE_NO_APPROVAL_NOTE)).toBeInTheDocument();

    const group = screen.getByRole('group', { name: 'Kontrol sınıfları' });
    expect(within(group).getAllByRole('checkbox')).toHaveLength(4);
    for (const info of ACTIVE_CHECK_CLASSES) {
      const checkbox = within(group).getByLabelText(info.label);
      expect(checkbox).toBeInTheDocument();
      expect(within(group).getByText(info.description)).toBeInTheDocument();
      expect(checkbox).toHaveAttribute(
        'aria-describedby',
        expect.stringContaining(`active-class-desc-${info.id}`),
      );
    }
    expect(within(group).getByLabelText('Güvenlik başlıkları ve yapılandırma')).toBeChecked();
    expect(within(group).getByLabelText('TLS temelleri')).not.toBeChecked();
    expect(within(group).getByLabelText('Giriş doğrulama (korumalı yollar)')).not.toBeChecked();
    expect(within(group).getByLabelText('Girdi yansıması (GET parametresi)')).not.toBeChecked();

    const budget = screen.getByLabelText('İstek bütçesi');
    const rate = screen.getByLabelText('Hız sınırı');
    expect(budget).toHaveValue(200);
    expect(rate).toHaveValue(5);
    expect(screen.getByText(/1–1000 arası istek \(varsayılan 200\)/)).toBeInTheDocument();
    expect(screen.getByText(new RegExp(`${activeRateLine(5)}\\.`))).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_PREPARE_NO_DESTRUCTIVE)).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_PREPARE_SCOPE_ONLY)).toBeInTheDocument();
    // Conditional fields only appear for their classes.
    expect(screen.queryByLabelText('Korumalı yollar')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Yol 1')).not.toBeInTheDocument();
    // Targets summary comes from the written authorization.
    expect(auth?.targets).toHaveLength(1);
  });

  it('reveals protected paths and reflection probe rows only when their classes are selected', async () => {
    const { user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    await user.click(screen.getByLabelText('Giriş doğrulama (korumalı yollar)'));
    const paths = await screen.findByLabelText('Korumalı yollar');
    expect(paths).toHaveAttribute('aria-describedby', expect.stringContaining('active-prepare-protected-hint'));
    await user.click(screen.getByLabelText('Girdi yansıması (GET parametresi)'));
    expect(await screen.findByLabelText('Yol 1')).toBeInTheDocument();
    expect(screen.getByLabelText('Parametre adı 1')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Test satırı ekle' }));
    expect(screen.getByLabelText('Yol 2')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Kaldır: test 2' }));
    expect(screen.queryByLabelText('Yol 2')).not.toBeInTheDocument();
    await user.click(screen.getByLabelText('Giriş doğrulama (korumalı yollar)'));
    expect(screen.queryByLabelText('Korumalı yollar')).not.toBeInTheDocument();
    await user.click(screen.getByLabelText('Girdi yansıması (GET parametresi)'));
    expect(screen.queryByLabelText('Yol 1')).not.toBeInTheDocument();
  });

  it('validates classes, budget, rate, protected paths and reflection probes inline with alerts; nothing is prepared', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });

    // Uncheck the default class: no class selected at all.
    await user.click(screen.getByLabelText('Güvenlik başlıkları ve yapılandırma'));
    await user.clear(screen.getByLabelText('İstek bütçesi'));
    await user.type(screen.getByLabelText('İstek bütçesi'), '0');
    await user.clear(screen.getByLabelText('Hız sınırı'));
    await user.type(screen.getByLabelText('Hız sınırı'), '21');
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));

    expect(await screen.findByText(ACTIVE_PREPARE_CLASSES_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.getByText(ACTIVE_PREPARE_BUDGET_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.getByText(ACTIVE_PREPARE_RATE_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.getByLabelText('İstek bütçesi')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('Hız sınırı')).toHaveAttribute('aria-invalid', 'true');

    // Select the two conditional classes without their required inputs.
    await user.click(screen.getByLabelText('Giriş doğrulama (korumalı yollar)'));
    await user.click(screen.getByLabelText('Girdi yansıması (GET parametresi)'));
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
    expect(await screen.findByText(ACTIVE_PREPARE_PROTECTED_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.getByText(ACTIVE_PREPARE_REFLECTION_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.queryByText(ACTIVE_PREPARE_CLASSES_ERROR)).not.toBeInTheDocument();
    expect(mock.getState().approvals).toEqual([]);
    expect(mock.getState().activeRuns).toEqual([]);

    // Fill a path and a probe but leave the parameter empty.
    await user.type(screen.getByLabelText('Korumalı yollar'), '/api/siparisler');
    await user.type(screen.getByLabelText('Yol 1'), '/arama');
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
    expect(screen.queryByText(ACTIVE_PREPARE_PROTECTED_ERROR)).not.toBeInTheDocument();
    expect(screen.getByText(ACTIVE_PREPARE_REFLECTION_ERROR)).toBeInTheDocument();
    expect(mock.getState().approvals).toEqual([]);
  });

  it('approves and starts: run.prepare -> approvals.decide(approve) -> E-24, with double-click protection', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    expect(mock.getState().aiKey).toBeNull();

    const release = mock.hold('run.prepare');
    const submit = screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT });
    await user.click(submit);
    const busy = await screen.findByRole('button', { name: ACTIVE_PREPARE_SUBMITTING });
    expect(busy).toBeDisabled();
    await user.click(busy);
    release();

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Aktif test çalışıyor' }),
    ).toBeInTheDocument();
    const state = mock.getState();
    expect(state.activeRuns).toHaveLength(1);
    expect(state.activeRuns[0]).toMatchObject({
      status: 'running',
      budget_requests: 200,
      rate_limit_per_sec: 5,
      requests_sent: 0,
      check_classes: ['security_headers_config'],
    });
    const activeApprovals = state.approvals.filter((a) => a.status === 'executed');
    expect(activeApprovals).toHaveLength(1);
    // E-24 shows the run targets from the authorization snapshot.
    expect(await screen.findByText(TARGET)).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByTestId('active-requests-line')).toHaveTextContent(
        'Gönderilen istek: 0 / 200',
      ),
    );
  });

  it('submits conditional inputs for protected paths and reflection probes and starts the run', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    await user.click(screen.getByLabelText('Giriş doğrulama (korumalı yollar)'));
    await user.click(screen.getByLabelText('Girdi yansıması (GET parametresi)'));
    await user.type(screen.getByLabelText('Korumalı yollar'), '/api/siparisler\n/api/kullanicilar');
    await user.type(screen.getByLabelText('Yol 1'), '/arama');
    await user.type(screen.getByLabelText('Parametre adı 1'), 'q');
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
    await screen.findByRole('heading', { level: 1, name: 'Aktif test çalışıyor' });
    const run = mock.getState().activeRuns[0]!;
    expect(run.check_classes).toEqual([
      'security_headers_config',
      'auth_required_probe',
      'input_reflection_probe',
    ]);
    // The plan runs protected-path and reflection requests (findings appear after advancing).
    mock.advanceActiveRun();
    await waitFor(() => expect(screen.getByTestId('active-requests-line')).toHaveTextContent('1 / 200'));
  });

  it.each(['OFFLINE', 'ACTIVE_NETWORK'] as const)(
    'maps %s to the fixed "aktif test başlatılamadı" copy and keeps the prepared approval cancellable',
    async (code) => {
      const mock = createMock();
      await seedReady(mock);
      await seedAuthorization(mock);
      mock.failNext('approvals.decide', { code, message: 'network unreachable' });
      const { user } = renderApp(mock, '/security/active/run');
      await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
      await user.click(await screen.findByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
      const alert = await screen.findByRole('alert');
      expect(alert).toHaveTextContent(ACTIVE_PREPARE_OFFLINE);
      expect(alert).not.toHaveTextContent('network unreachable');
      expect(mock.getState().activeRuns).toEqual([]);
      expect(mock.getState().approvals).toHaveLength(1);
      expect(mock.getState().approvals[0]!.status).toBe('pending');
      // [Vazgeç] cancels the pending approval and sends nothing.
      await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_CANCEL }));
      expect(await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' })).toBeInTheDocument();
      expect(mock.getState().approvals[0]!.status).toBe('cancelled');
      expect(mock.getState().activeRuns).toEqual([]);
    },
  );

  it('APPROVAL_CONTEXT_CHANGED shows "Yetki/kapsam değişti; onay ekranı yenilenmeli." and returns to E-22', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    mock.queueActiveContextChange();
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));

    expect(await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' })).toBeInTheDocument();
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(ACTIVE_PREPARE_CONTEXT_CHANGED);
    expect(mock.getState().activeRuns).toEqual([]);
    expect(mock.getState().approvals[0]!.status).toBe('invalidated');
    expect(window.location.hash).toContain('tab=active');
  });

  it('AUTHORIZATION_SCOPE_MISMATCH shows the error with a link back to the scope and no run starts', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    mock.failNext('run.prepare', { code: 'AUTHORIZATION_SCOPE_MISMATCH', message: 'stale scope' });
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Kapsam değişti; yazılı yetki onayı yenilenmeli.');
    expect(alert).not.toHaveTextContent('stale scope');
    expect(mock.getState().activeRuns).toEqual([]);
    await user.click(within(alert).getByRole('button', { name: ACTIVE_PREPARE_GO_SCOPE }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' })).toBeInTheDocument();
    expect(window.location.hash).toContain('tab=active');
  });

  it('maps INVALID_PARAMS details.field to inline field errors', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    mock.failNext('run.prepare', {
      code: 'INVALID_PARAMS',
      message: 'At least one check class must be selected.',
      details: { field: 'check_classes' },
    });
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
    expect(await screen.findByText(ACTIVE_PREPARE_CLASSES_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.queryByText('At least one check class must be selected.')).not.toBeInTheDocument();

    mock.failNext('run.prepare', {
      code: 'INVALID_PARAMS',
      message: 'budget_requests must be between 1 and 1000.',
      details: { field: 'budget_requests' },
    });
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_SUBMIT }));
    expect(await screen.findByText(ACTIVE_PREPARE_BUDGET_ERROR)).toHaveAttribute('role', 'alert');
    expect(screen.queryByText('budget_requests must be between 1 and 1000.')).not.toBeInTheDocument();
    expect(mock.getState().activeRuns).toEqual([]);
  });

  it('Vazgeç without a prepared approval returns to E-22 and sends nothing', async () => {
    const { mock, user } = await renderApproval();
    await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    await user.click(screen.getByRole('button', { name: ACTIVE_PREPARE_CANCEL }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Yazılı yetki kaydı' })).toBeInTheDocument();
    expect(mock.getState().approvals).toEqual([]);
    expect(mock.getState().activeRuns).toEqual([]);
    expect(window.location.hash).toContain('tab=active');
  });
});

describe('E-23 accessibility basics', () => {
  it('focus lands on the screen heading; fields are labelled; can be filled by keyboard', async () => {
    const { user } = await renderApproval();
    const heading = await screen.findByRole('heading', { level: 1, name: ACTIVE_PREPARE_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    // Tab reaches the first control class checkbox and Space toggles it.
    await user.tab();
    const focused = document.activeElement as HTMLElement;
    expect(focused.getAttribute('type')).toBe('checkbox');
    expect(focused.id).toBe('active-class-security_headers_config');
    await user.keyboard(' ');
    expect(focused).not.toBeChecked();
    expect(ACTIVE_SCOPE_OWNERSHIP_ERROR).toContain('beyan');
    expect(ACTIVE_PREPARE_CANCELLING).toContain('İptal');
  });
});
