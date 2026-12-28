/**
 * E-35 GitHub connection dialog (#21): GitHub App device flow (code, link,
 * remaining time, polling at the server interval, slow_down backoff, expired /
 * denied / app-not-configured), PAT validation (token never retained in the
 * DOM), sign-out confirmation, dialog focus + Esc.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { EventListener, IpcRequest, Transport } from '../../ipc/contract';
import {
  GITHUB_DEVICE_APP_NOT_CONFIGURED,
  GITHUB_DEVICE_DENIED,
  GITHUB_DEVICE_EXPIRED,
  GITHUB_DEVICE_PENDING,
  GITHUB_DEVICE_SLOW,
  GITHUB_PAT_INVALID,
  GITHUB_PAT_REQUIRED,
  GITHUB_SIGN_OUT_TITLE,
} from '../../domain/git';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

class RecordingTransport implements Transport {
  readonly requests: Array<{ method: string; params: Record<string, unknown> }> = [];
  constructor(private readonly inner: Transport) {}
  call(request: IpcRequest): Promise<unknown> {
    this.requests.push({ method: request.method, params: request.params });
    return this.inner.call(request);
  }
  subscribe(listener: EventListener): () => void {
    return this.inner.subscribe(listener);
  }
  count(method: string): number {
    return this.requests.filter((request) => request.method === method).length;
  }
}

async function openConnectDialog() {
  const mock = createMock();
  await seedReady(mock);
  const recording = new RecordingTransport(mock);
  const { user } = renderApp(recording, '/git');
  await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
  await user.click(await screen.findByRole('button', { name: 'GitHub bağla' }));
  const dialog = await screen.findByRole('dialog', { name: 'GitHub bağlantısı' });
  return { mock, recording, user, dialog };
}

afterEach(() => {
  window.sessionStorage.clear();
});

describe('GitHub connect dialog — device flow', () => {
  it('shows the user code (selectable), verification link and remaining time, then polls pending → authorized', async () => {
    const { user, dialog } = await openConnectDialog();
    await user.click(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' }));

    const code = (await within(dialog).findByTestId('github-device-code')) as HTMLInputElement;
    expect(code).toHaveValue('WDJB-MJHT');
    expect(code).toHaveAttribute('readonly');
    expect(code.tagName).toBe('INPUT');
    // Selecting on focus makes the code easy to copy.
    fireEvent.focus(code);
    expect(code.selectionStart).toBe(0);
    expect(code.selectionEnd).toBe('WDJB-MJHT'.length);

    const link = within(dialog).getByTestId('github-device-link');
    expect(link).toHaveAttribute('href', 'https://github.com/login/device');
    expect(link).toHaveAccessibleName('Doğrulama sayfasını aç');
    expect(within(dialog).getByTestId('github-device-remaining').textContent).toMatch(/Kalan süre: 1[45]:\d\d/);
    expect(within(dialog).getByTestId('github-device-status')).toHaveTextContent(GITHUB_DEVICE_PENDING);

    // First poll (pending) keeps waiting; second poll (authorized) connects.
    await waitFor(
      () => expect(within(dialog).getByTestId('github-connected-line')).toHaveTextContent('Bağlı: elif-kaya'),
      { timeout: 5000 },
    );
    expect(within(dialog).getByTestId('github-connected-panel')).toBeInTheDocument();
  });

  it('cancelling the device flow stops polling', async () => {
    const { user, dialog, recording } = await openConnectDialog();
    await user.click(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' }));
    await within(dialog).findByTestId('github-device-code');
    expect(recording.count('git.auth.pollDeviceFlow')).toBe(0);

    await user.click(within(dialog).getByRole('button', { name: 'İptal' }));
    expect(await within(dialog).findByRole('button', { name: 'GitHub ile bağlan' })).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 1400));
    expect(recording.count('git.auth.pollDeviceFlow')).toBe(0);
  });

  it('honours slow_down with a longer interval and shows the notice', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.queueDeviceFlowPolls([{ state: 'slow_down' }, { state: 'authorized', login: 'elif-kaya' }]);
    const recording = new RecordingTransport(mock);
    const { user } = renderApp(recording, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await user.click(await screen.findByRole('button', { name: 'GitHub bağla' }));
    const dialog = await screen.findByRole('dialog', { name: 'GitHub bağlantısı' });
    await user.click(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' }));
    await within(dialog).findByTestId('github-device-code');

    await waitFor(
      () => expect(within(dialog).getByTestId('github-device-status')).toHaveTextContent(GITHUB_DEVICE_SLOW),
      { timeout: 3000 },
    );
    expect(recording.count('git.auth.pollDeviceFlow')).toBe(1);
    // The next poll is scheduled at interval + 5 s (6 s), not after 1 s.
    await new Promise((resolve) => setTimeout(resolve, 1300));
    expect(recording.count('git.auth.pollDeviceFlow')).toBe(1);
    await user.click(within(dialog).getByRole('button', { name: 'İptal' }));
  });

  it('shows the expired state and lets the user request a new code', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.queueDeviceFlowPolls([{ state: 'expired' }]);
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await user.click(await screen.findByRole('button', { name: 'GitHub bağla' }));
    const dialog = await screen.findByRole('dialog', { name: 'GitHub bağlantısı' });
    await user.click(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' }));
    await within(dialog).findByTestId('github-device-code');
    expect(
      await within(dialog).findByText(GITHUB_DEVICE_EXPIRED, undefined, { timeout: 3000 }),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Yeni kod iste' }));
    expect(await within(dialog).findByTestId('github-device-code')).toHaveValue('WDJB-MJHT');
    await user.click(within(dialog).getByRole('button', { name: 'İptal' }));
  });

  it('shows the denied state with a retry action', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.queueDeviceFlowPolls([{ state: 'denied' }]);
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await user.click(await screen.findByRole('button', { name: 'GitHub bağla' }));
    const dialog = await screen.findByRole('dialog', { name: 'GitHub bağlantısı' });
    await user.click(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' }));
    expect(
      await within(dialog).findByText(GITHUB_DEVICE_DENIED, undefined, { timeout: 3000 }),
    ).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Yeni kod iste' })).toBeInTheDocument();
  });

  it('explains GITHUB_APP_NOT_CONFIGURED and points to the PAT method', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.setGitAppConfigured(false);
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    await user.click(await screen.findByRole('button', { name: 'GitHub bağla' }));
    const dialog = await screen.findByRole('dialog', { name: 'GitHub bağlantısı' });
    await user.click(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' }));
    const panel = await within(dialog).findByTestId('github-app-not-configured');
    expect(panel).toHaveTextContent(GITHUB_DEVICE_APP_NOT_CONFIGURED);
    await user.click(within(panel).getByRole('button', { name: 'Kişisel erişim belirteci (PAT)' }));
    expect(within(dialog).getByTestId('github-pat-panel')).toBeInTheDocument();
  });
});

describe('GitHub connect dialog — PAT, sign out and accessibility', () => {
  it('validates the PAT, connects on a valid token and never keeps the token in the DOM', async () => {
    const { user, dialog } = await openConnectDialog();
    await user.click(within(dialog).getByRole('button', { name: 'Kişisel erişim belirteci (PAT)' }));
    const field = within(dialog).getByLabelText('Kişisel erişim belirteci (PAT)') as HTMLInputElement;
    expect(field).toHaveAttribute('type', 'password');
    expect(within(dialog).getByText(/Contents \(read\/write\), Pull requests \(read\/write\)/)).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: 'Bağlan' }));
    expect(await within(dialog).findByText(GITHUB_PAT_REQUIRED)).toBeInTheDocument();

    const invalidToken = 'invalid-token-1234567890abcdef';
    await user.type(field, invalidToken);
    await user.click(within(dialog).getByRole('button', { name: 'Bağlan' }));
    expect(await within(dialog).findByText(GITHUB_PAT_INVALID)).toBeInTheDocument();
    expect(within(dialog).queryByTestId('github-connected-panel')).not.toBeInTheDocument();

    const goodToken = 'ghp_1234567890abcdefghijklmnop';
    await user.clear(field);
    await user.type(field, goodToken);
    await user.click(within(dialog).getByRole('button', { name: 'Bağlan' }));
    await waitFor(() =>
      expect(within(dialog).getByTestId('github-connected-line')).toHaveTextContent('Bağlı: elif-kaya'),
    );
    expect(within(dialog).getByText('Yöntem: Kişisel erişim belirteci (PAT)')).toBeInTheDocument();
    // The token never appears in the DOM and the field is gone.
    expect(document.body.textContent ?? '').not.toContain(goodToken);
    expect(document.body.textContent ?? '').not.toContain(invalidToken);
    expect(screen.queryByLabelText('Kişisel erişim belirteci (PAT)')).not.toBeInTheDocument();
  });

  it('requires confirmation to sign out; cancel keeps the connection, confirm disconnects', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectGitHub();
    const { user } = renderApp(mock, '/git');
    await screen.findByRole('heading', { level: 1, name: 'Git/CI' });
    expect(await screen.findByTestId('git-connected-line')).toHaveTextContent('Bağlı: elif-kaya');

    // Card [Bağlantıyı kes] opens the dialog directly on the confirmation.
    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: 'GitHub bağlantısı' });
    expect(within(dialog).getByText(GITHUB_SIGN_OUT_TITLE)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    expect(within(dialog).queryByText(GITHUB_SIGN_OUT_TITLE)).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: 'Bağlantıyı kes' }));
    expect(within(dialog).getByText(GITHUB_SIGN_OUT_TITLE)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Bağlantıyı kes' }));
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: 'GitHub ile bağlan' })).toBeInTheDocument(),
    );
    const auth = await mock.call({ id: 'auth', method: 'git.auth.status', params: {} });
    expect((auth as { result: { connected: boolean } }).result.connected).toBe(false);

    await user.click(within(dialog).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByTestId('git-not-connected-message')).toBeInTheDocument();
  });

  it('moves focus to the dialog heading and closes with Escape', async () => {
    const { user, dialog } = await openConnectDialog();
    const heading = within(dialog).getByRole('heading', { name: 'GitHub bağlantısı' });
    await waitFor(() => expect(document.activeElement).toBe(heading));
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
