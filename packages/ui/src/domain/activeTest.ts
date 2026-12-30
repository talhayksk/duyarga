/**
 * Authorized active test (DAST) — fixed Turkish copy, closed control-class
 * catalog and pure validation/formatting helpers (#11 / #12, UX F4).
 *
 * All strings here are UI-authored fixed copy (never the BE English
 * diagnostic). The catalog is closed: destructive/DoS classes do not exist.
 */
import type {
  ActiveCheckClass,
  ActiveEvidence,
  ActiveReflectionProbe,
  ActiveRun,
  ActiveRunDetail,
  ActiveTarget,
  Authorization,
} from '../ipc/contract';
import { formatDateTime, formatDuration } from './format';

/* ------------------------------ E-14 intro ------------------------------ */

export const ACTIVE_TAB_LABEL = 'Yetkili aktif test';
export const ACTIVE_TAB_INTRO =
  'Pasif tarama hiçbir istek göndermez. Aktif test yalnızca sizin belirlediğiniz hedeflere, onayladığınız bütçe ve hız sınırı içinde istek gönderir; yıkıcı veya hizmet kesmeyi amaçlayan payload göndermez.';

/* ------------------------------ E-22 scope ------------------------------ */

export const ACTIVE_SCOPE_TITLE = 'Kapsam ve yazılı yetki';
export const ACTIVE_SCOPE_SUMMARY_TITLE = 'Yazılı yetki kaydı';
export const ACTIVE_SCOPE_EDIT = 'Kapsamı düzenle';
export const ACTIVE_SCOPE_TARGETS_TITLE = 'Hedefler';
export const ACTIVE_SCOPE_TARGETS_NOTE = 'Bu listede olmayan hiçbir adrese istek gönderilmez.';
export const ACTIVE_SCOPE_ORIGIN_LABEL = 'Hedef adresi (origin)';
export const ACTIVE_SCOPE_ORIGIN_PLACEHOLDER = 'https://staging.siparis.anadolulojistik.com.tr';
export const ACTIVE_SCOPE_PREFIX_LABEL = 'Yol öneki';
export const ACTIVE_SCOPE_PREFIX_PLACEHOLDER = '/';
export const ACTIVE_SCOPE_ADD_TARGET = 'Hedef ekle';
export const ACTIVE_SCOPE_REMOVE_TARGET = 'Kaldır';
export const ACTIVE_SCOPE_EMPTY_TARGETS_ERROR = 'En az bir hedef ekleyin. Hedef listesi boş olamaz.';
export const ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR = 'Hedef adresi boş olamaz; bir adres girin veya satırı kaldırın.';
export const ACTIVE_SCOPE_INVALID_ORIGIN_ERROR =
  'Geçersiz hedef: http:// veya https:// ile başlayan tam bir adres girin (ör. https://staging.example.com).';
export const ACTIVE_SCOPE_INVALID_PREFIX_ERROR = 'Yol öneki / ile başlamalıdır ve boşluk içeremez (ör. / veya /api).';
export const ACTIVE_SCOPE_HTTP_WARNING = 'Bu hedef şifresiz (http://): istekler bu adrese şifrelenmeden gönderilir.';
export const ACTIVE_SCOPE_STATEMENT_TITLE = 'Yazılı yetki beyanı';
export const ACTIVE_SCOPE_STATEMENT_TEXT =
  'Bu hedeflerin sahibi veya yazılı yetkilisi olduğumu; yetkili aktif testin yalnızca yukarıda listelenen hedeflere, onayladığım istek bütçesi ve hız sınırı içinde, kapalı ve yıkıcı olmayan kontrol sınıflarıyla çalıştırılacağını; bu beyanın kim, tarih ve kapsamla kayda geçtiğini kabul ederim.';
export const ACTIVE_SCOPE_STATEMENT_VERSION_LABEL = 'Beyan sürümü';
export const ACTIVE_SCOPE_CONFIRM_OWNERSHIP =
  'Bu hedeflerin sahibi veya yazılı yetkilisi olduğumu beyan ederim';
export const ACTIVE_SCOPE_CONFIRM_TERMS = 'Kullanım şartlarını okudum';
export const ACTIVE_SCOPE_OWNERSHIP_ERROR =
  'Bu hedeflerin sahibi veya yazılı yetkilisi olduğunuzu beyan etmek için onay kutusunu işaretleyin.';
export const ACTIVE_SCOPE_TERMS_ERROR =
  'Kullanım şartlarını okuduğunuzu onaylamak için onay kutusunu işaretleyin.';
export const ACTIVE_SCOPE_SAVE = 'Kaydet ve devam et';
export const ACTIVE_SCOPE_SAVING = 'Kaydediliyor…';
export const ACTIVE_SCOPE_CANCEL = 'Vazgeç';
export const ACTIVE_SCOPE_ERROR_TITLE = 'Kapsam ve yazılı yetki kaydedilemedi';
export const ACTIVE_SCOPE_REQUIRED_NOTE =
  'Aktif test için geçerli bir hedef kapsamı ve yazılı yetki onayı gerekir. Onay olmadan hiçbir istek gönderilmez.';

/** "Yetki kaydedildi: <kim> • <tarih> • <N> hedef" (UX F4 / E-22). */
export function activeAuthorizationSavedMessage(
  acceptedBy: string,
  acceptedAt: string,
  targetCount: number,
): string {
  return `Yetki kaydedildi: ${acceptedBy} • ${formatDateTime(acceptedAt)} • ${targetCount} hedef`;
}

/** "https://staging.example.com (/) • https://… (/api)" */
export function formatActiveScopeSummary(targets: readonly ActiveTarget[]): string {
  if (targets.length === 0) return 'Hedef yok';
  return targets
    .map((target) => `${target.origin} (${target.path_prefix || '/'})`)
    .join(' • ');
}

/** "Yetkili: <kim> • <tarih> • <N> hedef" summary line. */
export function formatAuthorizationLine(auth: Authorization): string {
  return `${auth.accepted_by} • ${formatDateTime(auth.accepted_at)} • ${auth.targets.length} hedef`;
}

/* --------------------------- E-22 pure parsing --------------------------- */

export interface ActiveTargetDraft {
  origin: string;
  path_prefix: string;
}

export interface ActiveTargetValidation {
  target?: ActiveTarget;
  originError?: string;
  prefixError?: string;
}

const PREFIX_RE = /^\/[^\s?#]*$/;

/** Validates one target row; origin accepts a full http(s) URL and normalises to its origin. */
export function validateActiveTargetDraft(draft: ActiveTargetDraft): ActiveTargetValidation {
  const rawOrigin = draft.origin.trim();
  const rawPrefix = draft.path_prefix.trim() === '' ? '/' : draft.path_prefix.trim();
  let origin: string | null = null;
  if (rawOrigin !== '') {
    try {
      const url = new URL(rawOrigin);
      if (url.protocol !== 'https:' && url.protocol !== 'http:') {
        origin = null;
      } else if (url.username !== '' || url.password !== '') {
        origin = null;
      } else if (url.pathname !== '/' || url.search !== '' || url.hash !== '') {
        // The path prefix lives in its own field; the origin field takes scheme://host[:port].
        origin = null;
      } else {
        origin = url.origin;
      }
    } catch {
      origin = null;
    }
  }
  const prefixOk = rawPrefix === '/' || PREFIX_RE.test(rawPrefix);
  if (origin === null) {
    return {
      originError: ACTIVE_SCOPE_INVALID_ORIGIN_ERROR,
      ...(prefixOk ? {} : { prefixError: ACTIVE_SCOPE_INVALID_PREFIX_ERROR }),
    };
  }
  if (!prefixOk) return { prefixError: ACTIVE_SCOPE_INVALID_PREFIX_ERROR };
  return { target: { origin, path_prefix: rawPrefix } };
}

export function isHttpTarget(target: ActiveTarget): boolean {
  return target.origin.startsWith('http://');
}

/* --------------------------- E-23 control catalog ------------------------ */

export interface ActiveCheckClassInfo {
  id: ActiveCheckClass;
  label: string;
  description: string;
}

/** Closed catalog in fixed display order (architecture A6 / #12). */
export const ACTIVE_CHECK_CLASSES: readonly ActiveCheckClassInfo[] = [
  {
    id: 'security_headers_config',
    label: 'Güvenlik başlıkları ve yapılandırma',
    description:
      'Kapsamdaki adreslere GET/HEAD isteği gönderir; CSP, HSTS, çerez ve sunucu başlıklarının eksikliğini denetler. İstek gövdesi göndermez.',
  },
  {
    id: 'tls_basics',
    label: 'TLS temelleri',
    description:
      'Hedefin TLS sertifika geçerliliğini, süresini ve en az TLS 1.2 kullanıldığını denetler; zayıf şifre denemesi veya protokol düşürme yapmaz.',
  },
  {
    id: 'auth_required_probe',
    label: 'Giriş doğrulama (korumalı yollar)',
    description:
      'Korumalı olarak belirttiğiniz yollara kimlik bilgisi olmadan tek GET gönderir; yanıt herkese açıksa bulgu üretir. Giriş denemesi veya parola tahmini yapmaz.',
  },
  {
    id: 'input_reflection_probe',
    label: 'Girdi yansıması (GET parametresi)',
    description:
      "Belirttiğiniz GET parametresine etkisiz bir işaretçi koyar; yanıtta kaçışsız dönerse bulgu üretir. Script veya saldırı payload'u göndermez.",
  },
];

export function activeCheckClassLabel(id: string): string {
  return ACTIVE_CHECK_CLASSES.find((item) => item.id === id)?.label ?? id;
}

/* ------------------------------ E-23 copy ------------------------------- */

export const ACTIVE_PREPARE_TITLE = 'Çalıştırma onayı';
export const ACTIVE_PREPARE_EYEBROW = 'Yetkili aktif test';
export const ACTIVE_PREPARE_TARGETS_TITLE = 'Hedefler';
export const ACTIVE_PREPARE_CLASSES_TITLE = 'Kontrol sınıfları';
export const ACTIVE_PREPARE_CLASSES_HINT = 'Bu çalıştırmada kullanılacak kontrol sınıflarını seçin (kapalı liste).';
export const ACTIVE_PREPARE_CLASSES_ERROR = 'En az bir kontrol sınıfı seçin.';
export const ACTIVE_PREPARE_PROTECTED_LABEL = 'Korumalı yollar';
export const ACTIVE_PREPARE_PROTECTED_HINT =
  'Her satıra bir kapsam içi yol yazın (ör. /api/siparisler). Kimlik bilgisi gönderilmez.';
export const ACTIVE_PREPARE_PROTECTED_ERROR =
  'Korumalı yollar boş olamaz; en az bir kapsam içi yol girin.';
export const ACTIVE_PREPARE_REFLECTION_LABEL = 'Yansıma testleri';
export const ACTIVE_PREPARE_REFLECTION_HINT =
  'Her satır için kapsam içi yol ve parametre adı girin (ör. /arama ve q).';
export const ACTIVE_PREPARE_REFLECTION_PATH_LABEL = 'Yol';
export const ACTIVE_PREPARE_REFLECTION_PARAM_LABEL = 'Parametre adı';
export const ACTIVE_PREPARE_REFLECTION_ADD = 'Test satırı ekle';
export const ACTIVE_PREPARE_REFLECTION_REMOVE = 'Kaldır';
export const ACTIVE_PREPARE_REFLECTION_ERROR =
  'En az bir yansıma testi girin; her satırda yol ve parametre adı dolu olmalıdır.';
export const ACTIVE_PREPARE_BUDGET_LABEL = 'İstek bütçesi';
export const ACTIVE_PREPARE_BUDGET_HINT =
  '1–1000 arası istek (varsayılan 200). Bütçe dolunca çalıştırma kendiliğinden biter.';
export const ACTIVE_PREPARE_BUDGET_ERROR = 'İstek bütçesi 1 ile 1000 arasında bir tam sayı olmalıdır.';
export const ACTIVE_PREPARE_RATE_LABEL = 'Hız sınırı';
export const ACTIVE_PREPARE_RATE_HINT =
  'Saniyede en fazla kaç istek gönderileceği (1–20; varsayılan 5).';
export const ACTIVE_PREPARE_RATE_ERROR = 'Hız sınırı 1 ile 20 arasında bir tam sayı olmalıdır.';
export const ACTIVE_PREPARE_NO_DESTRUCTIVE = 'Yıkıcı veya DoS payload gönderilmez.';
export const ACTIVE_PREPARE_SCOPE_ONLY = 'Yapılmayacaklar: kapsam dışı hedefe istek yok.';
export const ACTIVE_PREPARE_SUBMIT = 'Onayla ve başlat';
export const ACTIVE_PREPARE_SUBMITTING = 'Hazırlanıyor…';
export const ACTIVE_PREPARE_CANCEL = 'Vazgeç';
export const ACTIVE_PREPARE_CANCELLING = 'İptal ediliyor…';
export const ACTIVE_PREPARE_NO_APPROVAL_NOTE = 'Onaysız hiçbir istek gönderilmez.';
export const ACTIVE_PREPARE_REQUIRED_ERROR =
  'Aktif test başlatılamadı: yazılı yetki onayı veya geçerli hedef kapsamı yok. Önce kapsamı ve yazılı yetkiyi kaydedin.';
export const ACTIVE_PREPARE_CONTEXT_CHANGED =
  'Yetki/kapsam değişti; onay ekranı yenilenmeli.';
export const ACTIVE_PREPARE_OFFLINE =
  'İnternet bağlantısı yok; aktif test başlatılamadı. Bağlantınızı kontrol edip yeniden deneyin.';
export const ACTIVE_PREPARE_GO_SCOPE = 'Kapsam ve yetkiye git';
export const ACTIVE_PREPARE_RETRY = 'Yeniden dene';
export const ACTIVE_PREPARE_AUTH_LOADING = 'Kapsam ve yazılı yetki yükleniyor…';

export const ACTIVE_DEFAULT_BUDGET = 200;
export const ACTIVE_DEFAULT_RATE = 5;
export const ACTIVE_MIN_BUDGET = 1;
export const ACTIVE_MAX_BUDGET = 1000;
export const ACTIVE_MIN_RATE = 1;
export const ACTIVE_MAX_RATE = 20;
export const ACTIVE_DEFAULT_CLASSES: readonly ActiveCheckClass[] = ['security_headers_config'];

/** "saniyede en fazla 5 istek" */
export function activeRateLine(rate: number): string {
  return `saniyede en fazla ${rate} istek`;
}

export function parseBudgetInput(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  if (!Number.isInteger(value) || value < ACTIVE_MIN_BUDGET || value > ACTIVE_MAX_BUDGET) {
    return null;
  }
  return value;
}

export function parseRateInput(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  if (!Number.isInteger(value) || value < ACTIVE_MIN_RATE || value > ACTIVE_MAX_RATE) {
    return null;
  }
  return value;
}

/** Splits a textarea into trimmed non-empty lines (protected paths). */
export function parsePathLines(raw: string): string[] {
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== '');
}

/** Validates protected paths: each must start with '/' and stay in-scope (no scheme/host). */
export function validateProtectedPaths(paths: readonly string[]): string | null {
  if (paths.length === 0) return ACTIVE_PREPARE_PROTECTED_ERROR;
  for (const path of paths) {
    if (!PREFIX_RE.test(path) || path.includes('..')) return ACTIVE_PREPARE_PROTECTED_ERROR;
  }
  return null;
}

/** Validates user reflection probes (path + param name, both in-scope and non-empty). */
export function validateReflectionProbes(probes: readonly ActiveReflectionProbe[]): string | null {
  if (probes.length === 0) return ACTIVE_PREPARE_REFLECTION_ERROR;
  for (const probe of probes) {
    if (!PREFIX_RE.test(probe.path) || probe.path.includes('..')) return ACTIVE_PREPARE_REFLECTION_ERROR;
    if (!/^[A-Za-z_][A-Za-z0-9_.-]*$/.test(probe.param)) return ACTIVE_PREPARE_REFLECTION_ERROR;
  }
  return null;
}

/* ------------------------------ E-24 copy ------------------------------- */

export const ACTIVE_RUNNING_TITLE = 'Aktif test çalışıyor';
export const ACTIVE_RUNNING_TARGETS_LABEL = 'Hedefler';
export const ACTIVE_RUNNING_REQUESTS_LABEL = 'Gönderilen istek';
export const ACTIVE_RUNNING_FINDINGS_LABEL = 'Bulunan bulgu';
export const ACTIVE_RUNNING_LAST_REQUEST_LABEL = 'Son istek';
export const ACTIVE_RUNNING_NO_REQUEST_YET = 'Henüz istek gönderilmedi.';
export const ACTIVE_RUNNING_ELAPSED_LABEL = 'Geçen süre';
export const ACTIVE_RUNNING_STOP = 'Durdur';
export const ACTIVE_RUNNING_STOPPING = 'Durduruluyor…';
export const ACTIVE_RUNNING_KEYBOARD_HINT =
  'Klavye kısayolu: Ctrl+Shift+X (⌘⇧X) çalışan işleri durdurur. Durdurma tek işlemdir; onay sormaz.';
export const ACTIVE_RUNNING_LOADING = 'Çalıştırma durumu yükleniyor…';
export const ACTIVE_RUNNING_RECOVERING = 'Çalıştırma durumu kurtarılıyor…';

/** "5 istek/sn sınırı içinde" */
export function activeRateWithinLine(rate: number): string {
  return `${rate} istek/sn sınırı içinde`;
}

/** "Gönderilen istek: 84 / 200" */
export function activeRequestsLine(sent: number, budget: number): string {
  return `Gönderilen istek: ${sent} / ${budget}`;
}

/** "Aktif test: 84/200 istek" (top bar) */
export function activeTopbarLabel(sent: number, budget: number): string {
  return `Aktif test: ${sent}/${budget} istek`;
}

/** "Durduruldu — 84 istek gönderildi; sonrasında yeni istek gönderilmedi." */
export function activeStoppedMessage(sent: number): string {
  return `Durduruldu — ${sent} istek gönderildi; sonrasında yeni istek gönderilmedi.`;
}

/* ------------------------------ E-25 copy ------------------------------- */

export const ACTIVE_RESULT_TITLE = 'Aktif test sonucu';
export const ACTIVE_RESULT_LOADING = 'Çalıştırma sonucu yükleniyor…';
export const ACTIVE_RESULT_NEW_RUN = 'Yeni çalıştırma';
export const ACTIVE_RESULT_OPEN_REPORT = 'İnteraktif raporda aç';
export const ACTIVE_RESULT_NO_FINDINGS = 'Bu çalıştırmada bulgu bulunmadı.';
export const ACTIVE_RESULT_RECORD_TITLE = 'Çalıştırma kaydı';
export const ACTIVE_RESULT_FINDINGS_TITLE = 'Bulgular ve kanıtlar';
export const ACTIVE_EVIDENCE_SHOW = 'Kanıtı gör';
export const ACTIVE_EVIDENCE_HIDE = 'Kanıtı gizle';
export const ACTIVE_EVIDENCE_REQUEST_LABEL = 'İstek özeti';
export const ACTIVE_EVIDENCE_RESPONSE_LABEL = 'Yanıt özeti';
export const ACTIVE_EVIDENCE_STEPS_LABEL = 'Yeniden üretim adımları';
export const ACTIVE_EVIDENCE_MASK_NOTE =
  'Kanıt özetleri maskelidir; kimlik bilgisi, çerez ve Authorization başlığı hiçbir zaman gönderilmez veya gösterilmez.';
export const ACTIVE_EVIDENCE_SECTION_TITLE = 'Aktif test kanıtı';
export const ACTIVE_RESULT_RETRY = 'Yeniden dene';
export const ACTIVE_RESULT_BACK = 'Kapsam ve yetkiye git';
export const ACTIVE_RECORD_AUTHORIZATION = 'Yazılı yetki onayı';
export const ACTIVE_RECORD_SCOPE = 'Kapsam';
export const ACTIVE_RECORD_BUDGET = 'Bütçe kullanımı';
export const ACTIVE_RECORD_STOP = 'Durdurma durumu';
export const ACTIVE_RECORD_DURATION = 'Süre';
export const ACTIVE_RECORD_CLASSES = 'Kontrol sınıfları';

/** Neutral Turkish stop-reason mapping (BE `stop_reason` codes). */
export function activeStopReasonLabel(reason: string | null | undefined, status: string): string {
  switch (reason) {
    case 'stopped_by_user':
    case 'user_stop':
      return 'Kullanıcı durdurdu';
    case 'budget_exhausted':
      return 'Bütçe doldu';
    case 'out_of_scope_redirect':
    case 'stopped_out_of_scope':
      return 'Kapsam dışına yönlendirme — durduruldu';
    case 'network_error':
      return 'Ağ hatası';
    case 'interrupted':
      return 'Kesildi (uygulama kapandı)';
    case null:
    case undefined:
    case '':
      if (status === 'completed') return 'Tamamlandı';
      if (status === 'failed') return 'Ağ hatası';
      if (status === 'stopped_out_of_scope') return 'Kapsam dışına yönlendirme — durduruldu';
      if (status === 'stopped') return 'Durduruldu';
      if (status === 'running') return 'Çalışıyor';
      return 'Durduruldu';
    default:
      return reason;
  }
}

export function activeRunStatusLabel(status: string): string {
  switch (status) {
    case 'running':
      return 'Çalışıyor';
    case 'completed':
      return 'Tamamlandı';
    case 'stopped':
      return 'Durduruldu';
    case 'stopped_out_of_scope':
      return 'Durduruldu (kapsam dışı)';
    case 'failed':
      return 'Başarısız';
    default:
      return status;
  }
}

export function isActiveRunRunning(status: string): boolean {
  return status === 'running';
}

export function isActiveRunTerminal(status: string): boolean {
  return status === 'completed' || status === 'stopped' || status === 'stopped_out_of_scope' || status === 'failed';
}

/** "84/200" */
export function activeBudgetUsage(run: Pick<ActiveRun, 'requests_sent' | 'budget_requests'>): string {
  return `${run.requests_sent}/${run.budget_requests}`;
}

/** Elapsed ms between `started_at` and now (or `finished_at`). */
export function activeRunElapsedMs(run: Pick<ActiveRun, 'started_at' | 'finished_at'>, nowMs: number): number {
  const start = Date.parse(run.started_at);
  if (Number.isNaN(start)) return 0;
  const end = run.finished_at ? Date.parse(run.finished_at) : nowMs;
  if (Number.isNaN(end)) return 0;
  return Math.max(0, end - start);
}

export function activeRunElapsedLabel(run: ActiveRun, nowMs: number): string {
  return formatDuration(activeRunElapsedMs(run, nowMs));
}



/** Evidence view model for E-25 and E-18. */
export interface ActiveEvidenceView {
  checkClass: string;
  checkClassLabel: string;
  method: string;
  url: string;
  requestSummary: string;
  responseSummary: string;
  reproductionSteps: string[];
}

export function toActiveEvidenceView(evidence: ActiveEvidence): ActiveEvidenceView {
  return {
    checkClass: evidence.check_class,
    checkClassLabel: activeCheckClassLabel(evidence.check_class),
    method: evidence.method,
    url: evidence.url,
    requestSummary: evidence.request_summary,
    responseSummary: evidence.response_summary,
    reproductionSteps: [...evidence.reproduction_steps],
  };
}

export function activeRunTitle(run: Pick<ActiveRun, 'started_at'>): string {
  return `Aktif test • ${formatDateTime(run.started_at)}`;
}

/**
 * E-25 header line with the date exactly once (#38 UX-11):
 * "Aktif test • 21.12.2026 14:05 • Tamamlandı" (a different end time on the
 * same day renders as "14:05 – 14:07"; another day shows the full end date).
 */
export function activeResultMetaLine(
  run: Pick<ActiveRun, 'started_at' | 'finished_at' | 'status' | 'stop_reason'>,
): string {
  const start = formatDateTime(run.started_at);
  let when = start;
  if (run.finished_at) {
    const end = formatDateTime(run.finished_at);
    if (end !== start) {
      const sameDay = end.slice(0, 10) === start.slice(0, 10);
      when = sameDay ? `${start} – ${end.slice(11)}` : `${start} – ${end}`;
    }
  }
  return `Aktif test • ${when} • ${activeStopReasonLabel(run.stop_reason, run.status)}`;
}

export function activeRunFindingCount(detail: ActiveRunDetail): number {
  return detail.findings.length;
}
