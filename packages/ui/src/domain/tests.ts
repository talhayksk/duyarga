/**
 * Module B — running existing .NET and Angular tests without AI (#13 / #15,
 * UX F6a, E-30, E-33). Fixed Turkish copy and pure helpers over the UI view
 * models built in `ipc/adapters.ts`.
 *
 * Invariants encoded here: "atlandı" is never counted as "geçti"; failed tests
 * are listed first; the product never claims unfinished tests ran.
 */
import type { TestFramework, TestOutcome, TestRun, TestRunStatus } from '../ipc/contract';
import { formatDuration } from './format';

/* ------------------------------------------------------------------ */
/* View models (built from wire payloads in ipc/adapters.ts)           */
/* ------------------------------------------------------------------ */

export interface TestProjectView {
  name: string;
  path: string;
  framework: TestFramework;
  /** Detected runner/framework (`xunit`, `vitest`, `playwright`, ...); null when unknown. */
  runner: string | null;
  testCount: number | null;
  supported: boolean;
  reasonCode: string | null;
}

export interface TestDiscoveryView {
  supportedFrameworks: TestFramework[];
  projects: TestProjectView[];
}

export interface TestRunView {
  id: string;
  sessionId: string;
  workspaceId: string;
  framework: TestFramework;
  target: string | null;
  status: TestRunStatus;
  passed: number;
  failed: number;
  skipped: number;
  total: number;
  completed: number;
  startedAt: string;
  finishedAt: string | null;
  durationMs: number | null;
  errorCode: string | null;
  errorMessage: string | null;
}

export interface TestResultView {
  id: string;
  runId: string;
  testKey: string;
  name: string;
  framework: TestFramework;
  outcome: TestOutcome;
  durationMs: number | null;
  failureMessage: string | null;
  locationFile: string | null;
  locationLine: number | null;
  stackTrace: string | null;
  remainingSteps: string[];
  screenshotPath: string | null;
  outputExcerpt: string | null;
  skipReason: string | null;
  /** True when the result belongs to an AI-generated test (#14). */
  isGenerated: boolean;
}

export type TestResultFilter = 'all' | 'failed' | 'skipped';

/* ------------------------------------------------------------------ */
/* Frameworks & tabs                                                   */
/* ------------------------------------------------------------------ */

/** Top-level E-30 tabs (.NET / Angular). Angular holds the unit + e2e kinds. */
export const TEST_FRAMEWORKS: readonly TestFramework[] = ['dotnet', 'angular'];

/** All wire frameworks in display order (discovery supported list). */
export const TEST_FRAMEWORK_ORDER: readonly TestFramework[] = ['dotnet', 'angular', 'angular_e2e'];

export const TEST_FRAMEWORK_TABS: Record<TestFramework, string> = {
  dotnet: '.NET',
  angular: 'Angular',
  angular_e2e: 'Angular e2e',
};

/** Long-form label used inside sentences ("yüklenen .NET testleri"). */
export const TEST_FRAMEWORK_LONG: Record<TestFramework, string> = {
  dotnet: '.NET/C#',
  angular: 'Angular/TypeScript',
  angular_e2e: 'Angular e2e (Playwright)',
};

/* ------------------------------------------------------------------ */
/* E-30 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const TESTS_SCREEN_TITLE = 'Testler';
export const TESTS_INTRO =
  'Bu projede var olan testler AI anahtarı olmadan ve çevrimdışı çalıştırılabilir; her test için tek sonuç görünür: geçti / kaldı / atlandı. Duyarga hiçbir testi onayınız olmadan silmez, atlamaz veya devre dışı bırakmaz.';
export const TESTS_TABS_LABEL = 'Test çerçeveleri';

/** Backlog #13/#15: unsupported project spells out the first supported set. */
export const TESTS_SUPPORTED_SET_LINE = 'Desteklenen ilk set: .NET/C# + Angular/TypeScript.';
export const TESTS_UNSUPPORTED_PROJECT =
  'Bu proje .NET/C# veya Angular/TypeScript değil. Desteklenen ilk set: .NET/C# + Angular/TypeScript.';
export const TESTS_NO_DOTNET_PROJECT = 'Bu projede .NET test projesi bulunamadı.';
export const TESTS_NO_ANGULAR_PROJECT = 'Bu projede Angular testi bulunamadı.';
export const TESTS_NO_TESTS = 'Bu projede test bulunamadı.';
export const TESTS_FRAMEWORK_UNSUPPORTED =
  'Bu proje Angular/TypeScript değil veya test çerçevesi desteklenmiyor. Desteklenen ilk set: .NET/C# + Angular/TypeScript.';
export const TESTS_KARMA_UNSUPPORTED =
  'Angular test çerçevesi desteklenmiyor: Karma bu sürümde desteklenmiyor. Desteklenen ilk set: .NET/C# + Angular/TypeScript.';
export const TESTS_UNSUPPORTED_RUNNER =
  'Bu Angular test yapılandırması desteklenmiyor (yalnız Vitest desteklenir). Desteklenen ilk set: .NET/C# + Angular/TypeScript.';

export const TESTS_NOT_RUN_YET = 'Henüz test çalıştırılmadı.';
export const TESTS_RUN = 'Testleri çalıştır';
export const TESTS_RERUN = 'Testleri yeniden çalıştır';
/** Angular e2e run action labels (#17). */
export const TESTS_RUN_E2E = 'E2E testlerini çalıştır';
export const TESTS_RERUN_E2E = 'E2E testlerini yeniden çalıştır';
export const TESTS_STARTING = 'Başlatılıyor…';
export const TESTS_CANCEL = 'İptal';
export const TESTS_CANCELLING = 'İptal ediliyor…';
export const TESTS_RETRY = 'Yeniden dene';
export const TESTS_LOADING = 'Testler listeleniyor…';
export const TESTS_GENERATE = 'Test üret';
export const TESTS_NO_AI_NOTE = 'Mevcut testleri çalıştırmak AI anahtarı gerektirmez.';

/** Angular tab kind filter (#17): unit (Vitest) vs e2e (Playwright). */
export const TESTS_KIND_LABEL = 'Angular test türü';
export const TESTS_KIND_UNIT = 'Birim';
export const TESTS_KIND_E2E = 'E2E';

/** Angular e2e unavailable reasons from `tests.discover` (#17). */
export const TESTS_E2E_NO_PLAYWRIGHT =
  'Playwright bulunamadı — e2e testleri bu cihazda çalıştırılamaz.';
export const TESTS_E2E_NO_CONFIG = 'E2E yapılandırması bulunamadı.';
export const TESTS_E2E_NO_TESTS = 'Bu projede e2e testi bulunamadı.';
export const TESTS_E2E_NOT_ANGULAR =
  'Bu proje bir Angular projesi değil; Angular e2e testleri çalıştırılamaz.';
export const TESTS_E2E_UNSUPPORTED = 'Angular e2e testleri bu cihazda çalıştırılamıyor.';
export const TESTS_E2E_NO_PROJECT = 'Bu projede Angular e2e testi çalıştırılamaz.';
export const TESTS_E2E_TARGET_NOTE =
  'Üretilen testler Playwright ile Angular e2e testleri olarak yazılır; sonuçlar Angular → E2E görünümünde listelenir.';

export const TESTS_RUNNING_PREFIX = 'Testler çalışıyor…';
export const TESTS_TOPBAR_PREFIX = 'Testler çalışıyor';
export const TESTS_ELAPSED_LABEL = 'Geçen süre';
export const TESTS_PROGRESS_LABEL = 'Test ilerlemesi';
export const TESTS_COUNTERS_PREFIX = 'Test sonuçları';

export const TESTS_SUMMARY_NOTE = 'Atlanan testler geçti sayılmaz';
export const TESTS_FILTER_LABEL = 'Sonuç filtresi';
export const TESTS_FILTER_ALL = 'Tümü';
export const TESTS_FILTER_FAILED = 'Kaldı';
export const TESTS_FILTER_SKIPPED = 'Atlanan';
export const TESTS_FILTER_EMPTY = 'Bu filtreye uyan test yok.';

export const TESTS_HISTORY_LABEL = 'Son çalıştırmalar';
export const TESTS_HISTORY_EMPTY = 'Henüz test çalıştırması yok.';
export const TESTS_HISTORY_CURRENT = 'Geçerli çalıştırma';

export const TESTS_BUILD_FAILED_TITLE = 'Derleme başarısız — testler çalıştırılamadı';
export const TESTS_BUILD_FAILED_GENERIC =
  'Testler çalıştırılamadı: derleme hatası. Hataları düzeltip yeniden deneyin.';
export const TESTS_RUN_FAILED_TITLE = 'Testler çalıştırılamadı';
export const TESTS_RUN_FAILED_GENERIC = 'Testler çalıştırılamadı. Yeniden deneyin.';
export const TESTS_RUN_NOT_STARTED = 'Test çalıştırması başlatılamadı';

export const TEST_OUTCOME_LABELS: Record<TestOutcome, string> = {
  passed: 'geçti',
  failed: 'kaldı',
  skipped: 'atlandı',
};

const OUTCOME_RANK: Record<TestOutcome, number> = { failed: 0, skipped: 1, passed: 2 };

/* ------------------------------------------------------------------ */
/* E-30 failed-test class grouping (#34-FE)                            */
/* ------------------------------------------------------------------ */

export const TEST_GROUP_OTHER = 'Diğer testler';
/** Passed / skipped single groups start collapsed above this count. */
export const TEST_GROUP_COLLAPSE_ABOVE = 5;

export interface TestClassGroup<T> {
  key: string;
  title: string;
  count: number;
  items: T[];
}

/**
 * Class title of one failed test (UX review §3.5 / #34): prefix before the
 * last `.` of the test name; else the location file; else "Diğer testler".
 */
export function testClassTitle(
  result: Pick<TestResultView, 'name' | 'locationFile'>,
): string {
  const name = result.name.trim();
  const dot = name.lastIndexOf('.');
  if (dot > 0) {
    const prefix = name.slice(0, dot);
    if (prefix !== '') return prefix;
  }
  if (result.locationFile && result.locationFile.trim() !== '') return result.locationFile;
  return TEST_GROUP_OTHER;
}

function testClassSlug(title: string): string {
  return title
    .toLocaleLowerCase('tr-TR')
    .replace(/ğ/g, 'g')
    .replace(/ü/g, 'u')
    .replace(/ş/g, 's')
    .replace(/ı/g, 'i')
    .replace(/ö/g, 'o')
    .replace(/ç/g, 'c')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

/** Groups failed tests by test class; order: failed count desc -> class name (tr-TR). */
export function groupFailedTestsByClass<
  T extends Pick<TestResultView, 'name' | 'locationFile' | 'outcome'>,
>(results: readonly T[]): TestClassGroup<T>[] {
  const buckets = new Map<string, TestClassGroup<T>>();
  for (const result of results) {
    if (result.outcome !== 'failed') continue;
    const title = testClassTitle(result);
    const key = `class-${testClassSlug(title)}`;
    const existing = buckets.get(key);
    if (existing) {
      existing.items.push(result);
      existing.count += 1;
    } else {
      buckets.set(key, { key, title, count: 1, items: [result] });
    }
  }
  return [...buckets.values()].sort((a, b) => {
    if (b.count !== a.count) return b.count - a.count;
    return a.title.localeCompare(b.title, 'tr');
  });
}

/** "<Sınıf> — N kaldı" (E-30 failed-test group heading). */
export function testClassGroupHeading(title: string, count: number): string {
  return `${title} — ${count} kaldı`;
}

export function testPassedGroupLabel(count: number): string {
  return `Geçti (${count})`;
}

export function testSkippedGroupLabel(count: number): string {
  return `Atlandı (${count})`;
}

/** Passed / skipped groups start collapsed when they hold more than 5 tests (#34-FE E-30). */
export function testGroupStartsCollapsed(count: number): boolean {
  return count > TEST_GROUP_COLLAPSE_ABOVE;
}

/* ------------------------------------------------------------------ */
/* E-33 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const TEST_DETAIL_TITLE = 'Başarısız test ayrıntısı';
/** #38 UX-14: passed/skipped tests use the neutral detail heading. */
export const TEST_DETAIL_TITLE_OTHER = 'Test ayrıntısı';
export const TEST_DETAIL_BACK = 'Testlere dön';
export const TEST_DETAIL_LOADING = 'Test sonucu yükleniyor…';
export const TEST_DETAIL_MESSAGE_LABEL = 'Hata mesajı';
export const TEST_DETAIL_LOCATION_LABEL = 'Konum';
export const TEST_DETAIL_DURATION_LABEL = 'Süre';
export const TEST_DETAIL_STACK_LABEL = 'Yığın izi özeti';
export const TEST_DETAIL_STACK_SHOW = 'Yığın izini göster';
export const TEST_DETAIL_STACK_HIDE = 'Yığın izini gizle';
export const TEST_DETAIL_STEPS_LABEL = 'Kalan adımlar';
export const TEST_DETAIL_OUTPUT_LABEL = 'Çıktı';
export const TEST_DETAIL_SCREENSHOT_LABEL = 'Ekran görüntüsü';
export const TEST_DETAIL_SCREENSHOT_NOTE =
  'Hata anı ekran görüntüsü çalıştırma klasöründe saklanır.';
/** #17: the failure-moment image rendered via `tests.screenshot` (data URL). */
export const TEST_DETAIL_SCREENSHOT_CAPTION = 'Hata anı ekran görüntüsü';
export const TEST_DETAIL_SCREENSHOT_LOADING = 'Ekran görüntüsü yükleniyor…';
export const TEST_DETAIL_SCREENSHOT_ERROR =
  'Ekran görüntüsü yüklenemedi. Dosya yolu aşağıda gösteriliyor.';
export const TEST_DETAIL_NO_STACK = 'Bu test için yığın izi kaydedilmedi.';
export const TEST_DETAIL_PASSED_NOTE = 'Bu test geçti; hata ayrıntısı yok.';
export const TEST_DETAIL_SKIPPED_NOTE = 'Bu test atlandı; geçti sayılmaz.';
export const TEST_DETAIL_NOT_FOUND = 'Test sonucu bulunamadı.';
export const TEST_DETAIL_RUN_NOT_FOUND = 'Test çalıştırması bulunamadı.';
export const TEST_DETAIL_AI_INVITE =
  'Kök nedeni açıklama ve düzeltme önerisi AI anahtarı gerektirir. Var olan testleri AI olmadan çalıştırmaya devam edebilirsiniz.';
export const TEST_DETAIL_AI_SOON = 'AI ile açıklama ve düzeltme yakında.';

/* ------------------------------------------------------------------ */
/* Pure helpers                                                        */
/* ------------------------------------------------------------------ */

/** Outcome -> fixed Turkish label ("geçti" / "kaldı" / "atlandı"). */
export function testOutcomeLabel(outcome: TestOutcome): string {
  return TEST_OUTCOME_LABELS[outcome];
}

/** E-33 H1 depends on the outcome: failed -> "Başarısız test ayrıntısı", else "Test ayrıntısı". */
export function testDetailTitle(outcome: TestOutcome): string {
  return outcome === 'failed' ? TEST_DETAIL_TITLE : TEST_DETAIL_TITLE_OTHER;
}

/** Empty failure messages are not rendered as an empty box; returns null then. */
export function testDetailMessageText(message: string | null | undefined): string | null {
  const text = message ?? '';
  return text.trim() === '' ? null : text;
}

export function testRunStatusLabel(status: string): string {
  switch (status) {
    case 'running':
      return 'Çalışıyor';
    case 'completed':
      return 'Tamamlandı';
    case 'cancelled':
      return 'İptal edildi';
    case 'build_failed':
      return 'Derleme başarısız';
    case 'runner_missing':
      return 'Koşucu bulunamadı';
    case 'unsupported':
      return 'Desteklenmiyor';
    case 'crashed':
      return 'Koşucu kapandı';
    case 'failed':
      return 'Başarısız';
    default:
      return status;
  }
}

export function isTestRunRunning(status: TestRunStatus | string): boolean {
  return status === 'running';
}

export function isTestRunTerminal(status: TestRunStatus | string): boolean {
  return !isTestRunRunning(status);
}

/** "Geçti 3 · Kaldı 1 · Atlandı 1" — skipped has its own counter, never folded into passed. */
export function testSummaryLine(passed: number, failed: number, skipped: number): string {
  return `Geçti ${passed} · Kaldı ${failed} · Atlandı ${skipped}`;
}

/** "Testler çalışıyor… 24/51" (F6a running line); total may be unknown (0) until the runner reports it. */
export function testRunningLine(run: Pick<TestRunView, 'completed' | 'total'>): string {
  return run.total > 0
    ? `${TESTS_RUNNING_PREFIX} ${run.completed}/${run.total}`
    : TESTS_RUNNING_PREFIX;
}

/** "Testler çalışıyor: 24/51" (E-04 top bar). */
export function testTopbarLabel(run: Pick<TestRunView, 'completed' | 'total'>): string {
  return run.total > 0 ? `${TESTS_TOPBAR_PREFIX}: ${run.completed}/${run.total}` : TESTS_RUNNING_PREFIX;
}

/** Live counters line on E-30 while running. */
export function testLiveCountersLine(run: Pick<TestRunView, 'passed' | 'failed' | 'skipped'>): string {
  return testSummaryLine(run.passed, run.failed, run.skipped);
}

/** Cancelled run: honest about what ran and what does not exist. */
export function testCancelledMessage(completed: number): string {
  if (completed <= 0) {
    return 'Test çalıştırması iptal edildi — tamamlanan test yok; kalan sonuçlar yok.';
  }
  return `Test çalıştırması iptal edildi — ${completed} test tamamlandı; kalan sonuçlar yok.`;
}

/** Crashed runner (G9): completed results are kept, the rest were never recorded. */
export function testCrashedMessage(completed: number): string {
  return `Test çalıştırması yarıda kesildi (koşucu kapandı). Tamamlanan testler: ${completed}.`;
}

/** "42 ms" / "1,2 sn" / "—" for one test row; null when the runner reported no duration. */
export function formatTestDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return '—';
  if (ms < 1000) return `${Math.max(0, Math.round(ms))} ms`;
  return `${(ms / 1000).toFixed(1).replace('.', ',')} sn`;
}

/** Total run duration: stored duration or finished-started, rendered with formatDuration. */
export function testRunDurationLabel(
  run: Pick<TestRunView, 'durationMs' | 'startedAt' | 'finishedAt'>,
): string {
  if (run.durationMs !== null) return formatDuration(run.durationMs);
  if (run.finishedAt) {
    const start = Date.parse(run.startedAt);
    const end = Date.parse(run.finishedAt);
    if (!Number.isNaN(start) && !Number.isNaN(end)) return formatDuration(Math.max(0, end - start));
  }
  return '—';
}

/** Elapsed ms for a running test run (started_at -> now). */
export function testRunElapsedMs(run: Pick<TestRunView, 'startedAt' | 'finishedAt'>, nowMs: number): number {
  const start = Date.parse(run.startedAt);
  if (Number.isNaN(start)) return 0;
  const end = run.finishedAt ? Date.parse(run.finishedAt) : nowMs;
  if (Number.isNaN(end)) return 0;
  return Math.max(0, end - start);
}

/** "file:line" (or just the file when no line); null when there is no location. */
export function formatTestLocation(file: string | null, line: number | null): string | null {
  if (!file) return null;
  if (line !== null && line > 0) return `${file}:${line}`;
  return file;
}

/** Outcome ordering: failed first, then skipped, then passed; name A→Z as tie-break (architecture §5.4). */
export function sortTestResults<T extends Pick<TestResultView, 'outcome' | 'name'>>(
  results: readonly T[],
): T[] {
  return [...results].sort((a, b) => {
    const rankDiff = OUTCOME_RANK[a.outcome] - OUTCOME_RANK[b.outcome];
    if (rankDiff !== 0) return rankDiff;
    return a.name.localeCompare(b.name, 'tr');
  });
}

export function filterTestResults<T extends Pick<TestResultView, 'outcome'>>(
  results: readonly T[],
  filter: TestResultFilter,
): T[] {
  if (filter === 'failed') return results.filter((result) => result.outcome === 'failed');
  if (filter === 'skipped') return results.filter((result) => result.outcome === 'skipped');
  return [...results];
}

/** First line of a failure message for the compact E-30 row summary. */
export function testFailureSummary(message: string | null): string | null {
  if (!message) return null;
  const first = message
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line !== '');
  return first ?? null;
}

/** File name (last path segment) of a saved screenshot path. */
export function testScreenshotFileName(path: string): string {
  const normalized = path.replace(/\\/g, '/').replace(/\/+$/, '');
  const index = normalized.lastIndexOf('/');
  return index >= 0 ? normalized.slice(index + 1) : normalized;
}

/** "Ekran görüntüsü kaydedildi: <ad>" (E-33). */
export function testScreenshotSavedLine(path: string): string {
  return `Ekran görüntüsü kaydedildi: ${testScreenshotFileName(path)}`;
}

/** Meaningful alt text for the failure-moment screenshot (E-33, #17). */
export function testScreenshotAlt(testName: string): string {
  return `${TEST_DETAIL_SCREENSHOT_CAPTION}: ${testName}`;
}

/** True for the Angular e2e framework (`angular_e2e`, #17). */
export function isAngularE2eFramework(framework: TestFramework): boolean {
  return framework === 'angular_e2e';
}

/**
 * Why Angular e2e runs are unavailable in this workspace, from the discovery
 * reason code (`NO_PLAYWRIGHT`, `NO_E2E_CONFIG`, ...); null when supported.
 */
export function testE2eUnavailableReason(reasonCode: string | null): string {
  if (reasonCode === 'NO_PLAYWRIGHT') return TESTS_E2E_NO_PLAYWRIGHT;
  if (reasonCode === 'NO_E2E_CONFIG' || reasonCode === 'NO_PLAYWRIGHT_CONFIG') {
    return TESTS_E2E_NO_CONFIG;
  }
  if (reasonCode === 'NO_E2E_TESTS') return TESTS_E2E_NO_TESTS;
  if (reasonCode === 'NOT_ANGULAR') return TESTS_E2E_NOT_ANGULAR;
  return TESTS_E2E_UNSUPPORTED;
}

/** Run/rerun button label for the active framework (e2e has its own action copy). */
export function testRunActionLabel(framework: TestFramework, rerun: boolean): string {
  if (framework === 'angular_e2e') return rerun ? TESTS_RERUN_E2E : TESTS_RUN_E2E;
  return rerun ? TESTS_RERUN : TESTS_RUN;
}

/** Rebuilds the wire run shape from a view (used when hydrating the store from `tests.get`). */
export function testRunViewToWire(view: TestRunView): TestRun {
  return {
    id: view.id,
    session_id: view.sessionId,
    workspace_id: view.workspaceId,
    framework: view.framework,
    ...(view.target ? { target: view.target } : {}),
    status: view.status,
    totals_passed: view.passed,
    totals_failed: view.failed,
    totals_skipped: view.skipped,
    totals_total: view.total,
    started_at: view.startedAt,
    ...(view.finishedAt ? { finished_at: view.finishedAt } : {}),
    duration_ms: view.durationMs,
    ...(view.errorCode ? { error_code: view.errorCode } : {}),
    ...(view.errorMessage ? { error_message: view.errorMessage } : {}),
  };
}

/** E-30 empty/unsupported copy for a framework tab. */
export function testFrameworkEmptyMessage(framework: TestFramework): string {
  return framework === 'dotnet' ? TESTS_NO_DOTNET_PROJECT : TESTS_NO_ANGULAR_PROJECT;
}

/** E-33 screenshot path validation: only image data URLs are accepted for rendering. */
export function isImageDataUrl(value: string): boolean {
  return /^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/i.test(value);
}

/** Run history option label: "21.12.2026 14:05 — Tamamlandı · Geçti 3 · Kaldı 1 · Atlandı 1". */
export function testHistoryOptionLabel(run: TestRunView, formattedDate: string): string {
  return `${formattedDate} — ${testRunStatusLabel(run.status)} · ${testSummaryLine(
    run.passed,
    run.failed,
    run.skipped,
  )}`;
}
