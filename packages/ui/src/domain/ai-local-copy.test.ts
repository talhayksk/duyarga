/**
 * #33 fixed copy helpers (UX addendum Ek-3..Ek-7): scan summary, connect
 * announcements, E-13 destination labels + CLI note, disconnect/switch bodies
 * and agent parsing from the server labels.
 */
import { describe, expect, it } from 'vitest';
import {
  AI_DISCONNECT_BODY,
  aiDisconnectBody,
  aiSwitchBody,
  cliAgentFromLabel,
  cliCardNote,
  cliContextNote,
  cliPossessive,
  connectedAnnouncement,
  connectingStatusText,
  contextBody,
  contextDestinationLabel,
  discoverySummary,
  localServerName,
} from './decisions';

describe('#33 AI discovery copy helpers', () => {
  it('summarises scan results in one sentence (found / partial / none)', () => {
    expect(discoverySummary(2, 1)).toBe('Tarama bitti: 2 komut satırı aracı, 1 yerel model bulundu.');
    expect(discoverySummary(1, 0)).toBe('Tarama bitti: 1 komut satırı aracı bulundu.');
    expect(discoverySummary(0, 2)).toBe('Tarama bitti: 2 yerel model bulundu.');
    expect(discoverySummary(0, 0)).toBe('Tarama bitti: kurulu AI aracı veya yerel model bulunamadı.');
  });

  it('builds the connecting and connected live announcements', () => {
    expect(connectingStatusText('CLI: opencode')).toBe('Bağlanıyor… CLI: opencode');
    expect(connectingStatusText('Yerel model — Ollama (llama3.2)')).toBe(
      'Bağlanıyor… Yerel model — Ollama (llama3.2)',
    );
    // #38 UX-20: the top announcement is only a short confirmation with the provider label.
    expect(connectedAnnouncement('CLI: opencode (kendi oturumu)')).toBe(
      'Bağlantı kuruldu: CLI: opencode (kendi oturumu)',
    );
    expect(connectedAnnouncement('Yerel model - Ollama')).toBe(
      'Bağlantı kuruldu: Yerel model - Ollama',
    );
  });

  it('parses the agent and server name from connection labels', () => {
    expect(cliAgentFromLabel('CLI: opencode (kendi oturumu)')).toBe('opencode');
    expect(cliAgentFromLabel('CLI: claude (kendi oturumu)')).toBe('claude');
    expect(cliAgentFromLabel('CLI: opencode (kendi oturumu — opencode\'un yapılandırdığı sağlayıcı)')).toBe(
      'opencode',
    );
    expect(cliAgentFromLabel('OpenAI')).toBeNull();
    expect(cliAgentFromLabel(null)).toBeNull();
    expect(localServerName('Yerel model — Ollama')).toBe('Ollama');
    expect(localServerName('Yerel model — LM Studio')).toBe('LM Studio');
    expect(localServerName('Yerel model - Ollama')).toBe('Ollama');
    expect(localServerName(null)).toBe('Yerel sunucu');
  });

  it('builds the E-13 destination label and body per connection kind (BYOK unchanged)', () => {
    expect(contextDestinationLabel('byok', 'OpenAI')).toBe('OpenAI');
    expect(contextDestinationLabel('cli', 'CLI: opencode (kendi oturumu)')).toBe(
      "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)",
    );
    // Already-disclosed labels from the core pass through unchanged.
    expect(
      contextDestinationLabel('cli', "CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)"),
    ).toBe("CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı)");
    expect(contextDestinationLabel('cli', 'CLI: claude (kendi oturumu)')).toBe(
      "CLI: claude (kendi oturumu — claude'un yapılandırdığı sağlayıcı)",
    );
    expect(contextDestinationLabel('local', 'Yerel model — Ollama')).toBe(
      'Yerel model — Ollama (veri cihazdan çıkmaz)',
    );
    expect(contextDestinationLabel('local', 'Yerel model — Ollama (veri cihazdan çıkmaz)')).toBe(
      'Yerel model — Ollama (veri cihazdan çıkmaz)',
    );

    expect(contextBody('byok', 'OpenAI')).toBe(
      'Aşağıdaki içerik OpenAI sağlayıcısına gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.',
    );
    expect(contextBody('cli', contextDestinationLabel('cli', 'CLI: opencode (kendi oturumu)'))).toBe(
      "Aşağıdaki içerik CLI: opencode (kendi oturumu — opencode'un yapılandırdığı sağlayıcı) üzerinden gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.",
    );
    expect(contextBody('local', contextDestinationLabel('local', 'Yerel model — Ollama'))).toBe(
      'Aşağıdaki içerik Yerel model — Ollama (veri cihazdan çıkmaz) sunucusuna gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.',
    );
    expect(cliContextNote('opencode')).toBe(
      "Bu çağrı opencode CLI'si ile yapılır; yalnız onayladığınız içerik opencode'a verilir, opencode kendi yapılandırdığınız sağlayıcıyı kullanır.",
    );
    expect(cliContextNote('claude')).toContain("claude CLI'si ile yapılır");
  });

  it('builds the per-kind card notes and disconnect bodies (BYOK body unchanged)', () => {
    expect(cliPossessive('opencode')).toBe("opencode'un");
    expect(cliPossessive('codex')).toBe("codex'in");
    expect(cliPossessive('gemini')).toBe("gemini'nin");
    expect(cliCardNote('opencode')).toBe(
      "Çağrılar opencode CLI'si ile, sizin oturumunuzla yapılır. Duyarga opencode'un oturum veya anahtar dosyalarını okumaz; opencode kendi yapılandırdığınız sağlayıcıyı kullanır.",
    );

    expect(aiDisconnectBody('byok', {})).toBe(AI_DISCONNECT_BODY);
    expect(aiDisconnectBody(null, {})).toBe(AI_DISCONNECT_BODY);
    expect(AI_DISCONNECT_BODY).toBe(
      'AI bağlantısı kesilsin mi? Kesildikten sonra yeni AI çağrısı yapılmaz; AI gerektiren eylemler kapanır.',
    );
    expect(aiDisconnectBody('cli', { agent: 'opencode' })).toBe(
      "AI bağlantısı kesilsin mi? Kesildikten sonra yeni AI çağrısı yapılmaz; AI gerektiren eylemler kapanır. opencode CLI'si ve kendi oturumunuz değişmez; Duyarga yalnız kendi bağlantısını keser.",
    );
    expect(aiDisconnectBody('local', { serverName: 'Ollama' })).toBe(
      'AI bağlantısı kesilsin mi? Kesildikten sonra yeni AI çağrısı yapılmaz; AI gerektiren eylemler kapanır. Yerel sunucu (Ollama) durdurulmaz; Duyarga yalnız kendi bağlantısını keser.',
    );
  });

  it('builds the switch confirmation body', () => {
    expect(aiSwitchBody('OpenAI', 'CLI: opencode (kendi oturumu)')).toBe(
      'Şu anki bağlantı: OpenAI. Bunun yerine CLI: opencode (kendi oturumu) bağlanacak; Duyarga tek seferde tek AI bağlantısı kullanır. Her AI çağrısı için bağlam onayı yine ayrıca istenir.',
    );
    expect(aiSwitchBody('CLI: opencode (kendi oturumu)', 'Yerel model — Ollama')).toBe(
      'Şu anki bağlantı: CLI: opencode (kendi oturumu). Bunun yerine Yerel model — Ollama bağlanacak; Duyarga tek seferde tek AI bağlantısı kullanır. Her AI çağrısı için bağlam onayı yine ayrıca istenir.',
    );
  });
});
