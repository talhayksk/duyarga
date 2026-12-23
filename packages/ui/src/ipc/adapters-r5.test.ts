/**
 * #33 adapters: key-status variants (CLI/local), discovery view, Ek-5 connect
 * error mapping and status bar labels. Pure unit tests on wire payloads.
 */
import { describe, expect, it } from 'vitest';
import {
  aiConnectErrorMessage,
  aiStatusBarLabel,
  toAiDiscoveryView,
  toAiKeyStatusView,
} from './adapters';

describe('round 5 adapters (#33 local AI discovery / connection kinds)', () => {
  it('builds CLI and local key status views with the fixed card lines and never a mask', () => {
    const cli = toAiKeyStatusView({
      connected: true,
      provider: null,
      connection_kind: 'cli',
      provider_label: 'CLI: opencode (kendi oturumu)',
      display_name: 'CLI: opencode (kendi oturumu)',
      model: 'cli-default',
      base_url: null,
      masked_hint: null,
      connected_at: '2026-12-21T12:10:00.000Z',
      last_used_at: null,
    });
    expect(cli.connectionKind).toBe('cli');
    expect(cli.providerLabel).toBe('CLI: opencode (kendi oturumu)');
    expect(cli.titleLine).toBe('Bağlı: CLI: opencode (kendi oturumu)');
    expect(cli.details).toEqual(['Anahtar: gerekmez', 'Son kullanım: —']);
    expect(cli.line).toBe(
      'Bağlı: CLI: opencode (kendi oturumu) • Anahtar: gerekmez • Son kullanım: —',
    );
    expect(cli.maskedKey).toBeNull();

    const local = toAiKeyStatusView({
      connected: true,
      provider: null,
      connection_kind: 'local',
      provider_label: 'Yerel model — Ollama',
      display_name: 'Yerel model — Ollama',
      model: 'llama3.2',
      base_url: 'http://127.0.0.1:11434/v1',
      masked_hint: null,
      connected_at: '2026-12-21T12:10:00.000Z',
      last_used_at: null,
    });
    expect(local.connectionKind).toBe('local');
    expect(local.titleLine).toBe('Bağlı: Yerel model — Ollama');
    expect(local.details).toEqual([
      'Adres: http://127.0.0.1:11434/v1',
      'Model: llama3.2',
      'Anahtar: gerekmez',
      'Son kullanım: —',
    ]);
    expect(local.line).toBe(
      'Bağlı: Yerel model — Ollama • Adres: http://127.0.0.1:11434/v1 • Model: llama3.2 • Anahtar: gerekmez • Son kullanım: —',
    );

    // Disconnected: no kind, no label, no line.
    const none = toAiKeyStatusView({
      connected: false,
      connection_kind: null,
      provider_label: null,
    });
    expect(none.connectionKind).toBeNull();
    expect(none.line).toBe('');
    expect(none.titleLine).toBe('');
    expect(none.details).toEqual([]);
  });

  it('keeps only found allowlisted CLI agents (allowlist order) and reachable endpoints with models', () => {
    const view = toAiDiscoveryView({
      cli_agents: [
        { id: 'gemini', display_name: 'gemini', found: true, binary_path: 'C:\\bin\\gemini.exe' },
        { id: 'codex', display_name: 'codex', found: false },
        { id: 'claude', display_name: 'claude', found: true, binary_path: 'C:\\bin\\claude.cmd' },
        {
          id: 'opencode',
          display_name: 'opencode',
          found: true,
          binary_path: 'C:\\bin\\opencode.exe',
        },
        { id: 'other', display_name: 'other', found: true },
      ],
      local_endpoints: [
        {
          id: 'ollama',
          display_name: 'Ollama',
          base_url: 'http://127.0.0.1:11434/v1',
          models: ['llama3.2', '', 'qwen2.5-coder:7b'],
        },
        { id: 'empty', display_name: 'Empty', base_url: 'http://127.0.0.1:9999/v1', models: [] },
        {
          id: 'dup',
          display_name: 'Duplicate',
          base_url: 'http://127.0.0.1:11434/v1',
          models: ['x'],
        },
        {
          id: 'lmstudio',
          display_name: 'LM Studio',
          base_url: 'http://127.0.0.1:1234/v1',
          models: ['local-model'],
        },
      ],
    });
    expect(view.cliAgents.map((agent) => agent.id)).toEqual(['opencode', 'claude', 'gemini']);
    expect(view.cliAgents[0]).toEqual({ id: 'opencode', displayName: 'opencode' });
    expect(view.localEndpoints).toEqual([
      {
        id: 'ollama',
        displayName: 'Ollama',
        baseUrl: 'http://127.0.0.1:11434/v1',
        models: ['llama3.2', 'qwen2.5-coder:7b'],
      },
      {
        id: 'lmstudio',
        displayName: 'LM Studio',
        baseUrl: 'http://127.0.0.1:1234/v1',
        models: ['local-model'],
      },
    ]);
    expect(toAiDiscoveryView(null)).toEqual({ cliAgents: [], localEndpoints: [] });
    expect(toAiDiscoveryView({ cli_agents: [], local_endpoints: [] })).toEqual({
      cliAgents: [],
      localEndpoints: [],
    });
  });

  it('maps connect errors to the Ek-5 copy (what happened + what did not change) without leaking diagnostics', () => {
    expect(
      aiConnectErrorMessage({ code: 'AI_CLI_NOT_FOUND', message: 'not on PATH' }, { agent: 'opencode' }),
    ).toBe(
      "Bağlanamadı: opencode bu cihazda artık bulunamıyor (kaldırılmış veya PATH'ten çıkarılmış olabilir). Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.",
    );
    expect(
      aiConnectErrorMessage({ code: 'AI_CLI_FAILED', message: 'spawn failed' }, { agent: 'claude' }),
    ).toBe(
      "Bağlanamadı: claude CLI'si başlatılamadı. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi. CLI'yi bir terminalde çalıştırmayı deneyin.",
    );
    expect(
      aiConnectErrorMessage(
        { code: 'AI_LOCAL_UNAVAILABLE', message: 'no answer' },
        { displayName: 'Ollama', baseUrl: 'http://127.0.0.1:11434/v1' },
      ),
    ).toBe(
      'Bağlanamadı: Ollama sunucusu http://127.0.0.1:11434/v1 adresinde artık yanıt vermiyor. Sunucunun çalıştığını kontrol edin. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.',
    );
    expect(
      aiConnectErrorMessage(
        { code: 'AI_MODEL_NOT_FOUND', message: 'missing model' },
        { displayName: 'Ollama', model: 'llama3.2' },
      ),
    ).toBe(
      'Bağlanamadı: llama3.2 modeli Ollama sunucusunda artık bulunmuyor; model listesi değişmiş olabilir. Bağlantı kurulmadı. Yeniden tarayıp güncel listeden bir model seçin.',
    );
    expect(aiConnectErrorMessage({ code: 'INVALID_PARAMS', message: 'bad field' }, {})).toBe(
      'Bağlanamadı: seçilen araç veya adres geçersiz. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.',
    );
    expect(aiConnectErrorMessage({ code: 'DB_ERROR', message: 'sqlite failed' }, {})).toBe(
      'Bağlanamadı: beklenmeyen bir hata oluştu. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.',
    );
    expect(aiConnectErrorMessage(new Error('random'), {})).toBe(
      'Bağlanamadı: beklenmeyen bir hata oluştu. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.',
    );
  });

  it('derives the status bar label for BYOK, CLI and local connections (and the loading fallback)', () => {
    const connected = (kind: 'byok' | 'cli' | 'local', label: string) =>
      toAiKeyStatusView({ connected: true, connection_kind: kind, provider_label: label });
    expect(aiStatusBarLabel(false, undefined, null)).toBe('AI: Bağlı değil —');
    expect(aiStatusBarLabel(true, connected('byok', 'OpenAI'), 'openai')).toBe('AI: Bağlı (OpenAI)');
    expect(
      aiStatusBarLabel(true, connected('cli', 'CLI: opencode (kendi oturumu)'), 'cli:opencode'),
    ).toBe('AI: Bağlı (opencode CLI)');
    expect(
      aiStatusBarLabel(
        true,
        connected('local', 'Yerel model — Ollama'),
        'local:http://127.0.0.1:11434/v1',
      ),
    ).toBe('AI: Bağlı (Yerel model — Ollama)');
    // While `ai.keyStatus` is loading the bootstrap provider ref still yields a sensible label.
    expect(aiStatusBarLabel(true, undefined, 'cli:claude')).toBe('AI: Bağlı (claude CLI)');
    expect(aiStatusBarLabel(true, undefined, 'openai')).toBe('AI: Bağlı (OpenAI)');
    expect(aiStatusBarLabel(true, undefined, null)).toBe('AI: Bağlı');
  });
});
