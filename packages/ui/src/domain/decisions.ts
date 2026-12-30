/**
 * Fixed Turkish copy for the interactive decision, BYOK AI and approved-fix
 * flows (#06 / #07 / #08). Strings follow UX §8.5 verbatim where the spec fixes
 * them; screens never invent synonyms for the finding status dictionary.
 */
import type { AiConnectionKind } from '../ipc/contract';

/* ----------------------------- #06 decisions ----------------------------- */

export const DECISION_LABELS = {
  solve: 'Çöz',
  leave: 'Öyle kalsın / Dokunma',
  applyOwn: 'Kendi önerimi uygula',
  acceptRisk: 'Risk kabul edildi olarak işaretle',
  undo: 'Kararı geri al',
} as const;

export const DECISION_HINTS = {
  solve: "AI bağlıysa düzeltme diff'i önerilir; onaylarsanız uygulanır ve yeniden taranır.",
  leave: "Dosyaya dokunulmaz; bulgu 'dokunulmadı (kullanıcı kararı)' olarak raporda kalır.",
  applyOwn:
    "Çözüm talimatınızı siz yazın; AI varsa diff'e çevrilir, yoksa diff'i kendiniz düzenlersiniz.",
  acceptRisk: 'Dosya değişmez; bulgu kapatılmış sayılmaz.',
} as const;

export const LEAVE_EXPLANATION =
  'Dosyaya dokunulmadı. Bu bulgu raporda dokunulmadı (kullanıcı kararı) olarak kalır; düzeltildi veya doğrulanmadı sayılmaz.';

export const RISK_ACCEPT_TITLE = 'Risk kabul edildi olarak işaretlensin mi?';
export const RISK_ACCEPT_BODY =
  'Bu bulgu risk kabul edildi olarak işaretlensin mi? Dosya değişmez; bulgu kapatılmış sayılmaz ve raporda risk kabul edildi olarak görünür.';
export const RISK_ACCEPT_NOTE_LABEL = 'Not (isteğe bağlı)';
export const RISK_ACCEPT_EXPLANATION =
  'Dosya değişmedi; bulgu kapatılmış sayılmaz. Risk kabul edildi olarak işaretlendi.';

export const GUIDANCE_PANEL_TITLE =
  'AI anahtarı bağlı değil; dosya değiştirilmedi. Aşağıdaki deterministik düzeltme yönlendirmesini uygulayabilir veya kendi önerinizi yazabilirsiniz.';
export const BULK_DECISIONS_SOON = 'Toplu AI düzeltmesi bu sürümde henüz etkin değil (yakında).';

/* ----------------------- #09 "Kendi önerimi uygula" ---------------------- */

export const OWN_PROPOSAL_EYEBROW = 'Kendi önerimi uygula';
export const OWN_PROPOSAL_TITLE = 'Kendi önerinizi yazın';
export const OWN_PROPOSAL_LABEL = 'Kendi önerinizi yazın';
export const OWN_PROPOSAL_PLACEHOLDER =
  "Örn. 'BinaryFormatter yerine System.Text.Json kullan ve içe aktarılan türleri beyaz listeye al.'";
/** BE `fix.prepareAi` accepts 1..=4000 trimmed characters for `mode:'own_proposal'`. */
export const OWN_PROPOSAL_MAX = 4000;
export const OWN_PROPOSAL_HINT =
  'Yazdığınız talimat yalnız bu bulgu için kullanılır ve karar kaydına işlenir.';
export const OWN_PROPOSAL_COUNTER_LABEL = (length: number): string =>
  `${length} / ${OWN_PROPOSAL_MAX} karakter`;
export const OWN_PROPOSAL_EMPTY_ERROR = 'Talimat boş olamaz. Çözüm önerinizi yazın.';
export const OWN_PROPOSAL_TOO_LONG_ERROR = `Talimat en fazla ${OWN_PROPOSAL_MAX} karakter olabilir.`;
export const OWN_PROPOSAL_SUBMIT_AI = "Diff'e çevir";
export const OWN_PROPOSAL_SUBMIT_EDIT = 'Düzeltmeyi kendim düzenleyeceğim';
export const OWN_PROPOSAL_NO_AI_NOTE =
  'AI anahtarı bağlı değil; düzeltmeyi kendiniz düzenleyeceksiniz.';
export const OWN_PROPOSAL_PREPARING = "Öneriniz diff'e çevriliyor…";
export const OWN_PROPOSAL_PREPARING_TITLE = "Öneriniz diff'e çevriliyor";
export const OWN_PROPOSAL_CANCEL = 'İptal';

export function ownInstructionLine(instruction: string): string {
  return `Talimatınız: ${instruction}`;
}

export const OWN_EDITOR_TITLE = 'Düzeltmeyi kendiniz düzenleyin';
export const OWN_EDITOR_FILE_LABEL = 'Dosya';
export const OWN_EDITOR_LOADING = 'Dosya yükleniyor…';
export const OWN_EDITOR_BEFORE_LABEL = 'Önceki içerik (mevcut)';
export const OWN_EDITOR_AFTER_LABEL = 'Sonraki içerik (düzenlenecek)';

/** File meta line of the editor base (`byte_len` from `fix.getUserEditBase`). */
export function ownEditorFileMeta(byteLen: number, lineCount: number): string {
  return `${byteLen} bayt • ${lineCount} satır`;
}
export const OWN_EDITOR_HINT =
  'Kaydettiğinizde onay ekranı açılır; siz onaylamadan hiçbir dosya değişmez.';
export const OWN_EDITOR_SUBMIT = 'Onaya geç';
export const OWN_EDITOR_SAVING = 'Hazırlanıyor…';
export const OWN_EDITOR_EMPTY_ERROR = 'Sonraki içerik boş olamaz.';
export const OWN_EDITOR_UNCHANGED_ERROR =
  'Değişiklik yok. İçeriği düzenledikten sonra onaya geçin.';
export const OWN_EDITOR_NO_FILE =
  'Bu bulgu bir dosya konumuna bağlı değil; düzenlenecek dosya yok.';
export const OWN_EDITOR_LEAVE_TITLE = 'Değişiklikler kaybolacak';
export const OWN_EDITOR_LEAVE_BODY =
  'Kaydedilmemiş değişiklikler var. Düzenleyiciyi kapatırsanız değişiklikler kaybolur.';
export const OWN_EDITOR_LEAVE_STAY = 'Düzenlemeye dön';
export const OWN_EDITOR_LEAVE_CONFIRM = 'Değişiklikleri kaydetmeden çık';
export const OWN_EDITOR_NO_PROPOSAL_NOTE =
  'Dosya değişti; bu düzenleme artık uygulanamaz. Yeni bir öneri için düzenlemeyi yeniden yapın.';

export const AI_INVITE_COPY =
  'AI anahtarı bağlı değil. Tespit, tarama, mevcut testleri çalıştırma ve envanter AI olmadan çalışır.';
export const AI_REQUIRED_COPY =
  'Bu işlem AI anahtarı gerektirir. Tespit, tarama, mevcut testleri çalıştırma ve envanter AI olmadan çalışmaya devam eder.';

export const DECISION_SAVE_ERROR_PREFIX = 'Karar kaydedilemedi; durum değişmedi.';

/** Fixed label for `finding_decisions.option` values (history rows, UX §8.5). */
export function decisionOptionLabel(option: string): string {
  switch (option) {
    case 'leave':
      return DECISION_LABELS.leave;
    case 'accept_risk':
      return DECISION_LABELS.acceptRisk;
    case 'clear_decision':
      return DECISION_LABELS.undo;
    case 'solve':
      return DECISION_LABELS.solve;
    case 'apply_own':
      return DECISION_LABELS.applyOwn;
    case 'revert':
      return 'Geri al';
    case 'ai_approved':
      return 'AI bağlamı onaylandı (onay)';
    case 'ai_denied':
      return 'AI bağlamı reddedildi (ret)';
    case 'fix_verified':
      return 'Düzeltme doğrulandı (onay)';
    case 'fix_still_open':
      return 'Düzeltme uygulandı; bulgu hâlâ açık';
    case 'fix_unverified':
      return 'Düzeltme uygulandı; yeniden tarama tamamlanamadı';
    default:
      return option;
  }
}

/** Explicit approval/ret tag when the BE record carries one (else null). */
export function decisionOutcomeLabel(option: string): 'onay' | 'ret' | null {
  if (option === 'ai_denied' || option === 'rejected') return 'ret';
  if (option === 'ai_approved' || option === 'fix_verified' || option === 'approved') return 'onay';
  return null;
}

/* ----------------------------- #07 BYOK AI ------------------------------ */

export const AI_SETTINGS_EMPTY_COPY =
  'AI anahtarı bağlı değil. Tarama, aktif test, mevcut testleri çalıştırma, envanter ve rapor AI olmadan çalışır. Düzeltme önerisi, test üretimi ve hata analizi için kendi API anahtarınızı bağlayın.';

export const AI_KEY_VERIFYING = 'Anahtar doğrulanıyor…';
export const AI_KEY_REQUIRED_ERROR = 'API anahtarı zorunlu.';
export const AI_MODEL_REQUIRED_ERROR = 'Model adı zorunlu.';
export const AI_BASE_URL_REQUIRED_ERROR = 'Bu sağlayıcı için temel adres (base URL) zorunlu.';

export const AI_DISCONNECT_TITLE = 'AI bağlantısı kesilsin mi?';
export const AI_DISCONNECT_BODY =
  'AI bağlantısı kesilsin mi? Kesildikten sonra yeni AI çağrısı yapılmaz; AI gerektiren eylemler kapanır.';
export const AI_DISCONNECTED_NOTICE =
  'AI bağlantısı kesildi. Tespit işlevleri AI olmadan çalışmaya devam eder.';

export const AI_CONNECT_ERROR_401 =
  'Anahtar doğrulanamadı: sağlayıcı anahtarı reddetti (401). Anahtarı kontrol edip yeniden deneyin.';
export const AI_CONNECT_ERROR_OFFLINE =
  'Sağlayıcıya ulaşılamadı: internet bağlantınızı kontrol edin.';
export const AI_CONNECT_ERROR_TIMEOUT = 'Sağlayıcı yanıt vermedi (zaman aşımı).';
export const AI_OFFLINE_NOTE = 'Çevrimdışısınız; AI bağlantısı internet gerektirir.';

/** "Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —" */
export function aiConnectedLine(
  providerLabel: string,
  maskedKey: string,
  lastUsedLabel: string,
): string {
  return `Bağlı: ${providerLabel} • Anahtar: ${maskedKey} • Son kullanım: ${lastUsedLabel}`;
}

/* ------------------------ #07/#08 context approval ----------------------- */

export const CONTEXT_DIALOG_TITLE = "AI'ya gönderilecek bağlam";
export const CONTEXT_SINGLE_USE_NOTE = 'Bu onay yalnızca bu çağrı için geçerlidir.';
export const CONTEXT_SENT_HEADING = 'Gönderilecek';
export const CONTEXT_NOT_SENT_HEADING = 'Gönderilmeyecek';
export const CONTEXT_APPROVE = 'Onayla ve gönder';
export const CONTEXT_DENY = 'Vazgeç';
export const CONTEXT_WAITING = 'Yanıt bekleniyor…';
export const CONTEXT_CANCEL = 'İptal';
export const CONTEXT_DENIED_TOAST = 'Gönderim iptal edildi; hiçbir bağlam gönderilmedi.';
export const CONTEXT_PREVIEW_SHOW = 'Önizlemeyi göster';
export const CONTEXT_PREVIEW_HIDE = 'Önizlemeyi gizle';

export function contextBody(connectionKind: AiConnectionKind, destinationLabel: string): string {
  if (connectionKind === 'cli') {
    return `Aşağıdaki içerik ${destinationLabel} üzerinden gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`;
  }
  if (connectionKind === 'local') {
    return `Aşağıdaki içerik ${destinationLabel} sunucusuna gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`;
  }
  return `Aşağıdaki içerik ${destinationLabel} sağlayıcısına gönderilecek. Bu onay yalnızca bu çağrı için geçerlidir.`;
}

/**
 * E-13 destination label per connection kind (UX Ek-7). BYOK labels are the
 * catalog name unchanged; CLI/local add the fixed disclosure to the
 * server-sent provider label (tolerates an already-disclosed label).
 */
export function contextDestinationLabel(
  connectionKind: AiConnectionKind | null,
  providerLabel: string,
): string {
  if (connectionKind === 'cli') {
    if (providerLabel.includes('yapılandırdığı sağlayıcı')) return providerLabel;
    const agent = cliAgentFromLabel(providerLabel);
    if (agent === null) return providerLabel;
    return `CLI: ${agent} (kendi oturumu — ${cliPossessive(agent)} yapılandırdığı sağlayıcı)`;
  }
  if (connectionKind === 'local') {
    if (providerLabel.includes('veri cihazdan çıkmaz')) return providerLabel;
    return `${providerLabel} (veri cihazdan çıkmaz)`;
  }
  return providerLabel;
}

/** E-13 CLI info note (shown only for a CLI connection; UX Ek-7). */
export function cliContextNote(agent: string): string {
  return `Bu çağrı ${agent} CLI'si ile yapılır; yalnız onayladığınız içerik ${agent}'a verilir, ${agent} kendi yapılandırdığınız sağlayıcıyı kullanır.`;
}

/* --------------------------- #08 fix approval ---------------------------- */

export const FIX_APPROVAL_TITLE = 'Bu düzeltme uygulansın mı?';
export const FIX_APPROVE = 'Onayla ve uygula';
export const FIX_REJECT = 'Vazgeç';
export const FIX_REVERSIBLE_COPY =
  'Geri alınabilir: uygulamadan önce geri dönüş noktası oluşturulur; tek işlemle geri alabilirsiniz.';
export const FIX_AUTO_RESCAN_COPY =
  'Sonrasında tarama otomatik yeniden çalışır ve sonuç kanıtla gösterilir.';
export const FIX_REJECTED_TOAST = 'Düzeltme reddedildi; çalışma alanında değişiklik yapılmadı.';
export const FIX_ERROR_TITLE = 'Düzeltme hazırlanamadı';
export const FIX_EMPTY_DIFF_COPY = 'Seçilen bulgular için uygulanacak dosya değişikliği yok.';
export const FIX_NEW_PROPOSAL = 'Yeni öneri iste';
export const FIX_TEST_EXPECTATION_WARNING =
  "Bu öneri testin beklenen değerini değiştiriyor (örn. `500` → `400`). Testi geçer hâle getirmek için beklentiyi değiştirmek yerine önce kodun doğru olup olmadığını kontrol edin. Onaylarsanız bu değişiklik raporda ayrı bir kalem olarak gösterilir.";
export const FIX_TEST_EXPECTATION_CHECKBOX =
  'Testin beklenen değerinin değişmesini onaylıyorum';
export const FIX_CONFIRMATION_HINT = 'Devam etmek için gerekli onay kutularını işaretleyin.';

export function fixContextChangedMessage(file: string): string {
  return `${file} onaydan önce değişti; öneri artık uygulanamaz.`;
}

export function fixApplySummary(fileCount: number, summary: string): string {
  return `${fileCount} dosya değişecek: ${summary}.`;
}

/* --------------------------- #08 E-21 outcome ---------------------------- */

export const E21_APPLYING = 'Uygulanıyor';
export const E21_SNAPSHOT = 'Geri dönüş noktası oluşturuldu';
export const E21_RESCANNING = 'Yeniden taranıyor';
export const E21_RESULT = 'Sonuç';
export const E21_CANCEL_RESCAN = 'Yeniden taramayı iptal et';
export const E21_REVERT = 'Geri al';
export const E21_BACK_TO_REPORT = 'Rapora dön';
export const E21_INSPECT_NEW = 'Yeni öneriyi incele';
export const E21_RESCAN_AGAIN = 'Yeniden tara';
export const E21_REVERTING = 'Geri alınıyor…';
export const E21_REVERTED_MESSAGE =
  'Geri alındı — dosyalar uygulama öncesi durumuna döndü; bulgu yeniden açık.';
export const E21_STILL_OPEN_HEADLINE = 'Hâlâ açık — yeniden taramada bulgu yine üretildi.';
export const E21_NEW_PROPOSAL_READY = 'Yeni öneri hazır.';
export const E21_UNVERIFIED_MESSAGE =
  'Düzeltme uygulandı; yeniden tarama tamamlanamadı (iptal edildi / araç hatası). Durum: düzeltildi (doğrulanmadı).';

export function e21VerifiedMessage(dateText: string): string {
  return `Doğrulandı — yeniden tarama bulguyu artık üretmedi (${dateText}).`;
}

export function e21RescanStepLabel(current: number, total: number): string {
  return `${E21_RESCANNING} (${current}/${total})`;
}

export const RESCAN_OUTCOME_LABELS = {
  verified: 'doğrulandı',
  still_open: 'açık',
  unverified: 'düzeltildi (doğrulanmadı)',
} as const;

/** Fixed result headline for an outcome (never "doğrulandı" unless verified). */
export function outcomeHeadline(outcome: 'verified' | 'still_open' | 'unverified'): string {
  if (outcome === 'still_open') return E21_STILL_OPEN_HEADLINE;
  if (outcome === 'unverified') return E21_UNVERIFIED_MESSAGE;
  return 'Doğrulandı';
}

/* ------------------- #33 local AI discovery (UX Ek-1..Ek-10) ------------ */

export const AI_DISCOVER_HEADING = 'Sistemde bulunanlar';
export const AI_DISCOVER_INTRO =
  'Bu cihazda kurulu AI araçları ve yerel modeller. Keşif hiçbir proje verisi göndermez ve hiçbir aracı çalıştırmaz; yalnız bu cihazdaki araçlara ve yerel adreslere bakar.';
export const AI_DISCOVER_RESCAN = 'Yeniden tara';
export const AI_DISCOVER_SCANNING = 'Sistemdeki AI araçları taranıyor…';
export const AI_DISCOVER_NONE_LEAD =
  'Bu cihazda kurulu bir AI aracı veya yanıt veren bir yerel model bulunamadı. Duyarga şu komut satırı araçlarına bakar:';
export const AI_DISCOVER_NONE_MID =
  'Yerel modeller için Ollama, LM Studio, llama.cpp ve vLLM gibi sunucuların bu cihazdaki adresleri denenir. Bir aracı yeni kurduysanız veya yerel sunucuyu başlattıysanız Yeniden tara\'yı kullanın.';
export const AI_DISCOVER_NONE_BYOK =
  'Yukarıdan kendi API anahtarınızla (BYOK) bağlanmaya devam edebilirsiniz.';
export const AI_DISCOVER_GROUP_CLI = 'Komut satırı araçları';
export const AI_DISCOVER_GROUP_LOCAL = 'Yerel modeller';
export const AI_DISCOVER_SECTION_NOTE =
  'Duyarga diğer araçların oturum veya anahtar dosyalarını okumaz. CLI bağlandığında kendi oturumunuz ve yapılandırmanız kullanılır.';
export const AI_DISCOVER_CLI_META = 'Kurulu — CLI, kendi oturumunuz';
export const AI_DISCOVER_CLI_CONNECTED_META = 'Bağlı — CLI, kendi oturumunuz';
export const AI_DISCOVER_LOCAL_NOTE =
  'Bağlanınca çağrılar yalnız bu cihazdaki sunucuya gider; veri cihazdan çıkmaz.';
export const AI_DISCOVER_CONNECT = 'Bağlan';
export const AI_DISCOVER_CONNECTING = 'Bağlanıyor…';
export const AI_DISCOVER_CONNECTED_CHIP = 'Bağlı';
export const AI_DISCOVER_MODEL_LABEL = 'Model';

/** Accessible names include the visible label + destination (WCAG 2.5.3). */
export function cliConnectAriaLabel(agent: string): string {
  return `Bağlan: ${agent} CLI`;
}
export function localConnectAriaLabel(displayName: string, model: string): string {
  return `Bağlan: ${displayName} (${model})`;
}
export function localModelAriaLabel(displayName: string): string {
  return `Model: ${displayName}`;
}

/** "Bağlanıyor… CLI: opencode" / "Bağlanıyor… Yerel model — Ollama (llama3.2)" */
export function connectingStatusText(target: string): string {
  return `${AI_DISCOVER_CONNECTING} ${target}`;
}

/** "Bağlandı: CLI: opencode (kendi oturumu)" / "Bağlandı: Yerel model — Ollama" */
/**
 * #38 UX-20: the top role=status announcement is only a short confirmation;
 * the connected card stays the single source of the full connection status.
 */
export function connectedAnnouncement(label: string): string {
  return `Bağlantı kuruldu: ${label}`;
}

/** Single-sentence scan summary announced once (UX Ek-8). */
export function discoverySummary(cliCount: number, localCount: number): string {
  if (cliCount === 0 && localCount === 0) {
    return 'Tarama bitti: kurulu AI aracı veya yerel model bulunamadı.';
  }
  const parts: string[] = [];
  if (cliCount > 0) parts.push(`${cliCount} komut satırı aracı`);
  if (localCount > 0) parts.push(`${localCount} yerel model`);
  return `Tarama bitti: ${parts.join(', ')} bulundu.`;
}

/** Agent id parsed from a `CLI: <agent> (kendi oturumu…)` label (null if absent). */
export function cliAgentFromLabel(label: string | null | undefined): string | null {
  if (!label) return null;
  const match = /^CLI:\s*([^\s(]+)/.exec(label.trim());
  return match ? match[1]! : null;
}

/** Turkish possessive used by the fixed E-13/note copy for allowlisted agents. */
export function cliPossessive(agent: string): string {
  switch (agent) {
    case 'opencode':
      return "opencode'un";
    case 'claude':
      return "claude'un";
    case 'codex':
      return "codex'in";
    case 'gemini':
      return "gemini'nin";
    default:
      return `${agent}'un`;
  }
}

/** Server display name parsed from "Yerel model — Ollama" (tolerates an ASCII hyphen; fallback: label). */
export function localServerName(label: string | null | undefined): string {
  if (!label) return 'Yerel sunucu';
  const trimmed = label.trim();
  const match = /^Yerel model\s*[—–-]\s*(.+)$/.exec(trimmed);
  if (match) return match[1]!.trim();
  const index = trimmed.indexOf('—');
  if (index >= 0) return trimmed.slice(index + 1).trim() || trimmed;
  return trimmed;
}

/** CLI card note (UX Ek-6): agent-specific, fixed template. */
export function cliCardNote(agent: string): string {
  return `Çağrılar ${agent} CLI'si ile, sizin oturumunuzla yapılır. Duyarga ${cliPossessive(agent)} oturum veya anahtar dosyalarını okumaz; ${agent} kendi yapılandırdığınız sağlayıcıyı kullanır.`;
}
export const LOCAL_CARD_NOTE =
  'Çağrılar yalnız bu cihazdaki sunucuya gider; veri cihazdan çıkmaz.';

/** Disconnect confirmation body per connection kind (UX Ek-6; BYOK unchanged). */
export function aiDisconnectBody(
  kind: AiConnectionKind | null,
  opts: { agent?: string | null; serverName?: string | null } = {},
): string {
  if (kind === 'cli') {
    const agent = opts.agent ?? 'CLI';
    return `AI bağlantısı kesilsin mi? Kesildikten sonra yeni AI çağrısı yapılmaz; AI gerektiren eylemler kapanır. ${agent} CLI'si ve kendi oturumunuz değişmez; Duyarga yalnız kendi bağlantısını keser.`;
  }
  if (kind === 'local') {
    const server = opts.serverName ?? 'Yerel sunucu';
    return `AI bağlantısı kesilsin mi? Kesildikten sonra yeni AI çağrısı yapılmaz; AI gerektiren eylemler kapanır. Yerel sunucu (${server}) durdurulmaz; Duyarga yalnız kendi bağlantısını keser.`;
  }
  return AI_DISCONNECT_BODY;
}

/* ---- E-07 connect errors (UX Ek-5 table; what happened + what didn't change) ---- */

export function aiConnectCliNotFoundError(agent: string): string {
  return `Bağlanamadı: ${agent} bu cihazda artık bulunamıyor (kaldırılmış veya PATH'ten çıkarılmış olabilir). Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.`;
}
export function aiConnectCliFailedError(agent: string): string {
  return `Bağlanamadı: ${agent} CLI'si başlatılamadı. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi. CLI'yi bir terminalde çalıştırmayı deneyin.`;
}
export function aiConnectLocalUnavailableError(displayName: string, baseUrl: string): string {
  return `Bağlanamadı: ${displayName} sunucusu ${baseUrl} adresinde artık yanıt vermiyor. Sunucunun çalıştığını kontrol edin. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.`;
}
export function aiConnectModelNotFoundError(displayName: string, model: string): string {
  return `Bağlanamadı: ${model} modeli ${displayName} sunucusunda artık bulunmuyor; model listesi değişmiş olabilir. Bağlantı kurulmadı. Yeniden tarayıp güncel listeden bir model seçin.`;
}
export const AI_CONNECT_INVALID_PARAMS_ERROR =
  'Bağlanamadı: seçilen araç veya adres geçersiz. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.';
export const AI_CONNECT_UNEXPECTED_ERROR =
  'Bağlanamadı: beklenmeyen bir hata oluştu. Bağlantı kurulmadı; mevcut AI ayarlarınız değişmedi.';

/* ---- Connection switch confirmation (UX Ek-5) ---- */

export const AI_SWITCH_TITLE = 'AI bağlantısı değiştirilsin mi?';
export function aiSwitchBody(currentLabel: string, nextLabel: string): string {
  return `Şu anki bağlantı: ${currentLabel}. Bunun yerine ${nextLabel} bağlanacak; Duyarga tek seferde tek AI bağlantısı kullanır. Her AI çağrısı için bağlam onayı yine ayrıca istenir.`;
}
