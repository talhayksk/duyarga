/**
 * #17 E-31 Angular e2e form validation and copy: base URL required/absolute
 * http(s), at least one flow, untouched rows ignored, flow name 1..=80 and
 * description 1..=2000, selection shape {base_url, flows}; e2e unavailable
 * reasons, run action labels, screenshot alt/caption and image data URL guard.
 */
import { describe, expect, it } from 'vitest';
import {
  TEST_FIX_ANGULAR_NOTE,
  TEST_GEN_E2E_DESC_MAX,
  TEST_GEN_E2E_EMPTY_FLOWS_ERROR,
  TEST_GEN_E2E_FLOW_DESC_ERROR,
  TEST_GEN_E2E_FLOW_NAME_ERROR,
  TEST_GEN_E2E_NAME_MAX,
  TEST_GEN_E2E_URL_INVALID_ERROR,
  TEST_GEN_E2E_URL_REQUIRED_ERROR,
  TEST_WRITE_E2E_BASE_URL_LABEL,
  TEST_WRITE_E2E_PROJECT_LABEL,
  emptyTestGenE2eForm,
  testWriteSummary,
  validateTestGenE2eForm,
  type TestGenE2eFormInput,
} from './testAi';
import {
  TESTS_E2E_NO_CONFIG,
  TESTS_E2E_NO_PLAYWRIGHT,
  TESTS_E2E_NO_TESTS,
  TESTS_E2E_NOT_ANGULAR,
  TESTS_E2E_UNSUPPORTED,
  TESTS_RERUN_E2E,
  TESTS_RUN_E2E,
  TEST_DETAIL_SCREENSHOT_CAPTION,
  TEST_DETAIL_SCREENSHOT_ERROR,
  TEST_DETAIL_SCREENSHOT_LOADING,
  TEST_FRAMEWORK_LONG,
  TEST_FRAMEWORK_ORDER,
  TEST_FRAMEWORK_TABS,
  isAngularE2eFramework,
  isImageDataUrl,
  testE2eUnavailableReason,
  testRunActionLabel,
  testScreenshotAlt,
  testScreenshotSavedLine,
} from './tests';
import { TEST_WRITE_GENERATED_TAG } from './testAi';

function form(partial: Partial<TestGenE2eFormInput> = {}): TestGenE2eFormInput {
  return {
    baseUrl: 'http://localhost:4200',
    flows: [{ name: 'Giriş yapıp sipariş listesini açar', description: 'Kullanıcı giriş yapar, liste yüklenir' }],
    ...partial,
  };
}

describe('#17 E-31 Angular e2e form validation', () => {
  it('starts with one empty flow row and no URL', () => {
    const initial = emptyTestGenE2eForm();
    expect(initial.baseUrl).toBe('');
    expect(initial.flows).toEqual([{ name: '', description: '' }]);
  });

  it('requires the base URL and validates it as an absolute http(s) URL', () => {
    const missing = validateTestGenE2eForm(form({ baseUrl: '   ' }));
    expect(missing.selection).toBeNull();
    expect(missing.errors.baseUrl).toBe(TEST_GEN_E2E_URL_REQUIRED_ERROR);

    for (const bad of ['localhost:4200', 'ftp://sunucu', '/siparisler', 'http://']) {
      const result = validateTestGenE2eForm(form({ baseUrl: bad }));
      expect(result.selection, bad).toBeNull();
      expect(result.errors.baseUrl, bad).toBe(TEST_GEN_E2E_URL_INVALID_ERROR);
    }

    const https = validateTestGenE2eForm(form({ baseUrl: ' https://siparis.example.com/app ' }));
    expect(https.errors).toEqual({});
    expect(https.selection).toEqual({
      base_url: 'https://siparis.example.com/app',
      flows: [{ name: 'Giriş yapıp sipariş listesini açar', description: 'Kullanıcı giriş yapar, liste yüklenir' }],
    });
  });

  it('requires at least one flow; untouched empty rows are ignored', () => {
    const none = validateTestGenE2eForm(form({ flows: [] }));
    expect(none.selection).toBeNull();
    expect(none.errors.selection).toBe(TEST_GEN_E2E_EMPTY_FLOWS_ERROR);

    const untouched = validateTestGenE2eForm(form({ flows: [{ name: '  ', description: ' ' }] }));
    expect(untouched.selection).toBeNull();
    expect(untouched.errors.selection).toBe(TEST_GEN_E2E_EMPTY_FLOWS_ERROR);
    expect(untouched.errors.flows).toBeUndefined();

    // An empty extra row next to a valid flow is ignored, the valid row passes.
    const withEmptyRow = validateTestGenE2eForm(
      form({
        flows: [
          { name: 'Sipariş listesi', description: 'Liste yüklenir' },
          { name: '', description: '' },
        ],
      }),
    );
    expect(withEmptyRow.errors).toEqual({});
    expect(withEmptyRow.selection?.flows).toEqual([
      { name: 'Sipariş listesi', description: 'Liste yüklenir' },
    ]);
  });

  it('flags a touched flow with missing name or description inline', () => {
    const noName = validateTestGenE2eForm(form({ flows: [{ name: '', description: 'Sadece adımlar' }] }));
    expect(noName.selection).toBeNull();
    expect(noName.errors.flows?.[0]?.name).toBe(TEST_GEN_E2E_FLOW_NAME_ERROR);

    const noDesc = validateTestGenE2eForm(form({ flows: [{ name: 'Sadece ad', description: '' }] }));
    expect(noDesc.selection).toBeNull();
    expect(noDesc.errors.flows?.[0]?.description).toBe(TEST_GEN_E2E_FLOW_DESC_ERROR);

    const secondRow = validateTestGenE2eForm(
      form({
        flows: [
          { name: 'İlk akış', description: 'İlk adımlar' },
          { name: 'İkinci akış', description: '' },
        ],
      }),
    );
    expect(secondRow.selection).toBeNull();
    expect(secondRow.errors.flows?.[1]?.description).toBe(TEST_GEN_E2E_FLOW_DESC_ERROR);
    expect(secondRow.errors.flows?.[0]).toBeUndefined();
  });

  it('enforces the 80-char name and 2000-char description bounds', () => {
    expect(TEST_GEN_E2E_NAME_MAX).toBe(80);
    expect(TEST_GEN_E2E_DESC_MAX).toBe(2000);

    const maxOk = validateTestGenE2eForm(
      form({ flows: [{ name: 'a'.repeat(80), description: 'b'.repeat(2000) }] }),
    );
    expect(maxOk.selection?.flows?.[0]).toEqual({ name: 'a'.repeat(80), description: 'b'.repeat(2000) });

    const tooLong = validateTestGenE2eForm(
      form({ flows: [{ name: 'a'.repeat(81), description: 'b'.repeat(2001) }] }),
    );
    expect(tooLong.selection).toBeNull();
    expect(tooLong.errors.flows?.[0]?.name).toBe(TEST_GEN_E2E_FLOW_NAME_ERROR);
    expect(tooLong.errors.flows?.[0]?.description).toBe(TEST_GEN_E2E_FLOW_DESC_ERROR);
  });

  it('keeps the E-32 summary, target labels and .NET-only AI note copy', () => {
    expect(testWriteSummary(3, 0, true)).toBe('3 yeni dosya yazılacak; onaylarsan testler çalıştırılacak.');
    expect(TEST_WRITE_E2E_PROJECT_LABEL).toBe('E2E yapılandırması');
    expect(TEST_WRITE_E2E_BASE_URL_LABEL).toBe('Başlangıç adresi');
    expect(TEST_FIX_ANGULAR_NOTE).toContain('yalnız .NET testleri');
    expect(TEST_WRITE_GENERATED_TAG).toBe('üretilen test');
  });
});

describe('#17 framework labels, run action copy and e2e reasons', () => {
  it('knows angular_e2e in the framework order, labels and helpers', () => {
    expect(TEST_FRAMEWORK_ORDER).toEqual(['dotnet', 'angular', 'angular_e2e']);
    expect(TEST_FRAMEWORK_TABS.angular_e2e).toBe('Angular e2e');
    expect(TEST_FRAMEWORK_LONG.angular_e2e).toBe('Angular e2e (Playwright)');
    expect(isAngularE2eFramework('angular_e2e')).toBe(true);
    expect(isAngularE2eFramework('angular')).toBe(false);
    expect(testRunActionLabel('angular_e2e', false)).toBe(TESTS_RUN_E2E);
    expect(testRunActionLabel('angular_e2e', true)).toBe(TESTS_RERUN_E2E);
    expect(testRunActionLabel('angular', false)).toBe('Testleri çalıştır');
    expect(testRunActionLabel('dotnet', true)).toBe('Testleri yeniden çalıştır');
  });

  it('maps discovery reason codes to fixed e2e copy', () => {
    expect(testE2eUnavailableReason('NO_PLAYWRIGHT')).toBe(TESTS_E2E_NO_PLAYWRIGHT);
    expect(testE2eUnavailableReason('NO_E2E_CONFIG')).toBe(TESTS_E2E_NO_CONFIG);
    expect(testE2eUnavailableReason('NO_E2E_TESTS')).toBe(TESTS_E2E_NO_TESTS);
    expect(testE2eUnavailableReason('NOT_ANGULAR')).toBe(TESTS_E2E_NOT_ANGULAR);
    expect(testE2eUnavailableReason('SOMETHING_ELSE')).toBe(TESTS_E2E_UNSUPPORTED);
    expect(testE2eUnavailableReason(null)).toBe(TESTS_E2E_UNSUPPORTED);
  });

  it('provides E-33 screenshot copy and only accepts image data URLs', () => {
    expect(testScreenshotAlt('Giriş akışı')).toBe(`${TEST_DETAIL_SCREENSHOT_CAPTION}: Giriş akışı`);
    expect(TEST_DETAIL_SCREENSHOT_CAPTION).toBe('Hata anı ekran görüntüsü');
    expect(TEST_DETAIL_SCREENSHOT_LOADING).toBe('Ekran görüntüsü yükleniyor…');
    expect(TEST_DETAIL_SCREENSHOT_ERROR).toContain('Dosya yolu aşağıda gösteriliyor');
    expect(testScreenshotSavedLine('runs/r1/shots/akis.png')).toBe(
      'Ekran görüntüsü kaydedildi: akis.png',
    );
    expect(isImageDataUrl('data:image/png;base64,iVBORw0KGgo=')).toBe(true);
    expect(isImageDataUrl('data:image/jpeg;base64,/9j/4AAQ')).toBe(true);
    expect(isImageDataUrl('https://example.com/shot.png')).toBe(false);
    expect(isImageDataUrl('data:text/html;base64,PHA+')).toBe(false);
    expect(isImageDataUrl('data:image/svg+xml;base64,PHN2Zz4=')).toBe(false);
    expect(isImageDataUrl('data:image/png;base64,')).toBe(false);
  });
});
