/**
 * P3 — E-10 application update banner/approval and E-11 uninstall data choice
 * (tickets #29/#32). Drives the real UI against MockTransport: Panel banner,
 * approval step (nothing installed before approval), progress, errors,
 * `evt.appUpdate`, Settings → Gizlilik version/channel/manual check and the
 * uninstall data decision.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady } from '../../test/renderApp';
import type { EventListener, IpcRequest, Transport } from '../../ipc/contract';
import {
  UNINSTALL_DATA_QUESTION,
  UNINSTALL_DELETE_LABEL,
  UNINSTALL_DELETE_WARNING,
  UNINSTALL_INFO,
  UNINSTALL_KEEP_LABEL,
  UPDATE_CONFIRM_NOTE,
  UPDATE_D_NOTE,
} from '../../domain/appUpdate';
import { APP_UPDATE_AVAILABLE_VERSION } from '../../ipc/mock/fixtures';

class Recorder implements Transport {
  readonly calls: Array<{ method: string; params: Record<string, unknown> }> = [];
  constructor(private readonly inner: Transport) {}
  call(request: IpcRequest): Promise<unknown> {
    this.calls.push({
      method: request.method,
      params: JSON.parse(JSON.stringify(request.params)) as Record<string, unknown>,
    });
    return this.inner.call(request);
  }
  subscribe(listener: EventListener): () => void {
    return this.inner.subscribe(listener);
  }
  callsOf(method: string): Array<Record<string, unknown>> {
    return this.calls.filter((call) => call.method === method).map((call) => call.params);
  }
}

async function openPanel(options: Parameters<typeof createMock>[0] = {}) {
  const mock = createMock(options);
  await seedReady(mock, { completedScan: true });
  const recorder = new Recorder(mock);
  const view = renderApp(recorder, '/');
  await screen.findByRole('heading', { level: 1, name: 'Panel' });
  return { mock, recorder, ...view };
}

describe('E-10 UI — Panel update banner and approval (#32)', () => {
  it('available: banner shows the version/channel, [İndir ve kur] only prepares a token, approval installs', async () => {
    const { mock, recorder, user } = await openPanel({ appUpdate: 'available' });

    const banner = await screen.findByTestId('update-banner');
    expect(banner).toHaveAttribute('role', 'status');
    expect(banner).toHaveTextContent(
      `Duyarga ${APP_UPDATE_AVAILABLE_VERSION} hazır (kararlı kanal). Şu anki sürüm: 0.1.0.`,
    );
    expect(within(banner).getByRole('button', { name: 'İndir ve kur' })).toBeInTheDocument();
    expect(within(banner).getByRole('button', { name: 'Daha sonra' })).toBeInTheDocument();
    expect(recorder.callsOf('appUpdate.check')).toEqual([{}]);
    expect(recorder.callsOf('appUpdate.prepareInstall')).toEqual([]);
    expect(recorder.callsOf('appUpdate.install')).toEqual([]);

    // [İndir ve kur] -> prepareInstall({version}) -> approval step; nothing is installed yet.
    await user.click(within(banner).getByRole('button', { name: 'İndir ve kur' }));
    const dialog = await screen.findByRole('dialog', { name: 'Güncelleme kurulsun mu?' });
    expect(recorder.callsOf('appUpdate.prepareInstall')).toEqual([
      { version: APP_UPDATE_AVAILABLE_VERSION },
    ]);
    expect(recorder.callsOf('appUpdate.install')).toEqual([]);
    expect(dialog).toHaveTextContent(`Duyarga ${APP_UPDATE_AVAILABLE_VERSION}`);
    expect(dialog).toHaveTextContent('kararlı kanal');
    expect(dialog).toHaveTextContent(UPDATE_CONFIRM_NOTE);
    expect(mock.getState().appUpdate.pendingInstall).toBe(true);

    // [Vazgeç] closes the approval without calling install; the banner stays available.
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Güncelleme kurulsun mu?' })).not.toBeInTheDocument(),
    );
    expect(recorder.callsOf('appUpdate.install')).toEqual([]);
    expect(mock.getState().appUpdate.pendingInstall).toBe(true);
    expect(await screen.findByTestId('update-banner')).toBeInTheDocument();

    // Confirm: install({confirm_token}) with the prepared single-use token -> installing.
    await user.click(screen.getByRole('button', { name: 'İndir ve kur' }));
    const secondDialog = await screen.findByRole('dialog', { name: 'Güncelleme kurulsun mu?' });
    await user.click(within(secondDialog).getByRole('button', { name: 'Onayla ve kur' }));
    const installCalls = recorder.callsOf('appUpdate.install');
    expect(installCalls).toHaveLength(1);
    expect((installCalls[0] as { confirm_token: string }).confirm_token).toMatch(/^[0-9a-f]{64}$/);
    const progress = await screen.findByTestId('update-progress');
    expect(progress).toHaveAttribute('role', 'status');
    expect(progress).toHaveTextContent('Kuruluyor… Uygulama yeniden başlatılacak.');
    expect(mock.getState().appUpdate.state).toBe('installing');
    expect(mock.getState().appUpdate.pendingInstall).toBe(false);
    expect(screen.queryByTestId('update-banner')).not.toBeInTheDocument();
  });

  it('D enabled: the banner and the approval step state that monitoring stops during the update', async () => {
    const { user } = await openPanel({
      appUpdate: 'available',
      d: {
        status: { state: 'enabled', service_installed: true, service_running: true },
      },
    });
    const banner = await screen.findByTestId('update-banner');
    expect(banner).toHaveTextContent(UPDATE_D_NOTE);
    await user.click(within(banner).getByRole('button', { name: 'İndir ve kur' }));
    const dialog = await screen.findByRole('dialog', { name: 'Güncelleme kurulsun mu?' });
    expect(dialog).toHaveTextContent(UPDATE_D_NOTE);
  });

  it('signature failure: explicit error copy, current version keeps running, [Yeniden denetle] recovers', async () => {
    const { mock, user } = await openPanel({ appUpdate: 'signature_error' });
    const banner = await screen.findByTestId('update-banner');
    await user.click(within(banner).getByRole('button', { name: 'İndir ve kur' }));
    const dialog = await screen.findByRole('dialog', { name: 'Güncelleme kurulsun mu?' });
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve kur' }));

    const alert = await screen.findByTestId('update-error');
    expect(alert).toHaveAttribute('role', 'alert');
    expect(alert).toHaveTextContent(
      'Güncelleme paketi doğrulanamadı (imza); kabul edilmedi. Mevcut sürüm (0.1.0) çalışmaya devam ediyor.',
    );
    expect(mock.getState().appUpdate.state).toBe('failed');
    expect(screen.queryByTestId('update-banner')).not.toBeInTheDocument();

    await user.click(within(alert).getByRole('button', { name: 'Yeniden denetle' }));
    expect(await screen.findByTestId('update-banner')).toBeInTheDocument();
    expect(mock.getState().appUpdate.state).toBe('idle');
  });

  it('network failure during install shows the UX G3 download copy', async () => {
    const { user } = await openPanel({ appUpdate: 'network_error' });
    const banner = await screen.findByTestId('update-banner');
    await user.click(within(banner).getByRole('button', { name: 'İndir ve kur' }));
    const dialog = await screen.findByRole('dialog', { name: 'Güncelleme kurulsun mu?' });
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve kur' }));
    const alert = await screen.findByTestId('update-error');
    expect(alert).toHaveTextContent(
      'Güncelleme indirilemedi (bağlantı kesildi). Mevcut sürüm (0.1.0) çalışmaya devam ediyor.',
    );
  });

  it('offline / up_to_date checks stay silent on the Panel (no banner, no error)', async () => {
    for (const scenario of ['offline', 'up_to_date'] as const) {
      const mock = createMock({ appUpdate: scenario });
      await seedReady(mock, { completedScan: true });
      const recorder = new Recorder(mock);
      const view = renderApp(recorder, '/');
      await screen.findByRole('heading', { level: 1, name: 'Panel' });
      await waitFor(() => expect(recorder.callsOf('appUpdate.check')).toHaveLength(1));
      expect(screen.queryByTestId('update-banner')).not.toBeInTheDocument();
      expect(screen.queryByTestId('update-error')).not.toBeInTheDocument();
      expect(screen.queryByTestId('update-progress')).not.toBeInTheDocument();
      view.unmount();
    }
  });

  it('[Daha sonra] dismisses the banner until a new check finds the version again', async () => {
    const { recorder, user } = await openPanel({ appUpdate: 'available' });
    const banner = await screen.findByTestId('update-banner');
    await user.click(within(banner).getByRole('button', { name: 'Daha sonra' }));
    expect(screen.queryByTestId('update-banner')).not.toBeInTheDocument();
    expect(recorder.callsOf('appUpdate.prepareInstall')).toEqual([]);
    expect(recorder.callsOf('appUpdate.install')).toEqual([]);
  });

  it('first run without a completed scan issues no automatic update request (minimal request set)', async () => {
    const mock = createMock({ appUpdate: 'available' });
    await seedReady(mock);
    const recorder = new Recorder(mock);
    renderApp(recorder, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    await waitFor(() => expect(recorder.callsOf('settings.get')).toHaveLength(1));
    expect(recorder.callsOf('appUpdate.check')).toEqual([]);
    expect(screen.queryByTestId('update-banner')).not.toBeInTheDocument();
  });
});

describe('P3 Settings → Gizlilik: version, channel, manual check (E-10)', () => {
  it('shows version/channel and "Henüz denetlenmedi." without any automatic request; [Güncellemeyi denetle] runs the check', async () => {
    const mock = createMock();
    await seedReady(mock);
    const recorder = new Recorder(mock);
    const { user } = renderApp(recorder, '/settings/privacy');

    expect(await screen.findByRole('heading', { level: 2, name: 'Uygulama güncellemeleri' })).toBeInTheDocument();
    expect(screen.getByTestId('app-update-version')).toHaveTextContent('Sürüm 0.1.0 • kanal: kararlı');
    expect(screen.getByTestId('app-update-status')).toHaveTextContent('Henüz denetlenmedi.');
    expect(recorder.callsOf('appUpdate.check')).toEqual([]);
    expect(
      screen.getByText('Güncellemeler kullanıcı onayı olmadan indirilmez veya kurulmaz.'),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Güncellemeyi denetle' }));
    await waitFor(() =>
      expect(screen.getByTestId('app-update-status')).toHaveTextContent(
        /^Duyarga güncel \(0\.1\.0, kararlı kanal\)\. Son denetim: \d{2}\.\d{2}\.\d{4} \d{2}:\d{2}\.$/,
      ),
    );
    expect(recorder.callsOf('appUpdate.check')).toHaveLength(1);
  });

  it('offline check shows "Güncelleme denetlenemedi: çevrimdışısınız."', async () => {
    const mock = createMock({ appUpdate: 'offline' });
    await seedReady(mock);
    const { user } = renderApp(mock, '/settings/privacy');
    await screen.findByRole('heading', { level: 2, name: 'Uygulama güncellemeleri' });
    await user.click(screen.getByRole('button', { name: 'Güncellemeyi denetle' }));
    await waitFor(() =>
      expect(screen.getByTestId('app-update-status')).toHaveTextContent(
        'Güncelleme denetlenemedi: çevrimdışısınız.',
      ),
    );
  });

  it('manual available update offers [İndir ve kur] and approves through the shared dialog', async () => {
    const mock = createMock({ appUpdate: 'available' });
    await seedReady(mock);
    const recorder = new Recorder(mock);
    const { user } = renderApp(recorder, '/settings/privacy');
    await screen.findByRole('heading', { level: 2, name: 'Uygulama güncellemeleri' });
    await user.click(screen.getByRole('button', { name: 'Güncellemeyi denetle' }));
    await waitFor(() =>
      expect(screen.getByTestId('app-update-status')).toHaveTextContent(
        `Duyarga ${APP_UPDATE_AVAILABLE_VERSION} hazır (kararlı kanal). Şu anki sürüm: 0.1.0.`,
      ),
    );
    const banner = await screen.findByTestId('update-banner');
    expect(within(banner).queryByRole('button', { name: 'Daha sonra' })).not.toBeInTheDocument();
    await user.click(within(banner).getByRole('button', { name: 'İndir ve kur' }));
    const dialog = await screen.findByRole('dialog', { name: 'Güncelleme kurulsun mu?' });
    await user.click(within(dialog).getByRole('button', { name: 'Onayla ve kur' }));
    expect(await screen.findByTestId('update-progress')).toHaveTextContent(
      'Kuruluyor… Uygulama yeniden başlatılacak.',
    );
    expect(recorder.callsOf('appUpdate.install')).toHaveLength(1);
  });

  it('keeps the E-06 consent / telemetry / notice content next to the new cards', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/settings/privacy');
    expect(await screen.findByRole('heading', { level: 2, name: 'Onay kaydı' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'Telemetri' })).toBeInTheDocument();
    expect(screen.getByText('Kullanım verisi/telemetri: Kapalı (varsayılan)')).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { level: 2, name: 'Verileriniz cihazınızda kalır' }),
    ).toBeInTheDocument();
  });
});

describe('E-11 uninstall data choice in Settings → Gizlilik', () => {
  it('defaults to "Sakla", warns on "Sil" and explains the uninstaller choice after [Kaldır]', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/settings/privacy');

    expect(await screen.findByRole('heading', { level: 2, name: 'Kaldırma' })).toBeInTheDocument();
    expect(screen.getByText(UNINSTALL_INFO)).toBeInTheDocument();
    const group = screen.getByRole('group', { name: UNINSTALL_DATA_QUESTION });
    const keep = within(group).getByLabelText(UNINSTALL_KEEP_LABEL);
    const remove = within(group).getByLabelText(UNINSTALL_DELETE_LABEL);
    expect(keep).toBeChecked();
    expect(remove).not.toBeChecked();
    expect(screen.queryByText(UNINSTALL_DELETE_WARNING)).not.toBeInTheDocument();

    // Choosing "Sil" warns that local data is permanently deleted.
    await user.click(remove);
    expect(remove).toBeChecked();
    expect(await screen.findByText(UNINSTALL_DELETE_WARNING)).toBeInTheDocument();

    // [Kaldır] does not fake an uninstall: it explains the system uninstaller choice for "Sil".
    await user.click(screen.getByRole('button', { name: 'Kaldır' }));
    const outcome = await screen.findByTestId('uninstall-outcome');
    expect(outcome).toHaveAttribute('role', 'status');
    expect(outcome).toHaveTextContent('işaretleyin; yerel veriler (bulgular, raporlar, olay kayıtları) silinir');
    expect(outcome).toHaveTextContent('Arka planda çalışan ürün süreci kalmaz');
    // Nothing was deleted or stopped by the mock.
    expect(mock.getState().consents.length).toBeGreaterThan(0);
    expect(mock.getState().d.state).toBe('disabled');

    // [Vazgeç] returns to the default "Sakla" choice; the keep guidance is the default hint.
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    expect(await screen.findByLabelText(UNINSTALL_KEEP_LABEL)).toBeChecked();
    await user.click(screen.getByRole('button', { name: 'Kaldır' }));
    expect(await screen.findByTestId('uninstall-outcome')).toHaveTextContent(
      'işaretlemeyin (varsayılan işaretsizdir); yerel veriler saklanır',
    );
  });
});
