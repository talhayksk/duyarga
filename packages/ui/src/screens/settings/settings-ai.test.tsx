/**
 * #07 — BYOK AI key (E-07) + status bar AI state (E-04).
 * Covers provider catalogue, password field + show/hide, base URL providers,
 * loading, masked status, 401/offline/timeout error copy (key not saved),
 * single-action disconnect with confirmation, and persistence across relaunch.
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady } from '../../test/renderApp';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import {
  AI_CONNECT_ERROR_401,
  AI_CONNECT_ERROR_OFFLINE,
  AI_CONNECT_ERROR_TIMEOUT,
  AI_DISCONNECT_BODY,
  AI_DISCONNECT_TITLE,
  AI_DISCONNECTED_NOTICE,
  AI_KEY_REQUIRED_ERROR,
  AI_KEY_VERIFYING,
  AI_MODEL_REQUIRED_ERROR,
  AI_BASE_URL_REQUIRED_ERROR,
  AI_SETTINGS_EMPTY_COPY,
} from '../../domain/decisions';

const PROVIDER_LABELS = [
  'OpenAI',
  'Anthropic',
  'Google Gemini',
  'Azure OpenAI',
  'OpenAI uyumlu',
];

// Test helper: the E-07 page now always renders the #33 "Sistemde bulunanlar"
// section, which also has a visible "Model" label (per-endpoint select), so
// BYOK model field lookups select the text input explicitly.
async function openAiSettings(mock?: MockTransport) {
  const m = mock ?? createMock();
  if (!mock) await seedReady(m);
  const rendered = renderApp(m, '/settings/ai');
  await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
  await screen.findByText(AI_SETTINGS_EMPTY_COPY);
  await waitFor(() =>
    expect(screen.getByLabelText('Sağlayıcı')).toHaveValue('openai'),
  );
  return { mock: m, ...rendered };
}

describe('#07 E-07 settings section and empty state', () => {
  it('shows AI as an enabled Settings tab and keeps "Genel ve veriler" disabled with yakında', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/settings');
    await screen.findByRole('heading', { level: 1, name: 'Gizlilik' });
    const nav = screen.getByRole('navigation', { name: 'Ayarlar bölümleri' });
    const aiLink = within(nav).getByRole('link', { name: 'AI' });
    const disabled = within(nav).getByText('Genel ve veriler').closest('[aria-disabled="true"]');
    expect(disabled).not.toBeNull();
    expect(disabled!.textContent).toContain('yakında');

    await user.click(aiLink);
    expect(await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'AI' })).toHaveAttribute('aria-current', 'page');
  });

  it('renders the fixed empty copy, the five providers, password field with show/hide and base_url only for azure/openai_compatible', async () => {
    const { user } = await openAiSettings();

    const provider = screen.getByLabelText('Sağlayıcı');
    expect(within(provider).getAllByRole('option').map((o) => o.textContent)).toEqual(
      PROVIDER_LABELS,
    );
    expect(screen.getByLabelText('Model', { selector: 'input' })).toHaveValue('gpt-4o-mini');
    expect(screen.getByLabelText('API anahtarı')).toHaveAttribute('type', 'password');
    expect(screen.queryByLabelText(/Temel adres/)).not.toBeInTheDocument();

    // Show/hide toggle reveals the field without saving anything.
    await user.click(screen.getByRole('button', { name: 'Anahtarı göster' }));
    expect(screen.getByLabelText('API anahtarı')).toHaveAttribute('type', 'text');
    expect(screen.getByRole('button', { name: 'Anahtarı gizle' })).toBeInTheDocument();
    expect(screen.queryByText(/Bağlı:/)).not.toBeInTheDocument();

    // base_url appears for Azure OpenAI and OpenAI-compatible providers.
    await user.selectOptions(provider, 'azure_openai');
    expect(screen.getByLabelText(/Temel adres/)).toBeInTheDocument();
    await user.selectOptions(provider, 'openai_compatible');
    expect(screen.getByLabelText(/Temel adres/)).toBeInTheDocument();
    await user.selectOptions(provider, 'anthropic');
    expect(screen.queryByLabelText(/Temel adres/)).not.toBeInTheDocument();
  });

  it('validates required fields with visible inline errors and sends no request when invalid', async () => {
    const { mock, user } = await openAiSettings();
    await user.clear(screen.getByLabelText('Model', { selector: 'input' }));
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));

    expect(await screen.findByText(AI_KEY_REQUIRED_ERROR)).toBeInTheDocument();
    expect(screen.getByText(AI_MODEL_REQUIRED_ERROR)).toBeInTheDocument();
    expect(screen.getByLabelText('API anahtarı')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('API anahtarı')).toHaveAttribute(
      'aria-describedby',
      expect.stringContaining('ai-api-key-error'),
    );
    expect(mock.getState().aiKey).toBeNull();

    // Azure OpenAI additionally requires the base URL.
    await user.selectOptions(screen.getByLabelText('Sağlayıcı'), 'azure_openai');
    await user.type(screen.getByLabelText('API anahtarı'), 'sk-test-1234-7kQ2');
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    expect(await screen.findByText(AI_BASE_URL_REQUIRED_ERROR)).toBeInTheDocument();
    expect(mock.getState().aiKey).toBeNull();
  });
});

describe('#07 E-07 connect / verify', () => {
  it('shows "Anahtar doğrulanıyor…" while verifying, then the masked status, never the raw key', async () => {
    const { mock, user } = await openAiSettings();
    const rawKey = 'sk-test-12345678-7kQ2';
    await user.type(screen.getByLabelText('API anahtarı'), rawKey);
    const release = mock.hold('ai.keySet');
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));

    const verifying = await screen.findByText(AI_KEY_VERIFYING);
    expect(verifying).toHaveAttribute('role', 'status');
    expect(screen.getByRole('button', { name: 'Doğrulanıyor…' })).toBeDisabled();

    await act(async () => {
      release();
    });

    const status = await screen.findByTestId('ai-key-status');
    expect(status).toHaveTextContent('Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —');
    expect(document.body.textContent).not.toContain(rawKey);
    // The form is replaced by the masked status card; no key field remains.
    expect(screen.queryByLabelText('API anahtarı')).not.toBeInTheDocument();

    // Status bar reflects the connected state (shell refetched).
    await waitFor(() =>
      expect(screen.getByText('AI: Bağlı (OpenAI)')).toBeInTheDocument(),
    );
    expect(screen.queryByRole('button', { name: 'AI anahtarı bağla' })).not.toBeInTheDocument();

    const state = mock.getState();
    expect(state.aiKey).toMatchObject({
      provider: 'openai',
      maskedKey: '••••••••7kQ2',
      model: 'gpt-4o-mini',
      lastUsedAt: null,
    });
  });

  it('keeps the typed key in a password field and saves azure_openai with base_url', async () => {
    const { mock, user } = await openAiSettings();
    await user.selectOptions(screen.getByLabelText('Sağlayıcı'), 'azure_openai');
    // Azure OpenAI has no default model (BE catalog): the user types one.
    expect(screen.getByLabelText('Model', { selector: 'input' })).toHaveValue('');
    await user.type(screen.getByLabelText('Model', { selector: 'input' }), 'gpt-4o-mini');
    await user.type(screen.getByLabelText(/Temel adres/), 'https://ornek.openai.azure.com');
    await user.type(screen.getByLabelText('API anahtarı'), 'sk-azure-0000-abcd');
    expect(screen.getByLabelText('API anahtarı')).toHaveAttribute('type', 'password');
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));

    const status = await screen.findByTestId('ai-key-status');
    expect(status).toHaveTextContent('Bağlı: Azure OpenAI • Anahtar: ••••••••abcd');
    await waitFor(() =>
      expect(screen.getByText('AI: Bağlı (Azure OpenAI)')).toBeInTheDocument(),
    );
    expect(mock.getState().aiKey?.provider).toBe('azure_openai');
  });

  it('maps 401 to the fixed copy, saves nothing, and allows a retry', async () => {
    const { mock, user } = await openAiSettings();
    mock.failNext('ai.keySet', {
      code: 'AI_AUTH_FAILED',
      message: 'provider rejected key: 401',
      details: { provider_status: 401 },
    });
    await user.type(screen.getByLabelText('API anahtarı'), 'sk-bad-key-0000');
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(AI_CONNECT_ERROR_401);
    expect(alert.textContent).not.toContain('provider rejected key');
    expect(mock.getState().aiKey).toBeNull();
    expect(screen.getByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
    expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument();

    // Retrying with a valid key succeeds; the typed value is still in the password field.
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    expect(await screen.findByTestId('ai-key-status')).toBeInTheDocument();
  });

  it('maps offline and timeout errors to their fixed copy', async () => {
    const { mock, user } = await openAiSettings();
    await user.type(screen.getByLabelText('API anahtarı'), 'sk-test-1234-7kQ2');

    mock.failNext('ai.keySet', { code: 'AI_OFFLINE', message: 'network unreachable' });
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(AI_CONNECT_ERROR_OFFLINE);
    expect(mock.getState().aiKey).toBeNull();

    mock.failNext('ai.keySet', { code: 'AI_TIMEOUT', message: 'request timed out' });
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(AI_CONNECT_ERROR_TIMEOUT);
    expect(mock.getState().aiKey).toBeNull();
  });

  it('keeps the masked connection across a relaunch and shows it in the status bar', async () => {
    const { mock, user, unmount } = await openAiSettings();
    await user.type(screen.getByLabelText('API anahtarı'), 'sk-test-1234-7kQ2');
    await user.click(screen.getByRole('button', { name: 'Bağlan ve doğrula' }));
    await screen.findByTestId('ai-key-status');
    unmount();

    renderApp(mock, '/settings/ai');
    const status = await screen.findByTestId('ai-key-status');
    expect(status).toHaveTextContent('Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —');
    expect(screen.getByText('AI: Bağlı (OpenAI)')).toBeInTheDocument();
  });
});

describe('#07 E-07 disconnect (ai.keyRemove)', () => {
  it('asks for confirmation, [Vazgeç] keeps the key, confirming removes it in one action', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const { user, unmount } = renderApp(mock, '/settings/ai');
    const status = await screen.findByTestId('ai-key-status');
    expect(status).toHaveTextContent('Bağlı: OpenAI • Anahtar: ••••••••7kQ2');
    expect(screen.getByText('AI: Bağlı (OpenAI)')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: AI_DISCONNECT_TITLE });
    expect(within(dialog).getByText(AI_DISCONNECT_BODY)).toBeInTheDocument();
    await waitFor(() =>
      expect(within(dialog).getByRole('heading', { level: 2, name: AI_DISCONNECT_TITLE })).toHaveFocus(),
    );
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiKey).not.toBeNull();

    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog2 = await screen.findByRole('dialog', { name: AI_DISCONNECT_TITLE });
    await user.click(within(dialog2).getByRole('button', { name: 'Bağlantıyı kes' }));

    expect(await screen.findByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
    expect(screen.getByText(AI_DISCONNECTED_NOTICE)).toBeInTheDocument();
    expect(mock.getState().aiKey).toBeNull();
    await waitFor(() =>
      expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument(),
    );
    expect(screen.getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();

    // Persisted across relaunch: still disconnected.
    unmount();
    renderApp(mock, '/settings/ai');
    expect(await screen.findByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
  });
});
