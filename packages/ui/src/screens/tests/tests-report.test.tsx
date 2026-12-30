/**
 * E-12 Kanıt raporu — "Test sonuçları" bölümü (#13/#15): run counts with the
 * skipped note, failed tests with message + location; the section is absent
 * when the session has no test run.
 */
import { describe, expect, it } from 'vitest';
import { screen, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';
import { REPORT_SCREEN_TITLE } from '../../domain/report';

async function runDotnetTests(mock: ReturnType<typeof createMock>): Promise<void> {
  const started = await mock.call({
    id: 'seed-run',
    method: 'tests.run',
    params: { framework: 'dotnet' },
  });
  if ('error' in started) throw new Error(started.error.code);
  mock.advanceTestRunAll();
}

describe('#13/#15 E-12 report "Test sonuçları" section', () => {
  it('lists run counts, the skipped note and failed tests with message + location', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    await runDotnetTests(mock);
    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });

    const sectionHeading = await screen.findByRole('heading', { level: 2, name: 'Test sonuçları' });
    // TOC includes the section too.
    const toc = screen.getByRole('navigation', { name: 'İçindekiler' });
    expect(within(toc).getByRole('button', { name: /^Test sonuçları/ })).toBeInTheDocument();

    const section = sectionHeading.closest('section')!;
    const runHeading = within(section).getByRole('heading', {
      level: 3,
      name: `Test çalıştırması: .NET/C# — ${TEST_NOW_DISPLAY}`,
    });
    const runArticle = runHeading.closest('article')!;
    expect(within(runArticle).getByText('Çerçeve')).toBeInTheDocument();
    expect(within(runArticle).getByText('.NET/C#')).toBeInTheDocument();
    expect(within(runArticle).getByText('Tamamlandı')).toBeInTheDocument();
    expect(within(runArticle).getByText('Geçti 3 · Kaldı 1 · Atlandı 1')).toBeInTheDocument();
    expect(within(runArticle).getByText('Atlanan testler geçti sayılmaz')).toBeInTheDocument();

    const failedHeading = within(section).getByRole('heading', {
      level: 3,
      name: 'Başarısız test: Import_Json_Dosyasi_Siparis_Uretir',
    });
    const failedArticle = failedHeading.closest('article')!;
    expect(within(failedArticle).getByText(/Assert\.Equal\(\) Failure/)).toBeInTheDocument();
    expect(
      within(failedArticle).getByText('tests/Siparis.Api.Tests/OrderImportServiceTests.cs:48'),
    ).toBeInTheDocument();
  });

  it('omits the "Test sonuçları" section when the session has no test run', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    renderApp(mock, '/reports');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });
    await screen.findByRole('heading', { level: 2, name: 'Bulgular ve kararlar' });
    expect(
      screen.queryByRole('heading', { level: 2, name: 'Test sonuçları' }),
    ).not.toBeInTheDocument();
  });
});
