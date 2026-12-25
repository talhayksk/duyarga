import { describe, expect, it } from 'vitest';
import type {
  TestDiscoveryResult,
  TestHistoryResult,
  TestResultsResult,
  TestRunCancelResult,
  TestRunDetail,
  TestsProgressEvent,
  TestsUpdatedEvent,
} from '../contract';
import { chooseWorkspace, createMock, grantConsent, TEST_NOW } from '../../test/renderApp';
import { MOCK_PATHS } from './fixtures';

async function ready(path: string = MOCK_PATHS.siparis) {
  const mock = createMock();
  await grantConsent(mock);
  await chooseWorkspace(mock, path);
  return mock;
}

async function call(mock: ReturnType<typeof createMock>, method: string, params: Record<string, unknown>) {
  return mock.call({ id: `t-${method}`, method, params });
}

async function discover(mock: ReturnType<typeof createMock>, framework?: string) {
  const res = await call(mock, 'tests.discover', framework ? { framework } : {});
  if ('error' in res) throw new Error(`discover failed: ${res.error.code}`);
  return res.result as TestDiscoveryResult;
}

async function startRunDetail(
  mock: ReturnType<typeof createMock>,
  framework: 'dotnet' | 'angular' = 'dotnet',
) {
  const res = await call(mock, 'tests.run', { framework });
  if ('error' in res) throw new Error(`tests.run failed: ${res.error.code}`);
  return res.result as TestRunDetail;
}

async function startRun(mock: ReturnType<typeof createMock>, framework: 'dotnet' | 'angular' = 'dotnet') {
  return (await startRunDetail(mock, framework)).run;
}

async function getRun(mock: ReturnType<typeof createMock>, runId: string) {
  const res = await call(mock, 'tests.get', { run_id: runId });
  if ('error' in res) throw new Error(`tests.get failed: ${res.error.code}`);
  return res.result as TestRunDetail;
}

async function cancelRun(mock: ReturnType<typeof createMock>, runId: string) {
  const res = await call(mock, 'tests.cancel', { run_id: runId });
  if ('error' in res) throw new Error(`tests.cancel failed: ${res.error.code}`);
  return res.result as TestRunCancelResult;
}

describe('mock test runner (#13/#15)', () => {
  it('tests.discover reports .NET + Angular projects, .NET only, and none for unsupported projects', async () => {
    const siparis = await ready();
    const both = await discover(siparis);
    // #17: Angular e2e (Playwright) is reported as a project next to .NET and Angular unit;
    // `supported_frameworks` stays the BE fixed first set (dotnet, angular).
    expect(both.supported_frameworks).toEqual(['dotnet', 'angular']);
    expect(both.workspace_kind).toBe('dotnet_angular');
    expect(both.projects).toEqual([
      {
        framework: 'dotnet',
        name: 'Siparis.Api.Tests',
        path: 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj',
        runner: 'xunit',
        supported: true,
      },
      {
        framework: 'angular',
        name: 'Siparis.Web',
        path: 'src/Siparis.Web/angular.json',
        runner: 'vitest',
        supported: true,
      },
      {
        framework: 'angular_e2e',
        name: 'e2e',
        path: 'playwright.config.ts',
        runner: 'playwright',
        supported: true,
      },
    ]);
    const angularOnly = await discover(siparis, 'angular');
    expect(angularOnly.supported_frameworks).toEqual(['angular']);
    expect(angularOnly.projects.map((p) => p.name)).toEqual(['Siparis.Web']);
    const e2eOnly = await discover(siparis, 'angular_e2e');
    expect(e2eOnly.projects).toEqual([
      {
        framework: 'angular_e2e',
        name: 'e2e',
        path: 'playwright.config.ts',
        runner: 'playwright',
        supported: true,
      },
    ]);

    const kutuphane = await ready(MOCK_PATHS.cleanApi);
    const dotnetOnly = await discover(kutuphane);
    expect(dotnetOnly.supported_frameworks).toEqual(['dotnet']);
    expect(dotnetOnly.projects.map((p) => p.name)).toEqual(['Kutuphane.Api.Tests']);
    expect(dotnetOnly.projects[0]!.runner).toBe('xunit');

    const python = await ready(MOCK_PATHS.pythonOnly);
    const none = await discover(python);
    expect(none.supported_frameworks).toEqual([]);
    expect(none.projects).toEqual([]);
    expect(none.workspace_kind).toBe('unsupported');
  });

  it('tests.run returns the run detail and emits progress frames + a terminal updated event; skipped is never passed', async () => {
    const mock = await ready();
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));

    const detail = await startRunDetail(mock, 'dotnet');
    const run = detail.run;
    expect(run.status).toBe('running');
    expect(run.totals_total).toBe(5);
    expect(run.totals_passed).toBe(0);
    expect(run.duration_ms).toBeNull();
    expect(detail.results).toEqual([]);

    mock.advanceTestRun();
    expect(events.filter((e) => e.event === 'evt.tests.progress')).toHaveLength(1);
    expect(events[0]!.payload).toEqual<TestsProgressEvent>({
      run_id: run.id,
      passed: 1,
      failed: 0,
      skipped: 0,
      completed: 1,
      total: 5,
    });

    mock.advanceTestRunAll();
    const progress = events
      .filter((e) => e.event === 'evt.tests.progress')
      .map((e) => e.payload as TestsProgressEvent);
    expect(progress).toHaveLength(5);
    expect(progress[4]).toMatchObject({
      passed: 3,
      failed: 1,
      skipped: 1,
      completed: 5,
      total: 5,
    });
    const updated = events.filter((e) => e.event === 'evt.tests.updated');
    expect(updated).toHaveLength(1);
    expect(updated[0]!.payload).toEqual<TestsUpdatedEvent>({ run_id: run.id, status: 'completed' });

    const result = await getRun(mock, run.id);
    expect(result.run).toMatchObject({
      status: 'completed',
      totals_passed: 3,
      totals_failed: 1,
      totals_skipped: 1,
      totals_total: 5,
    });
    expect(result.run.finished_at).toBeTruthy();
    expect(typeof result.run.duration_ms).toBe('number');
    expect(result.results).toHaveLength(5);
    // Failed first, then skipped, then passed (name asc).
    expect(result.results.map((r) => r.status)).toEqual(['failed', 'skipped', 'passed', 'passed', 'passed']);
    const failed = result.results[0]!;
    expect(failed.name).toBe('Import_Json_Dosyasi_Siparis_Uretir');
    expect(failed.failure_message).toContain('Assert.Equal() Failure');
    expect(failed.location_file).toBe('tests/Siparis.Api.Tests/OrderImportServiceTests.cs');
    expect(failed.location_line).toBe(48);
    expect(failed.stack_trace).toContain('OrderImportServiceTests.cs:line 48');
    const skipped = result.results[1]!;
    expect(skipped.name).toBe('WindowsSelfTest');
    expect(skipped.duration_ms).toBe(0);
    expect(mock.getState().testRuns[0]!.status).toBe('completed');
  });

  it('the Angular plan carries remaining steps, a screenshot path and an output excerpt', async () => {
    const mock = await ready();
    const run = await startRun(mock, 'angular');
    mock.advanceTestRunAll();
    const detail = await getRun(mock, run.id);
    expect(detail.run).toMatchObject({
      framework: 'angular',
      status: 'completed',
      totals_passed: 2,
      totals_failed: 1,
      totals_skipped: 1,
      totals_total: 4,
    });
    const failed = detail.results[0]!;
    expect(failed.name).toBe('liste yüklenirken yükleme göstergesi görünür');
    expect(failed.status).toBe('failed');
    expect(failed.remaining_steps).toHaveLength(4);
    expect(failed.remaining_steps?.[0]).toContain('Adım 4/7');
    expect(failed.screenshot_path).toMatch(/shots\/siparis-listesi\.png$/);
    expect(failed.output_excerpt).toContain('Yükleniyor…');
    expect(failed.location_file).toBe('src/Siparis.Web/src/app/siparis/siparis-list.component.spec.ts');
    expect(failed.location_line).toBe(63);
    expect(detail.results[1]!.status).toBe('skipped');
  });

  it('rejects a second concurrent run with TEST_RUN_ALREADY_RUNNING and allows one after cancel', async () => {
    const mock = await ready();
    const first = await startRun(mock, 'dotnet');
    const concurrent = await call(mock, 'tests.run', { framework: 'angular' });
    expect(concurrent).toMatchObject({ error: { code: 'TEST_RUN_ALREADY_RUNNING' } });

    expect(await cancelRun(mock, first.id)).toEqual({
      run_id: first.id,
      cancelled: true,
      status: 'cancelled',
    });
    const second = await startRun(mock, 'angular');
    expect(second.id).not.toBe(first.id);
    expect(second.status).toBe('running');
  });

  it('tests.cancel stops a running test run once, keeps completed results and is idempotent', async () => {
    const mock = await ready();
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));
    const run = await startRun(mock, 'dotnet');
    mock.advanceTestRun(); // passed
    mock.advanceTestRun(); // failed
    expect(await cancelRun(mock, run.id)).toEqual({
      run_id: run.id,
      cancelled: true,
      status: 'cancelled',
    });
    const updates = events.filter((e) => e.event === 'evt.tests.updated');
    expect(updates.map((e) => e.payload)).toEqual([{ run_id: run.id, status: 'cancelled' }]);

    // Idempotent: a second cancel reports cancelled=false and emits nothing new.
    expect(await cancelRun(mock, run.id)).toEqual({
      run_id: run.id,
      cancelled: false,
      status: 'cancelled',
    });
    expect(events.filter((e) => e.event === 'evt.tests.updated')).toHaveLength(1);

    const detail = await getRun(mock, run.id);
    expect(detail.results).toHaveLength(2);
    expect(detail.run).toMatchObject({
      status: 'cancelled',
      totals_passed: 1,
      totals_failed: 1,
      totals_total: 5,
    });
  });

  it('unknown run ids fail with TEST_RUN_NOT_FOUND', async () => {
    const mock = await ready();
    for (const [method, params] of [
      ['tests.get', { run_id: 'missing' }],
      ['tests.results', { run_id: 'missing' }],
      ['tests.cancel', { run_id: 'missing' }],
    ] as const) {
      expect(await call(mock, method, { ...params }), method).toMatchObject({
        error: { code: 'TEST_RUN_NOT_FOUND' },
      });
    }
  });

  it('tests.results pages and filters by outcome in failed/skipped/passed order', async () => {
    const mock = await ready();
    const run = await startRun(mock, 'angular');
    mock.advanceTestRunAll();

    const first = await call(mock, 'tests.results', { run_id: run.id, limit: 2 });
    if ('error' in first) throw new Error(first.error.code);
    const page1 = first.result as TestResultsResult;
    expect(page1.items.map((i) => i.status)).toEqual(['failed', 'skipped']);
    expect(page1.next_cursor).not.toBeNull();

    const second = await call(mock, 'tests.results', {
      run_id: run.id,
      limit: 2,
      cursor: page1.next_cursor!,
    });
    if ('error' in second) throw new Error(second.error.code);
    const page2 = second.result as TestResultsResult;
    expect(page2.items.map((i) => i.status)).toEqual(['passed', 'passed']);
    expect(page2.next_cursor).toBeNull();

    const failedOnly = await call(mock, 'tests.results', {
      run_id: run.id,
      filter: { outcome: ['failed'] },
    });
    if ('error' in failedOnly) throw new Error(failedOnly.error.code);
    expect((failedOnly.result as TestResultsResult).items.map((i) => i.name)).toEqual([
      'liste yüklenirken yükleme göstergesi görünür',
    ]);
  });

  it('tests.history lists newest first per workspace and filters by framework and limit', async () => {
    let tick = 0;
    const mock = createMock({ now: () => new Date(TEST_NOW.getTime() + tick * 60_000) });
    await grantConsent(mock);
    await chooseWorkspace(mock, MOCK_PATHS.siparis);
    const first = await startRun(mock, 'dotnet');
    mock.advanceTestRunAll();
    tick = 1;
    const second = await startRun(mock, 'angular');
    mock.advanceTestRunAll();
    tick = 2;

    const all = await call(mock, 'tests.history', { limit: 20 });
    if ('error' in all) throw new Error(all.error.code);
    expect((all.result as TestHistoryResult).items.map((r) => r.id)).toEqual([second.id, first.id]);

    const dotnetOnly = await call(mock, 'tests.history', { framework: 'dotnet', limit: 20 });
    if ('error' in dotnetOnly) throw new Error(dotnetOnly.error.code);
    expect((dotnetOnly.result as TestHistoryResult).items.map((r) => r.id)).toEqual([first.id]);

    const limited = await call(mock, 'tests.history', { limit: 1 });
    if ('error' in limited) throw new Error(limited.error.code);
    expect((limited.result as TestHistoryResult).items.map((r) => r.id)).toEqual([second.id]);

    await chooseWorkspace(mock, MOCK_PATHS.cleanApi);
    const otherWorkspace = await call(mock, 'tests.history', { limit: 20 });
    if ('error' in otherWorkspace) throw new Error(otherWorkspace.error.code);
    expect((otherWorkspace.result as TestHistoryResult).items).toEqual([]);
  });

  it('scenario karma: Angular discovery is unsupported with KARMA_UNSUPPORTED and a direct run ends unsupported', async () => {
    const mock = await ready();
    mock.setTestsScenario({ angular: 'karma' });
    const discovery = await discover(mock);
    // #17: Karma only blocks the Angular unit runner; the e2e project stays available.
    expect(discovery.supported_frameworks).toEqual(['dotnet']);
    const angular = discovery.projects.find((p) => p.framework === 'angular')!;
    expect(angular.supported).toBe(false);
    expect(angular.runner).toBe('karma');
    expect(angular.reason).toBe('KARMA_UNSUPPORTED');

    const run = await startRun(mock, 'angular');
    expect(run.status).toBe('unsupported');
    expect(run.error_code).toBe('KARMA_UNSUPPORTED');
    expect(run.totals_total).toBe(0);
  });

  it('scenarios runner_missing / build_failed / unsupported end the run on the first advance with honest errors', async () => {
    const mock = await ready();

    mock.setTestsScenario({ dotnet: 'runner_missing' });
    const missing = await startRun(mock, 'dotnet');
    mock.advanceTestRun();
    expect((await getRun(mock, missing.id)).run).toMatchObject({
      status: 'runner_missing',
      error_code: 'DOTNET_SDK_NOT_FOUND',
    });

    mock.setTestsScenario({ angular: 'runner_missing' });
    const nodeMissing = await startRun(mock, 'angular');
    mock.advanceTestRun();
    expect((await getRun(mock, nodeMissing.id)).run).toMatchObject({
      status: 'runner_missing',
      error_code: 'NODE_NOT_FOUND',
    });

    mock.setTestsScenario({ dotnet: 'build_failed' });
    const buildFailed = await startRun(mock, 'dotnet');
    mock.advanceTestRun();
    const buildDetail = await getRun(mock, buildFailed.id);
    expect(buildDetail.run.status).toBe('build_failed');
    expect(buildDetail.run.error_code).toBe('BUILD_FAILED');
    expect(buildDetail.run.error_message).toContain('error CS1061');
    expect(buildDetail.run.error_message).toContain('error CS0029');
    expect(buildDetail.results).toEqual([]);

    mock.setTestsScenario({ dotnet: 'unsupported' });
    const unsupported = await startRun(mock, 'dotnet');
    mock.advanceTestRun();
    expect((await getRun(mock, unsupported.id)).run).toMatchObject({
      status: 'unsupported',
      error_code: 'UNSUPPORTED_RUNNER',
    });
  });

  it('scenario crashed stops after two tests and keeps the completed results', async () => {
    const mock = await ready();
    mock.setTestsScenario({ dotnet: 'crashed' });
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));
    const run = await startRun(mock, 'dotnet');
    mock.advanceTestRunAll();
    expect(events.filter((e) => e.event === 'evt.tests.progress')).toHaveLength(2);
    expect(events.filter((e) => e.event === 'evt.tests.updated')).toEqual([
      { event: 'evt.tests.updated', payload: { run_id: run.id, status: 'crashed' } },
    ]);
    const detail = await getRun(mock, run.id);
    expect(detail.run).toMatchObject({
      status: 'crashed',
      error_code: 'RUNNER_CRASHED',
      totals_passed: 1,
      totals_failed: 1,
      totals_skipped: 0,
      totals_total: 5,
    });
    expect(detail.results).toHaveLength(2);
  });

  it('scenario empty runs a plan with zero tests and completes with zero totals', async () => {
    const mock = await ready();
    mock.setTestsScenario({ dotnet: 'empty' });
    const discovery = await discover(mock, 'dotnet');
    expect(discovery.projects[0]!.supported).toBe(true);
    const run = await startRun(mock, 'dotnet');
    expect(run.totals_total).toBe(0);
    mock.advanceTestRun();
    const detail = await getRun(mock, run.id);
    expect(detail.run.status).toBe('completed');
    expect(detail.run.totals_total).toBe(0);
    expect(detail.results).toEqual([]);
  });

  it('runtime.stopAll cancels a running test run and reports cancelled_test_run_ids', async () => {
    const mock = await ready();
    const run = await startRun(mock, 'dotnet');
    const stopped = await call(mock, 'runtime.stopAll', {});
    if ('error' in stopped) throw new Error(stopped.error.code);
    expect((stopped.result as { cancelled_test_run_ids: string[] }).cancelled_test_run_ids).toEqual([
      run.id,
    ]);
    expect((await getRun(mock, run.id)).run.status).toBe('cancelled');
    // No longer running: a fresh run can start.
    const next = await startRun(mock, 'dotnet');
    expect(next.status).toBe('running');
  });

  it('tests.run rejects unsupported workspaces, unknown frameworks and missing projects', async () => {
    const python = await ready(MOCK_PATHS.pythonOnly);
    const unsupported = await call(python, 'tests.run', { framework: 'dotnet' });
    expect(unsupported).toMatchObject({ error: { code: 'TEST_FRAMEWORK_UNSUPPORTED' } });

    const siparis = await ready();
    const bad = await call(siparis, 'tests.run', { framework: 'jest' });
    expect(bad).toMatchObject({ error: { code: 'INVALID_PARAMS' } });
    const noAngular = await ready(MOCK_PATHS.cleanApi);
    const missing = await call(noAngular, 'tests.run', { framework: 'angular' });
    expect(missing).toMatchObject({ error: { code: 'TEST_FRAMEWORK_UNSUPPORTED' } });
  });

  it('reports.preview/export include the test_results section with counts, failed tests and the skipped note', async () => {
    const mock = await ready();
    mock.seedCompletedScan({ workspacePath: MOCK_PATHS.siparis });
    const sessionId = mock.getState().scans[0]!.session_id;
    const run = await startRun(mock, 'dotnet');
    mock.advanceTestRunAll();

    const preview = await call(mock, 'reports.preview', { session_id: sessionId });
    if ('error' in preview) throw new Error(preview.error.code);
    const content = (
      preview.result as {
        content: {
          sections: Array<{
            key: string;
            title: string;
            items: Array<{ title: string; fields: Array<{ label: string; value: string }> }>;
          }>;
          summary: { included_sections: string[]; omitted_sections: string[] };
        };
      }
    ).content;
    expect(content.summary.included_sections).toContain('test_results');
    expect(content.summary.omitted_sections).not.toContain('test_results');
    const section = content.sections.find((s) => s.key === 'test_results')!;
    expect(section.title).toBe('Test sonuçları');
    const runItem = section.items[0]!;
    expect(runItem.title).toBe('Test çalıştırması: .NET/C# — 21.12.2026 14:05');
    expect(runItem.fields.map((f) => f.label)).toEqual(['Çerçeve', 'Durum', 'Sonuçlar', 'Not']);
    expect(runItem.fields.map((f) => f.value)).toEqual([
      '.NET/C#',
      'Tamamlandı',
      'Geçti 3 · Kaldı 1 · Atlandı 1',
      'Atlanan testler geçti sayılmaz',
    ]);
    const failedItem = section.items[1]!;
    expect(failedItem.title).toBe('Başarısız test: Import_Json_Dosyasi_Siparis_Uretir');
    expect(failedItem.fields).toEqual([
      { label: 'Hata mesajı', value: expect.stringContaining('Assert.Equal() Failure') },
      { label: 'Konum', value: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs:48' },
    ]);

    const exported = await call(mock, 'reports.export', {
      session_id: sessionId,
      format: 'markdown',
      target_path: 'C:\\Users\\kullanici\\Belgeler\\rapor.md',
    });
    if ('error' in exported) throw new Error(exported.error.code);
    expect(mock.getState().reportFiles).toHaveLength(1);
    expect(run.id).toBeTruthy();
  });

  it('test_results is omitted from the report when the session has no test run', async () => {
    const mock = await ready();
    const scan = mock.seedCompletedScan({ workspacePath: MOCK_PATHS.siparis });
    const preview = await call(mock, 'reports.preview', { session_id: scan.session_id });
    if ('error' in preview) throw new Error(preview.error.code);
    const content = (
      preview.result as {
        content: { sections: Array<{ key: string }>; summary: { omitted_sections: string[] } };
      }
    ).content;
    expect(content.sections.map((s) => s.key)).not.toContain('test_results');
    expect(content.summary.omitted_sections).toContain('test_results');
  });
});
