/**
 * #33 — E-07 connect flows: CLI / local connect (connecting state, card,
 * focus, announcement, status bar), the switch confirmation and every
 * Ek-5 error box with focus retention and [Yeniden tara] recovery.
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { renderApp, createMock, seedReady } from '../../test/renderApp';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { MOCK_LOCAL_OLLAMA } from '../../ipc/mock/fixtures';
import {
  AI_CONNECT_INVALID_PARAMS_ERROR,
  AI_CONNECT_UNEXPECTED_ERROR,
  AI_DISCOVER_GROUP_CLI,
  AI_DISCOVER_GROUP_LOCAL,
  AI_DISCOVER_HEADING,
  AI_DISCOVER_RESCAN,
  AI_SWITCH_TITLE,
  aiConnectCliFailedError,
  aiConnectCliNotFoundError,
  aiConnectLocalUnavailableError,
  aiConnectModelNotFoundError,
} from '../../domain/decisions';

async function openAi(mock?: MockTransport) {
  const m = mock ?? createMock();
  if (!mock) await seedReady(m);
  const rendered = renderApp(m, '/settings/ai');
  await screen.findByRole('heading', { level: 2, name: 'AI anahtarı' });
  return { mock: m, ...rendered };
}

async function discoveryRows(): Promise<HTMLElement> {
  const region = await screen.findByRole('region', { name: AI_DISCOVER_HEADING });
  await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_CLI });
  return region;
}

function rowByButton(region: HTMLElement, buttonName: string): HTMLElement {
  const button = within(region).getByRole('button', { name: buttonName });
  return button.closest('li')!;
}

describe('#33 E-07 connect: CLI and local', () => {
  it('connects a CLI agent: connecting state disables other actions, then CLI card, "Bağlı" chip, status bar label, announcement and focus on the heading', async () => {
    const { mock, user } = await openAi();
    const region = await discoveryRows();
    const release = mock.hold('ai.connectCli');
    await user.click(within(region).getByRole('button', { name: 'Bağlan: opencode CLI' }));

    // Connecting: clicked row shows "Bağlanıyor…" (aria-busy); other actions are disabled.
    const opencodeRow = rowByButton(region, 'Bağlan: opencode CLI');
    expect(opencodeRow).toHaveAttribute('aria-busy', 'true');
    const connectingButton = within(opencodeRow).getByRole('button', {
      name: 'Bağlan: opencode CLI',
    });
    expect(connectingButton).toHaveTextContent('Bağlanıyor…');
    expect(connectingButton).toBeDisabled();
    expect(within(region).getByRole('button', { name: 'Bağlan: claude CLI' })).toBeDisabled();
    expect(within(region).getByRole('button', { name: 'Bağlan: Ollama (llama3.2)' })).toBeDisabled();
    expect(within(region).getByRole('combobox', { name: 'Model: Ollama' })).toBeDisabled();
    expect(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN })).toBeDisabled();
    expect(within(region).getByRole('status')).toHaveTextContent('Bağlanıyor… CLI: opencode');
    expect(within(region).queryByRole('button', { name: /iptal/i })).not.toBeInTheDocument();

    await act(async () => {
      release();
    });

    const heading = await screen.findByTestId('ai-key-status');
    await waitFor(() =>
      expect(heading).toHaveTextContent('Bağlı: CLI: opencode (kendi oturumu)'),
    );
    expect(heading).toHaveAttribute('tabindex', '-1');
    await waitFor(() => expect(heading).toHaveFocus());
    const card = heading.closest('section')!;
    expect(card).toHaveTextContent('Anahtar: gerekmez');
    expect(card).toHaveTextContent('Son kullanım: —');
    expect(card).toHaveTextContent(
      "Çağrılar opencode CLI'si ile, sizin oturumunuzla yapılır. Duyarga opencode'un oturum veya anahtar dosyalarını okumaz; opencode kendi yapılandırdığınız sağlayıcıyı kullanır.",
    );
    expect(card.textContent).not.toContain('••••');
    // The BYOK form is replaced by the single connected card.
    expect(screen.queryByLabelText('API anahtarı')).not.toBeInTheDocument();

    // Live announcement + status bar label.
    expect(await screen.findByText('Bağlantı kuruldu: CLI: opencode (kendi oturumu)')).toHaveAttribute(
      'role',
      'status',
    );
    await waitFor(() => expect(screen.getByText('AI: Bağlı (opencode CLI)')).toBeInTheDocument());

    // Connected row: "Bağlı" chip + meta; other rows keep [Bağlan].
    const cliList = within(region).getByRole('list', { name: AI_DISCOVER_GROUP_CLI });
    const rows = within(cliList).getAllByRole('listitem');
    expect(rows[0]).toHaveTextContent('Bağlı — CLI, kendi oturumunuz');
    expect(within(rows[0]!).getByText('Bağlı')).toBeInTheDocument();
    expect(within(rows[0]!).queryByRole('button')).not.toBeInTheDocument();
    expect(rows[1]).toHaveTextContent('Kurulu — CLI, kendi oturumunuz');
    expect(within(rows[1]!).getByRole('button', { name: 'Bağlan: claude CLI' })).toBeEnabled();
    expect(
      within(region).getByRole('button', { name: 'Bağlan: Ollama (llama3.2)' }),
    ).toBeEnabled();

    // Mock state: single CLI connection, no key material at all.
    expect(mock.getState().aiKey).toMatchObject({
      kind: 'cli',
      provider: 'cli:opencode',
      providerLabel: 'CLI: opencode (kendi oturumu)',
      maskedKey: null,
      model: 'cli-default',
    });
  });

  it('connects a local endpoint with the selected model: connecting status, Adres/Model/Anahtar: gerekmez card, status bar and focus', async () => {
    const { mock, user } = await openAi();
    const region = await discoveryRows();
    const localList = within(region).getByRole('list', { name: AI_DISCOVER_GROUP_LOCAL });
    const row = within(localList).getAllByRole('listitem')[0]!;
    await user.selectOptions(
      within(row).getByRole('combobox', { name: 'Model: Ollama' }),
      'qwen2.5-coder:7b',
    );

    const release = mock.hold('ai.connectLocal');
    await user.click(
      within(row).getByRole('button', { name: 'Bağlan: Ollama (qwen2.5-coder:7b)' }),
    );
    expect(row).toHaveAttribute('aria-busy', 'true');
    expect(
      within(row).getByRole('button', { name: 'Bağlan: Ollama (qwen2.5-coder:7b)' }),
    ).toHaveTextContent('Bağlanıyor…');
    expect(within(region).getByRole('status')).toHaveTextContent(
      'Bağlanıyor… Yerel model — Ollama (qwen2.5-coder:7b)',
    );
    expect(within(region).getByRole('button', { name: 'Bağlan: opencode CLI' })).toBeDisabled();

    await act(async () => {
      release();
    });

    await waitFor(() =>
      expect(screen.getByTestId('ai-key-status')).toHaveTextContent('Bağlı: Yerel model — Ollama'),
    );
    const heading = screen.getByTestId('ai-key-status');
    await waitFor(() => expect(heading).toHaveFocus());
    const card = heading.closest('section')!;
    expect(card).toHaveTextContent('Adres: http://127.0.0.1:11434/v1');
    expect(card).toHaveTextContent('Model: qwen2.5-coder:7b');
    expect(card).toHaveTextContent('Anahtar: gerekmez');
    expect(card).toHaveTextContent('Son kullanım: —');
    expect(card).toHaveTextContent(
      'Çağrılar yalnız bu cihazdaki sunucuya gider; veri cihazdan çıkmaz.',
    );
    expect(card.textContent).not.toContain('••••');

    expect(await screen.findByText('Bağlantı kuruldu: Yerel model — Ollama')).toHaveAttribute(
      'role',
      'status',
    );
    await waitFor(() =>
      expect(screen.getByText('AI: Bağlı (Yerel model — Ollama)')).toBeInTheDocument(),
    );

    // Connected local row: chip + "Model: …", no select or [Bağlan].
    const connectedRow = within(
      within(region).getByRole('list', { name: AI_DISCOVER_GROUP_LOCAL }),
    ).getAllByRole('listitem')[0]!;
    expect(connectedRow).toHaveTextContent('Model: qwen2.5-coder:7b');
    expect(within(connectedRow).getByText('Bağlı')).toBeInTheDocument();
    expect(within(connectedRow).queryByRole('combobox')).not.toBeInTheDocument();
    expect(within(connectedRow).queryByRole('button')).not.toBeInTheDocument();

    expect(mock.getState().aiKey).toMatchObject({
      kind: 'local',
      provider: 'local:http://127.0.0.1:11434/v1',
      providerLabel: 'Yerel model — Ollama',
      maskedKey: null,
      model: 'qwen2.5-coder:7b',
    });
  });

  it('asks to switch when another connection is active: Esc / [Vazgeç] returns focus to [Bağlan] and keeps the connection; confirming replaces it', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ kind: 'cli', agentId: 'opencode' });
    const { user } = renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 2, name: 'AI anahtarı' });
    const region = await discoveryRows();
    await waitFor(() => expect(screen.getByText('AI: Bağlı (opencode CLI)')).toBeInTheDocument());
    const localButton = within(region).getByRole('button', { name: 'Bağlan: Ollama (llama3.2)' });

    await user.click(localButton);
    const dialog = await screen.findByRole('dialog', { name: AI_SWITCH_TITLE });
    await waitFor(() =>
      expect(
        within(dialog).getByRole('heading', { level: 2, name: AI_SWITCH_TITLE }),
      ).toHaveFocus(),
    );
    expect(dialog).toHaveTextContent(
      'Şu anki bağlantı: CLI: opencode (kendi oturumu). Bunun yerine Yerel model — Ollama bağlanacak; Duyarga tek seferde tek AI bağlantısı kullanır. Her AI çağrısı için bağlam onayı yine ayrıca istenir.',
    );
    expect(dialog).toHaveTextContent('Model: llama3.2');
    expect(within(dialog).getByRole('button', { name: 'Bağlan' })).not.toHaveFocus();

    // Esc cancels: focus returns to the row [Bağlan], the CLI connection stays.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(localButton).toHaveFocus());
    expect(mock.getState().aiKey).toMatchObject({ kind: 'cli', provider: 'cli:opencode' });

    // [Vazgeç] also cancels and restores focus.
    await user.click(localButton);
    const dialog2 = await screen.findByRole('dialog', { name: AI_SWITCH_TITLE });
    await user.click(within(dialog2).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(localButton).toHaveFocus());
    expect(screen.getByTestId('ai-key-status')).toHaveTextContent(
      'Bağlı: CLI: opencode (kendi oturumu)',
    );

    // Confirming replaces the single connection (CLI → local).
    await user.click(localButton);
    const dialog3 = await screen.findByRole('dialog', { name: AI_SWITCH_TITLE });
    await user.click(within(dialog3).getByRole('button', { name: 'Bağlan' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() =>
      expect(screen.getByTestId('ai-key-status')).toHaveTextContent('Bağlı: Yerel model — Ollama'),
    );
    await waitFor(() => expect(screen.getByTestId('ai-key-status')).toHaveFocus());
    expect(mock.getState().aiKey).toMatchObject({
      kind: 'local',
      provider: 'local:http://127.0.0.1:11434/v1',
      model: 'llama3.2',
      maskedKey: null,
    });
    await waitFor(() =>
      expect(screen.getByText('AI: Bağlı (Yerel model — Ollama)')).toBeInTheDocument(),
    );
    // The previous CLI row is no longer marked connected.
    const cliRow = rowByButton(screen.getByRole('region', { name: AI_DISCOVER_HEADING }), 'Bağlan: opencode CLI');
    expect(cliRow).toHaveTextContent('Kurulu — CLI, kendi oturumunuz');
  });
});

describe('#33 E-07 connect errors (UX Ek-5)', () => {
  const cases: Array<{
    name: string;
    method: 'ai.connectCli' | 'ai.connectLocal';
    button: string;
    error: { code: string; message: string; details?: Record<string, unknown> };
    copy: string;
  }> = [
    {
      name: 'AI_CLI_NOT_FOUND',
      method: 'ai.connectCli',
      button: 'Bağlan: opencode CLI',
      error: {
        code: 'AI_CLI_NOT_FOUND',
        message: 'CLI agent opencode is not on PATH',
        details: { agent_id: 'opencode', retryable: false },
      },
      copy: aiConnectCliNotFoundError('opencode'),
    },
    {
      name: 'AI_CLI_FAILED',
      method: 'ai.connectCli',
      button: 'Bağlan: opencode CLI',
      error: {
        code: 'AI_CLI_FAILED',
        message: 'CLI spawn failed',
        details: { agent_id: 'opencode', retryable: false },
      },
      copy: aiConnectCliFailedError('opencode'),
    },
    {
      name: 'AI_LOCAL_UNAVAILABLE',
      method: 'ai.connectLocal',
      button: 'Bağlan: Ollama (llama3.2)',
      error: {
        code: 'AI_LOCAL_UNAVAILABLE',
        message: 'Local endpoint is not answering',
        details: { base_url: 'http://127.0.0.1:11434/v1', retryable: true },
      },
      copy: aiConnectLocalUnavailableError('Ollama', 'http://127.0.0.1:11434/v1'),
    },
    {
      name: 'AI_MODEL_NOT_FOUND',
      method: 'ai.connectLocal',
      button: 'Bağlan: Ollama (llama3.2)',
      error: {
        code: 'AI_MODEL_NOT_FOUND',
        message: 'Model is not served',
        details: { base_url: 'http://127.0.0.1:11434/v1', model: 'llama3.2', retryable: false },
      },
      copy: aiConnectModelNotFoundError('Ollama', 'llama3.2'),
    },
    {
      name: 'INVALID_PARAMS',
      method: 'ai.connectLocal',
      button: 'Bağlan: Ollama (llama3.2)',
      error: {
        code: 'INVALID_PARAMS',
        message: 'base_url is not a fixed loopback candidate',
        details: { field: 'base_url' },
      },
      copy: AI_CONNECT_INVALID_PARAMS_ERROR,
    },
    {
      name: 'unexpected error',
      method: 'ai.connectCli',
      button: 'Bağlan: opencode CLI',
      error: { code: 'INTERNAL_ERROR', message: 'boom', details: {} },
      copy: AI_CONNECT_UNEXPECTED_ERROR,
    },
  ];

  it.each(cases)(
    '$name: role=alert box (no inner button), list stays, focus returns to the clicked [Bağlan], connection unchanged, [Yeniden tara] clears it',
    async ({ method, button, error, copy }) => {
      const { mock, user } = await openAi();
      const region = await discoveryRows();
      mock.failNext(method, error);
      const target = within(region).getByRole('button', { name: button });
      await user.click(target);

      const alert = await within(region).findByRole('alert');
      expect(alert).toHaveTextContent(copy);
      expect(alert.textContent).not.toContain(error.message);
      expect(within(alert).queryAllByRole('button')).toEqual([]);
      // Focus returns to the clicked [Bağlan] button (re-enabled).
      await waitFor(() => expect(within(region).getByRole('button', { name: button })).toHaveFocus());
      expect(within(region).getByRole('button', { name: button })).toBeEnabled();
      // Last successful list stays visible; the connection is unchanged.
      expect(within(region).getByRole('list', { name: AI_DISCOVER_GROUP_CLI })).toBeInTheDocument();
      expect(
        within(region).getByRole('list', { name: AI_DISCOVER_GROUP_LOCAL }),
      ).toBeInTheDocument();
      expect(mock.getState().aiKey).toBeNull();
      expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument();
      expect(screen.queryByTestId('ai-key-status')).not.toBeInTheDocument();

      // Recovery: the single [Yeniden tara] clears the error on a successful scan.
      await user.click(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN }));
      await waitFor(() => expect(within(region).queryByRole('alert')).not.toBeInTheDocument());
      expect(within(region).getByRole('status')).toHaveTextContent(
        'Tarama bitti: 2 komut satırı aracı, 1 yerel model bulundu.',
      );
    },
  );

  it('maps stale discovery from the mock handlers: a removed CLI agent and a stopped local endpoint clear on rescan', async () => {
    const { mock, user } = await openAi();
    const region = await discoveryRows();

    // Agent disappeared from PATH after discovery.
    mock.setDiscoveryConfig({ cliFound: { opencode: false } });
    await user.click(within(region).getByRole('button', { name: 'Bağlan: opencode CLI' }));
    const alert = await within(region).findByRole('alert');
    expect(alert).toHaveTextContent(
      "Bağlanamadı: opencode bu cihazda artık bulunamıyor (kaldırılmış veya PATH'ten çıkarılmış olabilir). Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.",
    );
    expect(mock.getState().aiKey).toBeNull();
    await user.click(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN }));
    await waitFor(() => expect(within(region).queryByRole('alert')).not.toBeInTheDocument());
    expect(
      within(region).queryByRole('button', { name: 'Bağlan: opencode CLI' }),
    ).not.toBeInTheDocument();
    expect(within(region).getByRole('button', { name: 'Bağlan: claude CLI' })).toBeInTheDocument();

    // Local server stopped after discovery.
    mock.setDiscoveryConfig({ localEndpoints: [] });
    await user.click(within(region).getByRole('button', { name: 'Bağlan: Ollama (llama3.2)' }));
    const alert2 = await within(region).findByRole('alert');
    expect(alert2).toHaveTextContent(
      'Bağlanamadı: Ollama sunucusu http://127.0.0.1:11434/v1 adresinde artık yanıt vermiyor. Sunucunun çalıştığını kontrol edin. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.',
    );
    expect(mock.getState().aiKey).toBeNull();
    await user.click(within(region).getByRole('button', { name: AI_DISCOVER_RESCAN }));
    await waitFor(() => expect(within(region).queryByRole('alert')).not.toBeInTheDocument());
    expect(
      within(region).queryByRole('heading', { level: 3, name: AI_DISCOVER_GROUP_LOCAL }),
    ).not.toBeInTheDocument();
  });

  it('maps AI_MODEL_NOT_FOUND when the chosen model disappeared from the endpoint list', async () => {
    const { mock, user } = await openAi();
    const region = await discoveryRows();
    const localRow = rowByButton(region, 'Bağlan: Ollama (llama3.2)');
    await user.selectOptions(
      within(localRow).getByRole('combobox', { name: 'Model: Ollama' }),
      'deepseek-r1:8b',
    );
    // Rescan discovers a changed model list; the stale selection is rejected on connect.
    mock.setDiscoveryConfig({
      localEndpoints: [{ ...MOCK_LOCAL_OLLAMA, models: ['llama3.2'] }],
    });
    await user.click(within(region).getByRole('button', { name: 'Bağlan: Ollama (deepseek-r1:8b)' }));
    const alert = await within(region).findByRole('alert');
    expect(alert).toHaveTextContent(
      'Bağlanamadı: deepseek-r1:8b modeli Ollama sunucusunda artık bulunmuyor; model listesi değişmiş olabilir. Bağlantı kurulmadı. Yeniden tarayıp güncel listeden bir model seçin.',
    );
    expect(mock.getState().aiKey).toBeNull();
  });
});
