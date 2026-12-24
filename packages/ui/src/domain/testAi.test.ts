/**
 * #14/#16 domain helpers — E-31 selection validation, E-32 payload helpers,
 * E-34 guard/expectation/outcome helpers and fixed Turkish copy.
 */
import { describe, expect, it } from 'vitest';
import type { FixProposalView, TestWritePayloadView, TestWriteFileView } from '../ipc/adapters';
import {
  TEST_FIX_APPROVE,
  TEST_FIX_EXPECTATION_CHECKBOX,
  TEST_FIX_EXPECTATION_WARNING,
  TEST_FIX_GUARD_BLOCKED,
  TEST_FIX_RESULT_STILL_FAILED,
  TEST_FIX_RESULT_UNVERIFIED,
  TEST_FIX_RESULT_VERIFIED,
  TEST_FIX_SKIPPED_NOTE,
  TEST_FIX_STILL_FAILED_BODY,
  TEST_FIX_UNVERIFIED_BODY,
  TEST_GEN_ADD_ENDPOINT,
  TEST_GEN_EMPTY_SELECTION_ERROR,
  TEST_GEN_ENDPOINT_PATH_ERROR,
  TEST_GEN_ENV_URL_INVALID_ERROR,
  TEST_GEN_ENV_URL_REQUIRED_ERROR,
  TEST_GEN_MODULE_NAME_ERROR,
  TEST_WRITE_APPROVE,
  TEST_WRITE_CANCEL,
  TEST_WRITE_MODIFY_TAG,
  TEST_WRITE_NEW_TAG,
  emptyTestGenForm,
  shortSha,
  testFixExpectationRequired,
  testFixGuardBlocked,
  testFixOutcomeFromRun,
  testFixOutcomeHeadline,
  testFixOutcomeMessage,
  testFixSummaryLine,
  testWriteCounts,
  testWriteExpectationRequired,
  testWriteFileTag,
  testWriteGuardNote,
  testWriteSummary,
  validateTestGenForm,
} from './testAi';
import type { TestResultView, TestRunView } from './tests';

function writeFile(partial: Partial<TestWriteFileView> = {}): TestWriteFileView {
  return {
    path: 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs',
    fileName: 'ApiEndpointTests.cs',
    changeType: 'add',
    isNew: true,
    contentSha256: 'a'.repeat(64),
    content: 'x',
    diff: '+x',
    expectationChanged: false,
    added: 1,
    removed: 0,
    lines: [],
    ...partial,
  };
}

function payload(partial: Partial<TestWritePayloadView> = {}): TestWritePayloadView {
  return {
    kind: 'test_write',
    generatedTestId: 'generated-test-1',
    target: 'dotnet',
    sessionId: 's1',
    testEnvUrl: 'http://localhost:5000',
    testProject: 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj',
    files: [writeFile()],
    runAfterApproval: true,
    testExpectationChanged: false,
    expectationChangeFiles: [],
    requiresConfirmations: [],
    statements: [],
    reversibility: '',
    ...partial,
  };
}

function fix(partial: Partial<FixProposalView> = {}): FixProposalView {
  return {
    fixId: 'test-fix-1',
    findingId: null,
    origin: 'ai_test_fix',
    ownProposalText: null,
    state: 'proposed',
    summary: 'özet',
    rootCause: 'kök neden',
    testResultId: 'test-result-1',
    rerunRunId: null,
    rerunOutcome: null,
    rerunNote: null,
    files: [],
    added: 0,
    removed: 0,
    touchesTests: false,
    testExpectationChange: false,
    guardResult: 'ok',
    guardBlocked: false,
    approvalId: null,
    snapshotId: null,
    rescanScanId: null,
    rescanOutcome: null,
    rescanNote: null,
    appliedAt: null,
    revertedAt: null,
    rescanFinishedAt: null,
    createdAt: null,
    filesSummary: '',
    ...partial,
  };
}

describe('#14 E-31 form validation', () => {
  it('requires at least one endpoint or module (empty rows are ignored)', () => {
    const empty = validateTestGenForm(emptyTestGenForm());
    expect(empty.selection).toBeNull();
    expect(empty.errors.selection).toBe(TEST_GEN_EMPTY_SELECTION_ERROR);
    expect(empty.errors.endpoints).toBeUndefined();

    const blankModule = validateTestGenForm({
      endpoints: [],
      modules: [{ name: '   ', description: 'açıklama' }],
      testEnvUrl: '',
    });
    expect(blankModule.errors.modules?.[0]?.name).toBe(TEST_GEN_MODULE_NAME_ERROR);
    expect(blankModule.selection).toBeNull();
  });

  it('validates endpoint path and requires an absolute http(s) test env URL with endpoints', () => {
    const badPath = validateTestGenForm({
      endpoints: [{ method: 'POST', path: 'api/siparisler', description: '' }],
      modules: [],
      testEnvUrl: 'http://localhost:5000',
    });
    expect(badPath.errors.endpoints?.[0]?.path).toBe(TEST_GEN_ENDPOINT_PATH_ERROR);

    const noEnv = validateTestGenForm({
      endpoints: [{ method: 'POST', path: '/api/siparisler', description: '' }],
      modules: [],
      testEnvUrl: '',
    });
    expect(noEnv.errors.testEnvUrl).toBe(TEST_GEN_ENV_URL_REQUIRED_ERROR);
    expect(noEnv.selection).toBeNull();

    for (const url of ['localhost:5000', 'ftp://host', 'http://', 'http://a b']) {
      const invalid = validateTestGenForm({
        endpoints: [{ method: 'GET', path: '/api/siparisler', description: '' }],
        modules: [],
        testEnvUrl: url,
      });
      expect(invalid.errors.testEnvUrl, url).toBe(TEST_GEN_ENV_URL_INVALID_ERROR);
      expect(invalid.selection).toBeNull();
    }
  });

  it('builds the wire selection: trimmed endpoint/module rows + env URL', () => {
    const result = validateTestGenForm({
      endpoints: [
        { method: 'post', path: ' /api/siparisler ', description: ' Sipariş oluşturur ' },
        { method: 'GET', path: '', description: '' },
      ],
      modules: [{ name: ' Siparis.Application/SiparisService ', description: '' }],
      testEnvUrl: ' http://localhost:5000 ',
    });
    expect(result.errors).toEqual({});
    expect(result.selection).toEqual({
      endpoints: [{ method: 'POST', path: '/api/siparisler', description: 'Sipariş oluşturur' }],
      modules: [{ name: 'Siparis.Application/SiparisService' }],
      test_env_url: 'http://localhost:5000',
    });
  });

  it('allows module-only selections without a test env URL and rejects non-http env URL when given', () => {
    const ok = validateTestGenForm({
      endpoints: [],
      modules: [{ name: 'SiparisService', description: 'Birim' }],
      testEnvUrl: '',
    });
    expect(ok.errors).toEqual({});
    expect(ok.selection).toEqual({ modules: [{ name: 'SiparisService', description: 'Birim' }] });

    const bad = validateTestGenForm({
      endpoints: [],
      modules: [{ name: 'SiparisService', description: '' }],
      testEnvUrl: 'not-a-url',
    });
    expect(bad.errors.testEnvUrl).toBe(TEST_GEN_ENV_URL_INVALID_ERROR);
  });
});

describe('#14 E-32 write payload helpers', () => {
  it('builds the summary and file tags', () => {
    expect(testWriteSummary(2, 0)).toBe('2 yeni dosya yazılacak; onaylarsan testler çalıştırılacak.');
    expect(testWriteSummary(1, 1)).toBe(
      '1 yeni dosya yazılacak, 1 dosya değişecek; onaylarsan testler çalıştırılacak.',
    );
    expect(testWriteSummary(0, 1, false)).toBe(
      '1 dosya değişecek; onaylarsan dosyalar yazılacak; testler otomatik çalıştırılmayacak.',
    );
    expect(testWriteFileTag({ isNew: true })).toBe(TEST_WRITE_NEW_TAG);
    expect(testWriteFileTag({ isNew: false })).toBe(TEST_WRITE_MODIFY_TAG);
    expect(shortSha('abcdef0123456789')).toBe('abcdef012345…');
    expect(shortSha('abc')).toBe('abc');
    expect(shortSha('')).toBe('—');
    expect(testWriteCounts([{ isNew: true }, { isNew: false }, { isNew: true }])).toEqual({
      newCount: 2,
      modifyCount: 1,
    });
  });

  it('flags expectation changes and builds the guard note', () => {
    expect(testWriteExpectationRequired(payload())).toBe(false);
    expect(
      testWriteExpectationRequired(
        payload({ requiresConfirmations: ['test_expectation_change'] }),
      ),
    ).toBe(true);
    expect(
      testWriteExpectationRequired(
        payload({ files: [writeFile({ isNew: false, changeType: 'modify', expectationChanged: true })] }),
      ),
    ).toBe(true);

    expect(testWriteGuardNote(payload())).toBeNull();
    expect(
      testWriteGuardNote(payload({ requiresConfirmations: ['test_expectation_change'] })),
    ).toBe(TEST_FIX_EXPECTATION_WARNING);
    expect(testWriteGuardNote(payload({ requiresConfirmations: ['major_risk'] }))).toBe(
      'Ek onay gerekli: major_risk',
    );
  });
});

describe('#16 E-34 guard / expectation / outcome helpers', () => {
  it('detects guard blocks and expectation confirmations', () => {
    expect(testFixGuardBlocked(fix())).toBe(false);
    expect(testFixGuardBlocked(fix({ guardResult: 'blocked_test_removal_or_skip' }))).toBe(true);
    expect(testFixGuardBlocked(fix({ guardBlocked: true }))).toBe(true);
    expect(testFixExpectationRequired(fix())).toBe(false);
    expect(testFixExpectationRequired(fix({ guardResult: 'expectation_requires_confirm' }))).toBe(true);
    expect(testFixExpectationRequired(fix({ testExpectationChange: true }))).toBe(true);
  });

  it('derives the outcome honestly from the single-test rerun run', () => {
    const run = (status: TestRunView['status']): Pick<TestRunView, 'status'> => ({ status });
    const result = (outcome: TestResultView['outcome']): Pick<TestResultView, 'outcome'> => ({ outcome });
    expect(testFixOutcomeFromRun(run('completed'), result('passed'))).toBe('verified');
    expect(testFixOutcomeFromRun(run('completed'), result('failed'))).toBe('still_open');
    expect(testFixOutcomeFromRun(run('completed'), result('skipped'))).toBe('skipped');
    expect(testFixOutcomeFromRun(run('completed'), null)).toBe('unverified');
    expect(testFixOutcomeFromRun(run('failed'), result('passed'))).toBe('unverified');
    expect(testFixOutcomeFromRun(run('cancelled'), result('passed'))).toBe('unverified');
    expect(testFixOutcomeFromRun(run('crashed'), result('passed'))).toBe('unverified');
    expect(testFixOutcomeFromRun(run('running'), result('passed'))).toBe('unverified');
  });

  it('uses fixed outcome headlines/messages and never claims "doğrulandı" for skipped/unverified', () => {
    expect(testFixOutcomeHeadline('verified')).toBe(TEST_FIX_RESULT_VERIFIED);
    expect(testFixOutcomeHeadline('still_open')).toBe(TEST_FIX_RESULT_STILL_FAILED);
    expect(testFixOutcomeHeadline('skipped')).toBe(TEST_FIX_RESULT_STILL_FAILED);
    expect(testFixOutcomeHeadline('unverified')).toBe(TEST_FIX_RESULT_UNVERIFIED);
    expect(testFixOutcomeMessage('verified', 'Test_A', '21.12.2026 14:05')).toBe(
      'Düzeltildi ve doğrulandı — Test_A artık geçti (21.12.2026 14:05).',
    );
    expect(testFixOutcomeMessage('still_open', 'Test_A', 'x')).toBe(TEST_FIX_STILL_FAILED_BODY);
    const skipped = testFixOutcomeMessage('skipped', 'Test_A', 'x');
    expect(skipped).toContain(TEST_FIX_SKIPPED_NOTE.toLowerCase());
    expect(skipped.toLowerCase()).not.toContain('doğrulandı —');
    expect(testFixOutcomeMessage('unverified', 'Test_A', 'x')).toBe(TEST_FIX_UNVERIFIED_BODY);
  });

  it('formats the E-34 summary line and keeps the fixed UX copy', () => {
    expect(testFixSummaryLine(fix({ filesSummary: 'src/A.cs (+1 −1)', files: [] }))).toBe(
      'Dosya değişikliği yok.',
    );
    expect(
      testFixSummaryLine({
        ...fix({ filesSummary: 'src/A.cs (+1 −1)' }),
        files: [
          {
            path: 'src/A.cs',
            fileName: 'A.cs',
            changeType: 'modify',
            added: 1,
            removed: 1,
            isTestFile: false,
            lines: [],
          },
        ],
      }),
    ).toBe('1 dosya değişecek: src/A.cs (+1 −1).');
    expect(TEST_FIX_GUARD_BLOCKED).toBe(
      'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.',
    );
    expect(TEST_FIX_EXPECTATION_WARNING).toBe(
      'Testin beklenen değeri değişiyor — onaylarsan raporda ayrı kalem olarak gösterilir',
    );
    expect(TEST_FIX_APPROVE).toBe('Onayla ve düzelt');
    expect(TEST_WRITE_APPROVE).toBe('Onayla, yaz ve çalıştır');
    expect(TEST_WRITE_CANCEL).toBe('Vazgeç');
    expect(TEST_FIX_EXPECTATION_CHECKBOX).toBe('Testin beklenen değerinin değişmesini onaylıyorum');
    expect(TEST_GEN_ADD_ENDPOINT).toBe('Uç nokta ekle');
  });
});
