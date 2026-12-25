/**
 * MockTransport round 9 (#17 Angular e2e): `tests.generate.prepare`
 * (base_url + flows validation, E-13 manifest), deny/approve → generated e2e
 * files (e2e/<slug>.spec.ts + playwright.config.ts) → prepareWrite payload →
 * approvals.decide writes files + starts the generated e2e run (failed result
 * with remaining steps + screenshot path + is_generated), manual
 * `tests.run({framework:'angular_e2e'})`, discovery scenarios
 * (playwright / NO_PLAYWRIGHT / NO_E2E_CONFIG / NO_E2E_TESTS), `tests.screenshot`
 * (PNG data URL + TEST_SCREENSHOT_NOT_FOUND / TEST_RESULT_NOT_FOUND) and the
 * E-12 report items for the generated e2e run.
 */
import { describe, expect, it } from 'vitest';
import { createMock, seedReady } from '../../test/renderApp';
import { MOCK_PATHS } from './fixtures';
import type { MockTransport } from './MockTransport';

const BASE_URL = 'http://localhost:4200';

async function call<T = any>(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) {
    throw Object.assign(new Error(response.error.code), {
      code: response.error.code,
      details: response.error.details,
    });
  }
  return response.result as T;
}

async function readyWithAi() {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  return mock;
}

function e2eSelection(flows = [
  { name: 'Giriş yapıp sipariş listesini açar', description: 'Kullanıcı giriş yapar, Siparişler menüsüne gider, liste yüklenir' },
  { name: 'Sipariş formu doğrular', description: 'Form açılır, zorunlu alanlar doğrulanır' },
]) {
  return { base_url: BASE_URL, flows };
}

async function generateToProposal(mock: MockTransport, flows?: Array<{ name: string; description: string }>) {
  const prepared = await call(mock, 'tests.generate.prepare', {
    target: 'angular_e2e',
    selection: e2eSelection(flows),
  });
  const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
  return { prepared, generatedTestId: decided.generated_test_id as string };
}

describe('#17 tests.generate.prepare (angular_e2e) — validation and E-13 manifest', () => {
  it('requires an AI connection, an Angular project and a valid base_url + flows selection', async () => {
    const noAi = createMock();
    await seedReady(noAi, { completedScan: true });
    await expect(
      call(noAi, 'tests.generate.prepare', { target: 'angular_e2e', selection: e2eSelection() }),
    ).rejects.toMatchObject({ code: 'AI_KEY_MISSING' });

    const mock = await readyWithAi();
    await expect(
      call(mock, 'tests.generate.prepare', { target: 'angular_e2e', selection: { flows: e2eSelection().flows } }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.base_url', reason: 'required' } });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'angular_e2e',
        selection: { base_url: 'ftp://sunucu', flows: e2eSelection().flows },
      }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.base_url', reason: 'invalid_url' } });
    await expect(
      call(mock, 'tests.generate.prepare', { target: 'angular_e2e', selection: { base_url: BASE_URL, flows: [] } }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.flows', reason: 'required' } });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'angular_e2e',
        selection: { base_url: BASE_URL, flows: [{ name: '', description: 'adımlar' }] },
      }),
    ).rejects.toMatchObject({
      code: 'INVALID_PARAMS',
      details: { field: 'selection.flows', index: 0, reason: 'name' },
    });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'angular_e2e',
        selection: { base_url: BASE_URL, flows: [{ name: 'Akış', description: 'x'.repeat(2001) }] },
      }),
    ).rejects.toMatchObject({
      code: 'INVALID_PARAMS',
      details: { field: 'selection.flows', index: 0, reason: 'description' },
    });
    expect(mock.getState().aiCalls).toHaveLength(0);

    // A .NET-only workspace cannot generate Angular e2e tests.
    const dotnetOnly = createMock();
    await seedReady(dotnetOnly, { workspacePath: MOCK_PATHS.cleanApi, completedScan: true });
    dotnetOnly.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    await expect(
      call(dotnetOnly, 'tests.generate.prepare', { target: 'angular_e2e', selection: e2eSelection() }),
    ).rejects.toMatchObject({ code: 'TEST_FRAMEWORK_UNSUPPORTED', details: { target: 'angular_e2e' } });
  });

  it('returns the E-13 manifest with flows, base URL and e2e project items; approve proposes e2e files', async () => {
    const mock = await readyWithAi();
    const prepared = await call(mock, 'tests.generate.prepare', {
      target: 'angular_e2e',
      selection: e2eSelection(),
    });
    expect(prepared.status).toBe('awaiting_approval');
    expect(prepared.items.map((item: { key: string }) => item.key)).toEqual(['selection', 'base_url', 'project']);
    expect(prepared.items[0].label).toBe('Seçim: 2 kullanıcı akışı');
    expect(prepared.items[0].preview).toContain('Giriş yapıp sipariş listesini açar — Kullanıcı giriş yapar');
    expect(prepared.items[1].label).toBe(`Başlangıç adresi: ${BASE_URL}`);
    expect(prepared.items[2].preview).toContain('Playwright e2e');
    expect(prepared.not_sent).toContain('seçilmeyen dosyalar');
    expect(mock.getState().generatedTests).toHaveLength(0);

    // Deny → nothing generated, nothing written.
    const denied = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'deny' });
    expect(denied.status).toBe('denied');
    expect(mock.getState().generatedTests).toHaveLength(0);
    expect(mock.getState().approvals).toHaveLength(0);

    // Approve → proposed files: one spec per flow + playwright.config.ts.
    const { generatedTestId } = await generateToProposal(mock);
    const generated = await call(mock, 'tests.generate.get', { generated_test_id: generatedTestId });
    expect(generated.target).toBe('angular_e2e');
    expect(generated.state).toBe('proposed');
    expect(generated.selection.base_url).toBe(BASE_URL);
    expect(generated.selection.flows).toHaveLength(2);
    const paths = generated.files.map((file: { path: string }) => file.path);
    expect(paths).toEqual([
      'e2e/giris-yapip-siparis-listesini-acar.spec.ts',
      'e2e/siparis-formu-dogrular.spec.ts',
      'playwright.config.ts',
    ]);
    expect(generated.files.every((file: { is_new: boolean }) => file.is_new)).toBe(true);
    const config = generated.files.find((file: { path: string }) => file.path === 'playwright.config.ts');
    expect(config.content).toContain(`baseURL: '${BASE_URL}'`);
    expect(config.content).toContain("testDir: './e2e'");
    expect(config.content).toContain("trace: 'retain-on-failure'");
    expect(config.content).toContain('reporter');
    const spec = generated.files[0];
    expect(spec.content).toContain("import { test, expect } from '@playwright/test';");
    expect(spec.content).toContain("test.step('Kullanıcı giriş yapar'");
    expect(spec.content).toContain("test.step('Siparişler menüsüne gider'");
    expect(mock.getMockFile('e2e/giris-yapip-siparis-listesini-acar.spec.ts')).toBeNull();
  });
});

describe('#17 E-32 test_write approval and generated e2e run', () => {
  it('prepareWrite exposes the e2e payload; approve writes files and auto-runs with is_generated results and failure detail', async () => {
    const mock = await readyWithAi();
    const { generatedTestId } = await generateToProposal(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: generatedTestId });
    expect(write.payload.target).toBe('angular_e2e');
    expect(write.payload.test_project).toBe('playwright.config.ts');
    expect(write.payload.test_env_url).toBe(BASE_URL);
    expect(write.payload.files).toHaveLength(3);
    expect(write.payload.files[0].is_new).toBe(true);
    expect(write.payload.files[0].content).toContain("import { test, expect } from '@playwright/test';");
    expect(write.payload.run_after_approval).toBe(true);
    expect(write.payload.statements.join(' ')).toContain('Playwright');
    expect(write.payload.test_expectation_changed).toBe(false);

    const decided = await call(mock, 'approvals.decide', {
      approval_id: write.approval_id,
      decision: 'approve',
    });
    expect(decided.test_run_id).toBeTruthy();
    expect(mock.getState().generatedTests[0]!.state).toBe('approved_written');
    expect(mock.getMockFile('playwright.config.ts')).toContain(`baseURL: '${BASE_URL}'`);
    expect(mock.getMockFile('e2e/giris-yapip-siparis-listesini-acar.spec.ts')).toContain('test.describe');

    mock.advanceTestRunAll();
    const detail = await call(mock, 'tests.get', { run_id: decided.test_run_id });
    expect(detail.run).toMatchObject({
      framework: 'angular_e2e',
      trigger: 'generated_tests',
      target: 'playwright.config.ts',
      status: 'completed',
      totals_passed: 1,
      totals_failed: 1,
      totals_skipped: 0,
      totals_total: 2,
    });
    expect(detail.results.every((r: { is_generated?: boolean }) => r.is_generated === true)).toBe(true);
    // Failed e2e result: remaining steps, screenshot path, output excerpt, location + stack.
    const failed = detail.results[0];
    expect(failed.status).toBe('failed');
    expect(failed.name).toBe('Sipariş formu doğrular');
    expect(failed.failure_message).toContain('expect(locator).toBeVisible() failed');
    expect(failed.location_file).toBe('e2e/siparis-formu-dogrular.spec.ts');
    expect(failed.remaining_steps).toEqual([
      'Adım 2/2 kaldı: zorunlu alanlar doğrulanır',
    ]);
    expect(failed.screenshot_path).toBe(`runs/${decided.test_run_id}/shots/siparis-formu-dogrular.png`);
    expect(failed.output_excerpt).toContain('Sayfa: http://localhost:4200/');
    expect(failed.stack_trace).toContain('e2e/siparis-formu-dogrular.spec.ts:');
    const passed = detail.results[1];
    expect(passed.status).toBe('passed');
    expect(passed.name).toBe('Giriş yapıp sipariş listesini açar');

    // Screenshot of the failed result is a PNG data URL.
    const shot = await call(mock, 'tests.screenshot', { test_result_id: failed.id });
    expect(shot.test_result_id).toBe(failed.id);
    expect(shot.mime).toBe('image/png');
    expect(shot.data_url).toMatch(/^data:image\/png;base64,/);
    expect(shot.bytes).toBe(70);
  });

  it('a single failing flow fails deterministically; reject/cancel writes nothing', async () => {
    const mock = await readyWithAi();
    const single = await generateToProposal(mock, [
      { name: 'Rapor indirir', description: 'Rapor sayfası açılır, indir düğmesine basılır' },
    ]);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: single.generatedTestId });
    expect(write.payload.files.map((f: { path: string }) => f.path)).toEqual([
      'e2e/rapor-indirir.spec.ts',
      'playwright.config.ts',
    ]);

    // Vazgeç = approvals.cancel: proposal rejected, no file written, no run.
    const cancelled = await call(mock, 'approvals.cancel', { approval_id: write.approval_id });
    expect(cancelled.approval.status).toBe('cancelled');
    expect(mock.getState().generatedTests[0]!.state).toBe('rejected');
    expect(mock.getMockFile('e2e/rapor-indirir.spec.ts')).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
  });

  it('queues TARGET_FILE_CHANGED before the e2e test_write approval: nothing is written and the proposal fails', async () => {
    const mock = await readyWithAi();
    const first = await generateToProposal(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: first.generatedTestId });
    mock.queueTestWriteTargetChanged('playwright.config.ts');
    await expect(
      call(mock, 'approvals.decide', { approval_id: write.approval_id, decision: 'approve' }),
    ).rejects.toMatchObject({ code: 'TARGET_FILE_CHANGED', details: { reason: 'file_hash_changed' } });
    expect(mock.getState().generatedTests[0]!.state).toBe('failed');
    expect(mock.getMockFile('playwright.config.ts')).toBeNull();
  });
});

describe('#17 discovery, manual e2e runs and screenshots', () => {
  it('reports the e2e project with runner playwright and the NO_PLAYWRIGHT / NO_E2E_CONFIG / NO_E2E_TESTS scenarios', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const ok = await call(mock, 'tests.discover', {});
    expect(ok.supported_frameworks).toEqual(['dotnet', 'angular']);
    const e2e = ok.projects.find((p: { framework: string }) => p.framework === 'angular_e2e');
    expect(e2e).toEqual({
      framework: 'angular_e2e',
      name: 'e2e',
      path: 'playwright.config.ts',
      runner: 'playwright',
      supported: true,
    });

    mock.setTestsScenario({ e2e: 'no_playwright' });
    const unavailable = await call(mock, 'tests.discover', {});
    expect(unavailable.supported_frameworks).toEqual(['dotnet', 'angular']);
    expect(unavailable.projects.find((p: { framework: string }) => p.framework === 'angular_e2e')).toMatchObject({
      runner: 'playwright',
      supported: false,
      reason: 'NO_PLAYWRIGHT',
    });

    mock.setTestsScenario({ e2e: 'no_config' });
    const noConfig = await call(mock, 'tests.discover', { framework: 'angular_e2e' });
    expect(noConfig.projects[0]).toMatchObject({ supported: false, reason: 'NO_E2E_CONFIG' });

    mock.setTestsScenario({ e2e: 'no_tests' });
    const noTests = await call(mock, 'tests.discover', { framework: 'angular_e2e' });
    expect(noTests.projects[0]).toMatchObject({ supported: false, reason: 'NO_E2E_TESTS' });

    // The .NET-only workspace has no e2e project at all.
    const kutuphane = createMock();
    await seedReady(kutuphane, { workspacePath: MOCK_PATHS.cleanApi, completedScan: true });
    const dotnetOnly = await call(kutuphane, 'tests.discover', {});
    expect(dotnetOnly.supported_frameworks).toEqual(['dotnet']);
    expect(dotnetOnly.projects.some((p: { framework: string }) => p.framework === 'angular_e2e')).toBe(false);
  });

  it('tests.run angular_e2e runs the e2e plan (2 passed, 1 failed, 1 skipped) and filters by framework in history', async () => {
    const mock = await readyWithAi();
    const started = await call(mock, 'tests.run', { framework: 'angular_e2e' });
    expect(started.run).toMatchObject({ framework: 'angular_e2e', trigger: 'manual', status: 'running', totals_total: 4 });
    mock.advanceTestRunAll();
    const detail = await call(mock, 'tests.get', { run_id: started.run.id });
    expect(detail.run).toMatchObject({ status: 'completed', totals_passed: 2, totals_failed: 1, totals_skipped: 1 });
    const failed = detail.results[0];
    expect(failed.name).toBe('Giriş yapıp sipariş listesini açar');
    expect(failed.remaining_steps).toEqual([
      'Adım 2/4 kaldı: Siparişler menüsüne gider',
      'Adım 3/4: Liste yüklenir',
      'Adım 4/4: Satırlar görünür',
    ]);
    expect(failed.screenshot_path).toBe('runs/test-run/shots/e2e-siparis-listesi.png');
    expect(detail.results.map((r: { status: string }) => r.status)).toEqual(['failed', 'skipped', 'passed', 'passed']);

    const e2eHistory = await call(mock, 'tests.history', { framework: 'angular_e2e', limit: 10 });
    expect(e2eHistory.items.map((r: { id: string }) => r.id)).toEqual([started.run.id]);
    const unitHistory = await call(mock, 'tests.history', { framework: 'angular', limit: 10 });
    expect(unitHistory.items).toEqual([]);
  });

  it('runner_missing for e2e maps to PLAYWRIGHT_UNAVAILABLE and an unsupported project is refused honestly', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.setTestsScenario({ e2e: 'runner_missing' });
    const started = await call(mock, 'tests.run', { framework: 'angular_e2e' });
    mock.advanceTestRun();
    const detail = await call(mock, 'tests.get', { run_id: started.run.id });
    expect(detail.run).toMatchObject({ status: 'runner_missing', error_code: 'PLAYWRIGHT_UNAVAILABLE' });

    mock.setTestsScenario({ e2e: 'no_playwright' });
    const direct = await call(mock, 'tests.run', { framework: 'angular_e2e' });
    expect(direct.run).toMatchObject({ status: 'unsupported', error_code: 'NO_PLAYWRIGHT' });
  });

  it('tests.screenshot returns TEST_SCREENSHOT_NOT_FOUND for results without a screenshot and TEST_RESULT_NOT_FOUND for unknown ids', async () => {
    const mock = await readyWithAi();
    const run = await call(mock, 'tests.run', { framework: 'dotnet' });
    mock.advanceTestRunAll();
    const detail = await call(mock, 'tests.get', { run_id: run.run.id });
    const failedDotnet = detail.results.find((r: { status: string }) => r.status === 'failed');
    await expect(
      call(mock, 'tests.screenshot', { test_result_id: failedDotnet.id }),
    ).rejects.toMatchObject({ code: 'TEST_SCREENSHOT_NOT_FOUND' });
    await expect(
      call(mock, 'tests.screenshot', { test_result_id: 'missing-result' }),
    ).rejects.toMatchObject({ code: 'TEST_RESULT_NOT_FOUND' });
  });

  it('report mock includes the generated e2e files, the failed e2e test remaining steps and screenshot reference', async () => {
    const mock = await readyWithAi();
    await call(mock, 'tests.generate.prepare', { target: 'angular_e2e', selection: e2eSelection() });
    const decided = await call(mock, 'ai.decide', { ai_call_id: 'ai-call-1', decision: 'approve' });
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: decided.generated_test_id });
    const approved = await call(mock, 'approvals.decide', {
      approval_id: write.approval_id,
      decision: 'approve',
    });
    mock.advanceTestRunAll();
    const scans = await call(mock, 'scan.list', { limit: 5 });
    const sessionId = scans.items[0].session_id;
    const preview = await call(mock, 'reports.preview', { session_id: sessionId });
    const report = preview.content;
    const section = report.sections.find((s: { key: string }) => s.key === 'test_results');
    expect(section).toBeTruthy();
    const items = section.items as Array<{ title: string; fields: Array<{ label: string; value: string }> }>;
    const generated = items.find((item) => item.title.startsWith('Üretilen test dosyaları:'));
    expect(generated).toBeTruthy();
    const fieldMap = Object.fromEntries(generated!.fields.map((f) => [f.label, f.value]));
    expect(fieldMap['Hedef']).toBe('Angular e2e (Playwright)');
    expect(fieldMap['Başlangıç adresi']).toBe(BASE_URL);
    expect(fieldMap['Dosyalar']).toContain('e2e/giris-yapip-siparis-listesini-acar.spec.ts (yeni)');
    expect(fieldMap['Dosyalar']).toContain('playwright.config.ts (yeni)');
    expect(fieldMap['Sonuç']).toContain('kaldı 1');
    const runItem = items.find((item) => item.title.includes('Test çalıştırması: Angular e2e (Playwright)'));
    expect(runItem).toBeTruthy();
    const failedItem = items.find(
      (item) => item.title === 'Başarısız test: Sipariş formu doğrular',
    );
    expect(failedItem).toBeTruthy();
    const failedFields = Object.fromEntries(failedItem!.fields.map((f) => [f.label, f.value]));
    expect(failedFields['Kalan adımlar']).toContain('Adım 2/2 kaldı: zorunlu alanlar doğrulanır');
    expect(failedFields['Ekran görüntüsü']).toBe(
      `runs/${approved.test_run_id}/shots/siparis-formu-dogrular.png`,
    );
  });
});
