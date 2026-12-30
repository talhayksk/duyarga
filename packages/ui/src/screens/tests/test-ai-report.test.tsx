/**
 * E-12 evidence report "Test sonuçları" section for #14/#16: generated test
 * files with their run totals, test fix items (root cause, rerun outcome,
 * expectation change as a separate item) and the revert item, rendering the
 * mock report via the generic E-12 screen.
 */
import { describe, expect, it } from 'vitest';
import { screen, within } from '@testing-library/react';
import { REPORT_SCREEN_TITLE } from '../../domain/report';
import type { TestRun } from '../../ipc/contract';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const NEW_ENDPOINT_FILE = 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs';
const NEW_MODULE_FILE = 'tests/Siparis.Api.Tests/Generated/ModuleTests.cs';
const CSPROJ_FILE = 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj';
const TEST_FILE = 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs';

async function call<T = any>(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  const response = await mock.call({ id: `t-${method}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function seedFlows(): Promise<MockTransport> {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });

  // #14: generate endpoint + module tests, approve the write, run them.
  const prepared = await call(mock, 'tests.generate.prepare', {
    target: 'dotnet',
    selection: {
      endpoints: [{ method: 'POST', path: '/api/siparisler' }],
      modules: [{ name: 'Siparis.Application/SiparisService' }],
      test_env_url: 'http://localhost:5000',
    },
  });
  const decided = await call(mock, 'ai.decide', { ai_call_id: prepared.ai_call_id, decision: 'approve' });
  const write = await call(mock, 'tests.generate.prepareWrite', {
    generated_test_id: decided.generated_test_id,
  });
  await call(mock, 'approvals.decide', { approval_id: write.approval_id, decision: 'approve' });
  mock.advanceTestRunAll();

  // #16: run existing tests, fix the failed test with an expectation change
  // (still failing on rerun), then revert.
  const started = await call(mock, 'tests.run', { framework: 'dotnet' });
  mock.advanceTestRunAll();
  const detail = await call(mock, 'tests.get', { run_id: (started.run as TestRun).id });
  const failedId = detail.results.find((r: { status: string }) => r.status === 'failed').id;
  mock.setNextTestFixGuard('expectation');
  mock.queueTestFixRerunOutcome('still_open');
  const fixPrep = await call(mock, 'tests.fix.prepareAi', { test_result_id: failedId });
  const fixDecided = await call(mock, 'ai.decide', {
    ai_call_id: fixPrep.ai_call_id,
    decision: 'approve',
  });
  const apply = await call(mock, 'fix.prepareApply', { fix_id: fixDecided.fix_id });
  await call(mock, 'approvals.decide', {
    approval_id: apply.approval_id,
    decision: 'approve',
    confirmations: { test_expectation_change: true },
  });
  mock.advanceTestRunAll();
  await call(mock, 'fix.revert', { fix_id: fixDecided.fix_id });
  return mock;
}

describe('#14/#16 E-12 report "Test sonuçları" section', () => {
  it('lists generated files with run totals, the test fix with root cause/rerun outcome, a separate expectation item and the revert item', async () => {
    const mock = await seedFlows();
    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });

    const sectionHeading = await screen.findByRole('heading', { level: 2, name: 'Test sonuçları' });
    const section = sectionHeading.closest('section')!;
    const toc = screen.getByRole('navigation', { name: 'İçindekiler' });
    expect(within(toc).getByRole('button', { name: /^Test sonuçları/ })).toBeInTheDocument();

    // Generated test files + auto-run totals.
    const generatedHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Üretilen test dosyaları: generated-test-1',
    });
    const generatedArticle = generatedHeading.closest('article')!;
    const generatedText = generatedArticle.textContent ?? '';
    expect(generatedText).toContain('Hedef');
    expect(generatedText).toContain('.NET/C#');
    expect(generatedText).toContain(`${NEW_ENDPOINT_FILE} (yeni)`);
    expect(generatedText).toContain(`${NEW_MODULE_FILE} (yeni)`);
    expect(generatedText).toContain(`${CSPROJ_FILE} (değişecek)`);
    expect(generatedText).toContain('Tamamlandı (geçti 2, kaldı 0, atlandı 0, toplam 2)');
    expect(generatedText).toContain('Beklenti değişikliği');
    expect(generatedText).toContain('yok');

    // Test fix item: root cause + rerun outcome + expectation flag.
    const fixHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Test düzeltmesi test-fix-1 — hâlâ başarısız',
    });
    const fixArticle = fixHeading.closest('article')!;
    const fixText = fixArticle.textContent ?? '';
    expect(fixText).toContain('Kök neden');
    expect(fixText).toContain('Test gövdesi 201 bekliyor');
    expect(fixText).toContain('Yeniden çalıştırma sonucu');
    expect(fixText).toContain('kaldı');
    expect(fixText).toContain('expectation_requires_confirm');
    expect(fixText).toContain('Test beklentisi değişikliği');
    expect(fixText).toContain('var');
    expect(fixText).toContain('Geri alma');

    // Separate expectation change item (already reverted).
    const expectationHeading = within(section).getByRole('heading', {
      level: 3,
      name: `Test beklentisi değişikliği: ${TEST_FILE}`,
    });
    const expectationText = expectationHeading.closest('article')!.textContent ?? '';
    expect(expectationText).toContain('AI test düzeltmesi');
    expect(expectationText).toContain('kullanıcı onayıyla uygulandı (geri alındı)');

    // Revert item kept for history.
    const revertHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Geri alma — test-fix-1',
    });
    const revertText = revertHeading.closest('article')!.textContent ?? '';
    expect(revertText).toContain('Geri alma zamanı');
    expect(revertText).toContain('Dosyalar önceki haline döndürüldü; test beklentisi değişikliği kaydı korunur.');
  });
});
