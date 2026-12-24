import { describe, expect, it } from 'vitest';
import { userMessageForError } from './errors';
import {
  readTestRunFromResult,
  readTestRunWire,
  testRunStateMessage,
  toTestDiscoveryView,
  toTestHistoryView,
  toTestResultListView,
  toTestResultView,
  toTestRunDetailView,
  toTestRunView,
} from './adapters';

const FALLBACK = 'Beklenmeyen bir hata oluştu. Yeniden deneyin.';

describe('round 7 test error codes map to calm Turkish copy', () => {
  it('maps every new test-run code and never leaks the English diagnostic', () => {
    const codes = [
      'TEST_FRAMEWORK_UNSUPPORTED',
      'DOTNET_SDK_NOT_FOUND',
      'KARMA_UNSUPPORTED',
      'UNSUPPORTED_RUNNER',
      'NPM_DEPS_MISSING',
      'RUNNER_MISSING',
      'NODE_NOT_FOUND',
      'NOT_ANGULAR',
      'NO_TEST_TARGET',
      'BUILD_FAILED',
      'RUNNER_CRASHED',
      'TEST_RUN_NOT_FOUND',
      'TEST_RESULT_NOT_FOUND',
      'TEST_RUN_ALREADY_RUNNING',
    ];
    for (const code of codes) {
      const message = userMessageForError({ code, message: 'english diagnostic only' });
      expect(message, code).not.toBe(FALLBACK);
      expect(message, code).not.toContain('english diagnostic');
      expect(message.length, code).toBeGreaterThan(10);
    }
    expect(userMessageForError({ code: 'DOTNET_SDK_NOT_FOUND', message: 'x' })).toBe(
      'Test koşucusu çalıştırılamadı: .NET SDK bulunamadı veya test çerçevesi projede yok. Testler çalıştırılmadı.',
    );
    expect(userMessageForError({ code: 'KARMA_UNSUPPORTED', message: 'x' })).toContain(
      'Karma bu sürümde desteklenmiyor',
    );
    expect(userMessageForError({ code: 'KARMA_UNSUPPORTED', message: 'x' })).toContain(
      'Desteklenen ilk set: .NET/C# + Angular/TypeScript.',
    );
    expect(userMessageForError({ code: 'TEST_RUN_NOT_FOUND', message: 'x' })).toBe(
      'Test çalıştırması bulunamadı.',
    );
    expect(userMessageForError({ code: 'TEST_RUN_ALREADY_RUNNING', message: 'x' })).toContain(
      'Önce onu iptal edin.',
    );
  });
});

describe('round 7 adapters normalize discovery, runs and results defensively', () => {
  it('toTestDiscoveryView keeps only dotnet/angular and reads projects', () => {
    const view = toTestDiscoveryView({
      supported_frameworks: ['angular', 'dotnet', 'go'],
      projects: [
        { name: 'Siparis.Api.Tests', path: 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj', framework: 'dotnet', test_count: 5, supported: true },
        { name: 'Siparis.Web', path: 'src/Siparis.Web', framework: 'angular', test_count: 4, supported: false, reason_code: 'KARMA_UNSUPPORTED' },
        { name: 'weird', framework: 'go' },
      ],
    });
    expect(view.supportedFrameworks).toEqual(['dotnet', 'angular']);
    expect(view.projects).toHaveLength(2);
    expect(view.projects[1]).toMatchObject({
      name: 'Siparis.Web',
      framework: 'angular',
      testCount: 4,
      supported: false,
      reasonCode: 'KARMA_UNSUPPORTED',
    });
    expect(toTestDiscoveryView(null)).toEqual({ supportedFrameworks: [], projects: [] });
  });

  it('toTestRunView reads the wire fields and keeps totals_total >= sum', () => {
    const view = toTestRunView({
      id: 'run-1',
      session_id: 's1',
      workspace_id: 'w1',
      framework: 'angular',
      status: 'completed',
      totals_passed: 2,
      totals_failed: 1,
      totals_skipped: 1,
      totals_total: 4,
      started_at: '2026-12-21T11:05:00.000Z',
      finished_at: '2026-12-21T11:05:03.000Z',
      duration_ms: 3000,
      error_code: null,
      error_message: null,
    });
    expect(view).toMatchObject({
      id: 'run-1',
      framework: 'angular',
      status: 'completed',
      passed: 2,
      failed: 1,
      skipped: 1,
      total: 4,
      completed: 4,
      durationMs: 3000,
    });
    expect(toTestRunView({ id: 'x', totals_passed: 3, totals_failed: 1, totals_skipped: 1, totals_total: 0 })).toMatchObject({
      total: 5,
    });
    expect(toTestRunView({ id: '' })).toBeNull();
    expect(toTestRunView({ id: 'x', status: 'unsupported' })?.status).toBe('unsupported');
    expect(toTestRunView({ id: 'x', status: 'bogus' })?.status).toBe('failed');
  });

  it('toTestResultView accepts both JSON names and raw column names', () => {
    const fromJson = toTestResultView({
      id: 'res-1',
      run_id: 'run-1',
      test_key: 'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir',
      name: 'Import_Json_Dosyasi_Siparis_Uretir',
      framework: 'dotnet',
      status: 'failed',
      duration_ms: 128,
      failure_message: 'Assert.Equal() Failure',
      location_file: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
      location_line: 48,
      stack_trace: '   at …',
    });
    expect(fromJson).toMatchObject({
      outcome: 'failed',
      name: 'Import_Json_Dosyasi_Siparis_Uretir',
      locationFile: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
      locationLine: 48,
      failureMessage: 'Assert.Equal() Failure',
    });

    const fromColumns = toTestResultView(
      {
        id: 'res-2',
        run_id: 'run-1',
        test_key: 'spec > suite > test',
        test_name: 'test',
        outcome: 'failed',
        failure_file: 'src/a.spec.ts',
        failure_line: 63,
        screenshot_ref: 'runs/r1/shots/a.png',
        output_tail: 'DOM text',
        remaining_steps_json: JSON.stringify(['Adım 4/7 kaldı: A']),
        skip_reason: 'atlandı notu',
      },
      'angular',
    );
    expect(fromColumns).toMatchObject({
      outcome: 'failed',
      framework: 'angular',
      locationFile: 'src/a.spec.ts',
      locationLine: 63,
      screenshotPath: 'runs/r1/shots/a.png',
      outputExcerpt: 'DOM text',
      remainingSteps: ['Adım 4/7 kaldı: A'],
      skipReason: 'atlandı notu',
    });
    expect(toTestResultView({ test_key: 'x', outcome: 'unknown' })).toBeNull();
  });

  it('toTestRunDetailView puts failed tests first and tolerates missing results', () => {
    const detail = toTestRunDetailView({
      run: { id: 'r1', framework: 'dotnet', status: 'completed', totals_passed: 1, totals_failed: 1, totals_skipped: 0, totals_total: 2, started_at: '2026-12-21T11:05:00.000Z' },
      results: [
        { id: 'a', test_key: 'a', name: 'a_gecer', status: 'passed' },
        { id: 'b', test_key: 'b', name: 'b_kalir', status: 'failed', failure_message: 'boom' },
      ],
    });
    expect(detail?.run.id).toBe('r1');
    expect(detail?.results.map((r) => r.name)).toEqual(['b_kalir', 'a_gecer']);
    expect(toTestRunDetailView({ run: { id: 'r2', status: 'cancelled' } })).toEqual({
      run: expect.objectContaining({ id: 'r2', status: 'cancelled' }),
      results: [],
    });
    expect(toTestRunDetailView({ results: [] })).toBeNull();
  });

  it('toTestHistoryView and toTestResultListView read runs/items and cursors', () => {
    expect(toTestHistoryView({ runs: [{ id: 'r1' }, { id: 'r2' }] }).map((r) => r.id)).toEqual(['r1', 'r2']);
    expect(toTestHistoryView({ items: [{ id: 'r3' }] }).map((r) => r.id)).toEqual(['r3']);
    expect(toTestHistoryView(null)).toEqual([]);
    const page = toTestResultListView({
      items: [{ id: 'x', name: 'x', status: 'passed' }],
      next_cursor: 'Y3Vyc29y',
    });
    expect(page.items).toHaveLength(1);
    expect(page.nextCursor).toBe('Y3Vyc29y');
    expect(toTestResultListView(null)).toEqual({ items: [], nextCursor: null });
  });

  it('reads the run record from tests.run / tests.cancel results (bare or { run })', () => {
    expect(readTestRunWire({ id: 'r1', status: 'running' })).toMatchObject({ id: 'r1' });
    expect(readTestRunWire({ run: { id: 'r2', status: 'cancelled' } })).toMatchObject({ id: 'r2' });
    expect(readTestRunWire({})).toBeNull();
    expect(readTestRunFromResult({ run: { id: 'r3', status: 'completed' } })?.id).toBe('r3');
    expect(readTestRunFromResult({ id: 'r4', status: 'running' })?.status).toBe('running');
  });

  it('testRunStateMessage maps every non-completed state to honest copy', () => {
    const base = {
      id: 'r1',
      sessionId: 's',
      workspaceId: 'w',
      framework: 'dotnet' as const,
      target: null,
      passed: 1,
      failed: 1,
      skipped: 0,
      total: 5,
      completed: 2,
      startedAt: '2026-12-21T11:05:00.000Z',
      finishedAt: null,
      durationMs: null,
    };
    expect(testRunStateMessage({ ...base, status: 'cancelled', errorCode: null, errorMessage: null })).toBe(
      'Test çalıştırması iptal edildi — 2 test tamamlandı; kalan sonuçlar yok.',
    );
    expect(
      testRunStateMessage({ ...base, status: 'build_failed', errorCode: 'BUILD_FAILED', errorMessage: 'CS1061 line' }),
    ).toBe('CS1061 line');
    expect(
      testRunStateMessage({ ...base, status: 'build_failed', errorCode: 'BUILD_FAILED', errorMessage: null }),
    ).toContain('derleme hatası');
    expect(
      testRunStateMessage({ ...base, status: 'runner_missing', errorCode: 'DOTNET_SDK_NOT_FOUND', errorMessage: null }),
    ).toContain('.NET SDK bulunamadı');
    expect(
      testRunStateMessage({ ...base, status: 'unsupported', errorCode: 'KARMA_UNSUPPORTED', errorMessage: null }),
    ).toContain('Karma bu sürümde desteklenmiyor');
    expect(testRunStateMessage({ ...base, status: 'crashed', errorCode: null, errorMessage: null })).toBe(
      'Test çalıştırması yarıda kesildi (koşucu kapandı). Tamamlanan testler: 2.',
    );
    expect(testRunStateMessage({ ...base, status: 'completed', errorCode: null, errorMessage: null })).toBeNull();
  });
});
