/**
 * E-44 - install progress (DInstallProgress) and the failure paths driven by
 * the DScreen (evt.d.install_progress buffered before approvals.decide
 * resolves, D_ELEVATION_DENIED / D_PERMISSION_REQUIRED / D_INSTALL_FAILED /
 * UNSUPPORTED_KERNEL guides).
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, within } from '@testing-library/react';
import {
  DInstallProgress,
  emptyInstallSteps,
  type InstallStepMap,
} from './DInstallProgress';
import { DScreen } from './DScreen';
import { createDFake, makeStatus, renderD } from './dTestKit';
import {
  D_ACTIVATION_CONSENTS_HEADING,
  D_ACTIVATION_READ,
  D_ACTIVATION_SUBMIT,
  D_APPROVAL_SUBMIT,
  D_DISABLED_LAST_ERROR_TITLE,
  D_DISABLED_OPEN_ACTIVATION,
  D_INSTALL_ELEVATION_LINE,
  D_INSTALL_FAILURE_TITLE,
  D_INSTALL_GUIDE_ELEVATION,
  D_INSTALL_GUIDE_INSTALL_FAILED,
  D_INSTALL_GUIDE_LINUX,
  D_INSTALL_GUIDE_MACOS,
  D_INSTALL_HEADING,
  D_INSTALL_RETRY,
  D_INSTALL_RUNNING_LINE,
  D_INSTALL_STEP_LABELS,
} from './dCopy';

function stepMap(overrides: Partial<InstallStepMap>): InstallStepMap {
  return { ...emptyInstallSteps(), ...overrides };
}

describe('E-44 DInstallProgress', () => {
  it('shows the four steps in order with pending status and the UAC wait line', () => {
    renderD(
      <DInstallProgress
        platform="windows"
        steps={emptyInstallSteps()}
        busy
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );

    expect(screen.getByRole('heading', { level: 2, name: D_INSTALL_HEADING })).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(D_INSTALL_ELEVATION_LINE);

    const list = screen.getByRole('list', { name: 'Kurulum adımları' });
    const items = within(list).getAllByRole('listitem');
    expect(items).toHaveLength(4);
    expect(items.map((item) => item.getAttribute('data-step'))).toEqual([
      'elevation',
      'register',
      'start',
      'verify',
    ]);
    for (const item of items) {
      expect(item).toHaveAttribute('data-status', 'pending');
      expect(item).toHaveTextContent('Bekleniyor');
    }
    expect(items[0]).toHaveTextContent(D_INSTALL_STEP_LABELS.elevation);
    expect(items[3]).toHaveTextContent(D_INSTALL_STEP_LABELS.verify);
  });

  it('marks completed steps with text labels (elevation "Verildi", others "Tamamlandı")', () => {
    renderD(
      <DInstallProgress
        platform="windows"
        steps={stepMap({
          elevation: { status: 'ok' },
          register: { status: 'ok' },
        })}
        busy
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );
    const items = within(screen.getByRole('list', { name: 'Kurulum adımları' })).getAllByRole(
      'listitem',
    );
    expect(items[0]).toHaveAttribute('data-status', 'ok');
    expect(items[0]).toHaveTextContent('Verildi');
    expect(items[1]).toHaveTextContent('Tamamlandı');
    expect(items[2]).toHaveAttribute('data-status', 'pending');
    // Elevation is no longer pending: the generic running line replaces the UAC line.
    expect(screen.getByRole('status')).toHaveTextContent(D_INSTALL_RUNNING_LINE);
  });

  it('D_ELEVATION_DENIED: message, admin-rights guide and retry/cancel buttons; error receives focus', () => {
    renderD(
      <DInstallProgress
        platform="windows"
        steps={stepMap({ elevation: { status: 'denied', errorCode: 'D_ELEVATION_DENIED' } })}
        busy={false}
        errorCode="D_ELEVATION_DENIED"
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );
    expect(
      screen.getByRole('heading', { level: 2, name: D_INSTALL_FAILURE_TITLE }),
    ).toBeInTheDocument();
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('Yönetici izni vermediniz; servis kurulmadı, izleme kapalı.');
    expect(alert).toHaveTextContent(D_INSTALL_GUIDE_ELEVATION);
    expect(alert).toHaveFocus();
    expect(screen.getByRole('button', { name: D_INSTALL_RETRY })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
  });

  it('D_PERMISSION_REQUIRED: macOS system extension guide; retry calls onRetry', async () => {
    const onRetry = vi.fn();
    const onCancel = vi.fn();
    const { user } = renderD(
      <DInstallProgress
        platform="macos"
        steps={stepMap({
          elevation: { status: 'ok' },
          register: { status: 'denied', errorCode: 'D_PERMISSION_REQUIRED' },
        })}
        busy={false}
        errorCode="D_PERMISSION_REQUIRED"
        onRetry={onRetry}
        onCancel={onCancel}
      />,
    );
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('Gerekli izin verilmedi (Sistem Uzantısı)');
    expect(alert).toHaveTextContent(D_INSTALL_GUIDE_MACOS);
    await user.click(screen.getByRole('button', { name: D_INSTALL_RETRY }));
    expect(onRetry).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('D_INSTALL_FAILED: service install failure message and guide', () => {
    renderD(
      <DInstallProgress
        platform="windows"
        steps={stepMap({
          elevation: { status: 'ok' },
          register: { status: 'ok' },
          start: { status: 'failed', errorCode: 'D_INSTALL_FAILED' },
        })}
        busy={false}
        errorCode="D_INSTALL_FAILED"
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('Etkinleştirme tamamlanamadı: servis kurulamadı veya başlatılamadı.');
    expect(alert).toHaveTextContent(D_INSTALL_GUIDE_INSTALL_FAILED);
  });

  it('UNSUPPORTED_KERNEL: Linux kernel/BTF guide and no retry button (permanent)', () => {
    renderD(
      <DInstallProgress
        platform="linux"
        steps={stepMap({
          elevation: { status: 'ok' },
          register: { status: 'failed', errorCode: 'UNSUPPORTED_KERNEL' },
        })}
        busy={false}
        errorCode="UNSUPPORTED_KERNEL"
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('çekirdek 5.8 veya üzeri ve BTF');
    expect(alert).toHaveTextContent(D_INSTALL_GUIDE_LINUX);
    expect(screen.queryByRole('button', { name: D_INSTALL_RETRY })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
  });

  it('derives a failed step even when only the step map reports an error', () => {
    renderD(
      <DInstallProgress
        platform="windows"
        steps={stepMap({ elevation: { status: 'denied' } })}
        busy={false}
        onRetry={() => undefined}
        onCancel={() => undefined}
      />,
    );
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Yönetici izni vermediniz; servis kurulmadı, izleme kapalı.',
    );
  });
});

describe('E-44 DScreen install integration', () => {
  async function startActivation(
    user: ReturnType<typeof renderD>['user'],
  ): Promise<void> {
    await user.click(screen.getByRole('button', { name: D_DISABLED_OPEN_ACTIVATION }));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_READ }));
    await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING });
    await user.click(
      screen.getByLabelText('Bu cihaz kuruma aittir ve çalışanlar bilgilendirilmiştir.'),
    );
    await user.click(
      screen.getByLabelText(
        'Bilgilendirmeyi okudum; arka plan servisinin çalışmasını ve olay kaydını onaylıyorum.',
      ),
    );
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    await screen.findByRole('button', { name: D_APPROVAL_SUBMIT });
    await user.click(screen.getByRole('button', { name: D_APPROVAL_SUBMIT }));
  }

  it('buffers evt.d.install_progress during approvals.decide and shows the failed install (denied)', async () => {
    const fake = createDFake({
      status: makeStatus({ state: 'disabled', platform: 'windows' }),
      installOutcome: 'elevation_denied',
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('heading', { level: 1, name: 'İzleme' });
    await startActivation(user);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Yönetici izni vermediniz; servis kurulmadı, izleme kapalı.');
    expect(alert).toHaveTextContent(D_INSTALL_GUIDE_ELEVATION);
    const items = within(screen.getByRole('list', { name: 'Kurulum adımları' })).getAllByRole(
      'listitem',
    );
    expect(items[0]).toHaveAttribute('data-status', 'denied');
    expect(items[0]).toHaveTextContent('Reddedildi');

    // Retry restarts at the consent stage (the information was already read).
    await user.click(screen.getByRole('button', { name: D_INSTALL_RETRY }));
    expect(
      await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING }),
    ).toBeInTheDocument();

    // Cancel returns to E-41; the status refetch shows the recorded last error.
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(await screen.findByText(D_DISABLED_LAST_ERROR_TITLE)).toBeInTheDocument();

    // A fresh attempt with outcome ok lands on E-45 (enabled).
    fake.state.installOutcome = 'ok';
    await user.click(screen.getByRole('button', { name: D_DISABLED_OPEN_ACTIVATION }));
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_READ }));
    await screen.findByRole('heading', { level: 2, name: D_ACTIVATION_CONSENTS_HEADING });
    await user.click(
      screen.getByLabelText('Bu cihaz kuruma aittir ve çalışanlar bilgilendirilmiştir.'),
    );
    await user.click(
      screen.getByLabelText(
        'Bilgilendirmeyi okudum; arka plan servisinin çalışmasını ve olay kaydını onaylıyorum.',
      ),
    );
    await user.click(screen.getByRole('button', { name: D_ACTIVATION_SUBMIT }));
    await user.click(await screen.findByRole('button', { name: D_APPROVAL_SUBMIT }));
    expect(await screen.findByText('İzleme etkin')).toBeInTheDocument();
  });

  it('shows the perm/install failure from the decide result (d_status.last_error_code)', async () => {
    const fake = createDFake({
      status: makeStatus({ state: 'disabled', platform: 'macos' }),
      installOutcome: 'permission_required',
    });
    const { user } = renderD(<DScreen transport={fake.transport} />);
    await screen.findByRole('heading', { level: 1, name: 'İzleme' });
    await startActivation(user);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Gerekli izin verilmedi (Sistem Uzantısı)');
    expect(alert).toHaveTextContent(D_INSTALL_GUIDE_MACOS);

    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(
      await screen.findByText(D_DISABLED_LAST_ERROR_TITLE),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: D_DISABLED_OPEN_ACTIVATION }),
    ).toBeInTheDocument();
  });
});
