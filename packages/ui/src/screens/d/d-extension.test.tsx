/**
 * E-48 - browser extension panel: three browsers with DExtensionStatus,
 * guided install steps, activation consent (extension_activation) ->
 * d.extension.setEnabled, one-step disable, evt.d.extension_status, D off
 * (why) and D_NOT_ACTIVATED / D_EXTENSION_NOT_AVAILABLE errors.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { DExtensionPanel } from './DExtensionPanel';
import { dErrorMessage } from './dApi';
import {
  D_EXT_ACTIVATION_BODY,
  D_EXT_ACTIVATION_ENABLE,
  D_EXT_ACTIVATION_ERROR_TITLE,
  D_EXT_ACTIVATION_TEXT_ID,
  D_EXT_ACTIVATION_TEXT_SHA256,
  D_EXT_ACTIVATION_TEXT_VERSION,
  D_EXT_ACTIVATION_TITLE,
  D_EXT_CHECKING,
  D_EXT_DESC,
  D_EXT_DISABLED_BY_D,
  D_EXT_DISABLED_MESSAGE,
  D_EXT_DISABLE_WHY,
  D_EXT_HEADING,
  D_EXT_INSTALL,
  D_EXT_INSTALL_GUIDE_COMMON,
  D_EXT_INSTALL_GUIDE_TITLE,
  D_EXT_LOAD_ERROR_TITLE,
  D_EXT_NOTE_TYPES,
  D_EXT_RECHECK,
  D_EXT_STATE_LABELS,
  D_EXT_TOGGLE_ERROR_TITLE,
  dExtensionInstallSteps,
} from './dCopy';
import { createDFake, makeExtensionStatuses, makeStatus, renderD } from './dTestKit';

function renderPanel(
  fake: ReturnType<typeof createDFake>,
  dEnabled: boolean,
) {
  return renderD(<DExtensionPanel transport={fake.transport} dEnabled={dEnabled} />);
}

describe('E-48 DExtensionPanel', () => {
  it('lists Chrome, Edge and Firefox with state text, supported list and Safari note', async () => {
    const fake = createDFake({
      status: makeStatus({
        extension: [
          { browser: 'chrome', state: 'enabled', extension_version: '1.0.0', connected_at: '2026-12-30T08:00:00Z' },
          { browser: 'edge', state: 'installed_disabled', extension_version: '1.0.0', disabled_at: '2026-12-30T08:10:00Z' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    renderPanel(fake, true);

    expect(
      await screen.findByRole('heading', { level: 2, name: D_EXT_HEADING }),
    ).toBeInTheDocument();
    expect(screen.getByText(/Desteklenen tarayıcılar: Chrome, Edge, Firefox/)).toBeInTheDocument();
    expect(screen.getByText(/Safari v1\.0'da desteklenmiyor/)).toBeInTheDocument();

    const rows = await screen.findAllByRole('listitem');
    expect(rows.map((row) => row.getAttribute('data-browser'))).toEqual([
      'chrome',
      'edge',
      'firefox',
    ]);
    expect(rows[0]).toHaveTextContent('Chrome');
    expect(rows[0]).toHaveTextContent(D_EXT_STATE_LABELS.enabled);
    expect(rows[0]).toHaveTextContent(D_EXT_DESC.enabled);
    expect(rows[0]).toHaveTextContent('1.0.0');
    expect(rows[1]).toHaveTextContent(D_EXT_STATE_LABELS.installed_disabled);
    expect(rows[1]).toHaveTextContent(D_EXT_DESC.installed_disabled);
    expect(rows[2]).toHaveTextContent(D_EXT_STATE_LABELS.not_installed);
    expect(rows[2]).toHaveTextContent(D_EXT_DESC.not_installed);
    expect(screen.getByText(D_EXT_NOTE_TYPES)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: D_EXT_RECHECK })).toBeInTheDocument();
  });

  it('shows the loading line and a retryable load error', async () => {
    const fake = createDFake();
    fake.failNext('d.extension.status', { code: 'DB_ERROR', message: 'db' });
    const { user } = renderPanel(fake, true);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(D_EXT_LOAD_ERROR_TITLE);
    expect(screen.queryByRole('listitem')).not.toBeInTheDocument();

    // Retry via the ErrorBox action loads the rows.
    await user.click(screen.getByRole('button', { name: 'Yeniden dene' }));
    expect(await screen.findByRole('heading', { level: 3, name: 'Chrome' })).toBeInTheDocument();
  });

  it('shows [Eklenti bağlantısı denetleniyor…] while the status call is held', async () => {
    const fake = createDFake();
    const release = fake.hold('d.extension.status');
    renderPanel(fake, true);
    expect(await screen.findByText(D_EXT_CHECKING)).toBeInTheDocument();
    release();
    expect(await screen.findByRole('heading', { level: 3, name: 'Chrome' })).toBeInTheDocument();
    expect(screen.queryByText(D_EXT_CHECKING)).not.toBeInTheDocument();
  });

  it('guides the install for a browser that is not installed (toggle + browser steps)', async () => {
    const fake = createDFake();
    const { user } = renderPanel(fake, true);
    const chromeRow = (await screen.findByRole('heading', { level: 3, name: 'Chrome' })).closest(
      'li',
    ) as HTMLElement;
    const installButton = within(chromeRow).getByRole('button', { name: D_EXT_INSTALL });
    expect(installButton).toHaveAttribute('aria-expanded', 'false');
    const guide = within(chromeRow).getByRole('region', { hidden: true });
    expect(guide).toHaveAttribute('hidden');

    await user.click(installButton);
    expect(installButton).toHaveAttribute('aria-expanded', 'true');
    expect(guide).not.toHaveAttribute('hidden');
    expect(
      within(chromeRow).getByRole('heading', { level: 4, name: `${D_EXT_INSTALL_GUIDE_TITLE} - Chrome` }),
    ).toBeInTheDocument();
    for (const step of dExtensionInstallSteps('chrome')) {
      expect(within(chromeRow).getByText(step)).toBeInTheDocument();
    }
    // The guide names the repository output folder and how to build it.
    expect(chromeRow).toHaveTextContent('packages/extension/dist/chrome');
    expect(chromeRow).toHaveTextContent('npm --prefix packages/extension run build');
    expect(within(chromeRow).getByText(D_EXT_INSTALL_GUIDE_COMMON)).toBeInTheDocument();
    // Opening the guide sends no install/enable command.
    expect(fake.callsOf('d.extension.setEnabled')).toHaveLength(0);

    await user.click(installButton);
    expect(guide).toHaveAttribute('hidden');
  });

  it('D off: explains why and disables enable/disable actions (install stays available)', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'disabled',
        extension: [
          { browser: 'chrome', state: 'installed_disabled' },
          { browser: 'edge', state: 'enabled' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    renderPanel(fake, false);
    expect(await screen.findByText(D_EXT_DISABLED_BY_D)).toBeInTheDocument();
    expect(screen.getByText(D_EXT_DISABLE_WHY)).toBeInTheDocument();

    const enable = screen.getByRole('button', { name: 'Etkinleştir' });
    expect(enable).toBeDisabled();
    expect(enable).toHaveAccessibleDescription(
      new RegExp(D_EXT_DISABLED_BY_D.slice(0, 24)),
    );
    const disable = screen.getByRole('button', { name: 'Devre dışı bırak' });
    expect(disable).toBeDisabled();
    expect(screen.getByRole('button', { name: D_EXT_INSTALL })).toBeEnabled();
  });

  it('enables an installed-disabled extension only after the activation confirmation and consent', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'enabled',
        extension: [
          { browser: 'chrome', state: 'installed_disabled', extension_version: '1.0.0' },
          { browser: 'edge', state: 'not_installed' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    const { user } = renderPanel(fake, true);
    const enable = await screen.findByRole('button', { name: 'Etkinleştir' });
    expect(enable).toBeEnabled();
    await user.click(enable);

    expect(
      await screen.findByRole('heading', { level: 2, name: D_EXT_ACTIVATION_TITLE }),
    ).toBeInTheDocument();
    expect(screen.getByText(new RegExp(D_EXT_ACTIVATION_BODY.slice(0, 40)))).toBeInTheDocument();
    expect(fake.callsOf('d.extension.setEnabled')).toHaveLength(0);

    // Cancel first: nothing is sent.
    await user.click(screen.getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(fake.callsOf('consents.grant')).toHaveLength(0);

    // Confirm: consent grant -> setEnabled with consent_id.
    await user.click(screen.getByRole('button', { name: 'Etkinleştir' }));
    await screen.findByRole('heading', { level: 2, name: D_EXT_ACTIVATION_TITLE });
    const dialog = screen.getByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: D_EXT_ACTIVATION_ENABLE }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    const grants = fake.callsOf('consents.grant');
    expect(grants).toHaveLength(1);
    expect(grants[0]).toMatchObject({
      kind: 'extension_activation',
      text_id: D_EXT_ACTIVATION_TEXT_ID,
      text_version: D_EXT_ACTIVATION_TEXT_VERSION,
      text_sha256: D_EXT_ACTIVATION_TEXT_SHA256,
    });
    const consent = fake.state.consents[0]!;
    expect(fake.callsOf('d.extension.setEnabled')[0]).toEqual({
      browser: 'chrome',
      enabled: true,
      consent_id: consent.id,
    });
    const chromeRow = screen.getByRole('heading', { level: 3, name: 'Chrome' }).closest('li')!;
    expect(chromeRow).toHaveAttribute('data-state', 'enabled');
    expect(chromeRow).toHaveTextContent(D_EXT_STATE_LABELS.enabled);
  });

  it('disables an enabled extension in one action without a consent', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'enabled',
        extension: [
          { browser: 'edge', state: 'enabled', extension_version: '1.0.0' },
          { browser: 'chrome', state: 'not_installed' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    const { user } = renderPanel(fake, true);
    const disable = await screen.findByRole('button', { name: 'Devre dışı bırak' });
    await user.click(disable);

    expect(await screen.findByText(D_EXT_DISABLED_MESSAGE)).toBeInTheDocument();
    expect(fake.callsOf('consents.grant')).toHaveLength(0);
    expect(fake.callsOf('d.extension.setEnabled')[0]).toEqual({
      browser: 'edge',
      enabled: false,
    });
    const edgeRow = screen.getByRole('heading', { level: 3, name: 'Edge' }).closest('li')!;
    expect(edgeRow).toHaveAttribute('data-state', 'installed_disabled');
    expect(edgeRow).toHaveTextContent(D_EXT_STATE_LABELS.installed_disabled);
  });

  it('D_EXTENSION_NOT_AVAILABLE and D_NOT_ACTIVATED map to Turkish messages', async () => {
    const fake = createDFake({
      status: makeStatus({
        state: 'enabled',
        extension: [
          { browser: 'chrome', state: 'installed_disabled' },
          { browser: 'edge', state: 'not_installed' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    fake.failNext('d.extension.setEnabled', { code: 'D_EXTENSION_NOT_AVAILABLE', message: 'no ext' });
    const { user } = renderPanel(fake, true);
    await user.click(await screen.findByRole('button', { name: 'Etkinleştir' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: D_EXT_ACTIVATION_ENABLE }));

    const alert = await within(dialog).findByRole('alert');
    expect(alert).toHaveTextContent(D_EXT_ACTIVATION_ERROR_TITLE);
    expect(alert).toHaveTextContent(dErrorMessage('D_EXTENSION_NOT_AVAILABLE'));

    // D_NOT_ACTIVATED on disable surfaces the panel-level error.
    fake.failNext('d.extension.setEnabled', { code: 'D_NOT_ACTIVATED', message: 'off' });
    // Close the dialog (cancel) and use a fresh fake for the toggle error.
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    const fake2 = createDFake({
      status: makeStatus({
        state: 'enabled',
        extension: [
          { browser: 'chrome', state: 'enabled' },
          { browser: 'edge', state: 'not_installed' },
          { browser: 'firefox', state: 'not_installed' },
        ],
      }),
    });
    fake2.failNext('d.extension.setEnabled', { code: 'D_NOT_ACTIVATED', message: 'off' });
    const second = renderD(<DExtensionPanel transport={fake2.transport} dEnabled />);
    await second.user.click(await second.findByRole('button', { name: 'Devre dışı bırak' }));
    const toggleAlert = await screen.findByRole('alert');
    expect(toggleAlert).toHaveTextContent(D_EXT_TOGGLE_ERROR_TITLE);
    expect(toggleAlert).toHaveTextContent(dErrorMessage('D_NOT_ACTIVATED'));
  });

  it('refreshes on evt.d.extension_status', async () => {
    const fake = createDFake({ status: makeStatus({ state: 'enabled', extension: makeExtensionStatuses() }) });
    renderPanel(fake, true);
    const firefoxHeading = await screen.findByRole('heading', { level: 3, name: 'Firefox' });
    const firefoxRow = firefoxHeading.closest('li')!;
    expect(firefoxRow).toHaveAttribute('data-state', 'not_installed');

    fake.state.status.extension = fake.state.status.extension.map((item) =>
      item.browser === 'firefox' ? { ...item, state: 'installed_disabled' } : item,
    );
    fake.emit('evt.d.extension_status', { browser: 'firefox', state: 'installed_disabled' });

    await waitFor(() => {
      expect(firefoxRow).toHaveAttribute('data-state', 'installed_disabled');
    });
    expect(firefoxRow).toHaveTextContent(D_EXT_DESC.installed_disabled);
    // A refetch happened after the event.
    expect(fake.callsOf('d.extension.status').length).toBeGreaterThanOrEqual(2);
  });
});

describe('dExtensionInstallSteps copy', () => {
  it('names the repository output path and build command for each browser', () => {
    const chrome = dExtensionInstallSteps('chrome');
    expect(chrome).toEqual([
      'Chrome tarayıcısında chrome://extensions sayfasını açın ve "Geliştirici modu"nu etkinleştirin.',
      'Duyarga eklenti klasörünü ("Paketlenmemiş öğe yükle") seçin: packages/extension/dist/chrome (klasör yoksa önce: npm --prefix packages/extension run build).',
      'Eklenti yerleşince bu ekranda [Yeniden denetle] düğmesine basın.',
    ]);

    const edge = dExtensionInstallSteps('edge');
    expect(edge[0]).toBe(
      'Edge tarayıcısında edge://extensions sayfasını açın ve "Geliştirici modu"nu etkinleştirin.',
    );
    expect(edge[1]).toContain('packages/extension/dist/chrome');
    expect(edge[1]).toContain('npm --prefix packages/extension run build');
    expect(edge[2]).toBe('Eklenti yerleşince bu ekranda [Yeniden denetle] düğmesine basın.');

    const firefox = dExtensionInstallSteps('firefox');
    expect(firefox).toEqual([
      'Firefox tarayıcısında about:debugging#/runtime/this-firefox sayfasını açın.',
      '"Geçici eklenti yükle..." ile Duyarga eklentisinin manifest.json dosyasını seçin: packages/extension/dist/firefox/manifest.json (klasör yoksa önce: npm --prefix packages/extension run build).',
      'Eklenti yerleşince bu ekranda [Yeniden denetle] düğmesine basın.',
    ]);
    expect(firefox[1]).toContain('packages/extension/dist/firefox/manifest.json');
    expect(firefox[1]).toContain('run build');

    // No stale ambiguous path wording remains.
    for (const steps of [chrome, edge, firefox]) {
      for (const step of steps) {
        expect(step).not.toContain('(dist/chrome)');
        expect(step).not.toContain('(dist/firefox)');
      }
    }
  });
});
