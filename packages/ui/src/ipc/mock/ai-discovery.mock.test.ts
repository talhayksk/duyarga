/**
 * #33 MockTransport handlers for `ai.discover`, `ai.connectCli`,
 * `ai.connectLocal` and the multi-kind `ai.keyStatus` / `ai.keyRemove` —
 * BE-shaped validation and responses (architecture §12.2).
 */
import { describe, expect, it } from 'vitest';
import { MockTransport } from './MockTransport';
import { MOCK_LOCAL_LMSTUDIO, MOCK_LOCAL_OLLAMA } from './fixtures';

function createMock(): MockTransport {
  return new MockTransport({ now: () => new Date('2026-12-21T11:05:00.000Z'), latencyMs: 0, autoTick: false });
}

async function call(mock: MockTransport, method: string, params: Record<string, unknown> = {}) {
  return (await mock.call({ id: `req-${method}`, method, params })) as {
    result?: Record<string, unknown>;
    error?: { code: string; details?: Record<string, unknown> };
  };
}

describe('#33 mock ai.discover / connect', () => {
  it('discover needs no consent, lists all four CLI agents in allowlist order (found flag) and only reachable local endpoints', async () => {
    const mock = createMock();
    const res = await call(mock, 'ai.discover');
    expect(res.error).toBeUndefined();
    const agents = res.result!.cli_agents as Array<Record<string, unknown>>;
    expect(agents.map((a) => a.id)).toEqual(['opencode', 'claude', 'codex', 'gemini']);
    expect(agents.map((a) => a.found)).toEqual([true, true, false, false]);
    expect(agents[0]!.binary_path).toContain('opencode.exe');
    expect(agents[2]).not.toHaveProperty('binary_path');
    expect(res.result!.local_endpoints).toEqual([MOCK_LOCAL_OLLAMA]);

    // Injectable variants: none found, multiple endpoints.
    mock.setDiscoveryConfig({
      cliFound: { opencode: false, claude: false, codex: false, gemini: false },
      localEndpoints: [],
    });
    const none = await call(mock, 'ai.discover');
    expect((none.result!.cli_agents as Array<Record<string, unknown>>).every((a) => a.found === false)).toBe(true);
    expect(none.result!.local_endpoints).toEqual([]);

    mock.setDiscoveryConfig({
      cliFound: { opencode: true, claude: true, codex: true },
      localEndpoints: [MOCK_LOCAL_OLLAMA, MOCK_LOCAL_LMSTUDIO],
    });
    const multi = await call(mock, 'ai.discover');
    expect((multi.result!.cli_agents as Array<Record<string, unknown>>).filter((a) => a.found).map((a) => a.id)).toEqual([
      'opencode',
      'claude',
      'codex',
    ]);
    expect((multi.result!.local_endpoints as Array<Record<string, unknown>>).map((e) => e.base_url)).toEqual([
      'http://127.0.0.1:11434/v1',
      'http://127.0.0.1:1234/v1',
    ]);
  });

  it('keyStatus starts disconnected with the new fields null; connectCli validates the allowlist/PATH and stores a keyless CLI connection', async () => {
    const mock = createMock();
    const initial = await call(mock, 'ai.keyStatus');
    expect(initial.result).toEqual({
      connected: false,
      provider: null,
      connection_kind: null,
      provider_label: null,
      display_name: null,
      model: null,
      base_url: null,
      masked_hint: null,
      connected_at: null,
      last_used_at: null,
    });

    const events: unknown[] = [];
    mock.subscribe((name, payload) => {
      if (name === 'evt.ai.updated') events.push(payload);
    });

    const bad = await call(mock, 'ai.connectCli', { agent_id: 'bash' });
    expect(bad.error?.code).toBe('INVALID_PARAMS');
    const notFound = await call(mock, 'ai.connectCli', { agent_id: 'codex' });
    expect(notFound.error?.code).toBe('AI_CLI_NOT_FOUND');
    expect(notFound.error?.details).toMatchObject({ agent_id: 'codex', retryable: false });
    expect(mock.getState().aiKey).toBeNull();

    const ok = await call(mock, 'ai.connectCli', { agent_id: 'opencode' });
    expect(ok.result).toMatchObject({
      connected: true,
      provider: null,
      connection_kind: 'cli',
      provider_label: 'CLI: opencode (kendi oturumu)',
      display_name: 'CLI: opencode (kendi oturumu)',
      model: 'cli-default',
      base_url: null,
      masked_hint: null,
    });
    expect(mock.getState().aiKey).toMatchObject({
      kind: 'cli',
      provider: 'cli:opencode',
      maskedKey: null,
      model: 'cli-default',
    });
    expect(events).toEqual([{ ai_call_id: null, status: 'connected' }]);

    // keyStatus works without a privacy consent (no consent gate for these commands).
    const status = await call(mock, 'ai.keyStatus');
    expect(status.result).toMatchObject({ connected: true, connection_kind: 'cli', masked_hint: null });

    // keyRemove (existing consent gate as before) works for CLI too; a second
    // remove reports removed:false because the single connection is gone.
    await call(mock, 'consents.grant', {
      kind: 'privacy_onboarding',
      text_id: 'privacy.v1',
      text_version: '1.0',
      text_sha256: 'a'.repeat(64),
      subject_label: 'yerel kullanıcı',
    });
    const removed = await call(mock, 'ai.keyRemove');
    expect(removed.result).toEqual({ removed: true, connected: false });
    const again = await call(mock, 'ai.keyRemove');
    expect(again.result).toEqual({ removed: false, connected: false });
  });

  it('connectLocal validates the fixed loopback candidates, endpoint reachability and the model list; stores base_url + model', async () => {
    const mock = createMock();
    for (const baseUrl of [
      'https://127.0.0.1:11434/v1',
      'http://localhost:11434/v1',
      'http://127.0.0.1:11435/v1',
      'http://127.0.0.1:11434/v1/chat/completions',
      'http://10.0.0.5:11434/v1',
    ]) {
      const bad = await call(mock, 'ai.connectLocal', { base_url: baseUrl, model: 'llama3.2' });
      expect(bad.error?.code, baseUrl).toBe('INVALID_PARAMS');
    }
    // LM Studio is a candidate but not reachable in the default sample.
    const unreachable = await call(mock, 'ai.connectLocal', {
      base_url: 'http://127.0.0.1:1234/v1',
      model: 'local-model',
    });
    expect(unreachable.error?.code).toBe('AI_LOCAL_UNAVAILABLE');
    expect(unreachable.error?.details).toMatchObject({
      base_url: 'http://127.0.0.1:1234/v1',
      retryable: true,
    });

    const badModel = await call(mock, 'ai.connectLocal', {
      base_url: 'http://127.0.0.1:11434/v1',
      model: 'yok-model',
    });
    expect(badModel.error?.code).toBe('AI_MODEL_NOT_FOUND');
    expect(badModel.error?.details).toMatchObject({
      base_url: 'http://127.0.0.1:11434/v1',
      model: 'yok-model',
      retryable: false,
    });
    const emptyModel = await call(mock, 'ai.connectLocal', {
      base_url: 'http://127.0.0.1:11434/v1',
      model: '',
    });
    expect(emptyModel.error?.code).toBe('AI_MODEL_NOT_FOUND');

    const ok = await call(mock, 'ai.connectLocal', {
      base_url: 'http://127.0.0.1:11434/v1',
      model: 'qwen2.5-coder:7b',
    });
    expect(ok.result).toMatchObject({
      connected: true,
      provider: null,
      connection_kind: 'local',
      provider_label: 'Yerel model — Ollama',
      display_name: 'Yerel model — Ollama',
      model: 'qwen2.5-coder:7b',
      base_url: 'http://127.0.0.1:11434/v1',
      masked_hint: null,
    });
    expect(mock.getState().aiKey).toMatchObject({
      kind: 'local',
      provider: 'local:http://127.0.0.1:11434/v1',
      maskedKey: null,
      model: 'qwen2.5-coder:7b',
    });

    // Switching to a BYOK key replaces the single local connection (and vice versa).
    await mock.call({
      id: 'seed-consent',
      method: 'consents.grant',
      params: {
        kind: 'privacy_onboarding',
        text_id: 'privacy.v1',
        text_version: '1.0',
        text_sha256: 'a'.repeat(64),
        subject_label: 'yerel kullanıcı',
      },
    });
    const byok = await call(mock, 'ai.keySet', {
      provider: 'openai',
      api_key: 'sk-test-1234-7kQ2',
      model: 'gpt-4o-mini',
    });
    expect(byok.result).toMatchObject({
      connected: true,
      provider: 'openai',
      connection_kind: 'byok',
      provider_label: 'OpenAI',
      masked_hint: '••••••••7kQ2',
      base_url: null,
    });
    expect(mock.getState().aiKey).toMatchObject({ kind: 'byok', provider: 'openai' });

    const backToLocal = await call(mock, 'ai.connectLocal', {
      base_url: 'http://127.0.0.1:11434/v1',
      model: 'llama3.2',
    });
    expect(backToLocal.result).toMatchObject({ connection_kind: 'local', masked_hint: null });
    expect(mock.getState().aiKey).toMatchObject({ kind: 'local', maskedKey: null });
  });

  it('connectAi seeds CLI/local connections for tests; prepareAi returns the E-13 destination label and null provider for non-BYOK', async () => {
    const mock = createMock();
    await call(mock, 'consents.grant', {
      kind: 'privacy_onboarding',
      text_id: 'privacy.v1',
      text_version: '1.0',
      text_sha256: 'a'.repeat(64),
      subject_label: 'yerel kullanıcı',
    });
    mock.seedCompletedScan();
    const finding = (await call(mock, 'findings.list', { session_id: mock.getState().sessionIds[0], limit: 50 }))
      .result!.items as Array<{ finding_id: string; title: string }>;
    const critical = finding.find((f) => f.title.includes('BinaryFormatter'))!;

    mock.connectAi({ kind: 'cli', agentId: 'opencode' });
    const cliCall = await call(mock, 'fix.prepareAi', { finding_id: critical.finding_id, mode: 'solve' });
    expect(cliCall.result).toMatchObject({
      provider: null,
      connection_kind: 'cli',
      provider_label: "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)",
      display_name: "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)",
      model: 'cli-default',
    });

    mock.connectAi({ kind: 'local', endpoint: MOCK_LOCAL_OLLAMA, model: 'llama3.2' });
    const localCall = await call(mock, 'fix.prepareAi', { finding_id: critical.finding_id, mode: 'solve' });
    expect(localCall.result).toMatchObject({
      provider: null,
      connection_kind: 'local',
      provider_label: 'Yerel model — Ollama (veri cihazdan çıkmaz)',
      display_name: 'Yerel model — Ollama (veri cihazdan çıkmaz)',
      model: 'llama3.2',
    });

    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234-7kQ2' });
    const byokCall = await call(mock, 'fix.prepareAi', { finding_id: critical.finding_id, mode: 'solve' });
    expect(byokCall.result).toMatchObject({
      provider: 'openai',
      connection_kind: 'byok',
      provider_label: 'OpenAI',
      display_name: 'OpenAI',
      model: 'gpt-4o-mini',
    });
  });
});
