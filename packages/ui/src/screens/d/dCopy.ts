/**
 * D module (veri çıkışı izleme) Turkish UI copy, labels and formatters.
 *
 * Stage S5a owns only the new files under `screens/d/**`; the shared copy
 * dictionaries (`domain/*`, `ipc/errors.ts`) are not touched in this round.
 * Every D text lives here so the S5b wiring can reuse the same constants.
 *
 * Text drafts follow UX §8.5 / G11 / G12 (legal wording Q12: draft until legal
 * review; the consent records carry text_version/text_sha256, which change
 * together with the wording).
 */
import type {
  DBrowser,
  DBytesQuality,
  DCaptureBackend,
  DContentVisibility,
  DExtensionFile,
  DExtensionInstallState,
  DExtensionKind,
  DFieldType,
  DHostSource,
  DInstallStep,
  DInstallStepStatus,
  DPlatform,
  DProtocol,
  DRecordsAction,
  DServiceState,
  DStopChoiceAction,
} from '../../ipc/contract';
import { formatClock } from '../../domain/format';

/* ------------------------------------------------------------------ */
/* Consent record text versions (draft texts, Q12)                     */
/* ------------------------------------------------------------------ */

export const D_ACTIVATION_TEXT_ID = 'd-activation.v1';
export const D_ACTIVATION_TEXT_VERSION = '1.0';
/**
 * SHA-256 (UTF-8 hex) of `[D_ACTIVATION_HEADING, ...blocks.map(b => `${b.title} ${b.body}`)].join('\n')`.
 * Verified by dApi.test.ts so the recorded consent digest always matches the shown copy.
 */
export const D_ACTIVATION_TEXT_SHA256 =
  'bb5a5a2407703bcc98d4701cd36a2c605106377b0f1b9dd430a45d08d6086c41';
export const D_INSTITUTION_TEXT_ID = 'd-institution-statement.v1';
export const D_INSTITUTION_TEXT_VERSION = '1.0';
/** SHA-256 (UTF-8 hex) of the institution statement sentence (D_CONSENT_DEVICE). */
export const D_INSTITUTION_TEXT_SHA256 =
  'd256c525df1a1e4dd73bf76ca3d845e6eaf3efe16012fde1c9696c166f5132a5';
export const D_EXT_ACTIVATION_TEXT_ID = 'extension-activation.v1';
export const D_EXT_ACTIVATION_TEXT_VERSION = '1.0';
/** SHA-256 (UTF-8 hex) of the extension activation explanation (D_EXT_ACTIVATION_BODY). */
export const D_EXT_ACTIVATION_TEXT_SHA256 =
  '42927262334179477e00784158406d30d856d59fc1846e97e4fcc74688549b79';

/* ------------------------------------------------------------------ */
/* Screen shell                                                        */
/* ------------------------------------------------------------------ */

export const D_SCREEN_TITLE = 'İzleme';
export const D_TABS_LABEL = 'İzleme görünümleri';
export const D_TAB_EVENTS = 'Olay gezgini';
export const D_TAB_EXTENSION = 'Tarayıcı eklentisi';
export const D_STATUS_LOADING = 'D servisinin durumu okunuyor…';
export const D_STATUS_ERROR_TITLE = 'D servisinin durumu okunamadı.';
export const D_RETRY = 'Yeniden dene';
export const D_REFRESH_STATUS = 'Durumu yenile';
export const D_CLOSE = 'Kapat';
export const D_CANCEL = 'Vazgeç';
export const D_INSTALL_RETRY = 'Yeniden dene';
export const D_STOP_ERROR_TITLE = 'İzleme durdurulamadı.';
export const D_STOP_BUTTON = 'Durdur';

export const D_STATE_LABELS: Record<DServiceState, string> = {
  disabled: 'Kapalı',
  enabling: 'Etkinleştiriliyor',
  enabled: 'Etkin',
  stopping: 'Durduruluyor',
  error: 'Hata',
};

export function dStatusLine(state: DServiceState, eventCount: number): string {
  return `${D_STATE_LABELS[state]} - ${formatCount(eventCount)} olay`;
}

/* ------------------------------------------------------------------ */
/* E-41 - monitoring disabled                                          */
/* ------------------------------------------------------------------ */

export const D_DISABLED_HEADLINE =
  'İzleme kapalı - bu cihazda dışarı veri çıkışı izlenmiyor. Arka planda servis çalışmıyor, olay kaydedilmiyor.';
export const D_DISABLED_SUMMARY_LABEL = 'Ne görür / ne görmez';
export const D_DISABLED_SEES =
  'Görür: hangi uygulamanın, hangi hedefe (alan adı / SNI / DNS), ne zaman, kaç bayt ve giden yönde veri gönderdiği.';
export const D_DISABLED_NOT_SEES =
  'Görmez: TLS içeriği. Trafik çözülmez, araya girilmez; içerik görünmez.';
export const D_DISABLED_OWNER_NOTE =
  'Bu modülü yalnız cihazın sahibi veya yetkilisi etkinleştirmelidir.';
export const D_DISABLED_OPEN_ACTIVATION = 'Etkinleştirme bilgilendirmesini aç';
export const D_DISABLED_UNSUPPORTED_REASON = 'Bu sistemde D izleme etkinleştirilemez.';
export const D_DISABLED_LAST_ERROR_TITLE = 'Önceki etkinleştirme tamamlanamadı';
export const D_DISABLED_RETAINED_HEADING = 'Kayıtlı olaylar (salt görüntüleme)';
export const D_DISABLED_RETAINED_NOTE =
  'İzleme kapalıyken uyarı üretilmez ve olay yeni kayıt oluşmaz; korunan kayıtlar salt görüntülenir ve silinebilir.';
export const D_DISABLED_NO_ALERTS = 'İzleme kapalı - uyarı üretilmez ve olay kaydedilmez.';
export const D_ENABLED_LABEL = 'İzleme etkin';
export const D_ERROR_HEADING = 'İzleme hatası';
export const D_STOPPING_LINE = 'İzleme durduruluyor…';
export const D_RETAINED_EMPTY = 'Korunan olay kaydı yok.';

/* Pending stop decision banner (E-47) */
export function dPendingStopBanner(count: number): string {
  return `Saklanan ${formatCount(count)} olay kaydı için kayıt kararı bekleniyor.`;
}
export const D_PENDING_STOP_DECIDE = 'Kayıt kararını ver';

/* ------------------------------------------------------------------ */
/* E-42 / E-43 - activation information and consents                   */
/* ------------------------------------------------------------------ */

export const D_ACTIVATION_HEADING = 'Arka plan servisi hakkında bilmeniz gerekenler';
export const D_ACTIVATION_BLOCKS: ReadonlyArray<{ id: string; title: string; body: string }> = [
  {
    id: 'service',
    title: '1. Arka planda bir servis çalışacak.',
    body: 'Duyarga, bu cihazdan dışarı veri çıkışını izlemek için bir arka plan servisi kurar ve çalıştırır.',
  },
  {
    id: 'watches',
    title: '2. Neyi gözler:',
    body: 'Hangi uygulamanın, hangi hedefe (alan adı / SNI / DNS), ne zaman, kaç bayt ve hangi yönde (giden) veri gönderdiğini.',
  },
  {
    id: 'sees-not',
    title: '3. Neyi görmez:',
    body: 'TLS içeriğini varsayılan olarak göremez. Duyarga trafiği çözmez, araya girmez. İçerik türü bilgisi yalnızca ayrıca kurulan tarayıcı eklentisiyle ve web gönderimleri için eklenir.',
  },
  {
    id: 'stores',
    title: '4. Neyi cihazda saklar:',
    body: 'Olay kaydı (uygulama, hedef, zaman, bayt, yön) bu cihazda yerel olarak saklanır. Kayıtları silebilirsiniz.',
  },
  {
    id: 'does-not-send',
    title: '5. Neyi göndermez:',
    body: "Olay kayıtları hiçbir şekilde Duyarga'ya veya başka bir sunucuya gönderilmez. Duyarga bağlantıyı engellemez, kesmez.",
  },
  {
    id: 'stop',
    title: '6. Nasıl durdurulur:',
    body: 'Her ekranda üst çubuktaki [Durdur] düğmesi (veya Ctrl+Shift+X) izlemeyi tek işlemle durdurur; durdurunca arka planda izleme süreci kalmaz. Ardından saklanan kayıtlar için koruma/silme seçeneği sorulur.',
  },
];
export const D_ACTIVATION_READ = 'Okudum, devam et';
export const D_ACTIVATION_CANCEL = 'Vazgeç';

export const D_ACTIVATION_CONSENTS_HEADING = 'Etkinleştirme onayları';
export const D_CONSENT_DEVICE = 'Bu cihaz kuruma aittir ve çalışanlar bilgilendirilmiştir.';
export const D_CONSENT_SERVICE =
  'Bilgilendirmeyi okudum; arka plan servisinin çalışmasını ve olay kaydını onaylıyorum.';
export const D_ACTIVATION_SUBMIT = 'Etkinleştir';
export const D_ACTIVATION_SUBMIT_BUSY = 'Hazırlanıyor…';
export const D_ACTIVATION_REQUIRED_NOTE = 'Devam etmek için iki onayı da işaretleyin.';
export const D_ACTIVATION_GRANT_ERROR_TITLE = 'Onaylar kaydedilemedi';
export const D_ACTIVATION_PREPARE_ERROR_TITLE = 'Etkinleştirme hazırlanamadı';

export const D_PLATFORM_GUIDE_TITLE = 'Platform izin rehberi';
export const D_PLATFORM_GUIDES: Record<
  DPlatform,
  { name: string; permission: string; reason: string }
> = {
  windows: {
    name: 'Windows',
    permission: 'Sistem servisi + yönetici onayı (UAC)',
    reason:
      "Windows'ta izleme için bir sistem servisi kurulur ve yönetici onayı (UAC) istenir. Gerekçe: ağ olaylarını cihaz genelinde gözlemek.",
  },
  macos: {
    name: 'macOS',
    permission: 'Sistem uzantısı (Network Extension) + Sistem Ayarları izni + yönetici onayı',
    reason:
      "macOS'ta bir sistem uzantısı (Network Extension) kurulur; Sistem Ayarları'ndan izin vermeniz ve yönetici onayı gerekir. Gerekçe: ağ olaylarını cihaz genelinde gözlemek.",
  },
  linux: {
    name: 'Linux',
    permission: 'root/yönetici ayrıcalığı + çekirdek düzeyi izleme',
    reason:
      "Linux'ta çekirdek düzeyi izleme için root/yönetici ayrıcalığı gerekir (sudo). Gerekçe: ağ olaylarını cihaz genelinde gözlemek.",
  },
};

/* Activation approval dialog (B-01 frame) */
export const D_APPROVAL_EYEBROW = 'D - Veri çıkışı izleme';
export const D_APPROVAL_TITLE = 'Etkinleştirme onayı';
export const D_APPROVAL_INTRO = 'Arka plan servisi kurulsun ve izleme başlatılsın mı?';
export const D_APPROVAL_STATEMENTS: readonly string[] = [
  'Bu cihaz kuruma aittir ve çalışanlar bilgilendirilmiştir.',
  'Bilgilendirmeyi okudum; arka plan servisinin çalışmasını ve olay kaydını onaylıyorum.',
  'Arka plan servisi kurulur, yönetici izni istenir ve izleme başlatılır.',
  'İzleme her zaman üst çubuktaki [Durdur] düğmesiyle tek işlemle durdurulur.',
  'İçerik görünmez; Duyarga trafiği çözmez, araya girmez, engellemez.',
];
export const D_APPROVAL_SUBMIT = 'Onayla ve etkinleştir';
export const D_APPROVAL_SUBMIT_BUSY = 'Etkinleştiriliyor…';
export const D_APPROVAL_CANCELLED_NOTICE = 'Onay iptal edildi; hiçbir şey değişmedi.';
export const D_ALREADY_ENABLED_TITLE = 'İzleme zaten etkin';
export const D_ALREADY_ENABLED_BODY =
  'İzleme zaten etkin; yeni etkinleştirme başlatılmadı. Durumu yenileyip olay gezginine dönebilirsiniz.';

/* ------------------------------------------------------------------ */
/* E-44 - install progress                                             */
/* ------------------------------------------------------------------ */

export const D_INSTALL_STEP_ORDER: readonly DInstallStep[] = [
  'elevation',
  'register',
  'start',
  'verify',
];
export const D_INSTALL_HEADING = 'Servis kuruluyor';
export const D_INSTALL_FALLBACK_HEADING = 'Etkinleştirme durumu';
export const D_INSTALL_ELEVATION_LINE =
  'Servis kuruluyor… Yönetici onayı bekleniyor - sistem penceresini onaylayın.';
export const D_INSTALL_RUNNING_LINE = 'Servis kuruluyor…';
export const D_INSTALL_STEP_LABELS: Record<DInstallStep, string> = {
  elevation: 'Yönetici izni',
  register: 'Servis kaydı',
  start: 'Servis başlatma',
  verify: 'Doğrulama',
};
export const D_INSTALL_STATUS_LABELS: Record<DInstallStepStatus, string> = {
  pending: 'Bekleniyor',
  ok: 'Tamamlandı',
  failed: 'Başarısız',
  denied: 'Reddedildi',
};
export function dInstallStepStatusLabel(step: DInstallStep, status: DInstallStepStatus): string {
  if (step === 'elevation' && status === 'ok') return 'Verildi';
  return D_INSTALL_STATUS_LABELS[status];
}
export const D_INSTALL_FAILURE_TITLE = 'Etkinleştirme tamamlanamadı';
export const D_INSTALL_GUIDE_ELEVATION =
  'Bu işlem için yönetici haklarına sahip değilsiniz. Yöneticinizden Duyarga D servisini etkinleştirmesini isteyin.';
export const D_INSTALL_GUIDE_MACOS =
  "Sistem Ayarları > Gizlilik ve Güvenlik > Sistem Uzantıları bölümünden Duyarga uzantısına izin verin, ardından [Yeniden dene] düğmesine basın.";
export const D_INSTALL_GUIDE_INSTALL_FAILED =
  'Diskte yer olduğundan ve yönetici izninin verildiğinden emin olup yeniden deneyin.';
export const D_INSTALL_GUIDE_LINUX =
  "Linux'ta D izleme çekirdek 5.8 veya üzeri ve BTF (/sys/kernel/btf/vmlinux) gerektirir. Bu cihazda D izleme etkinleştirilemez.";

export function dInstallErrorGuide(code: string, _platform: DPlatform): string | null {
  switch (code) {
    case 'D_ELEVATION_DENIED':
      return D_INSTALL_GUIDE_ELEVATION;
    case 'D_PERMISSION_REQUIRED':
      return D_INSTALL_GUIDE_MACOS;
    case 'D_INSTALL_FAILED':
      return D_INSTALL_GUIDE_INSTALL_FAILED;
    case 'UNSUPPORTED_KERNEL':
      return D_INSTALL_GUIDE_LINUX;
    default:
      return null;
  }
}

/* ------------------------------------------------------------------ */
/* E-47 - stop and records decision                                    */
/* ------------------------------------------------------------------ */

export const D_STOP_DIALOG_EYEBROW = 'D - Veri çıkışı izleme';
export const D_STOP_TITLE = 'İzlemeyi durdur';
export const D_STOP_CONFIRM_BODY =
  'İzleme durdurulsun mu? Arka planda izleme süreci kalmayacak ve yeni olay kaydedilmeyecek. Saklanan kayıtların ne olacağı durdurmadan sonra sorulur.';
export const D_STOP_BUSY = 'Durduruluyor…';
export const D_STOPPED_HEADLINE =
  'İzleme durduruldu. Arka planda izleme süreci kalmadı; yeni olay kaydedilmiyor.';
export const D_STOP_CHOICE_TITLE = 'Kayıt kararı';
export function dStopChoiceQuestion(count: number): string {
  return `Saklanan ${formatCount(count)} olay kaydı ne yapılsın?`;
}
export const D_STOP_KEEP = 'Koru';
export const D_STOP_KEEP_DESC = 'Kayıtlar görüntülenebilir kalır; yeni olay eklenmez.';
export const D_STOP_DELETE = 'Sil';
export const D_STOP_DELETE_DESC = 'Kayıtlar bu cihazdan kalıcı olarak silinir.';
export const D_STOP_APPLY = 'Seçimi uygula';
export const D_STOP_APPLY_BUSY = 'Uygulanıyor…';
export const D_STOP_LATER = 'Sonra sor';
export const D_STOP_DELETE_CONFIRM_TITLE = 'Silme onayı';
export function dStopDeleteConfirm(count: number): string {
  return `${formatCount(count)} olay kaydı kalıcı olarak silinecek. Bu işlem geri alınamaz.`;
}
export const D_STOP_CHOICE_ERROR_TITLE = 'Seçim uygulanamadı.';
export const D_STOP_DELETE_ERROR_TITLE = 'Kayıt silinemedi.';
export function dStopOutcomeMessage(action: DRecordsAction | DStopChoiceAction, count: number): string {
  if (action === 'delete' || action === 'deleted') {
    return `Kayıtlar silindi (${formatCount(count)} olay).`;
  }
  return `Kayıtlar korundu (${formatCount(count)} olay).`;
}

/* ------------------------------------------------------------------ */
/* E-45 / E-46 - live alerts, explorer, detail                         */
/* ------------------------------------------------------------------ */

export const D_EVENTS_LOADING = 'Olay akışı bağlanıyor…';
export const D_EVENTS_EMPTY =
  'İzleme etkin. Henüz veri çıkışı olayı yok. Bir uygulama uzak bir hedefe veri gönderdiğinde burada görünür ve uyarı alırsınız.';
export const D_EVENTS_EMPTY_NOTE = 'TLS içeriği görünmez; araya girme yok.';
export const D_EVENTS_FILTER_EMPTY = 'Bu filtreye uyan olay yok.';
export const D_EVENTS_LOAD_MORE = 'Daha fazla yükle';
export const D_EVENTS_LOADING_MORE = 'Yükleniyor…';
export const D_EVENTS_LOAD_ERROR_TITLE = 'Olay kayıtları okunamadı.';

export function dEventsDroppedWarning(dropped: number): string {
  return `Bazı canlı olaylar atlandı (${formatCount(dropped)} olay); listenin tamamı görünmeyebilir.`;
}
export const D_LIVE_ALERT_LABEL = 'Yeni veri çıkışı';
export function dLiveAlertBatch(count: number): string {
  return `Son 5 saniyede ${formatCount(count)} olay`;
}
export const D_PAUSE_STREAM = 'Uyarı akışını duraklat';
export const D_RESUME_STREAM = 'Uyarı akışını sürdür';
export const D_STREAM_PAUSED = 'Canlı duyurular duraklatıldı; kayıt sürüyor.';
export function dStreamPausedPending(count: number): string {
  return `Duraklatıldı - ${formatCount(count)} yeni olay birikti.`;
}
export const D_STREAM_LOST = 'Olay akışı kesildi: servis yanıt vermiyor.';
export function dStreamLostLine(lastEventAt: string | undefined): string {
  return lastEventAt ? `${D_STREAM_LOST} Son olay: ${formatClock(lastEventAt)}.` : D_STREAM_LOST;
}

/* Filters (B-24) */
export const D_FILTERS_HEADING = 'Filtreler';
export const D_FILTER_APP = 'Uygulama';
export const D_FILTER_HOST = 'Hedef alan adı';
export const D_FILTER_IP = 'Hedef IP';
export const D_FILTER_RANGE = 'Zaman aralığı';
export const D_FILTER_PERIOD = 'Dönem (period_id)';
export const D_FILTER_APPLY = 'Filtrele';
export const D_FILTER_CLEAR = 'Filtreleri temizle';
export const D_FILTER_RANGE_ALL = 'Tümü';
export const D_FILTER_RANGE_15M = 'Son 15 dk';
export const D_FILTER_RANGE_1H = 'Son 1 saat';
export const D_FILTER_RANGE_24H = 'Son 24 saat';
export const D_FILTER_RANGE_CUSTOM = 'Özel';
export const D_FILTER_FROM = 'Başlangıç';
export const D_FILTER_TO = 'Bitiş';
export const D_FILTER_INVALID_RANGE = 'Geçerli bir tarih ve saat girin.';

/* Table (B-21) */
export const D_TABLE_LABEL = 'Olay listesi';
export const D_COL_TIME = 'Zaman';
export const D_COL_APP = 'Uygulama';
export const D_COL_DEST = 'Hedef';
export const D_COL_BYTES = 'Bayt';
export const D_COL_DIRECTION = 'Yön';
export const D_COL_CONTENT = 'İçerik';
export const D_DIRECTION_LABELS = { outbound: 'giden' } as const;
export const D_CONTENT_NOT_VISIBLE = 'İçerik görünmüyor';
export const D_SELECT_ALL = 'Sayfadaki tüm olayları seç';
export function dSelectEventLabel(app: string, dest: string): string {
  return `${app} - ${dest} olayını seç`;
}
export function dSelectExtensionRowLabel(host: string, browser: string): string {
  return `${browser} web gönderimi - ${host}`;
}

/* Selection / deletion */
export function dSelectedCount(count: number): string {
  return `${formatCount(count)} seçili`;
}
export const D_DELETE_SELECTED = 'Sil';
export const D_DELETE_ALL = 'Tümünü sil';
export const D_DELETE_CONFIRM_TITLE = 'Kayıtlar silinsin mi?';
export function dDeleteSelectedConfirm(count: number): string {
  return `${formatCount(count)} olay kaydı kalıcı olarak silinecek. Bu işlem geri alınamaz.`;
}
export const D_DELETE_ALL_CONFIRM =
  'Tüm olay kayıtları (ve eklenti gönderim kayıtları) kalıcı olarak silinecek. Bu işlem geri alınamaz.';
export const D_DELETE_CONFIRM_BUTTON = 'Sil';
export const D_DELETE_BUSY = 'Siliniyor…';
export const D_DELETE_ERROR_TITLE = 'Kayıt silinemedi.';
export function dDeletedMessage(count: number): string {
  return `${formatCount(count)} olay kaydı silindi.`;
}
export function dRetentionLine(days: number, maxEvents: number): string {
  return `Saklama: en fazla ${formatCount(days)} gün veya ${formatCount(maxEvents)} olay kaydı; sınır aşılınca en eski kayıtlar silinir.`;
}

/* Detail drawer (E-46) */
export const D_DETAIL_TITLE = 'Olay ayrıntısı';
export const D_DETAIL_EYEBROW = 'D - Veri çıkışı izleme';
export const D_DETAIL_LABELS = {
  app: 'Uygulama',
  appPath: 'Uygulama yolu',
  signer: 'İmzalayan',
  bundleId: 'Paket kimliği (bundle_id)',
  pid: 'PID',
  time: 'Zaman',
  dest: 'Hedef',
  hostSource: 'Hedef kaynağı',
  sni: 'SNI',
  ip: 'IP',
  port: 'Port',
  protocol: 'Protokol',
  direction: 'Yön',
  bytes: 'Gönderilen bayt',
  bytesQuality: 'Bayt kalitesi',
  captureBackend: 'Yakalama arka ucu',
  agentVersion: 'Ajan sürümü',
  visibility: 'İçerik görünürlüğü',
  period: 'Dönem',
} as const;
export const D_DETAIL_CONTENT_TITLE = 'İçerik görünmüyor';
export const D_DETAIL_CONTENT_NOTE =
  'İçerik görünmüyor - TLS içeriği varsayılan olarak görünmez.';
export const D_DETAIL_NO_INTERCEPT_TITLE = 'Araya girme yok';
export const D_DETAIL_NO_INTERCEPT_NOTE =
  'Araya girme yok - Duyarga trafiği çözmez, engellemez, bağlantıyı kesmez.';
export const D_DETAIL_VISIBILITY_NOTE =
  'Her olayda içerik görünürlüğü "not_visible" değeridir: Duyarga içeriği hiçbir zaman görmez ve iddia etmez.';
export const D_DETAIL_DELETE = 'Bu kaydı sil';
export const D_DETAIL_CLOSE = 'Kapat';
export const D_DETAIL_EXTENSION_HEADING = 'Web gönderimi (tarayıcı eklentisi)';
export const D_DETAIL_EXTENSION_NOTE = 'Sayfa içeriği ve alan değerleri kaydedilmedi.';

/* Extension match rows */
export const D_EXT_SECTION_TITLE = 'Web gönderimi (tarayıcı eklentisi)';
export const D_EXT_NO_CONTENT_NOTE = 'Sayfa içeriği ve alan değerleri kaydedilmedi.';
export const D_EXT_FIELD_TYPES_LABEL = 'Alan türleri';
export const D_EXT_FILES_LABEL = 'Dosya';
export const D_EXT_BROWSER_LABEL = 'Tarayıcı';
export const D_EXT_KIND_LABEL = 'Gönderim türü';
export const D_EXT_OBSERVED_LABEL = 'Gözlem zamanı';

/* ------------------------------------------------------------------ */
/* E-48 - browser extension panel                                      */
/* ------------------------------------------------------------------ */

export const D_EXT_HEADING = 'Tarayıcı eklentisi';
export const D_EXT_INTRO =
  'Eklenti ayrı kurulur ve yalnız sen etkinleştirirsen çalışır; etkin değilken içerik bilgisi toplanmaz. Eklenti olmadan da uyarılar çalışır.';
export const D_EXT_SUPPORTED = 'Desteklenen tarayıcılar: Chrome, Edge, Firefox';
export const D_EXT_SAFARI = "Safari v1.0'da desteklenmiyor (sonraki sürüm).";
export const D_EXT_CHECKING = 'Eklenti bağlantısı denetleniyor…';
export const D_EXT_LOAD_ERROR_TITLE = 'Eklenti durumu okunamadı.';
export const D_EXT_DISABLED_BY_D =
  "Eklenti kurulabilir; ancak D izlemesi kapalıyken içerik bilgisi hiçbir olaya eklenmez. Önce D'yi etkinleştirin.";
export const D_EXT_DISABLE_WHY = "D izlemesi kapalıyken eklenti etkinleştirilemez.";
export const D_EXT_INSTALL = 'Eklentiyi kur';
export const D_EXT_ENABLE = 'Etkinleştir';
export const D_EXT_DISABLE = 'Devre dışı bırak';
export const D_EXT_RECHECK = 'Yeniden denetle';
export const D_EXT_INSTALL_GUIDE_TITLE = 'Kurulum adımları';
export const D_EXT_INSTALL_GUIDE_COMMON =
  "Eklenti ayrı kurulur; son adımda izni tarayıcı sorar. Tarayıcı izni reddedilirse: Eklenti kurulmadı; içerik bilgisi toplanmıyor.";
export const D_EXT_INSTALL_NOTE =
  'Kurulumdan sonra eklenti bağlantısı kurulduğunda durum "Devre dışı" olur; etkinleştirmeyi buradan yaparsınız.';
export const D_EXT_ACTIVATION_TITLE = 'Eklenti etkinleştirilsin mi?';
export const D_EXT_ACTIVATION_EYEBROW = 'D - Tarayıcı eklentisi';
export const D_EXT_ACTIVATION_BODY =
  'Web uygulamalarından yapılan gönderimlerde olay kaydına alan türleri (ör. e-posta, parola, metin), dosya adı ve dosya türü eklenir. Sayfa kaydedilmez; alan değerleri kaydedilmez. Tek işlemle devre dışı bırakabilirsiniz.';
export const D_EXT_ACTIVATION_ENABLE = 'Etkinleştir';
export const D_EXT_ACTIVATION_CANCEL = 'Vazgeç';
export const D_EXT_ACTIVATION_BUSY = 'Etkinleştiriliyor…';
export const D_EXT_ACTIVATION_ERROR_TITLE = 'Eklenti etkinleştirilemedi.';
export const D_EXT_TOGGLE_ERROR_TITLE = 'Eklenti durumu değiştirilemedi.';
export const D_EXT_DISABLED_MESSAGE =
  'Eklenti devre dışı bırakıldı; yeni içerik bilgisi toplanmıyor. Uyarılar (uygulama → hedef → zaman → bayt) çalışmaya devam eder.';
export const D_EXT_NOTE_TYPES =
  'Alan türleri (e-posta, parola, metin, dosya) ve dosya adı/türü eklenir; sayfa içeriği ve alan değerleri kaydedilmez.';
export const D_EXT_META = {
  version: 'Eklenti sürümü',
  connectedAt: 'Bağlandı',
  lastSeenAt: 'Son görülme',
  disabledAt: 'Devre dışı bırakılma',
} as const;
export const D_EXT_STATE_LABELS: Record<DExtensionInstallState, string> = {
  not_installed: 'Kurulu değil',
  installed_disabled: 'Devre dışı',
  enabled: 'Etkin',
};
export const D_EXT_DESC: Record<DExtensionInstallState, string> = {
  not_installed:
    'Tarayıcı eklentisi kurulu değil. Eklentiyle web gönderimlerinde veri türü (e-posta, parola, metin; dosya adı/türü) görünür. Eklenti olmadan da uyarılar çalışır; içerik görünmez.',
  installed_disabled:
    'Devre dışı - içerik bilgisi toplanmıyor. Uyarılar (uygulama → hedef → zaman → bayt) çalışmaya devam eder.',
  enabled:
    'Etkin - web gönderimlerinde alan türleri ve dosya meta verisi ekleniyor. Sayfa içeriği ve alan değerleri kaydedilmiyor.',
};
export const D_BROWSER_ORDER: readonly DBrowser[] = ['chrome', 'edge', 'firefox'];
export const D_BROWSER_LABELS: Record<DBrowser, string> = {
  chrome: 'Chrome',
  edge: 'Edge',
  firefox: 'Firefox',
};

export function dExtensionInstallSteps(browser: DBrowser): readonly string[] {
  switch (browser) {
    case 'chrome':
      return [
        'Chrome tarayıcısında chrome://extensions sayfasını açın ve "Geliştirici modu"nu etkinleştirin.',
        'Duyarga eklenti klasörünü ("Paketlenmemiş öğe yükle") seçin: packages/extension/dist/chrome (klasör yoksa önce: npm --prefix packages/extension run build).',
        'Eklenti yerleşince bu ekranda [Yeniden denetle] düğmesine basın.',
      ];
    case 'edge':
      return [
        'Edge tarayıcısında edge://extensions sayfasını açın ve "Geliştirici modu"nu etkinleştirin.',
        'Duyarga eklenti klasörünü ("Paketlenmemiş öğe yükle") seçin: packages/extension/dist/chrome (klasör yoksa önce: npm --prefix packages/extension run build).',
        'Eklenti yerleşince bu ekranda [Yeniden denetle] düğmesine basın.',
      ];
    case 'firefox':
      return [
        'Firefox tarayıcısında about:debugging#/runtime/this-firefox sayfasını açın.',
        '"Geçici eklenti yükle..." ile Duyarga eklentisinin manifest.json dosyasını seçin: packages/extension/dist/firefox/manifest.json (klasör yoksa önce: npm --prefix packages/extension run build).',
        'Eklenti yerleşince bu ekranda [Yeniden denetle] düğmesine basın.',
      ];
  }
}

/* ------------------------------------------------------------------ */
/* Wire enum labels and formatters                                     */
/* ------------------------------------------------------------------ */

export const D_HOST_SOURCE_LABELS: Record<DHostSource, string> = {
  dns: 'DNS',
  sni: 'SNI',
  flow_hostname: 'Akış adı',
  unknown: 'Bilinmiyor',
};
export const D_PROTOCOL_LABELS: Record<DProtocol, string> = {
  tcp: 'TCP',
  udp: 'UDP',
  quic: 'QUIC',
  unknown: 'Bilinmiyor',
};
export const D_BYTES_QUALITY_LABELS: Record<DBytesQuality, string> = {
  exact: 'kesin',
  approximate: 'yaklaşık',
  unavailable: 'bilinmiyor',
};
export const D_CAPTURE_BACKEND_LABELS: Record<DCaptureBackend, string> = {
  win_etw_kernel_network: 'Windows ETW (çekirdek ağ)',
  macos_ne_filter: 'macOS Network Extension',
  linux_ebpf: 'Linux eBPF',
  unknown: 'Bilinmiyor',
};
export const D_CONTENT_VISIBILITY_LABELS: Record<DContentVisibility, string> = {
  not_visible: 'İçerik görünmüyor',
};
export const D_FIELD_TYPE_LABELS: Record<DFieldType, string> = {
  password: 'parola',
  email: 'e-posta',
  tel: 'telefon',
  number: 'sayı',
  search: 'arama',
  files: 'dosya',
  text: 'metin',
};
export const D_EXTENSION_KIND_LABELS: Record<DExtensionKind, string> = {
  form_submit: 'form gönderimi',
  xhr_submit: 'XHR gönderimi',
};

/** Turkish thousands separator with dots: 1284 -> "1.284". Deterministic (no ICU dependency). */
export function formatCount(value: number): string {
  const negative = value < 0;
  const digits = Math.trunc(Math.abs(value)).toString();
  const grouped = digits.replace(/\B(?=(\d{3})+(?!\d))/g, '.');
  return negative ? `-${grouped}` : grouped;
}

/** Short human byte size: 2516582 -> "2,4 MB", 497664 -> "486 KB", 512 -> "512 B". */
export function formatBytesShort(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return 'bilinmiyor';
  if (bytes < 1024) return `${formatCount(bytes)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unitIndex = -1;
  do {
    value /= 1024;
    unitIndex += 1;
  } while (value >= 1024 && unitIndex < units.length - 1);
  const rounded = value >= 100 ? String(Math.round(value)) : value.toFixed(1).replace('.', ',');
  return `${rounded.replace(/,0$/, '')} ${units[unitIndex]}`;
}

/** Table cell byte label: "486 KB" (exact), "486 KB (yaklaşık)", "bilinmiyor". */
export function dBytesCellLabel(bytes: number, quality: DBytesQuality): string {
  if (quality === 'unavailable') return 'bilinmiyor';
  const short = formatBytesShort(bytes);
  return quality === 'approximate' ? `${short} (yaklaşık)` : short;
}

/** "2,4 MB (2.516.582 bayt)" per UX §8.5 live alert format. */
export function formatBytesWithExact(bytes: number, quality: DBytesQuality): string {
  if (quality === 'unavailable') return 'bilinmiyor';
  const short = formatBytesShort(bytes);
  if (quality === 'approximate') return `${short} (yaklaşık)`;
  return `${short} (${formatCount(bytes)} bayt)`;
}

export function formatFieldTypes(types: readonly DFieldType[]): string {
  if (types.length === 0) return 'belirtilmedi';
  return types.map((type) => D_FIELD_TYPE_LABELS[type]).join(', ');
}

export function formatExtensionFiles(files: readonly DExtensionFile[]): string {
  if (files.length === 0) return 'yok';
  return files.map((file) => `${file.name} (${file.mime})`).join(', ');
}

/** "Web gönderimi (tarayıcı eklentisi): alan türleri: e-posta, parola • dosya: teklif-2026.pdf (PDF)" */
export function dExtensionMatchLine(match: {
  field_types: readonly DFieldType[];
  files: readonly DExtensionFile[];
}): string {
  return `${D_EXT_SECTION_TITLE}: ${D_EXT_FIELD_TYPES_LABEL}: ${formatFieldTypes(match.field_types)} • ${D_EXT_FILES_LABEL}: ${formatExtensionFiles(match.files)} — ${D_EXT_NO_CONTENT_NOTE}`;
}

export function dEventDestLabel(event: {
  dest: { host?: string; ip?: string };
}): string {
  if (event.dest.host) return event.dest.host;
  if (event.dest.ip) return event.dest.ip;
  return 'bilinmiyor';
}
