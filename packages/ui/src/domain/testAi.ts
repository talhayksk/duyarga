/**
 * Module B — AI test generation (#14, E-31/E-32) and failed-test explanation
 * and fix (#16, E-33/E-34). Fixed Turkish copy and pure helpers over the view
 * models built in `ipc/adapters.ts`.
 *
 * Invariants encoded here: no file is written without approval; the test guard
 * blocks removal/skip proposals; expectation changes require a separate
 * checkbox and are reported as a separate item; "skipped" is never verified.
 */
import type { TestFlowSelection, TestGenerateSelection, TestHttpMethod } from '../ipc/contract';
import type { FixProposalView, TestWriteFileView, TestWritePayloadView } from '../ipc/adapters';
import type { TestResultView, TestRunView } from './tests';

/* ------------------------------------------------------------------ */
/* E-30 / E-31 fixed copy                                              */
/* ------------------------------------------------------------------ */

export const TEST_GEN_BUTTON = 'Test üret';
export const TEST_GEN_AI_LOCKED_NOTE = 'Test üretmek için AI anahtarı bağlayın.';
export const TEST_GEN_NO_PROJECT_NOTE =
  'Test üretimi için desteklenen bir .NET test projesi gerekir.';
export const TEST_GEN_AI_INVITE =
  'Test üretimi AI anahtarı gerektirir. Var olan testleri AI olmadan çalıştırmaya devam edebilirsiniz.';
export const TEST_GEN_ANGULAR_NO_PROJECT_NOTE =
  'Test üretimi için desteklenen bir Angular projesi gerekir.';
export const TEST_GEN_TITLE = 'Test üret — .NET';
export const TEST_GEN_EYEBROW = 'Test üretme';
export const TEST_GEN_INTRO =
  'API uç noktaları veya modüller seçin; AI seçilenler için çalıştırılabilir .NET testleri üretir. Üretilen dosyalar yazılmadan önce gösterilir ve onay istenir.';
export const TEST_GEN_ENDPOINTS_HEADING = 'API uç noktaları';
export const TEST_GEN_ENDPOINTS_HINT =
  'Örn. POST /api/siparisler. API testleri yalnız belirttiğiniz test ortamı adresine istek gönderir.';
export const TEST_GEN_MODULES_HEADING = 'Modüller';
export const TEST_GEN_MODULES_HINT = 'Örn. Siparis.Application/SiparisService — birim testleri üretilir.';
export const TEST_GEN_ADD_ENDPOINT = 'Uç nokta ekle';
export const TEST_GEN_ADD_MODULE = 'Modül ekle';
export const TEST_GEN_REMOVE_ENDPOINT = 'Uç noktayı kaldır';
export const TEST_GEN_REMOVE_MODULE = 'Modülü kaldır';
export const TEST_GEN_METHOD_LABEL = 'HTTP yöntemi';
export const TEST_GEN_PATH_LABEL = 'Yol';
export const TEST_GEN_PATH_PLACEHOLDER = '/api/siparisler';
export const TEST_GEN_DESC_LABEL = 'Açıklama (isteğe bağlı)';
export const TEST_GEN_MODULE_NAME_LABEL = 'Modül adı';
export const TEST_GEN_MODULE_PLACEHOLDER = 'Siparis.Application/SiparisService';
export const TEST_GEN_ENV_HEADING = 'Test ortamı';
export const TEST_GEN_ENV_URL_LABEL = 'Test ortamı adresi';
export const TEST_GEN_ENV_URL_PLACEHOLDER = 'http://localhost:5000';
export const TEST_GEN_ENV_URL_NOTE =
  'Belirtilmeden ve onaylanmadan dış adrese istek gönderilmez. API testleri yalnız bu adrese istek gönderir.';
export const TEST_GEN_ENV_URL_REQUIRED_ERROR =
  'API testleri için test ortamı adresi gerekli. Adres belirtilmeden dış adrese istek gönderilmez.';
export const TEST_GEN_ENV_URL_INVALID_ERROR =
  'Test ortamı adresi tam bir http(s) URL olmalı (ör. http://localhost:5000).';
export const TEST_GEN_EMPTY_SELECTION_ERROR = 'En az bir API uç noktası veya modül ekleyin.';
export const TEST_GEN_ENDPOINT_PATH_ERROR =
  'Uç nokta yolu / ile başlamalı ve boşluk içermemeli (ör. /api/siparisler).';
export const TEST_GEN_ENDPOINT_METHOD_ERROR = 'HTTP yöntemi seçin.';
export const TEST_GEN_MODULE_NAME_ERROR = 'Modül adı boş olamaz.';
export const TEST_GEN_SUBMIT = 'Test üret';
export const TEST_GEN_SUBMITTING = 'Hazırlanıyor…';
export const TEST_GEN_CANCEL = 'Vazgeç';
export const TEST_GEN_WAITING = 'Testler üretiliyor…';
export const TEST_GEN_ERROR_TITLE = 'Test üretilemedi';
export const TEST_GEN_RETRY = 'Yeniden dene';
export const TEST_GEN_CLOSE = 'Kapat';
export const TEST_GEN_PREPARING_PROPOSAL = 'Üretilen dosyalar hazırlanıyor…';

export const TEST_GEN_METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'] as const;
export type TestGenMethod = (typeof TEST_GEN_METHODS)[number];

/* ------------------------------------------------------------------ */
/* E-31 Angular e2e fixed copy (#17, UX F6b)                           */
/* ------------------------------------------------------------------ */

export const TEST_GEN_E2E_TITLE = 'Test üret — Angular e2e';
export const TEST_GEN_E2E_INTRO =
  'Başlangıç adresini ve test edilecek kullanıcı akışlarını girin; AI her akış için çalıştırılabilir Playwright e2e testi üretir. Üretilen dosyalar yazılmadan önce gösterilir ve onay istenir.';
export const TEST_GEN_E2E_URL_HEADING = 'Başlangıç adresi';
export const TEST_GEN_E2E_URL_LABEL = 'Başlangıç adresi (URL)';
export const TEST_GEN_E2E_URL_PLACEHOLDER = 'http://localhost:4200';
export const TEST_GEN_E2E_URL_NOTE =
  'Üretilen testler bu adreste çalışır; testler yalnız bu başlangıç adresini kullanır.';
export const TEST_GEN_E2E_URL_REQUIRED_ERROR = 'Başlangıç adresi gerekli (ör. http://localhost:4200).';
export const TEST_GEN_E2E_URL_INVALID_ERROR =
  'Başlangıç adresi tam bir http(s) URL olmalı (ör. http://localhost:4200).';
export const TEST_GEN_E2E_FLOWS_HEADING = 'Test edilecek kullanıcı akışları';
export const TEST_GEN_E2E_FLOWS_HINT =
  'Her akış için bir Playwright e2e testi üretilir. Örn. "Giriş yapıp sipariş listesini açar — kullanıcı giriş yapar, Siparişler menüsüne gider, liste yüklenir".';
export const TEST_GEN_E2E_FLOW_NAME_LABEL = 'Akış adı';
export const TEST_GEN_E2E_FLOW_NAME_PLACEHOLDER = 'Giriş yapıp sipariş listesini açar';
export const TEST_GEN_E2E_FLOW_DESC_LABEL = 'Adımların serbest metni';
export const TEST_GEN_E2E_FLOW_DESC_PLACEHOLDER =
  'Kullanıcı giriş yapar, Siparişler menüsüne gider, liste yüklenir';
export const TEST_GEN_E2E_ADD_FLOW = 'Akış ekle';
export const TEST_GEN_E2E_REMOVE_FLOW = 'Akışı kaldır';
export const TEST_GEN_E2E_EMPTY_FLOWS_ERROR = 'En az bir kullanıcı akışı ekleyin.';
export const TEST_GEN_E2E_FLOW_NAME_ERROR = 'Akış adı boş olamaz (en fazla 80 karakter).';
export const TEST_GEN_E2E_FLOW_DESC_ERROR =
  'Adımların serbest metni boş olamaz (en fazla 2000 karakter).';
export const TEST_GEN_E2E_NAME_MAX = 80;
export const TEST_GEN_E2E_DESC_MAX = 2000;
/** `tests.generate.prepare` target for Angular e2e generation (#17). */
export const TEST_GEN_TARGET_ANGULAR_E2E = 'angular_e2e' as const;

/* ------------------------------------------------------------------ */
/* E-32 fixed copy                                                     */
/* ------------------------------------------------------------------ */

export const TEST_WRITE_TITLE = 'Üretilen test dosyaları onayı';
export const TEST_WRITE_EYEBROW = 'Test üretme onayı';
export const TEST_WRITE_CANCEL = 'Vazgeç';
export const TEST_WRITE_APPROVE = 'Onayla, yaz ve çalıştır';
export const TEST_WRITE_APPROVING = 'Yazılıyor ve çalıştırılıyor…';
export const TEST_WRITE_KEEP_NOTE =
  'Üretilen testler projenizde kalır; düzenleyebilir veya silebilirsiniz.';
export const TEST_WRITE_NEW_TAG = 'Yeni';
export const TEST_WRITE_MODIFY_TAG = 'Değişecek';
export const TEST_WRITE_SHA_LABEL = 'İçerik özeti (SHA-256)';
export const TEST_WRITE_TARGET_CHANGED =
  'Dosya onaydan önce değişti; yeni dosyalar için yeniden öneri isteyin.';
export const TEST_WRITE_CONTEXT_CHANGED =
  'Onaylanacak içerik onaydan önce değişti; güncel içerikle yeniden onaylayın.';
export const TEST_WRITE_NEW_PROPOSAL = 'Yeni öneri iste';
export const TEST_WRITE_CANCELLED_TOAST = 'Test üretimi iptal edildi; projede değişiklik yapılmadı.';
export const TEST_WRITE_GENERATED_TAG = 'üretilen test';
export const TEST_WRITE_FILES_HEADING = 'Yazılacak dosyalar';
export const TEST_WRITE_DIFF_HEADING = 'Dosya içerikleri ve diff';

/* ------------------------------------------------------------------ */
/* E-33 / E-34 fixed copy                                              */
/* ------------------------------------------------------------------ */

export const TEST_FIX_BUTTON = 'Kök nedeni açıkla ve düzeltme öner';
export const TEST_FIX_ANGULAR_NOTE =
  'AI ile açıklama ve düzeltme şu an yalnız .NET testleri için kullanılabilir.';
export const TEST_FIX_PREPARING = 'Hazırlanıyor…';
export const TEST_FIX_WAITING = 'Öneri hazırlanıyor…';
export const TEST_FIX_ERROR_TITLE = 'Öneri üretilemedi';
export const TEST_FIX_TITLE = 'Açıklama ve düzeltme onayı';
export const TEST_FIX_EYEBROW = 'Başarısız test düzeltmesi';
export const TEST_FIX_ROOT_CAUSE_HEADING = 'Kök neden';
export const TEST_FIX_DIFF_HEADING = 'Önerilen değişiklik';
export const TEST_FIX_APPROVE = 'Onayla ve düzelt';
export const TEST_FIX_APPROVING = 'Uygulanıyor…';
export const TEST_FIX_REJECT = 'Vazgeç';
export const TEST_FIX_GUARD_BLOCKED =
  'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.';
export const TEST_FIX_EXPECTATION_WARNING =
  'Testin beklenen değeri değişiyor — onaylarsan raporda ayrı kalem olarak gösterilir';
export const TEST_FIX_EXPECTATION_CHECKBOX = 'Testin beklenen değerinin değişmesini onaylıyorum';
export const TEST_FIX_CONFIRMATION_HINT = 'Devam etmek için gerekli onay kutularını işaretleyin.';
export const TEST_FIX_REVERSIBLE_COPY =
  'Geri alınabilir: uygulamadan önce geri dönüş noktası oluşturulur; tek işlemle geri alabilirsiniz.';
export const TEST_FIX_RERUN_COPY = 'Onaylarsan yalnız ilgili başarısız test yeniden çalıştırılır.';
export const TEST_FIX_APPLYING = 'Düzeltme uygulanıyor, test yeniden çalıştırılıyor…';
export const TEST_FIX_RERUNNING = 'Test yeniden çalıştırılıyor…';
export const TEST_FIX_CLOSE = 'Kapat';
export const TEST_FIX_RETRY = 'Yeniden dene';
export const TEST_FIX_RESULT_VERIFIED = 'Düzeltildi ve doğrulandı';
export const TEST_FIX_RESULT_STILL_FAILED = 'Hâlâ başarısız';
export const TEST_FIX_RESULT_UNVERIFIED = 'Yeniden çalıştırma tamamlanamadı';
export const TEST_FIX_STILL_FAILED_BODY =
  'Hâlâ başarısız — test yine kaldı. Yeni öneri isteyebilirsiniz.';
export const TEST_FIX_SKIPPED_NOTE = 'Atlanan test doğrulanmış sayılmaz';
export const TEST_FIX_UNVERIFIED_BODY =
  'Düzeltme uygulandı; yeniden çalıştırma tamamlanamadı. Sonuç doğrulanmadı.';
export const TEST_FIX_REVERT = 'Geri al';
export const TEST_FIX_REVERTING = 'Geri alınıyor…';
export const TEST_FIX_REVERTED = 'Geri alındı — dosya içeriği eski hâline döndü.';
export const TEST_FIX_BACK_TO_TESTS = 'Testlere dön';
export const TEST_FIX_OPEN_REPORT = 'Raporda aç';
export const TEST_FIX_NEW_PROPOSAL = 'Yeni öneri iste';
export const TEST_FIX_REJECTED_TOAST = 'Düzeltme reddedildi; çalışma alanında değişiklik yapılmadı.';
export const TEST_FIX_CONTEXT_CHANGED =
  'Onaylanacak içerik onaydan önce değişti; güncel içerikle yeniden onaylayın.';
export const TEST_FIX_RERUN_RESULT_LABEL = 'Yeniden çalıştırma sonucu';
export const TEST_FIX_RERUN_TEST_LABEL = 'Test';
export const TEST_FIX_RERUN_LOCATION_LABEL = 'Konum';
export const TEST_FIX_RERUN_STATUS_LABEL = 'Sonuç';
export const TEST_FIX_EXPECTATION_REPORT_NOTE =
  'Test beklentisi değişikliği raporda ayrı kalem olarak gösterilir.';
export const TEST_FIX_APPLY_STEP = 'Uygulanıyor';
export const TEST_FIX_RERUN_STEP = 'Test yeniden çalıştırılıyor';
export const TEST_FIX_RESULT_STEP = 'Sonuç';
export const TEST_FIX_STEPS_LABEL = 'Düzeltme adımları';

/* ------------------------------------------------------------------ */
/* E-31 form model + validation                                        */
/* ------------------------------------------------------------------ */

export interface TestGenEndpointInput {
  method: string;
  path: string;
  description: string;
}

export interface TestGenModuleInput {
  name: string;
  description: string;
}

export interface TestGenFormInput {
  endpoints: TestGenEndpointInput[];
  modules: TestGenModuleInput[];
  testEnvUrl: string;
}

export interface TestGenEndpointErrors {
  method?: string;
  path?: string;
}

export interface TestGenFormErrors {
  endpoints?: Record<number, TestGenEndpointErrors>;
  modules?: Record<number, { name?: string }>;
  testEnvUrl?: string;
  selection?: string;
}

export function emptyTestGenForm(): TestGenFormInput {
  return {
    endpoints: [{ method: 'GET', path: '', description: '' }],
    modules: [],
    testEnvUrl: '',
  };
}

function isHttpUrl(value: string): boolean {
  try {
    const url = new URL(value);
    return (url.protocol === 'http:' || url.protocol === 'https:') && url.host !== '';
  } catch {
    return false;
  }
}

/**
 * Validates the E-31 .NET generation form. Empty rows are ignored; touched
 * rows must be complete. The test environment URL is required when at least
 * one endpoint is present and must be an absolute http(s) URL.
 */
export function validateTestGenForm(input: TestGenFormInput): {
  errors: TestGenFormErrors;
  selection: TestGenerateSelection | null;
} {
  const errors: TestGenFormErrors = {};
  const endpoints: Array<{ method: TestHttpMethod; path: string; description?: string }> = [];
  const endpointErrors: Record<number, TestGenEndpointErrors> = {};

  input.endpoints.forEach((row, index) => {
    const path = row.path.trim();
    const description = row.description.trim();
    const method = row.method.trim().toUpperCase();
    const touched = path !== '' || description !== '' || method !== 'GET';
    if (!touched) return;
    const rowErrors: TestGenEndpointErrors = {};
    if (!(TEST_GEN_METHODS as readonly string[]).includes(method)) {
      rowErrors.method = TEST_GEN_ENDPOINT_METHOD_ERROR;
    }
    if (path === '' || !path.startsWith('/') || /\s/.test(path)) {
      rowErrors.path = TEST_GEN_ENDPOINT_PATH_ERROR;
    }
    if (rowErrors.method || rowErrors.path) {
      endpointErrors[index] = rowErrors;
      return;
    }
    endpoints.push({
      method: method as TestHttpMethod,
      path,
      ...(description !== '' ? { description } : {}),
    });
  });
  if (Object.keys(endpointErrors).length > 0) errors.endpoints = endpointErrors;

  const modules: Array<{ name: string; description?: string }> = [];
  const moduleErrors: Record<number, { name?: string }> = {};
  input.modules.forEach((row, index) => {
    const name = row.name.trim();
    const description = row.description.trim();
    if (name === '' && description === '') return;
    if (name === '') {
      moduleErrors[index] = { name: TEST_GEN_MODULE_NAME_ERROR };
      return;
    }
    modules.push({ name, ...(description !== '' ? { description } : {}) });
  });
  if (Object.keys(moduleErrors).length > 0) errors.modules = moduleErrors;

  const envUrl = input.testEnvUrl.trim();
  if (endpoints.length > 0 && envUrl === '') {
    errors.testEnvUrl = TEST_GEN_ENV_URL_REQUIRED_ERROR;
  } else if (envUrl !== '' && !isHttpUrl(envUrl)) {
    errors.testEnvUrl = TEST_GEN_ENV_URL_INVALID_ERROR;
  }

  if (endpoints.length === 0 && modules.length === 0) {
    errors.selection = TEST_GEN_EMPTY_SELECTION_ERROR;
  }

  const hasErrors =
    errors.selection !== undefined ||
    errors.testEnvUrl !== undefined ||
    errors.endpoints !== undefined ||
    errors.modules !== undefined;
  if (hasErrors) return { errors, selection: null };

  return {
    errors,
    selection: {
      ...(endpoints.length > 0 ? { endpoints } : {}),
      ...(modules.length > 0 ? { modules } : {}),
      ...(envUrl !== '' ? { test_env_url: envUrl } : {}),
    },
  };
}

/* ------------------------------------------------------------------ */
/* E-31 Angular e2e form model + validation (#17, UX F6b)              */
/* ------------------------------------------------------------------ */

export interface TestGenE2eFlowInput {
  name: string;
  description: string;
}

export interface TestGenE2eFormInput {
  baseUrl: string;
  flows: TestGenE2eFlowInput[];
}

export interface TestGenE2eFlowErrors {
  name?: string;
  description?: string;
}

export interface TestGenE2eFormErrors {
  baseUrl?: string;
  flows?: Record<number, TestGenE2eFlowErrors>;
  selection?: string;
}

export function emptyTestGenE2eForm(): TestGenE2eFormInput {
  return {
    baseUrl: '',
    flows: [{ name: '', description: '' }],
  };
}

/**
 * Validates the E-31 Angular e2e generation form (UX F6b):
 *  - base URL is required and must be an absolute http(s) URL;
 *  - at least one flow (empty untouched rows are ignored);
 *  - each touched flow needs a non-empty name (<= 80 chars) and a non-empty
 *    description (<= 2000 chars).
 */
export function validateTestGenE2eForm(input: TestGenE2eFormInput): {
  errors: TestGenE2eFormErrors;
  selection: TestGenerateSelection | null;
} {
  const errors: TestGenE2eFormErrors = {};
  const baseUrl = input.baseUrl.trim();
  if (baseUrl === '') {
    errors.baseUrl = TEST_GEN_E2E_URL_REQUIRED_ERROR;
  } else if (!isHttpUrl(baseUrl)) {
    errors.baseUrl = TEST_GEN_E2E_URL_INVALID_ERROR;
  }

  const flows: TestFlowSelection[] = [];
  const flowErrors: Record<number, TestGenE2eFlowErrors> = {};
  input.flows.forEach((row, index) => {
    const name = row.name.trim();
    const description = row.description.trim();
    if (name === '' && description === '') return;
    const rowErrors: TestGenE2eFlowErrors = {};
    if (name === '' || name.length > TEST_GEN_E2E_NAME_MAX) {
      rowErrors.name = TEST_GEN_E2E_FLOW_NAME_ERROR;
    }
    if (description === '' || description.length > TEST_GEN_E2E_DESC_MAX) {
      rowErrors.description = TEST_GEN_E2E_FLOW_DESC_ERROR;
    }
    if (rowErrors.name || rowErrors.description) {
      flowErrors[index] = rowErrors;
      return;
    }
    flows.push({ name, description });
  });
  if (Object.keys(flowErrors).length > 0) errors.flows = flowErrors;

  if (flows.length === 0 && Object.keys(flowErrors).length === 0) {
    errors.selection = TEST_GEN_E2E_EMPTY_FLOWS_ERROR;
  }

  const hasErrors =
    errors.baseUrl !== undefined || errors.flows !== undefined || errors.selection !== undefined;
  if (hasErrors) return { errors, selection: null };

  return {
    errors,
    selection: { base_url: baseUrl, flows },
  };
}

/* ------------------------------------------------------------------ */
/* E-32 helpers                                                        */
/* ------------------------------------------------------------------ */

/** "2 yeni dosya yazılacak; onaylarsan testler çalıştırılacak." */
export function testWriteSummary(
  newCount: number,
  modifyCount: number,
  runAfterApproval = true,
): string {
  const parts: string[] = [];
  if (newCount > 0) parts.push(`${newCount} yeni dosya yazılacak`);
  if (modifyCount > 0) parts.push(`${modifyCount} dosya değişecek`);
  const head = parts.length > 0 ? parts.join(', ') : 'Dosya değişmeyecek';
  const tail = runAfterApproval
    ? 'onaylarsan testler çalıştırılacak.'
    : 'onaylarsan dosyalar yazılacak; testler otomatik çalıştırılmayacak.';
  return `${head}; ${tail}`;
}

export function testWriteFileTag(file: Pick<TestWriteFileView, 'isNew'>): string {
  return file.isNew ? TEST_WRITE_NEW_TAG : TEST_WRITE_MODIFY_TAG;
}

export function shortSha(sha: string): string {
  if (!sha) return '—';
  return sha.length > 12 ? `${sha.slice(0, 12)}…` : sha;
}

/** True when the E-32 approval changes an existing test's expectation (needs a checkbox). */
export function testWriteExpectationRequired(payload: TestWritePayloadView): boolean {
  return (
    payload.testExpectationChanged ||
    payload.requiresConfirmations.includes('test_expectation_change') ||
    payload.files.some((file) => file.expectationChanged)
  );
}

/** Extra guard/expectation note carried by the E-32 payload, if any. */
export function testWriteGuardNote(payload: TestWritePayloadView): string | null {
  if (testWriteExpectationRequired(payload)) return TEST_FIX_EXPECTATION_WARNING;
  const other = payload.requiresConfirmations.filter(
    (item) => item !== 'test_expectation_change',
  );
  if (other.length > 0) return `Ek onay gerekli: ${other.join(', ')}`;
  return null;
}

export function testWriteCounts(files: readonly Pick<TestWriteFileView, 'isNew'>[]): {
  newCount: number;
  modifyCount: number;
} {
  let newCount = 0;
  let modifyCount = 0;
  for (const file of files) {
    if (file.isNew) newCount += 1;
    else modifyCount += 1;
  }
  return { newCount, modifyCount };
}

export const TEST_WRITE_EXPECTATION_CHECKBOX = 'Testin beklenen değerinin değişmesini onaylıyorum';
export const TEST_WRITE_CONFIRMATION_HINT = 'Devam etmek için gerekli onay kutularını işaretleyin.';
export const TEST_WRITE_EXPECTATION_FILES_LABEL = 'Beklentisi değişen test dosyaları';
export const TEST_WRITE_TEST_PROJECT_LABEL = 'Test projesi';
export const TEST_WRITE_ENV_URL_LABEL = 'Test ortamı adresi';
/** #17: E-32 field labels for the Angular e2e target. */
export const TEST_WRITE_E2E_PROJECT_LABEL = 'E2E yapılandırması';
export const TEST_WRITE_E2E_BASE_URL_LABEL = 'Başlangıç adresi';
export const TEST_WRITE_REVERSIBILITY_FALLBACK =
  'Geri alınabilir: yazmadan önce geri dönüş noktası (snapshot) oluşturulur.';

/* ------------------------------------------------------------------ */
/* E-34 helpers                                                        */
/* ------------------------------------------------------------------ */

export type TestFixOutcome = 'verified' | 'still_open' | 'skipped' | 'unverified';

export function testFixGuardBlocked(fix: Pick<FixProposalView, 'guardResult' | 'guardBlocked'>): boolean {
  if (fix.guardBlocked) return true;
  const guard = fix.guardResult ?? '';
  return guard.startsWith('blocked');
}

export function testFixExpectationRequired(
  fix: Pick<FixProposalView, 'guardResult' | 'testExpectationChange'>,
): boolean {
  return fix.testExpectationChange || fix.guardResult === 'expectation_requires_confirm';
}

/** Derives the E-34 outcome from the single-test rerun run + the related test result. */
export function testFixOutcomeFromRun(
  run: Pick<TestRunView, 'status'>,
  result: Pick<TestResultView, 'outcome'> | null,
): TestFixOutcome {
  if (
    run.status === 'failed' ||
    run.status === 'cancelled' ||
    run.status === 'crashed' ||
    run.status === 'build_failed' ||
    run.status === 'runner_missing' ||
    run.status === 'unsupported' ||
    run.status === 'running'
  ) {
    return 'unverified';
  }
  if (!result) return 'unverified';
  if (result.outcome === 'passed') return 'verified';
  if (result.outcome === 'skipped') return 'skipped';
  return 'still_open';
}

export function testFixOutcomeHeadline(outcome: TestFixOutcome): string {
  if (outcome === 'verified') return TEST_FIX_RESULT_VERIFIED;
  if (outcome === 'unverified') return TEST_FIX_RESULT_UNVERIFIED;
  return TEST_FIX_RESULT_STILL_FAILED;
}

export function testFixOutcomeMessage(
  outcome: TestFixOutcome,
  testName: string,
  dateText: string,
): string {
  if (outcome === 'verified') {
    return `Düzeltildi ve doğrulandı — ${testName} artık geçti (${dateText}).`;
  }
  if (outcome === 'skipped') {
    return `Hâlâ başarısız — test atlandı; ${TEST_FIX_SKIPPED_NOTE.toLowerCase()}. Yeni öneri isteyebilirsiniz.`;
  }
  if (outcome === 'unverified') return TEST_FIX_UNVERIFIED_BODY;
  return TEST_FIX_STILL_FAILED_BODY;
}

/** "1 dosya değişecek: <dosya> (+N −M)." for the E-34 summary line. */
export function testFixSummaryLine(fix: Pick<FixProposalView, 'files' | 'filesSummary'>): string {
  if (fix.files.length === 0) return 'Dosya değişikliği yok.';
  return `${fix.files.length} dosya değişecek: ${fix.filesSummary}.`;
}
