import { describe, expect, it } from 'vitest';
import {
  TESTS_SUMMARY_NOTE,
  TESTS_SUPPORTED_SET_LINE,
  TESTS_UNSUPPORTED_PROJECT,
  filterTestResults,
  formatTestDuration,
  formatTestLocation,
  isTestRunRunning,
  testCancelledMessage,
  testCrashedMessage,
  testFailureSummary,
  testHistoryOptionLabel,
  testOutcomeLabel,
  testRunElapsedMs,
  testRunStatusLabel,
  testRunViewToWire,
  testRunningLine,
  testScreenshotFileName,
  testScreenshotSavedLine,
  testSummaryLine,
  testTopbarLabel,
  sortTestResults,
  type TestResultView,
  type TestRunView,
} from './tests';
import { formatDateTime } from './format';

function result(partial: Partial<TestResultView> & Pick<TestResultView, 'name' | 'outcome'>): TestResultView {
  return {
    id: partial.name,
    runId: 'r1',
    testKey: partial.name,
    framework: 'dotnet',
    durationMs: 10,
    failureMessage: null,
    locationFile: null,
    locationLine: null,
    stackTrace: null,
    remainingSteps: [],
    screenshotPath: null,
    outputExcerpt: null,
    skipReason: null,
    isGenerated: false,
    ...partial,
  };
}

const RUN_VIEW: TestRunView = {
  id: 'run-1',
  sessionId: 's1',
  workspaceId: 'w1',
  framework: 'dotnet',
  target: null,
  status: 'completed',
  passed: 3,
  failed: 1,
  skipped: 1,
  total: 5,
  completed: 5,
  startedAt: '2026-12-21T11:05:00.000Z',
  finishedAt: '2026-12-21T11:05:02.000Z',
  durationMs: 2000,
  errorCode: null,
  errorMessage: null,
};

describe('tests domain copy and helpers (#13/#15)', () => {
  it('counts skipped separately and never folds it into passed', () => {
    expect(testSummaryLine(3, 1, 1)).toBe('Geçti 3 · Kaldı 1 · Atlandı 1');
    expect(testSummaryLine(0, 0, 2)).toBe('Geçti 0 · Kaldı 0 · Atlandı 2');
    expect(TESTS_SUMMARY_NOTE).toBe('Atlanan testler geçti sayılmaz');
  });

  it('running lines include the live N/M counters, or omit them before the total is known', () => {
    expect(testRunningLine({ completed: 24, total: 51 })).toBe('Testler çalışıyor… 24/51');
    expect(testRunningLine({ completed: 0, total: 0 })).toBe('Testler çalışıyor…');
    expect(testTopbarLabel({ completed: 24, total: 51 })).toBe('Testler çalışıyor: 24/51');
    expect(testTopbarLabel({ completed: 0, total: 0 })).toBe('Testler çalışıyor…');
  });

  it('uses fixed outcome labels (geçti / kaldı / atlandı)', () => {
    expect(testOutcomeLabel('passed')).toBe('geçti');
    expect(testOutcomeLabel('failed')).toBe('kaldı');
    expect(testOutcomeLabel('skipped')).toBe('atlandı');
  });

  it('maps run statuses and running/terminal checks', () => {
    expect(testRunStatusLabel('running')).toBe('Çalışıyor');
    expect(testRunStatusLabel('completed')).toBe('Tamamlandı');
    expect(testRunStatusLabel('cancelled')).toBe('İptal edildi');
    expect(testRunStatusLabel('build_failed')).toBe('Derleme başarısız');
    expect(testRunStatusLabel('runner_missing')).toBe('Koşucu bulunamadı');
    expect(testRunStatusLabel('unsupported')).toBe('Desteklenmiyor');
    expect(testRunStatusLabel('crashed')).toBe('Koşucu kapandı');
    expect(testRunStatusLabel('failed')).toBe('Başarısız');
    expect(isTestRunRunning('running')).toBe(true);
    expect(isTestRunRunning('completed')).toBe(false);
  });

  it('cancelled/crashed messages are honest about completed tests', () => {
    expect(testCancelledMessage(2)).toBe(
      'Test çalıştırması iptal edildi — 2 test tamamlandı; kalan sonuçlar yok.',
    );
    expect(testCancelledMessage(0)).toBe(
      'Test çalıştırması iptal edildi — tamamlanan test yok; kalan sonuçlar yok.',
    );
    expect(testCrashedMessage(2)).toBe(
      'Test çalıştırması yarıda kesildi (koşucu kapandı). Tamamlanan testler: 2.',
    );
  });

  it('orders failed first, then skipped, then passed (name tie-break) and filters by outcome', () => {
    const rows = [
      result({ name: 'z_gecer', outcome: 'passed' }),
      result({ name: 'b_kalir', outcome: 'failed' }),
      result({ name: 'a_atlanir', outcome: 'skipped' }),
      result({ name: 'a_gecer', outcome: 'passed' }),
      result({ name: 'a_kalir', outcome: 'failed' }),
    ];
    const sorted = sortTestResults(rows);
    expect(sorted.map((row) => `${row.outcome}:${row.name}`)).toEqual([
      'failed:a_kalir',
      'failed:b_kalir',
      'skipped:a_atlanir',
      'passed:a_gecer',
      'passed:z_gecer',
    ]);
    expect(filterTestResults(sorted, 'failed').map((r) => r.name)).toEqual(['a_kalir', 'b_kalir']);
    expect(filterTestResults(sorted, 'skipped').map((r) => r.name)).toEqual(['a_atlanir']);
    expect(filterTestResults(sorted, 'all')).toHaveLength(5);
  });

  it('formats durations in ms/s and locations as file:line', () => {
    expect(formatTestDuration(null)).toBe('—');
    expect(formatTestDuration(0)).toBe('0 ms');
    expect(formatTestDuration(42)).toBe('42 ms');
    expect(formatTestDuration(1240)).toBe('1,2 sn');
    expect(formatTestLocation('a/b.cs', 48)).toBe('a/b.cs:48');
    expect(formatTestLocation('a/b.cs', null)).toBe('a/b.cs');
    expect(formatTestLocation(null, 12)).toBeNull();
  });

  it('takes the first non-empty failure line for the compact row summary', () => {
    expect(testFailureSummary('\n  Assert.Equal() Failure\nExpected: 201\nActual:   500')).toBe(
      'Assert.Equal() Failure',
    );
    expect(testFailureSummary('')).toBeNull();
    expect(testFailureSummary(null)).toBeNull();
  });

  it('extracts the screenshot file name from posix and windows paths', () => {
    expect(testScreenshotFileName('runs/test-run-2/shots/siparis-listesi.png')).toBe(
      'siparis-listesi.png',
    );
    expect(testScreenshotFileName('C:\\runs\\r1\\shots\\hata.png')).toBe('hata.png');
    expect(testScreenshotSavedLine('runs/r1/shots/hata.png')).toBe(
      'Ekran görüntüsü kaydedildi: hata.png',
    );
  });

  it('formats run duration/elapsed and history option labels', () => {
    expect(testRunElapsedMs({ startedAt: RUN_VIEW.startedAt, finishedAt: null }, Date.parse('2026-12-21T11:05:03.000Z'))).toBe(3000);
    expect(testRunViewToWire(RUN_VIEW)).toMatchObject({
      id: 'run-1',
      totals_passed: 3,
      totals_failed: 1,
      totals_skipped: 1,
      totals_total: 5,
      started_at: RUN_VIEW.startedAt,
      finished_at: RUN_VIEW.finishedAt,
      duration_ms: 2000,
    });
    expect(testHistoryOptionLabel(RUN_VIEW, formatDateTime(RUN_VIEW.startedAt))).toBe(
      '21.12.2026 14:05 — Tamamlandı · Geçti 3 · Kaldı 1 · Atlandı 1',
    );
  });

  it('spells out the supported first set for unsupported projects', () => {
    expect(TESTS_UNSUPPORTED_PROJECT).toContain('Desteklenen ilk set: .NET/C# + Angular/TypeScript.');
    expect(TESTS_SUPPORTED_SET_LINE).toBe('Desteklenen ilk set: .NET/C# + Angular/TypeScript.');
  });
});
