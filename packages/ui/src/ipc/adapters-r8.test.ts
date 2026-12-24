/**
 * Round 8 adapters (#14/#16): generated test prepare/get/prepareWrite
 * payloads, failed-test fix detail, approvals decisions and new error codes.
 */
import { describe, expect, it } from 'vitest';
import {
  errorMessage,
  readGeneratedTestIdFromDecision,
  readTestRunIdFromDecision,
  testFixErrorMessage,
  testGenerationErrorMessage,
  toAiCallView,
  toAiUpdatedEvent,
  toApprovalDecisionView,
  toFixProposalView,
  toGeneratedTestView,
  toTestResultView,
  toTestWriteApprovalView,
  toTestWriteFileView,
} from './adapters';

const SHA = 'a'.repeat(64);

describe('round 8 error mapping (#14/#16)', () => {
  it('maps the new canonical codes to fixed Turkish copy', () => {
    expect(errorMessage({ code: 'GENERATED_TEST_NOT_FOUND' })).toBe('Üretilen test kaydı bulunamadı.');
    expect(errorMessage({ code: 'TARGET_FILE_CHANGED' })).toBe(
      'Dosya onaydan önce değişti; yeni dosyalar için yeniden öneri isteyin.',
    );
    expect(errorMessage({ code: 'TEST_GENERATION_BAD_RESPONSE' })).toContain(
      'çalıştırılabilir test dosyası içermiyor',
    );
    expect(errorMessage({ code: 'TEST_RESULT_NOT_FOUND' })).toBe('Test sonucu bulunamadı.');
  });

  it('gives context-aware copy for generation guard blocks and selection errors', () => {
    expect(testGenerationErrorMessage({ code: 'FIX_GUARD_BLOCKED' })).toBe(
      'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.',
    );
    expect(
      testGenerationErrorMessage({
        code: 'INVALID_PARAMS',
        details: { field: 'selection.test_env_url', reason: 'required_with_endpoints' },
      }),
    ).toContain('Seçim geçersiz veya eksik');
    expect(testGenerationErrorMessage({ code: 'AI_KEY_MISSING' })).toContain('AI anahtarı');
    expect(testGenerationErrorMessage({ code: 'OFFLINE' })).toContain('Çevrimdışısınız');
  });

  it('gives test-specific copy for FIX_NOT_APPLICABLE on test results', () => {
    expect(
      testFixErrorMessage({
        code: 'FIX_NOT_APPLICABLE',
        details: { test_result_id: 'r1', reason: 'test_not_failed' },
      }),
    ).toBe(
      'Bu test için AI düzeltmesi uygulanamaz (test başarısız değil veya desteklenen .NET testi değil). Durum değişmedi.',
    );
    // Finding-level FIX_NOT_APPLICABLE keeps the finding copy.
    expect(testFixErrorMessage({ code: 'FIX_NOT_APPLICABLE', details: { finding_id: 'f1' } })).toContain(
      'Bu bulgu için AI düzeltmesi uygulanamaz',
    );
    expect(testFixErrorMessage({ code: 'FIX_BAD_RESPONSE' })).toContain('uygulanabilir bir düzeltme içermiyor');
  });
});

describe('round 8 AI context views (#14/#16)', () => {
  it('reads a flat TestGeneratePrepareResult manifest into the E-13 call view', () => {
    const call = toAiCallView({
      ai_call_id: 'ai-call-1',
      provider: 'openai',
      connection_kind: 'byok',
      provider_label: 'OpenAI',
      display_name: 'OpenAI',
      model: 'gpt-4o-mini',
      context_hash: 'h',
      context_bytes: 900,
      status: 'awaiting_approval',
      items: [
        {
          key: 'endpoints',
          label: 'Seçilen API uç noktaları',
          kind: 'selection',
          bytes: 52,
          sha256: SHA,
          preview: '[{"method":"POST","path":"/api/siparisler"}]',
          truncated: false,
        },
        {
          key: 'test_env_url',
          label: 'Test ortamı adresi',
          kind: 'selection',
          bytes: 21,
          sha256: SHA,
          preview: 'http://localhost:5000',
          truncated: false,
        },
      ],
      not_sent: ['projenin geri kalanı', 'seçilmeyen dosyalar'],
    })!;
    expect(call.aiCallId).toBe('ai-call-1');
    expect(call.connectionKind).toBe('byok');
    expect(call.providerLabel).toBe('OpenAI');
    expect(call.items).toHaveLength(2);
    expect(call.items[0]!.sizeLabel).toBe('52 B');
    expect(call.items[1]!.preview).toBe('http://localhost:5000');
    expect(call.notSent).toEqual(['projenin geri kalanı', 'seçilmeyen dosyalar']);
  });

  it('reads a CLI/local connection for test generation and test fix calls', () => {
    const gen = toAiCallView({
      ai_call_id: 'ai-call-2',
      provider: null,
      connection_kind: 'cli',
      provider_label: 'CLI: opencode (kendi oturumu — opencode\'un yapılandırdığı sağlayıcı)',
      display_name: 'CLI: opencode (kendi oturumu — opencode\'un yapılandırdığı sağlayıcı)',
      model: 'cli-default',
      status: 'awaiting_approval',
      items: [],
      not_sent: [],
    })!;
    expect(gen.connectionKind).toBe('cli');
    expect(gen.provider).toBe('');
    expect(gen.providerLabel).toContain('opencode');

    const fix = toAiCallView({
      ai_call_id: 'ai-call-3',
      test_result_id: 'result-1',
      provider: null,
      connection_kind: 'local',
      provider_label: 'Yerel model — Ollama (veri cihazdan çıkmaz)',
      display_name: 'Yerel model — Ollama (veri cihazdan çıkmaz)',
      model: 'llama3.2',
      status: 'awaiting_approval',
      items: [
        {
          key: 'test_result',
          label: 'Başarısız test bilgisi',
          kind: 'test_result',
          bytes: 120,
          sha256: SHA,
          preview: '{"test_name":"Import"}',
          truncated: false,
        },
      ],
      not_sent: ['projenin geri kalanı'],
    })!;
    expect(fix.aiCallId).toBe('ai-call-3');
    expect(fix.connectionKind).toBe('local');
    expect(fix.items[0]!.label).toBe('Başarısız test bilgisi');
  });
});

describe('round 8 generated test files (#14)', () => {
  it('renders a new file from content/diff with added markers and spoken words', () => {
    const file = toTestWriteFileView({
      path: 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs',
      is_new: true,
      change_type: 'add',
      content_sha256: SHA,
      content: 'using Xunit;\npublic class ApiEndpointTests {}',
      diff: '+using Xunit;\n+public class ApiEndpointTests {}',
      expectation_changed: false,
    })!;
    expect(file.isNew).toBe(true);
    expect(file.changeType).toBe('add');
    expect(file.path).toBe('tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs');
    expect(file.fileName).toBe('ApiEndpointTests.cs');
    expect(file.added).toBe(2);
    expect(file.removed).toBe(0);
    expect(file.lines.map((line) => line.kind)).toEqual(['add', 'add']);
    expect(file.lines[0]!.marker).toBe('+');
    expect(file.lines[0]!.spokenKind).toBe('Eklendi');
    expect(file.expectationChanged).toBe(false);
  });

  it('renders a modified file from a unified diff and builds added lines when diff is absent', () => {
    const modify = toTestWriteFileView({
      path: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
      is_new: false,
      change_type: 'modify',
      content_sha256: SHA,
      diff: ' public class Tests\n-    Assert.Equal(201, x);\n+    Assert.Equal(400, x);',
      expectation_changed: true,
    })!;
    expect(modify.isNew).toBe(false);
    expect(modify.changeType).toBe('modify');
    expect(modify.lines.map((line) => line.kind)).toEqual(['context', 'del', 'add']);
    expect(modify.lines[1]!.spokenKind).toBe('Çıkarıldı');
    expect(modify.lines[2]!.spokenKind).toBe('Eklendi');
    expect(modify.expectationChanged).toBe(true);

    const noDiff = toTestWriteFileView({
      path: 'tests/X/New.cs',
      is_new: true,
      change_type: 'add',
      content_sha256: SHA,
      content: 'line1\nline2',
      diff: '',
      expectation_changed: false,
    })!;
    expect(noDiff.lines.map((line) => line.kind)).toEqual(['add', 'add']);
    expect(noDiff.added).toBe(2);
  });

  it('reads tests.generate.get / prepareWrite payloads', () => {
    const generated = toGeneratedTestView({
      id: 'generated-test-1',
      session_id: 'session-1',
      target: 'dotnet',
      selection: {
        endpoints: [{ method: 'POST', path: '/api/siparisler', description: 'Sipariş' }],
        test_env_url: 'http://localhost:5000',
      },
      files: [
        {
          path: 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs',
          is_new: true,
          change_type: 'add',
          content_sha256: SHA,
          diff: '+using Xunit;',
          content: 'using Xunit;',
          expectation_changed: false,
        },
      ],
      state: 'proposed',
      approval_id: null,
      snapshot_id: null,
      ai_call_id: 'ai-call-1',
      run_id: null,
      test_expectation_changed: false,
      expectation_change_files: [],
      created_at: '2026-12-24T09:00:00Z',
      written_at: null,
    })!;
    expect(generated.id).toBe('generated-test-1');
    expect(generated.state).toBe('proposed');
    expect(generated.selection.endpoints?.[0]).toEqual({
      method: 'POST',
      path: '/api/siparisler',
      description: 'Sipariş',
    });
    expect(generated.selection.test_env_url).toBe('http://localhost:5000');
    expect(generated.files[0]!.isNew).toBe(true);
    expect(generated.aiCallId).toBe('ai-call-1');

    const approval = toTestWriteApprovalView({
      approval_id: 'approval-7',
      payload_hash: 'hash',
      payload: {
        kind: 'test_write',
        generated_test_id: 'generated-test-1',
        target: 'dotnet',
        session_id: 'session-1',
        test_env_url: 'http://localhost:5000',
        test_project: 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj',
        files: [
          {
            path: 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs',
            change_type: 'add',
            is_new: true,
            content_sha256: SHA,
            content: 'using Xunit;',
            diff: '+using Xunit;',
          },
        ],
        run_after_approval: true,
        test_expectation_changed: false,
        expectation_change_files: [],
        requires_confirmations: [],
        statements: ['1 yeni dosya yazılacak; 0 mevcut dosya değiştirilecek.'],
        reversibility: 'Geri alınabilir.',
      },
    })!;
    expect(approval.approvalId).toBe('approval-7');
    expect(approval.payload?.testProject).toBe('tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj');
    expect(approval.payload?.testEnvUrl).toBe('http://localhost:5000');
    expect(approval.payload?.files).toHaveLength(1);
    expect(approval.payload?.runAfterApproval).toBe(true);
    expect(approval.payload?.testExpectationChanged).toBe(false);

    const expectationApproval = toTestWriteApprovalView({
      approval_id: 'approval-8',
      payload_hash: 'hash',
      payload: {
        kind: 'test_write',
        generated_test_id: 'generated-test-2',
        target: 'dotnet',
        session_id: 'session-1',
        test_env_url: null,
        test_project: 'tests/X/X.csproj',
        files: [
          {
            path: 'tests/X/OrderTests.cs',
            change_type: 'modify',
            is_new: false,
            content_sha256: SHA,
            content: '...',
            diff: '-Assert.Equal(201, x);\n+Assert.Equal(400, x);',
          },
        ],
        run_after_approval: true,
        test_expectation_changed: true,
        expectation_change_files: ['tests/X/OrderTests.cs'],
        requires_confirmations: ['test_expectation_change'],
        statements: [],
        reversibility: '',
      },
    })!;
    expect(expectationApproval.payload?.testExpectationChanged).toBe(true);
    expect(expectationApproval.payload?.requiresConfirmations).toEqual(['test_expectation_change']);
    expect(expectationApproval.payload?.expectationChangeFiles).toEqual(['tests/X/OrderTests.cs']);
    expect(expectationApproval.payload?.files[0]!.expectationChanged).toBe(false);
  });
});

describe('round 8 failed-test fix and decisions (#16)', () => {
  it('reads the real FixDetail fields for a test fix', () => {
    const fix = toFixProposalView({
      fix_id: 'test-fix-1',
      session_id: 'session-1',
      finding_id: null,
      ai_call_id: 'ai-call-9',
      approval_id: null,
      origin: 'ai_test_fix',
      state: 'proposed',
      summary: 'Durum kodu düzeltildi',
      root_cause: 'Servis 500 döndürüyordu.',
      test_result_id: 'result-9',
      rerun_run_id: null,
      rerun_outcome: null,
      rerun_note: null,
      files: [
        {
          path: 'src/Siparis.Api/Services/OrderImportService.cs',
          change_type: 'modify',
          added: 1,
          removed: 1,
          is_test_file: false,
          diff: '-    return StatusCode(500);\n+    return StatusCode(201);',
        },
      ],
      summary_added: 1,
      summary_removed: 1,
      guard_result: 'ok',
      touches_tests: false,
      test_expectation_changed: false,
      base_manifest: [],
      snapshot_id: null,
      rescan_scan_id: null,
      rescan_outcome: null,
      created_at: '2026-12-24T09:00:00Z',
      applied_at: null,
      reverted_at: null,
      invalidated_reason: null,
      own_proposal_text: null,
    })!;
    expect(fix.origin).toBe('ai_test_fix');
    expect(fix.findingId).toBeNull();
    expect(fix.rootCause).toBe('Servis 500 döndürüyordu.');
    expect(fix.testResultId).toBe('result-9');
    expect(fix.rerunOutcome).toBeNull();
    expect(fix.guardBlocked).toBe(false);
    expect(fix.files[0]!.lines.map((line) => line.spokenKind)).toEqual(['Çıkarıldı', 'Eklendi']);

    const blocked = toFixProposalView({
      fix_id: 'test-fix-2',
      session_id: 'session-1',
      finding_id: null,
      origin: 'ai_test_fix',
      state: 'proposed',
      summary: 'x',
      files: [],
      guard_result: 'blocked_test_removal_or_skip',
      touches_tests: true,
      test_expectation_changed: false,
    })!;
    expect(blocked.guardBlocked).toBe(true);
    expect(blocked.guardResult).toBe('blocked_test_removal_or_skip');

    const rerun = toFixProposalView({
      fix_id: 'test-fix-3',
      session_id: 'session-1',
      finding_id: null,
      origin: 'ai_test_fix',
      state: 'applied',
      summary: 'x',
      files: [],
      guard_result: 'expectation_requires_confirm',
      touches_tests: true,
      test_expectation_changed: true,
      rerun_run_id: 'test-run-9',
      rerun_outcome: 'skipped',
      rerun_note: 'Test atlandı; geçti sayılmaz ve doğrulanmış sayılmaz.',
      rescan_outcome: 'still_open',
    })!;
    expect(rerun.testExpectationChange).toBe(true);
    expect(rerun.rerunRunId).toBe('test-run-9');
    expect(rerun.rerunOutcome).toBe('skipped');
    expect(rerun.rerunNote).toContain('Test atlandı');
    expect(rerun.rescanOutcome).toBe('still_open');
  });

  it('reads approvals.decide results for test_write and test fix reruns', () => {
    const testWrite = toApprovalDecisionView({
      approval: {
        approval_id: 'approval-1',
        status: 'executed',
        subject_type: 'generated_test',
        subject_id: 'generated-test-1',
        generated_test_id: 'generated-test-1',
        test_run_id: 'test-run-5',
        result: { generated_test_id: 'generated-test-1', snapshot_id: 'snap-1', test_run_id: 'test-run-5' },
      },
      generated_test_id: 'generated-test-1',
      test_run_id: 'test-run-5',
    })!;
    expect(testWrite.generatedTestId).toBe('generated-test-1');
    expect(testWrite.testRunId).toBe('test-run-5');
    expect(readGeneratedTestIdFromDecision({ generated_test_id: 'generated-test-1' })).toBe(
      'generated-test-1',
    );
    expect(readTestRunIdFromDecision({ test_run_id: 'test-run-5' })).toBe('test-run-5');

    const testFix = toApprovalDecisionView({
      approval: {
        approval_id: 'approval-2',
        status: 'executed',
        subject_id: 'test-fix-1',
        test_run_id: 'test-run-6',
        result: {
          fix_id: 'test-fix-1',
          snapshot_id: 'snap-2',
          rerun_run_id: 'test-run-6',
          rerun_outcome: 'passed',
          rescan_outcome: 'verified',
          test_expectation_changed: true,
        },
      },
      test_run_id: 'test-run-6',
    })!;
    expect(testFix.fixId).toBe('test-fix-1');
    expect(testFix.testRunId).toBe('test-run-6');
    expect(testFix.rescanOutcome).toBe('verified');
    expect(readTestRunIdFromDecision({ approval: { result: { rerun_run_id: 'test-run-6' } } })).toBe(
      'test-run-6',
    );
  });

  it('marks generated test results from is_generated and reads the defensive event field', () => {
    const base = {
      id: 'r1',
      run_id: 'test-run-1',
      test_key: 'Siparis.Api.Tests.Generated.ApiEndpointTests.Post_Api_Siparisler_Donus_Doner',
      name: 'POST /api/siparisler döner',
      framework: 'dotnet',
      status: 'passed',
      duration_ms: 18,
    };
    expect(toTestResultView({ ...base, is_generated: true }, 'dotnet')!.isGenerated).toBe(true);
    expect(toTestResultView(base, 'dotnet')!.isGenerated).toBe(false);
    expect(errorMessage({ code: 'INTERNAL_ERROR' })).toBe('Beklenmeyen bir hata oluştu. Yeniden deneyin.');
    expect(toAiUpdatedEvent({ ai_call_id: 'a', status: 'succeeded', generated_test_id: 'g' })).toEqual({
      aiCallId: 'a',
      status: 'succeeded',
      fixId: null,
      generatedTestId: 'g',
    });
  });
});
