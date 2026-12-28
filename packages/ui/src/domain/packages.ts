/**
 * Module A — "Sürüm ve paketler" (#18/#19/#20, UX F5, E-26…E-29). Fixed
 * Turkish copy and pure helpers over the view models built in
 * `ipc/adapters.ts`.
 *
 * Invariants encoded here:
 *  - inventory extraction is read-only and works offline without AI;
 *  - the product never installs/updates machine-level SDK/runtime (D14);
 *  - "bilinmiyor" is always written when KEV/EPSS/advisory data is absent;
 *  - a skipped test is never counted as passed and an update with skipped
 *    tests is never "doğrulandı";
 *  - unverified updates offer a single reversible action (revert);
 *  - the AI update-fix never hides failures (guard blocks test removal/skip,
 *    expectation changes need a separate confirmation).
 */
import type {
  PackageEcosystem,
  PackageKnowledge,
  PackageSeverity,
  PackageUpdateItem,
  PackageUpdateStepStatus,
  PackageUpdateTestSummary,
  PackageUpdateType,
} from '../ipc/contract';
import type { FixFileView, FixProposalView } from '../ipc/adapters';
import { SEVERITY_LABELS, SEVERITY_ORDER } from './labels';
import { fixedTr } from './format';

/* ------------------------------------------------------------------ */
/* View models (built from wire payloads in ipc/adapters.ts)           */
/* ------------------------------------------------------------------ */

export interface PackageAdvisoryView {
  osvId: string;
  aliases: string[];
  cveIds: string[];
  summary: string | null;
  severity: PackageSeverity;
  severityLabel: string;
  cvssScore: number | null;
  cvssVector: string | null;
  kev: boolean | null;
  kevDueDate: string | null;
  epssScore: number | null;
  epssPercentile: number | null;
  fixedVersions: string[];
  kbSnapshotVersion: string;
  knowledge: PackageKnowledge;
  /** "CVE-2024-21907 · Yüksek" */
  titleLine: string;
  /** "KEV: hayır" | "KEV: evet" | "KEV: bilinmiyor" */
  kevLabel: string;
  /** "EPSS %0,4" | "EPSS: bilinmiyor" */
  epssLabel: string;
  knowledgeLabel: string;
}

export interface PackageItemView {
  id: string;
  ecosystem: PackageEcosystem;
  name: string;
  installedVersion: string | null;
  requestedRange: string | null;
  isDirect: boolean;
  isDev: boolean;
  latestVersion: string | null;
  latestSource: string;
  proposedVersion: string | null;
  updateType: PackageUpdateType;
  isOutdated: boolean;
  advisoryCount: number;
  sourceFile: string | null;
  dependencyKind: string | null;
  knowledge: PackageKnowledge;
  advisories: PackageAdvisoryView[];
  /** Selectable only when a proposed update exists. */
  selectable: boolean;
  /** "2 açık · Yüksek" | "açık yok" | "bilinmiyor" */
  advisoryBadge: string;
  advisoryLevel: PackageSeverity;
  /** "KEV" / "EPSS %0,4" / "sahada sömürülme: bilinmiyor" (row-level tags). */
  exploitTags: string[];
  updateTypeLabel: string;
  sourceLabel: string;
  sourceNote: string | null;
  /** Accessible name of the row expand/collapse button. */
  rowSummary: string;
}

export interface PackageSdkGuidanceView {
  status: string;
  message: string;
  guidance: string | null;
}

export interface PackageInventoryView {
  id: string;
  sessionId: string;
  state: string;
  dotnetTfm: string | null;
  dotnetSdk: {
    globalJsonPin: string | null;
    installedSdks: string[];
    installedRuntimes: string[];
  } | null;
  sdkGuidance: PackageSdkGuidanceView | null;
  angularVersion: string | null;
  lockfiles: string[];
  summary: { totalItems: number; vulnItems: number; outdatedItems: number };
  createdAt: string;
  items: PackageItemView[];
}

export interface PackageUpdateItemView {
  package: string;
  ecosystem: PackageEcosystem;
  fromVersion: string | null;
  toVersion: string;
  updateType: PackageUpdateType;
  updateTypeLabel: string;
}

export interface PackageUpdateFileView {
  path: string;
  changeType: string | null;
  changeLabel: string;
  beforeShaShort: string | null;
  afterShaShort: string | null;
}

export interface PackageUpdateStepView {
  step: string;
  label: string;
  status: PackageUpdateStepStatus;
  statusLabel: string;
  message: string | null;
}

export interface PackageUpdateView {
  id: string;
  inventoryId: string;
  state: string;
  hasMajor: boolean;
  items: PackageUpdateItemView[];
  files: PackageUpdateFileView[];
  steps: PackageUpdateStepView[];
  diffFiles: FixFileView[];
  buildOk: boolean | null;
  testSummary: PackageUpdateTestSummary | null;
  errorMessage: string | null;
  guidance: string | null;
  fixId: string | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
  revertedAt: string | null;
}

export interface PackageUpdatePayloadView {
  updateId: string;
  inventoryId: string;
  items: PackageUpdateItemView[];
  files: PackageUpdateFileView[];
  hasMajor: boolean;
  steps: string[];
  reversibilityNote: string | null;
  /** Fixed approval statements (Turkish) carried by the BE payload. */
  statements: string[];
}

/* ------------------------------------------------------------------ */
/* E-26 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const PKG_TAB_TITLE = 'Sürüm ve paketler';
export const PKG_TABS_LABEL = 'Paket ekosistemleri';
export const PKG_ECO_LABELS: Record<'dotnet' | 'npm', string> = {
  dotnet: '.NET',
  npm: 'Angular',
};
export const PKG_INTRO =
  'Envanter .NET ve Angular bağımlılıklarını sürüm bazında listeler, bilinen açıkları ve önerilen güncellemeleri gösterir. Envanter çıkarma salt okunurdur; dosyalarınızı değiştirmez.';
export const PKG_LOADING = 'Bağımlılıklar okunuyor…';
export const PKG_REFRESHING = 'Envanter çıkarılıyor…';
export const PKG_EXTRACT = 'Envanteri çıkar';
export const PKG_REFRESH = 'Yenile';
export const PKG_READONLY_NOTE =
  'Envanter çıkarma dosyalarınızı değiştirmez; internet/AI gerekmez (sürüm önerileri için kayıt defteri yoksa bilgi tabanı kullanılır).';
export const PKG_READONLY_SHORT = 'Salt okunur: bu ekran hiçbir dosyayı değiştirmez.';
export const PKG_SDK_NO_INSTALL_NOTE =
  'Duyarga makine düzeyinde SDK/runtime kurmaz veya güncellemez.';
export const PKG_NO_INVENTORY =
  'Bu projede paket dosyası bulunamadı (package.json / *.csproj). Duyarga .NET ve Angular bağımlılıklarını listeler.';
export const PKG_EMPTY_ECO = 'Bu projede paket bulunamadı.';
export const PKG_UNSUPPORTED =
  'Bu projede .NET/Angular bağımlılığı bulunamadı. Desteklenen ilk set: .NET/C# + Angular/TypeScript.';
export const PKG_FILTER_LABEL = 'Paket filtresi';
export const PKG_FILTER_ALL = 'Tümü';
export const PKG_FILTER_VULN = 'Açığı olanlar';
export const PKG_FILTER_OUTDATED = 'Eski paketler';
export const PKG_FILTER_EMPTY = 'Bu filtreye uyan paket yok.';
export const PKG_CLEAR_FILTERS = 'Filtreleri temizle';
export const PKG_UPDATE_SELECTED = 'Seçilenleri güncelle';
export const PKG_PREPARING = 'Hazırlanıyor…';
export const PKG_NO_ADVISORY_UNKNOWN =
  'Bu paket için bilinen açık bilgisi yok (bilinmiyor).';
export const PKG_NO_ADVISORY_KNOWN = 'Bu paketin bilinen sürümünde açık yok.';
export const PKG_UNKNOWN = 'bilinmiyor';
export const PKG_DETAIL_ADVISORIES_HEADING = 'Bilinen açıklar';
export const PKG_DETAIL_SOURCE_LABEL = 'Kaynak dosya';
export const PKG_DETAIL_KIND_LABEL = 'Bağımlılık türü';
export const PKG_DETAIL_RANGE_LABEL = 'İstenen aralık';
export const PKG_DEV_TAG = 'geliştirme bağımlılığı';
export const PKG_DIRECT_TAG = 'doğrudan';
export const PKG_TRANSITIVE_TAG = 'transitif';
export const PKG_KNOWLEDGE_LABEL = 'Bilgi düzeyi';
export const PKG_SDK_BOX_TITLE = 'SDK / çalışma zamanı uyumluluğu';
export const PKG_TARGET_FRAMEWORK_LABEL = 'Hedef çatı';
export const PKG_ANGULAR_VERSION_LABEL = 'Angular sürümü';
export const PKG_LOCKFILES_LABEL = 'Kilit dosyaları';
export const PKG_SDK_INSTALLED_LABEL = 'Makinedeki SDK';
export const PKG_GLOBAL_JSON_LABEL = 'global.json pin';
export const PKG_GUIDANCE_OPEN = 'Yönlendirmeyi aç';
export const PKG_SDK_OK_PREFIX = 'Hedef çatı';

/* ------------------------------------------------------------------ */
/* E-27 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const PKG_APPROVAL_TITLE = 'Bu paket güncellemesi uygulansın mı?';
export const PKG_APPROVAL_EYEBROW = 'Paket güncelleme onayı';
export const PKG_APPROVAL_PACKAGES_HEADING = 'Güncellenecek paketler';
export const PKG_APPROVAL_FILES_HEADING = 'Değişecek bağımlılık dosyaları';
export const PKG_APPROVAL_STEPS_HEADING = 'Yapılacak adımlar';
export const PKG_APPROVAL_INTRO =
  'Onaylarsanız bağımlılık dosyaları güncellenir, paketler geri yüklenir, proje derlenir ve mevcut testler çalıştırılır.';
export const PKG_APPROVAL_WHAT =
  'Güncelleme sonrası: bağımlılık dosyaları güncellenir → paketler geri yüklenir → proje derlenir → mevcut testler çalıştırılır.';
export const PKG_MAJOR_TITLE = 'Majör güncelleme — kırılma riski';
export const PKG_MAJOR_BODY =
  "Majör sürüm atlaması API değişiklikleri içerebilir; derlemeyi veya testleri kırabilir. Güncelleme sonrası derleme ve mevcut testler çalıştırılır. Başarısız olursa sonuç 'güncelleme doğrulanmadı' olur ve tek işlemle geri dönebilirsiniz.";
export const PKG_MAJOR_CHECKBOX = 'Majör güncelleme riskini anladım';
export const PKG_MAJOR_HINT = 'Majör güncelleme riskini onaylamadan devam edilemez.';
export const PKG_APPROVE = 'Onayla ve güncelle';
export const PKG_APPROVING = 'Güncelleniyor…';
export const PKG_CANCEL = 'Vazgeç';
export const PKG_CANCELLING = 'Vazgeçiliyor…';
export const PKG_REVERSIBLE_NOTE =
  'Geri alınabilir: güncelleme öncesi geri dönüş noktası oluşturulur.';
export const PKG_CONTEXT_CHANGED =
  'Dosyalar onaydan önce değişti; envanteri yenileyip yeniden deneyin.';
export const PKG_CONFIRMATION_HINT = 'Devam etmek için gerekli onay kutularını işaretleyin.';
export const PKG_DEFAULT_STEPS: readonly string[] = [
  'Geri dönüş noktası',
  'Bağımlılık dosyaları',
  'Geri yükleme',
  'Derleme',
  'Mevcut testler',
  'Sonuç',
];
export const PKG_UPDATE_COLUMN_PACKAGE = 'Paket';
export const PKG_UPDATE_COLUMN_CHANGE = 'Eski → yeni';
export const PKG_UPDATE_COLUMN_TYPE = 'Tür';

/* ------------------------------------------------------------------ */
/* E-28 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const PKG_UPDATE_TITLE = 'Güncelleme sonucu';
export const PKG_UPDATE_LOADING = 'Güncelleme durumu okunuyor…';
export const PKG_STEPS_LABEL = 'Güncelleme adımları';
export const PKG_RUNNING = 'Güncelleme uygulanıyor…';
export const PKG_VERIFYING = 'Güncelleme uygulandı; doğrulama sürüyor…';
export const PKG_STARTING = 'Güncelleme başlatılıyor…';
export const PKG_VERIFIED_HEADLINE = 'Doğrulandı';
export const PKG_BUILD_ONLY_MESSAGE =
  'Doğrulandı (yalnız derleme) — bu projede test bulunamadı.';
export const PKG_UNVERIFIED_HEADLINE = 'Güncelleme doğrulanmadı';
export const PKG_UNVERIFIED_SKIPPED_HEADLINE =
  'Güncelleme doğrulanmadı — atlanan testler geçti sayılmaz';
export const PKG_SKIPPED_NOTE = 'Atlanan testler geçti sayılmaz.';
export const PKG_ERROR_DETAILS = 'Hata ayrıntısı';
export const PKG_GUIDANCE_HEADING = 'Yönlendirme';
export const PKG_REVERT_PRIMARY = 'Geri dön (güncelleme öncesine)';
export const PKG_REVERTING = 'Geri alınıyor…';
export const PKG_REVERTED_MESSAGE =
  'Geri alındı — dosyalar ve paketler güncelleme öncesi durumuna döndü.';
export const PKG_REVERT_CONFLICT = 'Geri alınamaz: dosya güncellemeden sonra değiştirilmiş.';
export const PKG_BACK_TO_INVENTORY = 'Envantere dön';
export const PKG_RETRY = 'Yeniden dene';
export const PKG_OPEN_REPORT = 'Rapora dön';
export const PKG_RETRY_UPDATE = 'Yeniden dene';
export const PKG_AI_FIX = 'AI ile hatayı çöz';
export const PKG_AI_INVITE_NOTE =
  'AI ile hata analizi için AI anahtarı gerekir; hata raporu ve deterministik yönlendirme yukarıda.';
export const PKG_FAILED_HEADLINE = 'Güncelleme tamamlanamadı';
export const PKG_CANCELLED_HEADLINE = 'Güncelleme iptal edildi';
export const PKG_FAILED_MESSAGE =
  'Güncelleme tamamlanamadı. Dosyalar ve paketler güncelleme öncesi durumuna döndürülemediyse geri dönerek yeniden deneyin.';
export const PKG_CANCELLED_MESSAGE = 'Güncelleme iptal edildi; dosyalar ve paketler değişmedi.';
export const PKG_DIFF_HEADING = 'Değişiklik farkı (diff)';
export const PKG_FILES_HEADING = 'Değişen dosyalar';
export const PKG_TESTS_HEADING = 'Test sonuçları';
export const PKG_BUILD_HEADING = 'Derleme';
export const PKG_BUILD_OK = 'Derleme başarılı';
export const PKG_BUILD_FAILED = 'Derleme başarısız';
export const PKG_HASH_BEFORE = 'önce';
export const PKG_HASH_AFTER = 'sonra';
export const PKG_UPDATE_NOT_FOUND = 'Güncelleme kaydı bulunamadı.';

/* ------------------------------------------------------------------ */
/* E-29 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const PKG_FIX_AI_WAITING = 'Hata analiz ediliyor…';
export const PKG_FIX_PREPARING = 'Düzeltme hazırlanıyor…';
export const PKG_FIX_TITLE = 'Bu düzeltme uygulansın mı?';
export const PKG_FIX_EYEBROW = 'Güncelleme düzeltme onayı';
export const PKG_FIX_ROOT_CAUSE_HEADING = 'Kök neden';
export const PKG_FIX_DIFF_HEADING = 'Önerilen düzeltme (diff)';
export const PKG_FIX_GUARD_TITLE = 'Test silme/atlama engeli';
export const PKG_FIX_GUARD_BLOCKED =
  'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.';
export const PKG_FIX_EXPECTATION_TITLE = 'Test beklentisi değişikliği';
export const PKG_FIX_EXPECTATION_WARNING =
  'Testin beklenen değeri değişiyor — onaylarsan raporda ayrı kalem olarak gösterilir.';
export const PKG_FIX_EXPECTATION_CHECKBOX =
  'Testin beklenen değeri değişiyor — onaylıyorum (raporda ayrı kalem olarak gösterilir)';
export const PKG_FIX_REVERSIBLE_NOTE =
  'Geri alınabilir: onaylarsanız düzeltme uygulanır, derleme ve testler yeniden çalıştırılır. Geri alınabilir.';
export const PKG_FIX_APPLYING =
  'Düzeltme uygulanıyor, derleme ve testler yeniden çalıştırılıyor…';
export const PKG_FIX_STEP_APPLY = 'Düzeltme uygulanıyor';
export const PKG_FIX_STEP_REBUILD = 'Derleme ve testler yeniden çalıştırılıyor';
export const PKG_FIX_STEP_RESULT = 'Sonuç';
export const PKG_FIX_OUTCOME_VERIFIED = 'Düzeltildi ve doğrulandı';
export const PKG_FIX_OUTCOME_STILL_OPEN = 'Hâlâ başarısız';
export const PKG_FIX_OUTCOME_UNVERIFIED = 'Yeniden çalıştırma tamamlanamadı';
export const PKG_FIX_REVERT_FIX = 'Düzeltmeyi geri al';
export const PKG_FIX_REVERTING_FIX = 'Düzeltme geri alınıyor…';
export const PKG_FIX_REVERTED_FIX = 'Düzeltme geri alındı; güncelleme duruyor.';
export const PKG_FIX_REVERT_UPDATE = 'Güncellemeyi geri al';
export const PKG_FIX_REVERTING_UPDATE = 'Güncelleme geri alınıyor…';
export const PKG_FIX_REVERT_NOTE =
  'Düzeltmeyi geri almak güncellemeyi korur; güncellemeyi geri almak güncelleme öncesine döner.';
export const PKG_FIX_ERROR_TITLE = 'Hata analiz edilemedi';
export const PKG_FIX_REJECTED_TOAST = 'AI düzeltmesi reddedildi; dosyalarda değişiklik yok.';
export const PKG_FIX_CLOSE = 'Kapat';
export const PKG_FIX_RESULT_HEADING = 'Düzeltme sonucu';
export const PKG_FIX_REVERTED_HEADING = 'Geri alındı';
export const PKG_FIX_UPDATE_REVERTED = PKG_REVERTED_MESSAGE;
export const PKG_FIX_REJECT = 'Vazgeç';
export const PKG_FIX_APPROVE = 'Onayla ve düzelt';
export const PKG_FIX_APPROVING = 'Uygulanıyor…';
export const PKG_FIX_CONFIRMATION_HINT = 'Devam etmek için gerekli onay kutularını işaretleyin.';
export const PKG_FIX_STEPS_LABEL = 'Düzeltme adımları';
export const PKG_FIX_STEP_RESULT_DONE = 'tamamlandı';
export const PKG_FIX_STEP_RESULT_STOPPED = 'tamamlanamadı';
export const PKG_FIX_NEW_PROPOSAL = "AI'dan yeni öneri iste";
export const PKG_PROGRESS_LABEL = 'Güncelleme ilerlemesi';
export const PKG_PROGRESS_TEXT = (finished: number, total: number): string =>
  `${finished}/${total} adım tamamlandı`;
export const PKG_UPDATED_PACKAGES_HEADING = 'Güncellenen paketler';
export const PKG_FIX_PREPARING_TITLE = 'Hata analizi hazırlanıyor';
export const PKG_FIX_APPLY_HEADING = 'Düzeltme uygulanıyor';
export const PKG_FIX_TEST_SKIPPED_NOTE = 'Atlanan testler geçti sayılmaz.';

/* ------------------------------------------------------------------ */
/* Labels & formatting                                                 */
/* ------------------------------------------------------------------ */

export function severityRank(severity: PackageSeverity): number {
  const idx = SEVERITY_ORDER.indexOf(severity);
  return idx === -1 ? 0 : SEVERITY_ORDER.length - idx;
}

export function packageSeverityLabel(severity: PackageSeverity): string {
  return SEVERITY_LABELS[severity] ?? SEVERITY_LABELS.unknown;
}

export function updateTypeLabel(type: PackageUpdateType): string {
  if (type === 'patch' || type === 'minor' || type === 'major') return type;
  if (type === 'none') return 'güncelleme yok';
  return 'bilinmiyor';
}

export function packageSourceLabel(source: string | null | undefined): string {
  if (source === 'registry') return 'kayıt defteri';
  if (source === 'kb') return 'bilgi tabanı';
  return 'bilinmiyor';
}

export function packageKnowledgeLabel(knowledge: PackageKnowledge): string {
  if (knowledge === 'known') return 'tam';
  if (knowledge === 'partial') return 'kısmi';
  return 'bilinmiyor';
}

/** "EPSS %0,4" (score 0..1) or "EPSS: bilinmiyor". */
export function formatEpss(score: number | null | undefined): string {
  if (score === null || score === undefined || !Number.isFinite(score)) return 'EPSS: bilinmiyor';
  return `EPSS %${fixedTr(score * 100, 1)}`;
}

export function formatKev(kev: boolean | null | undefined): string {
  if (kev === true) return 'KEV: evet';
  if (kev === false) return 'KEV: hayır';
  return 'KEV: bilinmiyor';
}

/** "12.0.3 → 13.0.3 (major)" from an update item. */
export function formatUpdateItemChange(item: {
  package: string;
  fromVersion: string | null;
  toVersion: string;
  updateType: PackageUpdateType | string;
}): string {
  const from = item.fromVersion ?? '—';
  const type = item.updateType as PackageUpdateType;
  return `${item.package} ${from} → ${item.toVersion} (${updateTypeLabel(type)})`;
}

export function formatTestSummary(ts: PackageUpdateTestSummary): string {
  return `Geçti ${ts.passed} · Kaldı ${ts.failed} · Atlandı ${ts.skipped}`;
}

/** "3 paket · 1 açıklı · 2 güncellenebilir" for one ecosystem tab. */
export function formatInventoryCounts(items: readonly PackageItemView[]): string {
  const total = items.length;
  const vuln = items.filter((item) => item.advisoryCount > 0 || item.advisories.length > 0).length;
  const updatable = items.filter((item) => item.selectable).length;
  return `${total} paket · ${vuln} açıklı · ${updatable} güncellenebilir`;
}

/* ------------------------------------------------------------------ */
/* Step labels                                                         */
/* ------------------------------------------------------------------ */

/** BE `PackageUpdateStep.step` values: `snapshot | edit | restore | build | test`. */
const STEP_LABELS: Record<string, string> = {
  snapshot: 'Geri dönüş noktası',
  edit: 'Bağımlılık dosyaları',
  restore: 'Geri yükleme',
  build: 'Derleme',
  test: 'Mevcut testler',
};

export function packageStepLabel(step: string): string {
  return STEP_LABELS[step] ?? step;
}

export function packageStepStatusLabel(status: PackageUpdateStepStatus): string {
  if (status === 'done') return 'tamamlandı';
  if (status === 'running') return 'sürüyor';
  if (status === 'failed') return 'başarısız';
  if (status === 'skipped') return 'atlandı';
  return 'bekliyor';
}

export function packageStepStatusIcon(status: PackageUpdateStepStatus): string {
  if (status === 'done') return '✓';
  if (status === 'running') return '▶';
  if (status === 'failed') return '✕';
  if (status === 'skipped') return '–';
  return '○';
}

export function packageChangeTypeLabel(changeType: string | null): string {
  if (changeType === 'modify' || changeType === 'edit') return 'değişiklik';
  if (changeType === 'new' || changeType === 'create' || changeType === 'add') return 'yeni dosya';
  if (changeType === 'delete' || changeType === 'remove') return 'dosya silme';
  return changeType ?? 'değişiklik';
}

export function shortHash(sha: string | null | undefined): string | null {
  if (!sha) return null;
  return sha.length > 8 ? sha.slice(0, 8) : sha;
}

/* ------------------------------------------------------------------ */
/* E-26 filters                                                        */
/* ------------------------------------------------------------------ */

export type PackageFilter = 'all' | 'vuln' | 'outdated';

export const PACKAGE_FILTER_OPTIONS: ReadonlyArray<{ id: PackageFilter; label: string }> = [
  { id: 'all', label: PKG_FILTER_ALL },
  { id: 'vuln', label: PKG_FILTER_VULN },
  { id: 'outdated', label: PKG_FILTER_OUTDATED },
];

export function filterPackageItems(
  items: readonly PackageItemView[],
  filter: PackageFilter,
): PackageItemView[] {
  if (filter === 'vuln') return items.filter((item) => item.advisoryCount > 0 || item.advisories.length > 0);
  if (filter === 'outdated') return items.filter((item) => item.isOutdated);
  return [...items];
}

/* ------------------------------------------------------------------ */
/* E-27 payload helpers                                                */
/* ------------------------------------------------------------------ */

export function approvalNeedsMajorAck(payload: Pick<PackageUpdatePayloadView, 'hasMajor'>): boolean {
  return payload.hasMajor;
}

export function approvalSteps(payload: Pick<PackageUpdatePayloadView, 'steps'>): string[] {
  if (payload.steps.length > 0) return payload.steps.map((step) => packageStepLabel(step));
  return [...PKG_DEFAULT_STEPS];
}

export function approvalReversibility(payload: Pick<PackageUpdatePayloadView, 'reversibilityNote'>): string {
  return payload.reversibilityNote && payload.reversibilityNote.trim() !== ''
    ? payload.reversibilityNote
    : PKG_REVERSIBLE_NOTE;
}

/* ------------------------------------------------------------------ */
/* E-28 result helpers                                                 */
/* ------------------------------------------------------------------ */

export type PackageResultKind =
  | 'starting'
  | 'running'
  | 'verifying'
  | 'verified'
  | 'verified_build_only'
  | 'fix_verified'
  | 'fix_still_open'
  | 'fix_unverified'
  | 'unverified_build'
  | 'unverified_test'
  | 'unverified_skipped'
  | 'unverified_generic'
  | 'reverted'
  | 'failed'
  | 'cancelled';

export type PackageFixOutcome = 'verified' | 'still_open' | 'unverified';

/** The outcome of an `ai_update_fix` proposal (`rescan_outcome`); null while not settled. */
export function packageFixOutcome(fix: FixProposalView | null): PackageFixOutcome | null {
  if (!fix) return null;
  if (fix.state === 'reverted' || fix.state === 'proposed' || fix.state === 'rejected') return null;
  if (fix.rescanOutcome === 'verified') return 'verified';
  if (fix.rescanOutcome === 'still_open') return 'still_open';
  if (fix.rescanOutcome === 'unverified') return 'unverified';
  return null;
}

export function isRunningUpdateState(state: string): boolean {
  return state === 'approved' || state === 'running' || state === 'applied' || state === 'proposed';
}

/**
 * Derives the E-28 result variant honestly:
 *  - `verified` only when the build succeeded AND no test was skipped/failed;
 *  - any skipped test makes the update "güncelleme doğrulanmadı";
 *  - after an AI update-fix the fix rerun outcome decides the final variant.
 */
export function packageResultKind(
  update: Pick<
    PackageUpdateView,
    'state' | 'buildOk' | 'testSummary' | 'fixId'
  >,
  fix: FixProposalView | null,
): PackageResultKind {
  const state = update.state;
  if (state === 'reverted') return 'reverted';
  if (state === 'cancelled') return 'cancelled';
  if (state === 'failed') return 'failed';
  if (state === 'proposed' || state === 'approved') return 'starting';
  if (state === 'running' || state === 'applied') {
    return update.fixId ? 'verifying' : state === 'applied' ? 'verifying' : 'running';
  }
  if (state === 'verified') {
    if (update.fixId && fix && fix.state !== 'reverted' && fix.rescanOutcome === 'verified') {
      return 'fix_verified';
    }
    const ts = update.testSummary;
    if (!ts || ts.total === 0) return 'verified_build_only';
    return 'verified';
  }
  // state === 'unverified'
  if (update.fixId && fix && fix.state !== 'reverted') {
    if (fix.rescanOutcome === 'still_open') return 'fix_still_open';
    if (fix.rescanOutcome === 'unverified') return 'fix_unverified';
  }
  if (update.buildOk === false) return 'unverified_build';
  const ts = update.testSummary;
  if (ts && ts.failed === 0 && ts.skipped > 0) return 'unverified_skipped';
  if (ts && ts.failed > 0) return 'unverified_test';
  return 'unverified_generic';
}

export function isTerminalResultKind(kind: PackageResultKind): boolean {
  return (
    kind !== 'starting' &&
    kind !== 'running' &&
    kind !== 'verifying'
  );
}

export function isUnverifiedKind(kind: PackageResultKind): boolean {
  return (
    kind === 'unverified_build' ||
    kind === 'unverified_test' ||
    kind === 'unverified_skipped' ||
    kind === 'unverified_generic' ||
    kind === 'fix_still_open' ||
    kind === 'fix_unverified'
  );
}

/** "Doğrulandı — derleme başarılı; 38 test geçti, 0 kaldı, 0 atlandı." */
export function verifiedMessage(ts: PackageUpdateTestSummary | null): string {
  if (!ts) return 'Doğrulandı — derleme başarılı.';
  return `Doğrulandı — derleme başarılı; ${ts.passed} test geçti, ${ts.failed} kaldı, ${ts.skipped} atlandı.`;
}

export interface PackageResultCopy {
  kind: PackageResultKind;
  headline: string;
  message: string;
  /** True when the "Atlanan testler geçti sayılmaz." note must be shown. */
  skippedNote: boolean;
  /** True when the executive "Güncelleme doğrulanmadı" banner/alert applies. */
  unverified: boolean;
}

export function packageResultCopy(
  update: Pick<PackageUpdateView, 'state' | 'buildOk' | 'testSummary' | 'fixId' | 'errorMessage'>,
  fix: FixProposalView | null,
): PackageResultCopy {
  const kind = packageResultKind(update, fix);
  const ts = update.testSummary;
  switch (kind) {
    case 'starting':
      return { kind, headline: PKG_STARTING, message: PKG_STARTING, skippedNote: false, unverified: false };
    case 'running':
      return { kind, headline: PKG_RUNNING, message: PKG_RUNNING, skippedNote: false, unverified: false };
    case 'verifying':
      return { kind, headline: PKG_VERIFYING, message: PKG_VERIFYING, skippedNote: false, unverified: false };
    case 'verified':
      return {
        kind,
        headline: PKG_VERIFIED_HEADLINE,
        message: verifiedMessage(ts),
        skippedNote: false,
        unverified: false,
      };
    case 'verified_build_only':
      return {
        kind,
        headline: PKG_VERIFIED_HEADLINE,
        message: PKG_BUILD_ONLY_MESSAGE,
        skippedNote: false,
        unverified: false,
      };
    case 'fix_verified':
      return {
        kind,
        headline: PKG_FIX_OUTCOME_VERIFIED,
        message: ts
          ? `Düzeltildi ve doğrulandı — derleme başarılı, ${ts.passed} test geçti.`
          : 'Düzeltildi ve doğrulandı — derleme ve testler yeniden çalıştırıldı.',
        skippedNote: false,
        unverified: false,
      };
    case 'fix_still_open':
      return {
        kind,
        headline: PKG_FIX_OUTCOME_STILL_OPEN,
        message:
          ts && ts.failed > 0
            ? `Hâlâ başarısız — ${ts.failed} test kaldı.`
            : 'Hâlâ başarısız — testler yine kaldı.',
        skippedNote: false,
        unverified: true,
      };
    case 'fix_unverified':
      return {
        kind,
        headline: PKG_FIX_OUTCOME_UNVERIFIED,
        message: 'Yeniden çalıştırma tamamlanamadı; düzeltme uygulandı ancak doğrulanamadı.',
        skippedNote: false,
        unverified: true,
      };
    case 'unverified_build':
      return {
        kind,
        headline: PKG_UNVERIFIED_HEADLINE,
        message:
          'Derleme başarısız. Dosyalar ve paketler şu an güncellenmiş durumda; geri dönerek güncelleme öncesine dönebilirsiniz.',
        skippedNote: false,
        unverified: true,
      };
    case 'unverified_test':
      return {
        kind,
        headline: PKG_UNVERIFIED_HEADLINE,
        message: ts
          ? `Derleme başarılı; testler: ${ts.passed} geçti, ${ts.failed} kaldı.`
          : 'Derleme başarılı; testler başarısız.',
        skippedNote: false,
        unverified: true,
      };
    case 'unverified_skipped':
      return {
        kind,
        headline: PKG_UNVERIFIED_SKIPPED_HEADLINE,
        message: ts
          ? `Derleme başarılı; testler: ${ts.passed} geçti, ${ts.failed} kaldı, ${ts.skipped} atlandı. Atlanan testler geçti sayılmaz.`
          : `Atlanan testler geçti sayılmaz.`,
        skippedNote: true,
        unverified: true,
      };
    case 'unverified_generic':
      return {
        kind,
        headline: PKG_UNVERIFIED_HEADLINE,
        message:
          'Güncelleme doğrulanamadı. Dosyalar ve paketler şu an güncellenmiş durumda; geri dönerek güncelleme öncesine dönebilirsiniz.',
        skippedNote: false,
        unverified: true,
      };
    case 'reverted':
      return {
        kind,
        headline: 'Geri alındı',
        message: PKG_REVERTED_MESSAGE,
        skippedNote: false,
        unverified: false,
      };
    case 'failed':
      return {
        kind,
        headline: PKG_FAILED_HEADLINE,
        message: PKG_FAILED_MESSAGE,
        skippedNote: false,
        unverified: false,
      };
    case 'cancelled':
      return {
        kind,
        headline: PKG_CANCELLED_HEADLINE,
        message: PKG_CANCELLED_MESSAGE,
        skippedNote: false,
        unverified: false,
      };
  }
}

/** True when the update carries a completed snapshot step (revert can restore it). */
export function updateHasSnapshot(update: Pick<PackageUpdateView, 'steps'>): boolean {
  return update.steps.some((step) => step.step === 'snapshot' && step.status === 'done');
}

/* ------------------------------------------------------------------ */
/* E-29 outcome helpers                                                */
/* ------------------------------------------------------------------ */

export function packageFixOutcomeHeadline(outcome: PackageFixOutcome): string {
  if (outcome === 'verified') return PKG_FIX_OUTCOME_VERIFIED;
  if (outcome === 'still_open') return PKG_FIX_OUTCOME_STILL_OPEN;
  return PKG_FIX_OUTCOME_UNVERIFIED;
}

export function packageFixOutcomeMessage(outcome: PackageFixOutcome): string {
  if (outcome === 'verified') return 'Düzeltildi ve doğrulandı — derleme başarılı, testler geçti.';
  if (outcome === 'still_open') return 'Hâlâ başarısız — testler yine kaldı. Yeni öneri isteyebilirsiniz.';
  return 'Yeniden çalıştırma tamamlanamadı; sonuç doğrulanamadı.';
}

/** "12.0.3 → 13.0.3" display used in the E-27 payload and update tables. */
export function formatItemVersions(item: Pick<PackageUpdateItem, 'from_version' | 'to_version'>): string {
  return `${item.from_version ?? '—'} → ${item.to_version}`;
}
