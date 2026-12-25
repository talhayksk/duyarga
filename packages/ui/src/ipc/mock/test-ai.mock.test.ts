/**
 * MockTransport round 8 (#14 .NET AI test generation, #16 failed-test AI fix):
 * prepare → E-13 deny/approve → generated proposal → prepareWrite → E-32
 * approve/cancel/reject/context+target changes → generated run; fix
 * prepareAi → guard variants → expectation confirmation → single-test rerun
 * outcomes → revert; report mock items.
 */
import { describe, expect, it } from 'vitest';
import { createMock, seedReady } from '../../test/renderApp';
import type { MockTransport } from './MockTransport';

const NEW_ENDPOINT_FILE = 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs';
const NEW_MODULE_FILE = 'tests/Siparis.Api.Tests/Generated/ModuleTests.cs';
const CSPROJ_FILE = 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj';
const TEST_FILE = 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs';
const SERVICE_FILE = 'src/Siparis.Api/Services/OrderImportStatusMapper.cs';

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

async function prepareGeneration(
  mock: MockTransport,
  selection: Record<string, unknown> = {
    endpoints: [{ method: 'POST', path: '/api/siparisler' }],
    test_env_url: 'http://localhost:5000',
  },
) {
  return call(mock, 'tests.generate.prepare', { target: 'dotnet', selection });
}

async function approveToGenerated(mock: MockTransport): Promise<string> {
  const prepared = await prepareGeneration(mock);
  const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
  return decided.generated_test_id as string;
}

async function seedFailedDotnetResult(mock: MockTransport): Promise<{ resultId: string; runId: string }> {
  const started = await call(mock, 'tests.run', { framework: 'dotnet' });
  mock.advanceTestRunAll();
  const detail = await call(mock, 'tests.get', { run_id: started.run.id });
  const failed = detail.results.find((r: { status: string }) => r.status === 'failed');
  return { resultId: failed.id, runId: started.run.id };
}

async function prepareFix(mock: MockTransport, resultId: string) {
  return call(mock, 'tests.fix.prepareAi', { test_result_id: resultId });
}

describe('#14 tests.generate.* — validation and context consent', () => {
  it('requires an AI connection and valid selection/environment URL', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'dotnet',
        selection: { endpoints: [{ method: 'GET', path: '/api/x' }], test_env_url: 'http://localhost:5000' },
      }),
    ).rejects.toMatchObject({ code: 'AI_KEY_MISSING' });

    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    await expect(
      call(mock, 'tests.generate.prepare', { target: 'dotnet', selection: {} }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection' } });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'dotnet',
        selection: { endpoints: [{ method: 'POST', path: 'api/siparisler' }], test_env_url: 'http://localhost:5000' },
      }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.endpoints' } });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'dotnet',
        selection: { endpoints: [{ method: 'POST', path: '/api/siparisler' }] },
      }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.test_env_url' } });
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'dotnet',
        selection: { endpoints: [{ method: 'POST', path: '/api/siparisler' }], test_env_url: 'ftp://host' },
      }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.test_env_url' } });
    // #17: angular_e2e is supported now and validates its own selection (base_url + flows).
    await expect(
      call(mock, 'tests.generate.prepare', {
        target: 'angular_e2e',
        selection: { modules: [{ name: 'SiparisService' }] },
      }),
    ).rejects.toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'selection.base_url' } });
    expect(mock.getState().aiCalls).toHaveLength(0);
  });

  it('returns the real E-13 result shape (flat items/not_sent, no generated row yet)', async () => {
    const mock = await readyWithAi();
    const prepared = await prepareGeneration(mock);
    expect(prepared.ai_call_id).toBe('ai-call-1');
    expect(prepared.connection_kind).toBe('byok');
    expect(prepared.provider).toBe('openai');
    expect(prepared.provider_label).toBe('OpenAI');
    expect(prepared.status).toBe('awaiting_approval');
    expect(prepared.manifest).toBeUndefined();
    expect(prepared.items.map((item: { key: string }) => item.key)).toEqual([
      'selection',
      'test_env',
      'project',
    ]);
    expect(prepared.items[1].label).toBe('Test ortamı adresi: http://localhost:5000');
    expect(prepared.not_sent).toContain('seçilmeyen dosyalar');
    expect(mock.getState().generatedTests).toHaveLength(0);
    expect(mock.getState().aiCalls[0]!.status).toBe('awaiting_approval');
  });

  it('deny sends nothing and writes nothing', async () => {
    const mock = await readyWithAi();
    const prepared = await prepareGeneration(mock);
    const denied = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'deny' });
    expect(denied.status).toBe('denied');
    expect(mock.getState().generatedTests).toHaveLength(0);
    expect(mock.getState().approvals).toHaveLength(0);
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
  });

  it('approve produces a proposed generated row with new + modified files and real fields', async () => {
    const mock = await readyWithAi();
    const prepared = await prepareGeneration(mock);
    const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
    expect(decided).toMatchObject({ status: 'succeeded', decision: 'approve', generated_test_id: 'generated-test-1' });
    expect(mock.getState().aiCalls[0]!.status).toBe('succeeded');

    const generated = await call(mock, 'tests.generate.get', { generated_test_id: 'generated-test-1' });
    expect(generated).toMatchObject({
      id: 'generated-test-1',
      target: 'dotnet',
      state: 'proposed',
      approval_id: null,
      snapshot_id: null,
      ai_call_id: 'ai-call-1',
      run_id: null,
      test_expectation_changed: false,
    });
    expect(generated.files.map((f: { path: string }) => f.path)).toEqual([NEW_ENDPOINT_FILE, CSPROJ_FILE]);
    expect(generated.files[0]).toMatchObject({
      is_new: true,
      change_type: 'add',
      expectation_changed: false,
    });
    expect(generated.files[0].content).toContain('BaseAddress = new Uri("http://localhost:5000")');
    expect(generated.files[0].diff.startsWith('+')).toBe(true);
    expect(generated.files[1]).toMatchObject({ is_new: false, change_type: 'modify' });
    expect(generated.files[1].diff).toContain('+  <ItemGroup>');
    expect(generated.selection).toEqual({
      endpoints: [{ method: 'POST', path: '/api/siparisler' }],
      test_env_url: 'http://localhost:5000',
    });
    // Nothing written before the E-32 approval.
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    await expect(
      call(mock, 'tests.generate.get', { generated_test_id: 'missing' }),
    ).rejects.toMatchObject({ code: 'GENERATED_TEST_NOT_FOUND' });
  });

  it('prepareWrite returns a pending test_write approval with the real payload (idempotent)', async () => {
    const mock = await readyWithAi();
    await approveToGenerated(mock);
    const first = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    expect(first.approval_id).toBe('approval-1');
    expect(typeof first.payload_hash).toBe('string');
    expect(first.payload).toMatchObject({
      kind: 'test_write',
      generated_test_id: 'generated-test-1',
      target: 'dotnet',
      test_env_url: 'http://localhost:5000',
      test_project: CSPROJ_FILE,
      run_after_approval: true,
      test_expectation_changed: false,
      expectation_change_files: [],
      requires_confirmations: [],
    });
    expect(first.payload.files).toHaveLength(2);
    const second = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    expect(second.approval_id).toBe('approval-1');
    expect(mock.getState().approvals).toHaveLength(1);
  });
});

describe('#14 E-32 approvals — write, run, cancel, reject, context changes', () => {
  it('approve writes the files, starts the generated run, and marks results is_generated', async () => {
    const mock = await readyWithAi();
    await approveToGenerated(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    const decided = await call(mock, 'approvals.decide', {
      approval_id: write.approval_id,
      decision: 'approve',
    });
    expect(decided.generated_test_id).toBe('generated-test-1');
    expect(decided.test_run_id).toBe('test-run-1');
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toContain('class ApiEndpointTests');
    expect(mock.getMockFile(CSPROJ_FILE)).toContain('Generated\\ApiEndpointTests.cs');
    const generated = await call(mock, 'tests.generate.get', { generated_test_id: 'generated-test-1' });
    expect(generated.state).toBe('approved_written');
    expect(generated.approval_id).toBe(write.approval_id);
    expect(generated.run_id).toBe('test-run-1');
    expect(generated.snapshot_id).toBe('snapshot-1');
    expect(generated.written_at).not.toBeNull();

    const running = await call(mock, 'tests.get', { run_id: 'test-run-1' });
    expect(running.run).toMatchObject({ status: 'running', trigger: 'generated_tests', totals_total: 1 });
    mock.advanceTestRunAll();
    const done = await call(mock, 'tests.get', { run_id: 'test-run-1' });
    expect(done.run).toMatchObject({ status: 'completed', totals_passed: 1, totals_failed: 0, totals_skipped: 0 });
    expect(done.results).toHaveLength(1);
    expect(done.results[0]).toMatchObject({
      status: 'passed',
      is_generated: true,
      name: 'POST /api/siparisler döner',
    });
    // A generated module file is also written when modules are selected.
    expect(mock.getMockFile(NEW_MODULE_FILE)).toBeNull();
  });

  it('cancel (Vazgeç) rejects the approval and writes nothing; reject records generated_test_id', async () => {
    const mock = await readyWithAi();
    await approveToGenerated(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    const cancelled = await call(mock, 'approvals.cancel', { approval_id: write.approval_id });
    expect(cancelled.approval.status).toBe('cancelled');
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
    const generated = await call(mock, 'tests.generate.get', { generated_test_id: 'generated-test-1' });
    expect(generated.state).toBe('rejected');

    await approveToGenerated(mock);
    const write2 = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-2' });
    const rejected = await call(mock, 'approvals.decide', {
      approval_id: write2.approval_id,
      decision: 'reject',
    });
    expect(rejected.approval.status).toBe('rejected');
    expect(rejected.generated_test_id).toBe('generated-test-2');
    const generated2 = await call(mock, 'tests.generate.get', { generated_test_id: 'generated-test-2' });
    expect(generated2.state).toBe('rejected');
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
  });

  it('TARGET_FILE_CHANGED invalidates the approval, marks the proposal failed and writes nothing', async () => {
    const mock = await readyWithAi();
    await approveToGenerated(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    mock.queueTestWriteTargetChanged(CSPROJ_FILE);
    await expect(
      call(mock, 'approvals.decide', { approval_id: write.approval_id, decision: 'approve' }),
    ).rejects.toMatchObject({
      code: 'TARGET_FILE_CHANGED',
      details: { generated_test_id: 'generated-test-1', files: [CSPROJ_FILE] },
    });
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
    const generated = await call(mock, 'tests.generate.get', { generated_test_id: 'generated-test-1' });
    expect(generated.state).toBe('failed');
  });

  it('APPROVAL_CONTEXT_CHANGED keeps the proposal and a new prepareWrite returns a new approval', async () => {
    const mock = await readyWithAi();
    await approveToGenerated(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    mock.queueTestWriteContextChange(NEW_ENDPOINT_FILE);
    await expect(
      call(mock, 'approvals.decide', { approval_id: write.approval_id, decision: 'approve' }),
    ).rejects.toMatchObject({
      code: 'APPROVAL_CONTEXT_CHANGED',
      details: { generated_test_id: 'generated-test-1', files: [NEW_ENDPOINT_FILE] },
    });
    const generated = await call(mock, 'tests.generate.get', { generated_test_id: 'generated-test-1' });
    expect(generated.state).toBe('proposed');
    const write2 = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: 'generated-test-1' });
    expect(write2.approval_id).toBe('approval-2');
    const decided = await call(mock, 'approvals.decide', {
      approval_id: write2.approval_id,
      decision: 'approve',
    });
    expect(decided.test_run_id).toBe('test-run-1');
  });

  it('generated bad response fails the call with TEST_GENERATION_BAD_RESPONSE and creates no row', async () => {
    const mock = await readyWithAi();
    const prepared = await prepareGeneration(mock);
    mock.queueGenerationFailure('TEST_GENERATION_BAD_RESPONSE');
    await expect(
      call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' }),
    ).rejects.toMatchObject({ code: 'TEST_GENERATION_BAD_RESPONSE' });
    expect(mock.getState().aiCalls[0]!.status).toBe('failed');
    expect(mock.getState().generatedTests).toHaveLength(0);
  });

  it('supports module-only generation (module test file + csproj modify)', async () => {
    const mock = await readyWithAi();
    const prepared = await prepareGeneration(mock, { modules: [{ name: 'Siparis.Application/SiparisService' }] });
    const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
    const write = await call(mock, 'tests.generate.prepareWrite', {
      generated_test_id: decided.generated_test_id,
    });
    expect(write.payload.test_env_url).toBeNull();
    expect(write.payload.files.map((f: { path: string }) => f.path)).toEqual([NEW_MODULE_FILE, CSPROJ_FILE]);
    const approved = await call(mock, 'approvals.decide', { approval_id: write.approval_id, decision: 'approve' });
    mock.advanceTestRunAll();
    const run = await call(mock, 'tests.get', { run_id: approved.test_run_id });
    expect(run.results[0]).toMatchObject({ status: 'passed', is_generated: true });
    expect(run.results[0].name).toContain('SiparisService');
  });
});

describe('#16 tests.fix.* — failed-test explanation and fix', () => {
  it('prepareAi validates the result and returns the real E-13 shape', async () => {
    const mock = await readyWithAi();
    const { resultId } = await seedFailedDotnetResult(mock);
    const passed = await call(mock, 'tests.get', { run_id: 'test-run-1' });
    const passedId = passed.results.find((r: { status: string }) => r.status === 'passed').id;

    await expect(prepareFix(mock, 'missing')).rejects.toMatchObject({ code: 'TEST_RESULT_NOT_FOUND' });
    await expect(prepareFix(mock, passedId)).rejects.toMatchObject({
      code: 'FIX_NOT_APPLICABLE',
      details: { test_result_id: passedId, reason: 'test_not_failed' },
    });

    // Angular failed test is not supported by the .NET test fix this round.
    mock.setTestsScenario({ angular: 'ok' });
    const angular = await call(mock, 'tests.run', { framework: 'angular' });
    mock.advanceTestRunAll();
    const angularDetail = await call(mock, 'tests.get', { run_id: angular.run.id });
    const angularFailed = angularDetail.results.find((r: { status: string }) => r.status === 'failed');
    await expect(prepareFix(mock, angularFailed.id)).rejects.toMatchObject({
      code: 'FIX_NOT_APPLICABLE',
      details: { reason: 'framework_not_supported' },
    });

    const prepared = await prepareFix(mock, resultId);
    expect(prepared).toMatchObject({
      test_result_id: resultId,
      connection_kind: 'byok',
      provider_label: 'OpenAI',
      status: 'awaiting_approval',
    });
    expect(prepared.manifest).toBeUndefined();
    expect(prepared.items.map((item: { key: string }) => item.key)).toEqual(['test_result', 'test_source']);
    expect(prepared.items[0].label).toBe('Başarısız test: Import_Json_Dosyasi_Siparis_Uretir');
    expect(prepared.items[0].preview).toContain('Hata: Assert.Equal() Failure: Values differ');
    expect(prepared.items[1].label).toContain('Test dosyası: tests/Siparis.Api.Tests/OrderImportServiceTests.cs');
    expect(prepared.not_sent).toContain('diğer test sonuçları');

    // Deny creates no fix row.
    const denied = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'deny' });
    expect(denied.status).toBe('denied');
    expect(mock.getState().fixes.filter((f) => f.origin === 'ai_test_fix')).toHaveLength(0);
  });

  it('approve creates a proposed ai_test_fix row with root cause and production-file diff', async () => {
    const mock = await readyWithAi();
    const { resultId } = await seedFailedDotnetResult(mock);
    const prepared = await prepareFix(mock, resultId);
    const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
    expect(decided).toMatchObject({
      status: 'succeeded',
      decision: 'approve',
      fix_id: 'test-fix-1',
      guard_result: 'ok',
    });
    const fix = await call(mock, 'fix.get', { fix_id: 'test-fix-1' });
    expect(fix).toMatchObject({
      fix_id: 'test-fix-1',
      origin: 'ai_test_fix',
      state: 'proposed',
      finding_id: null,
      test_result_id: resultId,
      guard_result: 'ok',
      touches_tests: false,
      test_expectation_changed: false,
      rerun_run_id: null,
      rerun_outcome: null,
    });
    expect(fix.root_cause).toContain('500 döndürüyor');
    expect(fix.files[0].path).toBe(SERVICE_FILE);
    expect(fix.files[0].is_test_file).toBe(false);
    expect(fix.files[0].diff).toContain('+    return StatusCode(201);');
    // Nothing is written before approval.
    expect(mock.getMockFile(SERVICE_FILE)).not.toContain('StatusCode(201)');
  });

  it('guard blocked: ai.decide rejects FIX_GUARD_BLOCKED with fix_id, the fix row exists and cannot be applied', async () => {
    const mock = await readyWithAi();
    const { resultId } = await seedFailedDotnetResult(mock);
    mock.setNextTestFixGuard('blocked');
    const prepared = await prepareFix(mock, resultId);
    await expect(
      call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' }),
    ).rejects.toMatchObject({
      code: 'FIX_GUARD_BLOCKED',
      details: { fix_id: 'test-fix-1', guard_result: 'blocked_test_removal_or_skip' },
    });
    const fix = await call(mock, 'fix.get', { fix_id: 'test-fix-1' });
    expect(fix.state).toBe('proposed');
    expect(fix.guard_result).toBe('blocked_test_removal_or_skip');
    expect(fix.files[0].diff).toContain('+    [Fact(Skip = "geçici olarak atlandı")]');
    await expect(
      call(mock, 'fix.prepareApply', { fix_id: 'test-fix-1' }),
    ).rejects.toMatchObject({ code: 'FIX_GUARD_BLOCKED', details: { guard_result: 'blocked_test_removal_or_skip' } });
    const rejected = await call(mock, 'fix.reject', { fix_id: 'test-fix-1' });
    expect(rejected.state).toBe('rejected');
    expect(mock.getState().testRuns).toHaveLength(1);
  });

  it('expectation change requires confirmation and applies only with test_expectation_change=true', async () => {
    const mock = await readyWithAi();
    const { resultId } = await seedFailedDotnetResult(mock);
    mock.setNextTestFixGuard('expectation');
    const prepared = await prepareFix(mock, resultId);
    const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
    expect(decided.guard_result).toBe('expectation_requires_confirm');
    const fix = await call(mock, 'fix.get', { fix_id: decided.fix_id });
    expect(fix.test_expectation_changed).toBe(true);
    expect(fix.files[0].is_test_file).toBe(true);
    expect(fix.files[0].diff).toContain('-        Assert.Equal(201, response.StatusCode);');
    expect(fix.files[0].diff).toContain('+        Assert.Equal(400, response.StatusCode);');

    const approval = await call(mock, 'fix.prepareApply', { fix_id: decided.fix_id });
    await expect(
      call(mock, 'approvals.decide', { approval_id: approval.approval_id, decision: 'approve' }),
    ).rejects.toMatchObject({
      code: 'APPROVAL_CONFIRMATION_REQUIRED',
      details: { missing: ['test_expectation_change'] },
    });
    expect(mock.getMockFile(TEST_FILE)).toBeNull();

    const approval2 = await call(mock, 'fix.prepareApply', {
      fix_id: decided.fix_id,
      confirmations: { test_expectation_change: true },
    });
    const approved = await call(mock, 'approvals.decide', {
      approval_id: approval2.approval_id,
      decision: 'approve',
      confirmations: { test_expectation_change: true },
    });
    expect(approved.test_run_id).toBe('test-run-2');
    expect(approved.approval.status).toBe('executed');
    expect(approved.approval.result).toMatchObject({
      fix_id: decided.fix_id,
      rerun_run_id: 'test-run-2',
      rerun_outcome: null,
      rescan_outcome: null,
      test_expectation_changed: true,
    });
    expect(mock.getMockFile(TEST_FILE)).toContain('Assert.Equal(400, response.StatusCode);');

    const rerunRun = await call(mock, 'tests.get', { run_id: 'test-run-2' });
    expect(rerunRun.run).toMatchObject({ status: 'running', trigger: 'fix_rerun', totals_total: 1 });
    expect(rerunRun.run.filter).toBe(
      'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir',
    );
    mock.advanceTestRunAll();
    const after = await call(mock, 'fix.get', { fix_id: decided.fix_id });
    expect(after).toMatchObject({
      state: 'applied',
      rerun_run_id: 'test-run-2',
      rerun_outcome: 'passed',
      rescan_outcome: 'verified',
      rerun_note: null,
      test_expectation_changed: true,
    });
    const rerunDone = await call(mock, 'tests.get', { run_id: 'test-run-2' });
    expect(rerunDone.results[0]).toMatchObject({ status: 'passed' });
    expect(rerunDone.results[0].is_generated).toBeUndefined();

    // Revert restores byte-identical content and keeps the expectation record.
    const reverted = await call(mock, 'fix.revert', { fix_id: decided.fix_id });
    expect(reverted.state).toBe('reverted');
    expect(mock.getMockFile(TEST_FILE)).toContain('Assert.Equal(201, response.StatusCode);');
    expect(mock.getMockFile(TEST_FILE)).not.toContain('Assert.Equal(400, response.StatusCode);');
    // Reverting twice is rejected with FIX_INVALID_STATE.
    await expect(call(mock, 'fix.revert', { fix_id: decided.fix_id })).rejects.toMatchObject({
      code: 'FIX_INVALID_STATE',
    });
  });

  it('reruns still_open / skipped honestly and unverified never counts as verified', async () => {
    const mock = await readyWithAi();
    const { resultId } = await seedFailedDotnetResult(mock);

    // still_open
    mock.queueTestFixRerunOutcome('still_open');
    const p1 = await prepareFix(mock, resultId);
    const d1 = await call(mock, 'ai.decide', { ai_call_id: p1.ai_call_id, decision: 'approve' });
    const a1 = await call(mock, 'fix.prepareApply', { fix_id: d1.fix_id });
    await call(mock, 'approvals.decide', { approval_id: a1.approval_id, decision: 'approve' });
    mock.advanceTestRunAll();
    const f1 = await call(mock, 'fix.get', { fix_id: d1.fix_id });
    expect(f1).toMatchObject({
      rerun_outcome: 'failed',
      rescan_outcome: 'still_open',
      rerun_note: 'Test hâlâ başarısız.',
    });
    const r1 = await call(mock, 'tests.get', { run_id: f1.rerun_run_id });
    expect(r1.results[0]).toMatchObject({ status: 'failed', name: 'Import_Json_Dosyasi_Siparis_Uretir' });

    // skipped
    mock.queueTestFixRerunOutcome('skipped');
    const p2 = await prepareFix(mock, resultId);
    const d2 = await call(mock, 'ai.decide', { ai_call_id: p2.ai_call_id, decision: 'approve' });
    const a2 = await call(mock, 'fix.prepareApply', { fix_id: d2.fix_id });
    await call(mock, 'approvals.decide', { approval_id: a2.approval_id, decision: 'approve' });
    mock.advanceTestRunAll();
    const f2 = await call(mock, 'fix.get', { fix_id: d2.fix_id });
    expect(f2).toMatchObject({
      rerun_outcome: 'skipped',
      rescan_outcome: 'still_open',
      rerun_note: 'Test atlandı; geçti sayılmaz ve doğrulanmış sayılmaz.',
    });
    expect(f2.rescan_outcome).not.toBe('verified');

    // unverified (run cannot complete)
    mock.queueTestFixRerunOutcome('unverified');
    const p3 = await prepareFix(mock, resultId);
    const d3 = await call(mock, 'ai.decide', { ai_call_id: p3.ai_call_id, decision: 'approve' });
    const a3 = await call(mock, 'fix.prepareApply', { fix_id: d3.fix_id });
    const decided3 = await call(mock, 'approvals.decide', {
      approval_id: a3.approval_id,
      decision: 'approve',
    });
    expect(decided3.test_run_id).toBeTruthy();
    const f3 = await call(mock, 'fix.get', { fix_id: d3.fix_id });
    expect(f3).toMatchObject({ rerun_outcome: null, rescan_outcome: 'unverified' });
    expect(f3.rerun_note).toContain('Yeniden çalıştırma tamamlanamadı');
  });

  it('report mock lists generated files, test fix result, expectation change and revert items', async () => {
    const mock = await readyWithAi();
    const sessionId = mock.seedCompletedScan({}).session_id;
    // Generation + write + run.
    const generatedId = await approveToGenerated(mock);
    const write = await call(mock, 'tests.generate.prepareWrite', { generated_test_id: generatedId });
    const approvedWrite = await call(mock, 'approvals.decide', {
      approval_id: write.approval_id,
      decision: 'approve',
    });
    mock.advanceTestRunAll();
    // Expectation-changing test fix (verified) then revert.
    const started = await call(mock, 'tests.run', { framework: 'dotnet' });
    mock.advanceTestRunAll();
    const detail = await call(mock, 'tests.get', { run_id: started.run.id });
    const failedId = detail.results.find((r: { status: string }) => r.status === 'failed').id;
    mock.setNextTestFixGuard('expectation');
    mock.queueTestFixRerunOutcome('verified');
    const prep = await prepareFix(mock, failedId);
    const fixDecided = await call(mock, 'ai.decide', { ai_call_id: prep.ai_call_id, decision: 'approve' });
    const apply = await call(mock, 'fix.prepareApply', { fix_id: fixDecided.fix_id });
    await call(mock, 'approvals.decide', {
      approval_id: apply.approval_id,
      decision: 'approve',
      confirmations: { test_expectation_change: true },
    });
    mock.advanceTestRunAll();

    const preview = await call(mock, 'reports.preview', { session_id: sessionId });
    const content = preview.content;
    const section = content.sections.find((s: { key: string }) => s.key === 'test_results');
    expect(section).toBeTruthy();
    const texts = JSON.stringify(section.items);
    expect(texts).toContain(`Üretilen test dosyaları: ${generatedId}`);
    expect(texts).toContain(NEW_ENDPOINT_FILE);
    expect(texts).toContain(approvedWrite.test_run_id);
    expect(texts).toContain('Test düzeltmesi test-fix-1 — düzeltildi ve doğrulandı');
    expect(texts).toContain('Kök neden');
    expect(texts).toContain('Test beklentisi değişikliği: tests/Siparis.Api.Tests/OrderImportServiceTests.cs');
    expect(texts).toContain('kullanıcı onayıyla uygulandı');
    expect(texts).toContain('Yeniden çalıştırma sonucu');
    expect(texts).toContain('geçti');
    expect(content.summary.included_sections).toContain('test_results');

    await call(mock, 'fix.revert', { fix_id: fixDecided.fix_id });
    const revertedPreview = await call(mock, 'reports.preview', { session_id: sessionId });
    const revertedSection = revertedPreview.content.sections.find(
      (s: { key: string }) => s.key === 'test_results',
    );
    const revertedText = JSON.stringify(revertedSection.items);
    expect(revertedText).toContain('Geri alma — test-fix-1');
    expect(revertedText).toContain('kullanıcı onayıyla uygulandı (geri alındı)');
    expect(revertedText).toContain('Dosyalar önceki haline döndürüldü; test beklentisi değişikliği kaydı korunur.');
  });
});
