/**
 * #33 — E-07 connected card variants (BYOK unchanged, CLI, local), the
 * per-kind disconnect confirmation, status bar labels for every connection
 * kind, `evt.ai.updated` refresh and switch-confirmation from BYOK.
 */
import { describe, expect, it } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderApp, createMock, seedReady, setRoute } from '../../test/renderApp';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { MOCK_LOCAL_LMSTUDIO, MOCK_LOCAL_OLLAMA } from '../../ipc/mock/fixtures';
import type { EventListener, IpcRequest, Transport } from '../../ipc/contract';
import { EVENTS } from '../../ipc/contract';
import { App } from '../../app/App';
import {
  AI_DISCONNECT_BODY,
  AI_DISCONNECTED_NOTICE,
  AI_DISCONNECT_TITLE,
  AI_DISCOVER_GROUP_CLI,
  AI_DISCOVER_HEADING,
  AI_SETTINGS_EMPTY_COPY,
  AI_SWITCH_TITLE,
  aiDisconnectBody,
} from '../../domain/decisions';

class RecordingTransport implements Transport {
  readonly methods: string[] = [];

  constructor(private readonly inner: Transport) {}

  call(request: IpcRequest): Promise<unknown> {
    this.methods.push(request.method);
    return this.inner.call(request);
  }

  subscribe(listener: EventListener): () => void {
    return this.inner.subscribe(listener);
  }
}

async function discoveryRows(): Promise<HTMLElement> {
  const region = await screen.findByRole('region', { name: AI_DISCOVER_HEADING });
  await within(region).findByRole('list', { name: AI_DISCOVER_GROUP_CLI });
  return region;
}

describe('#33 E-07 connected card variants and disconnect copy', () => {
  it('BYOK card and disconnect body are unchanged; disconnect focuses the page heading, updates the status bar and keeps the list (no auto rescan)', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const recording = new RecordingTransport(mock);
    setRoute('/settings/ai');
    const user2 = userEvent.setup();
    render(<App transport={recording} />);

    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    const heading = await screen.findByTestId('ai-key-status');
    expect(heading).toHaveTextContent(
      'Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —',
    );
    expect(screen.getByText('Model: gpt-4o-mini')).toBeInTheDocument();
    expect(
      screen.getByText(/Anahtar yalnızca işletim sisteminin kimlik bilgisi kasasında saklanır/),
    ).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText('AI: Bağlı (OpenAI)')).toBeInTheDocument());
    const region = await discoveryRows();
    const discoveriesBefore = recording.methods.filter((m) => m === 'ai.discover').length;

    // Disconnect confirmation: BYOK body unchanged.
    await user2.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: AI_DISCONNECT_TITLE });
    expect(within(dialog).getByText(AI_DISCONNECT_BODY)).toBeInTheDocument();
    await user2.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiKey).not.toBeNull();

    await user2.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog2 = await screen.findByRole('dialog', { name: AI_DISCONNECT_TITLE });
    await user2.click(within(dialog2).getByRole('button', { name: 'Bağlantıyı kes' }));

    expect(await screen.findByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
    expect(screen.getByText(AI_DISCONNECTED_NOTICE)).toHaveAttribute('role', 'status');
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: 'AI anahtarı' })).toHaveFocus(),
    );
    expect(mock.getState().aiKey).toBeNull();
    await waitFor(() => expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();
    // Rows returned to [Bağlan]; the list stays as-is (scanning is manual now).
    await waitFor(() =>
      expect(
        within(region).getByRole('button', { name: 'Bağlan: opencode CLI' }),
      ).toBeInTheDocument(),
    );
    expect(screen.queryByTestId('ai-key-status')).not.toBeInTheDocument();
    expect(recording.methods.filter((m) => m === 'ai.discover').length).toBe(discoveriesBefore);
    expect(within(region).queryByRole('alert')).not.toBeInTheDocument();
    // No raw key leaks into the page after disconnect.
    expect(document.body.textContent).not.toContain('sk-test-1234-7kQ2');
  });

  it('CLI card shows "Anahtar: gerekmez" (no mask) and the CLI note; disconnect body names the CLI and its session staying intact', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ kind: 'cli', agentId: 'opencode' });
    const { user } = renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });

    const heading = await screen.findByTestId('ai-key-status');
    expect(heading).toHaveTextContent('Bağlı: CLI: opencode (kendi oturumu)');
    const card = heading.closest('section')!;
    expect(card).not.toHaveTextContent('••••');
    expect(card).toHaveTextContent('Anahtar: gerekmez');
    expect(card).toHaveTextContent('Son kullanım: —');
    expect(card).toHaveTextContent(
      "Çağrılar opencode CLI'si ile, sizin oturumunuzla yapılır. Duyarga opencode'un oturum veya anahtar dosyalarını okumaz; opencode kendi yapılandırdığınız sağlayıcıyı kullanır.",
    );
    await waitFor(() => expect(screen.getByText('AI: Bağlı (opencode CLI)')).toBeInTheDocument());
    const region = await discoveryRows();
    expect(within(region).getByText('Bağlı')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: AI_DISCONNECT_TITLE });
    expect(within(dialog).getByText(aiDisconnectBody('cli', { agent: 'opencode' }))).toHaveTextContent(
      "opencode CLI'si ve kendi oturumunuz değişmez; Duyarga yalnız kendi bağlantısını keser.",
    );
    await user.click(within(dialog).getByRole('button', { name: 'Bağlantıyı kes' }));

    expect(await screen.findByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
    expect(screen.getByText(AI_DISCONNECTED_NOTICE)).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: 'AI anahtarı' })).toHaveFocus(),
    );
    expect(mock.getState().aiKey).toBeNull();
    await waitFor(() => expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument());
    expect(
      await within(region).findByRole('button', { name: 'Bağlan: opencode CLI' }),
    ).toBeInTheDocument();
    expect(within(region).getAllByText('Kurulu — CLI, kendi oturumunuz')).toHaveLength(2);
  });

  it('local card shows the address, model and "Anahtar: gerekmez"; disconnect body says the local server keeps running', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ kind: 'local', endpoint: MOCK_LOCAL_OLLAMA, model: 'llama3.2' });
    const { user } = renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });

    const heading = await screen.findByTestId('ai-key-status');
    expect(heading).toHaveTextContent('Bağlı: Yerel model — Ollama');
    const card = heading.closest('section')!;
    expect(card).not.toHaveTextContent('••••');
    expect(card).toHaveTextContent('Adres: http://127.0.0.1:11434/v1');
    expect(card).toHaveTextContent('Model: llama3.2');
    expect(card).toHaveTextContent('Anahtar: gerekmez');
    expect(card).toHaveTextContent('Son kullanım: —');
    expect(card).toHaveTextContent(
      'Çağrılar yalnız bu cihazdaki sunucuya gider; veri cihazdan çıkmaz.',
    );
    await waitFor(() =>
      expect(screen.getByText('AI: Bağlı (Yerel model — Ollama)')).toBeInTheDocument(),
    );

    await user.click(screen.getByRole('button', { name: 'Bağlantıyı kes' }));
    const dialog = await screen.findByRole('dialog', { name: AI_DISCONNECT_TITLE });
    expect(
      within(dialog).getByText(aiDisconnectBody('local', { serverName: 'Ollama' })),
    ).toHaveTextContent('Yerel sunucu (Ollama) durdurulmaz; Duyarga yalnız kendi bağlantısını keser.');
    await user.click(within(dialog).getByRole('button', { name: 'Bağlantıyı kes' }));

    expect(await screen.findByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: 'AI anahtarı' })).toHaveFocus(),
    );
    expect(mock.getState().aiKey).toBeNull();
    await waitFor(() => expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument());
  });

  it('switching from BYOK to a CLI shows the current BYOK label in the confirmation and replaces the connection (no key mask remains)', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const { user } = renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    await discoveryRows();

    await user.click(screen.getByRole('button', { name: 'Bağlan: claude CLI' }));
    const dialog = await screen.findByRole('dialog', { name: AI_SWITCH_TITLE });
    expect(
      within(dialog).getByText(
        /Şu anki bağlantı: OpenAI\. Bunun yerine CLI: claude \(kendi oturumu\) bağlanacak; Duyarga tek seferde tek AI bağlantısı kullanır\./,
      ),
    ).toBeInTheDocument();
    expect(dialog.textContent).not.toContain('Model:');
    await user.click(within(dialog).getByRole('button', { name: 'Bağlan' }));

    await waitFor(() =>
      expect(screen.getByTestId('ai-key-status')).toHaveTextContent(
        'Bağlı: CLI: claude (kendi oturumu)',
      ),
    );
    expect(mock.getState().aiKey).toMatchObject({
      kind: 'cli',
      provider: 'cli:claude',
      maskedKey: null,
      model: 'cli-default',
    });
    expect(screen.getByTestId('ai-key-status').closest('section')).not.toHaveTextContent('••••');
    await waitFor(() => expect(screen.getByText('AI: Bağlı (claude CLI)')).toBeInTheDocument());
  });

  it('a connect error during a switch keeps the current connection and focuses the clicked row [Bağlan]', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const { user } = renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    const region = await discoveryRows();
    const cliButton = within(region).getByRole('button', { name: 'Bağlan: opencode CLI' });

    mock.failNext('ai.connectCli', {
      code: 'AI_CLI_NOT_FOUND',
      message: 'CLI agent opencode is not on PATH',
      details: { agent_id: 'opencode', retryable: false },
    });
    await user.click(cliButton);
    const dialog = await screen.findByRole('dialog', { name: AI_SWITCH_TITLE });
    await user.click(within(dialog).getByRole('button', { name: 'Bağlan' }));

    const alert = await within(region).findByRole('alert');
    expect(alert).toHaveTextContent(
      "Bağlanamadı: opencode bu cihazda artık bulunamıyor (kaldırılmış veya PATH'ten çıkarılmış olabilir). Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.",
    );
    await waitFor(() =>
      expect(within(region).getByRole('button', { name: 'Bağlan: opencode CLI' })).toHaveFocus(),
    );
    // The BYOK connection is still active and unchanged.
    expect(mock.getState().aiKey).toMatchObject({
      kind: 'byok',
      provider: 'openai',
      maskedKey: '••••••••7kQ2',
    });
    expect(screen.getByTestId('ai-key-status')).toHaveTextContent(
      'Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —',
    );
    await waitFor(() => expect(screen.getByText('AI: Bağlı (OpenAI)')).toBeInTheDocument());
    expect(within(region).getByRole('list', { name: AI_DISCOVER_GROUP_CLI })).toBeInTheDocument();
  });

  it('refreshes the card, status bar and discovery rows from evt.ai.updated', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/settings/ai');
    await screen.findByRole('heading', { level: 1, name: 'AI anahtarı' });
    const region = await discoveryRows();
    expect(screen.queryByTestId('ai-key-status')).not.toBeInTheDocument();

    await act(async () => {
      mock.connectAi({ kind: 'cli', agentId: 'claude' });
      mock.emit(EVENTS.aiUpdated, { ai_call_id: null, status: 'connected' });
    });
    await waitFor(() =>
      expect(screen.getByTestId('ai-key-status')).toHaveTextContent(
        'Bağlı: CLI: claude (kendi oturumu)',
      ),
    );
    await waitFor(() => expect(screen.getByText('AI: Bağlı (claude CLI)')).toBeInTheDocument());
    const rows = within(
      within(region).getByRole('list', { name: AI_DISCOVER_GROUP_CLI }),
    ).getAllByRole('listitem');
    expect(rows[1]).toHaveTextContent('Bağlı — CLI, kendi oturumunuz');
    expect(within(rows[0]!).getByRole('button', { name: 'Bağlan: opencode CLI' })).toBeEnabled();

    await act(async () => {
      mock.connectAi({ kind: 'local', endpoint: MOCK_LOCAL_LMSTUDIO, model: 'local-model' });
      mock.emit(EVENTS.aiUpdated, { ai_call_id: null, status: 'connected' });
    });
    await waitFor(() =>
      expect(screen.getByTestId('ai-key-status')).toHaveTextContent(
        'Bağlı: Yerel model — LM Studio',
      ),
    );
    await waitFor(() =>
      expect(screen.getByText('AI: Bağlı (Yerel model — LM Studio)')).toBeInTheDocument(),
    );

    await act(async () => {
      await mock.call({ id: 'ext-remove', method: 'ai.keyRemove', params: {} });
      mock.emit(EVENTS.aiUpdated, { ai_call_id: null, status: 'disconnected' });
    });
    expect(await screen.findByText(AI_SETTINGS_EMPTY_COPY)).toBeInTheDocument();
    expect(screen.queryByTestId('ai-key-status')).not.toBeInTheDocument();
    await waitFor(() => expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument());
    await waitFor(() =>
      expect(within(region).getByRole('button', { name: 'Bağlan: claude CLI' })).toBeEnabled(),
    );
  });
});

describe('#33 E-04 status bar labels', () => {
  it.each([
    {
      kind: 'cli' as const,
      seed: (m: MockTransport) => m.connectAi({ kind: 'cli', agentId: 'opencode' }),
      label: 'AI: Bağlı (opencode CLI)',
    },
    {
      kind: 'local' as const,
      seed: (m: MockTransport) => m.connectAi({ kind: 'local', endpoint: MOCK_LOCAL_OLLAMA, model: 'llama3.2' }),
      label: 'AI: Bağlı (Yerel model — Ollama)',
    },
    {
      kind: 'byok' as const,
      seed: (m: MockTransport) => m.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' }),
      label: 'AI: Bağlı (OpenAI)',
    },
  ])('shows "$label" in the shell status bar for a $kind connection (fresh app / relaunch)', async ({ seed, label }) => {
    const mock = createMock();
    await seedReady(mock);
    seed(mock);
    renderApp(mock, '/');
    expect(await screen.findByText(label)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'AI anahtarı bağla' })).not.toBeInTheDocument();
  });

  it('keeps "AI: Bağlı değil —" with the [AI anahtarı bağla] link and sends no ai.keyStatus request while disconnected', async () => {
    const mock = createMock();
    await seedReady(mock);
    const recording = new RecordingTransport(mock);
    render(<App transport={recording} />);
    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
    expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();
    expect(recording.methods.filter((method) => method === 'ai.keyStatus')).toEqual([]);
  });
});
