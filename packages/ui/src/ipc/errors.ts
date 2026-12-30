/**
 * Error code -> Turkish user message dictionary (architecture §5.1, UX §8.5).
 *
 * Codes are the canonical UPPER_SNAKE values from `crates/contract`
 * (`ErrorCode` in src/generated/ErrorCode.ts) plus the external-call codes
 * defined by architecture §5.9 for later tickets. The English diagnostic
 * `message` from the core is never rendered; only `code` and enumerated,
 * UI-authored `details` fields are read.
 */
import type { ErrorCode } from './contract';

/** Canonical + §5.9 external-call codes mapped to fixed Turkish copy. */
const MESSAGES: Record<string, string> = {
  /* --- canonical crates/contract ErrorCode values --- */
  INVALID_REQUEST: 'İstek geçersiz. Alanları kontrol edip yeniden deneyin.',
  INVALID_PARAMS: 'İstek geçersiz. Alanları kontrol edip yeniden deneyin.',
  UNKNOWN_METHOD: 'Beklenmeyen bir hata oluştu. Yeniden deneyin.',
  INTERNAL_ERROR: 'Beklenmeyen bir hata oluştu. Yeniden deneyin.',
  DB_ERROR: 'Yerel veritabanı okunamadı veya yazılamadı. Yeniden deneyin.',
  DB_WRITE_FAILED: 'Kayıt yazılamadı (disk dolu veya klasör izni yok). Diskte yer açıp yeniden deneyin.',
  SCHEMA_MIGRATION_FAILED:
    'Yerel veritabanı güncellenemedi. Uygulama açılamıyor; lütfen yeniden deneyin.',
  SCHEMA_TOO_NEW: 'Yerel veritabanı bu uygulama sürümünden daha yeni. Uygulamayı güncelleyin.',
  CONSENT_REQUIRED:
    'Gizlilik onayı kaydı bulunamadı. Devam etmek için gizlilik bilgilendirmesini kabul edin.',
  WORKSPACE_UNREADABLE:
    'Klasör okunamadı: erişim izni yok. Başka bir klasör seçin veya bu klasör için okuma izni verin.',
  WORKSPACE_NOT_FOUND: 'Klasör bulunamadı: taşınmış veya silinmiş olabilir. Başka bir klasör seçin.',
  NO_ACTIVE_WORKSPACE: 'Henüz bir çalışma klasörü seçilmedi. Önce çalışma klasörünü seçin.',
  SCAN_NOT_FOUND: 'Tarama kaydı bulunamadı.',
  SCAN_ALREADY_RUNNING: 'Zaten sürmekte olan bir tarama var. Önce onu durdurun.',
  SESSION_NOT_FOUND: 'Tarama oturumu yüklenemedi.',
  FINDING_NOT_FOUND: 'Bulgu bulunamadı.',
  CONSENT_NOT_FOUND: 'Onay kaydı bulunamadı.',
  NOT_FOUND: 'İstenen kayıt bulunamadı.',
  SETTING_UNKNOWN: 'Bilinmeyen ayar. Yeniden deneyin.',
  KB_UNAVAILABLE: 'Bilgi tabanı açılamadı. Gömülü başlangıç sürümü kullanılamıyor.',
  RULE_PACK_BAD_FORMAT:
    'Kural paketi biçimi beklenenden farklı; reddedildi. Son başarılı sürüm korunuyor.',
  OFFLINE:
    'Çevrimdışısınız. Tarama, mevcut testleri çalıştırma ve rapor son kayıtlı bilgiyle çalışır; AI, aktif test, git/CI ve eklenti internet gerektirir.',
  UNSUPPORTED: 'Bu işlem bu sürümde desteklenmiyor.',

  /* --- architecture §5.9 external-call codes (later tickets) --- */
  KB_NETWORK:
    'Bilgi tabanı güncellenemedi (kaynak sunucuya ulaşılamadı). Son başarılı sürüm kullanılmaya devam ediyor.',
  KB_BAD_FORMAT:
    'Bilgi tabanı güncellenemedi (veri biçimi beklenenden farklı). Son başarılı sürüm kullanılmaya devam ediyor.',
  RULE_PACK_BAD_SIGNATURE:
    'Kural paketi doğrulanamadı (imza uyuşmuyor); reddedildi. Son başarılı sürüm korunuyor.',
  RULE_PACK_NETWORK:
    'Kural paketi güncellenemedi (kaynak sunucuya ulaşılamadı). Son başarılı sürüm korunuyor.',
  REGISTRY_NETWORK:
    'Paket kaynağına ulaşılamadı. Güncelleme doğrulanmadı; geri dönerek güncelleme öncesi duruma geçebilirsiniz.',
  REGISTRY_NOT_FOUND: 'Paket kaynağında paket bulunamadı.',
  AI_KEY_MISSING:
    'Bu işlem AI anahtarı gerektirir. Tespit, tarama, mevcut testleri çalıştırma ve envanter AI olmadan çalışmaya devam eder.',
  AI_AUTH_FAILED:
    "AI sağlayıcısı yanıt vermedi (401: anahtar geçersiz). Bağlam gönderilmedi; dosyalarda değişiklik yok. AI bağlantınızı Ayarlar'dan yenileyin.",
  AI_OFFLINE: 'AI sağlayıcısına ulaşılamadı (çevrimdışı). Bağlam gönderilmedi.',
  AI_TIMEOUT:
    'AI sağlayıcısı zaman aşımına uğradı. Bağlam gönderildi; yanıt alınamadı. Yeniden deneyebilirsiniz.',
  AI_RATE_LIMITED:
    'AI sağlayıcısı istek sınırına ulaştı (429). Kısa bir süre sonra yeniden deneyin.',
  AI_BAD_RESPONSE: 'AI sağlayıcısından beklenmeyen bir yanıt alındı. Yeniden deneyin.',
  AI_CONTENT_FILTER: 'AI sağlayıcısı bu içeriği güvenlik filtresi nedeniyle reddetti.',
  APPROVAL_CONTEXT_CHANGED:
    'Onaylanacak içerik onaydan önce değişti. Güncel içerikle yeniden onaylayın.',
  APPROVAL_CONFIRMATION_REQUIRED: 'Devam etmek için gerekli onay kutularını işaretleyin.',
  APPROVAL_ALREADY_DECIDED: 'Bu onay zaten sonuçlandırıldı.',
  GITHUB_NOT_CONNECTED: 'GitHub bağlı değil. Commit, push ve PR için GitHub bağlantısı gerekir.',
  GITHUB_AUTH_FAILED:
    'GitHub kimlik doğrulaması başarısız (belirteç süresi dolmuş). Commit ve push yapılmadı; çalışma alanınız değişmedi.',
  GIT_AUTH_FAILED:
    'Git kimlik doğrulaması başarısız. Commit ve push yapılmadı; çalışma alanınız değişmedi.',
  GUARD_BLOCKED:
    'Bu öneri testi siliyor veya atlıyor. Duyarga testleri onayınız olmadan silemez veya atlayamaz; öneri uygulanamaz.',
  REVERT_CONFLICT:
    'Dosya uygulamadan sonra değiştiği için geri alınamadı; dosyayı kendiniz eski hâline getirin.',
  /* --- generated round-3 canonical codes (#06/#07/#08) --- */
  AI_CALL_ALREADY_DECIDED: 'Bu AI çağrısı zaten sonuçlandırıldı.',
  AI_CALL_NOT_FOUND: 'AI çağrısı bulunamadı.',
  AI_KEY_STORE_FAILED:
    'AI anahtarı güvenli kasaya kaydedilemedi. İşletim sisteminin kimlik bilgisi kasasını kontrol edip yeniden deneyin.',
  APPROVAL_NOT_FOUND: 'Onay kaydı bulunamadı.',
  FIX_BAD_RESPONSE: 'AI yanıtı uygulanabilir bir değişiklik içermiyor. Yeniden deneyin.',
  FIX_GUARD_BLOCKED:
    'Bu öneri testi siliyor veya atlıyor. Duyarga testleri onayınız olmadan silemez veya atlayamaz; öneri uygulanamaz.',
  FIX_INVALID_STATE: 'Düzeltme önerisi artık bu işlem için uygun değil. Yeni bir öneri isteyin.',
  FIX_NOT_FOUND: 'Düzeltme önerisi bulunamadı.',
  FIX_APPLY_FAILED:
    'Değişiklik uygulanamadı (dosya başka programda açık olabilir). Dosyada değişiklik yok. Yeniden deneyin.',
  FIX_REVERT_CONFLICT:
    'Dosya uygulamadan sonra değiştiği için geri alınamadı; dosyayı kendiniz eski hâline getirin.',
  FIX_NOT_APPLICABLE:
    'Bu bulgu için AI düzeltmesi uygulanamaz (bulgu açık değil veya dosya konumu yok). Durum değişmedi.',
  FINDING_NOT_DECIDABLE:
    'Bu bulgu şu anki durumunda bu kararı kabul etmiyor. Durum değişmedi.',
  /* --- round 4 (#10 reports) codes from crates/contract ErrorCode --- */
  REPORT_FORMAT_UNSUPPORTED:
    'Bu biçim bu sürümde dışa aktarılamıyor. Farklı bir biçim seçip yeniden deneyin.',
  REPORT_TARGET_INVALID:
    'Rapor kaydedilemedi: kaydetme konumu geçersiz. Tam bir dosya yolu seçin.',
  REPORT_TARGET_EXISTS: 'Bu konumda aynı adlı bir dosya zaten var.',
  REPORT_WRITE_FAILED: 'Rapor kaydedilemedi. Farklı bir konum seçip yeniden deneyin.',
  /* --- round-4 fix (QA-R4-01) editor-base codes from crates/contract ErrorCode --- */
  FIX_NO_FILE_LOCATION:
    'Bu bulgu bir dosya konumuna bağlı değil; düzenlenecek dosya yok.',
  FIX_FILE_UNREADABLE:
    'Dosya okunamadı; erişim iznini veya dosyanın durumunu kontrol edip yeniden deneyin.',
  FIX_UNSUPPORTED_FILE:
    'Bu dosya ikili (binary) veya geçersiz kodlamada olduğu için metin olarak düzenlenemez.',
  FIX_FILE_TOO_LARGE:
    'Dosya çok büyük; bu düzenleyicide en fazla 256 KB dosya düzenlenebilir.',
  /* --- round 5 (#33 local AI discovery) codes from crates/contract ErrorCode --- */
  AI_CLI_NOT_FOUND: 'Seçilen CLI ajanı bulunamadı. Kurulu olduğundan emin olup yeniden tarayın.',
  AI_CLI_FAILED:
    'CLI ajanı isteği tamamlayamadı. Oturumunuzun açık olduğunu kontrol edip yeniden deneyin.',
  AI_LOCAL_UNAVAILABLE:
    'Yerel model sunucusuna ulaşılamadı. Sunucunun çalıştığını kontrol edin.',
  AI_MODEL_NOT_FOUND: 'Seçilen model yerel sunucuda bulunamadı.',
  /* --- round 6 (#11/#12 authorized active test) codes from crates/contract ErrorCode --- */
  AUTHORIZATION_REQUIRED:
    'Yazılı yetki onayı yok veya geçersiz. Önce kapsamı ve yazılı yetkiyi kaydedin; onaysız hiçbir istek gönderilmez.',
  AUTHORIZATION_SCOPE_MISMATCH:
    'Kapsam değişti; yazılı yetki onayı yenilenmeli. Kapsamı kaydedip yeniden onaylayın.',
  ACTIVE_RUN_NOT_FOUND: 'Aktif test çalıştırması bulunamadı.',
  ACTIVE_OUT_OF_SCOPE:
    'Kapsam dışına yönlendirme engellendi; çalıştırma durduruldu ve kapsam dışı adrese istek gönderilmedi.',
  ACTIVE_BUDGET_EXHAUSTED: 'İstek bütçesi doldu; çalıştırma tamamlandı ve yeni istek gönderilmedi.',
  ACTIVE_STOPPED: 'Çalıştırma durduruldu; sonrasında yeni istek gönderilmedi.',
  ACTIVE_NETWORK:
    'İnternet bağlantısı yok; aktif test başlatılamadı. Bağlantınızı kontrol edip yeniden deneyin.',
  /* --- round 7 (#13/#15 existing tests) codes from crates/contract ErrorCode --- */
  TEST_FRAMEWORK_UNSUPPORTED:
    'Proje .NET/C# veya Angular/TypeScript değil ya da test çerçevesi desteklenmiyor. Desteklenen ilk set: .NET/C# + Angular/TypeScript.',
  DOTNET_SDK_NOT_FOUND:
    'Test koşucusu çalıştırılamadı: .NET SDK bulunamadı veya test çerçevesi projede yok. Testler çalıştırılmadı.',
  KARMA_UNSUPPORTED:
    'Test çerçevesi çalıştırılamadı: Karma bu sürümde desteklenmiyor. Desteklenen ilk set: .NET/C# + Angular/TypeScript.',
  UNSUPPORTED_RUNNER:
    'Test çerçevesi çalıştırılamadı: bu Angular test yapılandırması desteklenmiyor (yalnız Vitest desteklenir). Desteklenen ilk set: .NET/C# + Angular/TypeScript.',
  NPM_DEPS_MISSING:
    'Test çerçevesi çalıştırılamadı: bağımlılıklar kurulu değil (npm install gerekli). Testler çalıştırılmadı.',
  RUNNER_MISSING:
    'Test koşucusu çalıştırılamadı: Node.js veya test koşucusu bulunamadı. Testler çalıştırılmadı.',
  NODE_NOT_FOUND:
    'Test koşucusu çalıştırılamadı: Node.js bulunamadı. Testler çalıştırılmadı.',
  NOT_ANGULAR: 'Bu proje bir Angular projesi değil; Angular testleri çalıştırılamadı.',
  NO_TEST_TARGET:
    'Angular projesinde test hedefi tanımlı değil. Testler çalıştırılamadı.',
  BUILD_FAILED:
    'Testler çalıştırılamadı: derleme hatası. Hataları düzeltip yeniden deneyin.',
  RUNNER_CRASHED:
    'Test çalıştırması yarıda kesildi (koşucu kapandı). Tamamlanan testler korundu.',
  BROWSER_CRASH: 'Test tarayıcısı beklenmedik şekilde kapandı. Tamamlanan testler korundu.',
  BROWSER_MISSING: 'Test tarayıcısı bulunamadı; testler çalıştırılamadı.',
  TEST_TIMEOUT:
    'Test çalıştırması zaman aşımına uğradı. Tamamlanan testler korundu; yeniden deneyin.',
  TEST_RUN_NOT_FOUND: 'Test çalıştırması bulunamadı.',
  TEST_RESULT_NOT_FOUND: 'Test sonucu bulunamadı.',
  TEST_RUN_ALREADY_RUNNING:
    'Zaten sürmekte olan bir test çalıştırması var. Önce onu iptal edin.',
  /* --- round 8 (#14/#16 AI test generation and failed-test fix) codes from crates/contract ErrorCode --- */
  GENERATED_TEST_NOT_FOUND: 'Üretilen test kaydı bulunamadı.',
  TARGET_FILE_CHANGED:
    'Dosya onaydan önce değişti; yeni dosyalar için yeniden öneri isteyin.',
  TEST_GENERATION_BAD_RESPONSE:
    'Test üretilemedi: AI yanıtı çalıştırılabilir test dosyası içermiyor. Yeniden deneyin.',
  /* --- round 9 (#17 Angular e2e generation/run + failure screenshot) codes --- */
  PLAYWRIGHT_UNAVAILABLE:
    'Test koşucusu çalıştırılamadı: Playwright bulunamadı. E2E testleri bu cihazda çalıştırılamaz.',
  TEST_SCREENSHOT_NOT_FOUND: 'Bu test için ekran görüntüsü bulunamadı.',
  TEST_SCREENSHOT_TOO_LARGE: 'Ekran görüntüsü çok büyük (en fazla 5 MB); bu görünümde gösterilemedi.',
  NO_PLAYWRIGHT: 'Playwright bulunamadı — e2e testleri bu cihazda çalıştırılamaz.',
  NO_E2E_CONFIG: 'E2E yapılandırması bulunamadı.',
  NO_E2E_TESTS: 'Bu projede e2e testi bulunamadı.',
  NOT_ANGULAR_E2E: 'Bu proje bir Angular projesi değil; Angular e2e testleri çalıştırılamadı.',
  PLAYWRIGHT_MISSING:
    'Test koşucusu çalıştırılamadı: Playwright bulunamadı. E2E testleri bu cihazda çalıştırılamaz.',
  /* test_runs.error_code reason codes (testkit) kept here for run-state copy */
  NO_TEST_PROJECTS: 'Bu projede test projesi bulunamadı. Desteklenen ilk set: .NET/C# + Angular/TypeScript.',
  TARGET_REQUIRED: 'Birden fazla test projesi var; hangisinin çalıştırılacağı belirtilmedi.',
  TIMEOUT: 'Test çalıştırması zaman aşımına uğradı. Tamamlanan testler korundu; yeniden deneyin.',
  RUNNER_ERROR: 'Test koşucusu beklenmeyen bir hata döndürdü. Testler çalıştırılamadı.',
  SPAWN_FAILED: 'Test koşucusu başlatılamadı. Testler çalıştırılmadı.',
  IO_ERROR: 'Test çalıştırması sırasında dosya okunamadı veya yazılamadı.',
  /* --- round 10 (#18/#19/#20 package inventory, update, update fix) codes --- */
  INVENTORY_NOT_FOUND: 'Paket envanteri bulunamadı. Envanteri yeniden çıkarın.',
  PACKAGE_INVENTORY_NOT_FOUND: 'Paket envanteri bulunamadı. Envanteri yeniden çıkarın.',
  INVENTORY_READ_FAILED:
    'Paket envanteri okunamadı. Envanteri yeniden çıkarmayı deneyin.',
  INVENTORY_BAD_FORMAT:
    'Paket dosyaları okunamadı (biçim beklenenden farklı). Envanter çıkarılamadı.',
  INVENTORY_UNREADABLE:
    'Paket dosyaları okunamadı (erişim izni yok). Envanter çıkarılamadı.',
  UPDATE_NOT_FOUND: 'Güncelleme kaydı bulunamadı.',
  PACKAGE_UPDATE_NOT_FOUND: 'Güncelleme kaydı bulunamadı.',
  UPDATE_INVALID_STATE:
    'Güncelleme bu adımda bu işlemi kabul etmiyor; ekranı yenileyip yeniden deneyin.',
  UPDATE_REVERT_CONFLICT: 'Geri alınamaz: dosya güncellemeden sonra değiştirilmiş.',
  UPDATE_FIX_NOT_APPLICABLE:
    'Bu güncelleme için AI düzeltmesi uygulanamaz (güncelleme doğrulanmadı durumunda değil). Durum değişmedi.',
  UPDATE_FIX_BAD_RESPONSE:
    'AI yanıtı uygulanabilir bir düzeltme içermiyor. Yeniden deneyin.',
  /* --- round 11 (#21/#22/#23 git/CI + auto select plan) codes from crates/contract ErrorCode --- */
  GITHUB_APP_NOT_CONFIGURED:
    'GitHub App yapılandırılmamış; kişisel erişim belirteci (PAT) ile bağlanabilirsiniz.',
  GITHUB_API_ERROR:
    'GitHub API isteği başarısız oldu. İnternet bağlantınızı kontrol edip yeniden deneyin.',
  GITHUB_PROTECTED_BRANCH:
    'Hedef dal korumalı; doğrudan push yapılmaz — yeni dal oluşturup PR açın.',
  GITHUB_PR_EXISTS: 'Bu dal için zaten açık bir PR var.',
  NOT_A_GIT_REPO: 'Bu klasör bir git deposu değil.',
  GIT_BRANCH_INVALID:
    'Dal adı geçersiz. Yalnız harf, rakam, nokta, alt çizgi, tire ve / kullanın (en fazla 100 karakter, ".." yok).',
  GIT_COMMIT_FAILED: 'Commit oluşturulamadı (git hatası veya hook reddi). Çalışma alanı değişmedi.',
  GIT_PUSH_FAILED:
    'Push tamamlanamadı (uzak depoda yeni commit’ler olabilir veya ağ hatası). Uzak depo ve yerel dal değişmedi.',
  GIT_NOTHING_TO_COMMIT: 'Commit edilecek değişiklik yok.',
  GIT_ACTION_FAILED: 'Git işlemi tamamlanamadı. Çalışma alanınız değişmedi; yeniden deneyin.',
  AUTO_SELECT_DISABLED:
    '"Otomatik seçim" modu kapalı; plan hazırlanmaz. Önce modu açın.',
  AUTO_PLAN_NOT_FOUND: 'Plan bulunamadı; yeniden plan hazırlayın.',
  AUTO_PLAN_INVALID_STATE:
    'Plan bu adımda bu işlemi kabul etmiyor; ekranı yenileyip yeniden deneyin.',
  /* --- D module (S0/§13.2; mirrors screens/d/dApi.ts to keep one shared fallback) --- */
  UNSUPPORTED_KERNEL:
    "Bu sistemde çekirdek düzeyi izleme desteklenmiyor (Linux'ta çekirdek 5.8 veya üzeri ve BTF gerekir). D izleme bu cihazda etkinleştirilemez.",
  D_NOT_ACTIVATED: 'İzleme etkin değil. Önce D modülünü etkinleştirin.',
  D_ALREADY_ENABLED: 'İzleme zaten etkin. Önce durdurun.',
  D_INSTALL_FAILED:
    'Etkinleştirme tamamlanamadı: servis kurulamadı veya başlatılamadı. Yeniden deneyin.',
  D_ELEVATION_DENIED: 'Yönetici izni vermediniz; servis kurulmadı, izleme kapalı.',
  D_PERMISSION_REQUIRED:
    'Gerekli izin verilmedi (Sistem Uzantısı); servis kurulmadı, izleme kapalı.',
  D_SERVICE_UNAVAILABLE:
    'İzleme servisi yanıt vermiyor. Yeniden deneyin; sorun sürerse uygulamayı yönetici olarak yeniden başlatın.',
  D_EXTENSION_NOT_AVAILABLE:
    'Eklenti kurulu görünmüyor veya tarayıcıyla bağlantı kurulamadı. Tarayıcıda eklentinin kurulu olduğundan emin olup yeniden denetleyin.',
  D_STOP_NOT_PENDING: 'Kayıt kararı artık gerekli değil (seçim zaten uygulanmış olabilir).',
  /* --- Packaging P0: application update (#32, §13.6) --- */
  APP_UPDATE_NETWORK:
    'Güncelleme indirilemedi (bağlantı kesildi). Mevcut sürüm çalışmaya devam ediyor.',
  APP_UPDATE_SIGNATURE:
    'Güncelleme paketi doğrulanamadı (imza); kabul edilmedi. Mevcut sürüm çalışmaya devam ediyor.',
  APP_UPDATE_NOT_AVAILABLE:
    'Güncelleme artık kullanılamıyor (yeni sürüm bilgisi güncel değil veya onay süresi doldu). Yeniden denetleyin.',
  APP_UPDATE_FAILED:
    'Güncelleme kurulamadı. Mevcut sürüm çalışmaya devam ediyor.',
};

const FALLBACK = 'Beklenmeyen bir hata oluştu. Yeniden deneyin.';

/**
 * Accepts an error code + details. A diagnostic `message` may be present on
 * the input (it comes with the payload) but is deliberately never read.
 */
export interface ErrorLike {
  code: ErrorCode | (string & {});
  details?: unknown;
  message?: string;
}

function readDetail(details: unknown, key: string): unknown {
  if (typeof details !== 'object' || details === null) return undefined;
  return (details as Record<string, unknown>)[key];
}

export function userMessageForError(error: ErrorLike): string {
  const code = error.code;

  if (code === 'WORKSPACE_UNREADABLE') {
    // BE details.reason: 'not_found' | 'permission_denied' | 'unreadable'
    const reason = readDetail(error.details, 'reason');
    if (reason === 'not_found') return MESSAGES.WORKSPACE_NOT_FOUND as string;
    return MESSAGES.WORKSPACE_UNREADABLE as string;
  }

  if (code.startsWith('KB_HTTP_')) {
    const status = code.slice('KB_HTTP_'.length);
    return `Bilgi tabanı güncellenemedi (kaynak sunucu yanıt vermedi: HTTP ${status}). Son başarılı sürüm kullanılmaya devam ediyor.`;
  }

  // #09: guard blocks are mapped by cause (test removal/skip, `.only`, binary).
  if (code === 'FIX_GUARD_BLOCKED' || code === 'GUARD_BLOCKED') {
    const cause = readDetail(error.details, 'guard_result') ?? readDetail(error.details, 'reason');
    if (cause === 'blocked_only_directive') {
      return 'Bu düzenleme testte .only bırakıyor; diğer testler atlanır. Öneri uygulanamaz; .only kaldırıp yeniden deneyin.';
    }
    if (cause === 'blocked_binary') {
      return 'Bu dosya ikili (binary) olduğu için metin olarak düzenlenemez.';
    }
    return MESSAGES.FIX_GUARD_BLOCKED as string;
  }

  // #09: the editor base could not be read; select calm copy by BE details.reason.
  if (code === 'FIX_FILE_UNREADABLE') {
    const reason = readDetail(error.details, 'reason');
    if (reason === 'not_found' || reason === 'not_a_file') {
      return 'Dosya çalışma alanında bulunamadı.';
    }
    if (reason === 'invalid_path' || reason === 'outside_workspace') {
      return 'Dosya yolu geçersiz veya çalışma alanının dışında.';
    }
    if (reason === 'workspace_missing') return 'Çalışma klasörü bulunamadı.';
    return MESSAGES.FIX_FILE_UNREADABLE as string;
  }

  // #10: report write failures are mapped by reason (UX G4 error copy).
  if (code === 'REPORT_WRITE_FAILED') {
    const reason = readDetail(error.details, 'reason');
    if (reason === 'permission_denied') return 'Rapor kaydedilemedi: seçilen konuma yazma izni yok.';
    if (reason === 'not_found') return 'Rapor kaydedilemedi: seçilen klasör bulunamadı.';
    if (reason === 'disk_full') return 'Rapor kaydedilemedi: disk dolu. Yer açıp yeniden deneyin.';
    return MESSAGES.REPORT_WRITE_FAILED as string;
  }

  const mapped = MESSAGES[code];
  if (mapped !== undefined) return mapped;
  // Unknown inventory/update read failures share one honest read-failure copy.
  if (code.startsWith('INVENTORY_')) return MESSAGES.INVENTORY_READ_FAILED as string;
  if (code.startsWith('UPDATE_')) {
    return 'Güncelleme işlemi tamamlanamadı; ekranı yenileyip yeniden deneyin.';
  }
  // Unknown git / GitHub failures keep one honest copy per family.
  if (code.startsWith('GIT_')) {
    return 'Git işlemi tamamlanamadı; ekranı yenileyip yeniden deneyin.';
  }
  if (code.startsWith('GITHUB_')) {
    return 'GitHub işlemi tamamlanamadı; bağlantıyı kontrol edip yeniden deneyin.';
  }
  if (code.startsWith('AUTO_PLAN_')) {
    return 'Plan işlemi tamamlanamadı; ekranı yenileyip yeniden deneyin.';
  }
  return FALLBACK;
}
