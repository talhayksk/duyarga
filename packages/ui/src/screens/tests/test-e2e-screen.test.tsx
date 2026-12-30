/**
 * #17 E-30 — Angular tab unit/e2e filter and manual Angular e2e runs:
 * "Birim / E2E" segmented filter persisted in the URL (`?kind=e2e`), deep
 * link `?framework=angular_e2e`, [E2E testlerini çalıştır] with live progress
 * + [İptal], completed results (2 passed · 1 failed · 1 skipped, failed first,
 * skipped separate, "Atlanan testler geçti sayılmaz"), per-kind history
 * ("Son çalıştırmalar") and the disabled run button with the discovery reason
 * (Playwright missing / no e2e config / no e2e tests).
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { TESTS_E2E_NO_CONFIG, TESTS_E2E_NO_PLAYWRIGHT, TESTS_E2E_NO_TESTS, TESTS_HISTORY_LABEL, TESTS_KIND_LABEL, TESTS_NOT_RUN_YET, TESTS_RUN_FAILED_TITLE, TESTS_RUN_E2E, TESTS_SUMMARY_NOTE } from '../../domain/tests';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

async function readyAngular(route = '/tests?framework=angular&kind=e2e') {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  const rendered = renderApp(mock, route);
  await screen.findByRole('heading', { level: 1, name: 'Testler' });
  await screen.findByTestId('tests-angular-kind');
  return { mock, ...rendered };
}

function readyMock() {
  const mock = createMock();
  return seedReady(mock, { completedScan: true }).then(() => mock);
}

describe('#17 E-30 Angular tab — unit / e2e kind filter', () => {
  it('shows the "Birim / E2E" filter only on the Angular tab and persists the kind in the URL', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests');
    await screen.findByText(TESTS_NOT_RUN_YET);
    // .NET tab: no Angular kind filter.
    expect(screen.queryByTestId('tests-angular-kind')).not.toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: 'Angular' }));
    const filter = await screen.findByRole('group', { name: TESTS_KIND_LABEL });
    const unit = within(filter).getByRole('button', { name: 'Birim' });
    const e2e = within(filter).getByRole('button', { name: 'E2E' });
    expect(unit).toHaveAttribute('aria-pressed', 'true');
    expect(e2e).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent('Testleri çalıştır');

    await user.click(e2e);
    await waitFor(() => expect(window.location.hash).toContain('framework=angular'));
    expect(window.location.hash).toContain('kind=e2e');
    expect(screen.getByTestId('tests-kind-e2e')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent(TESTS_RUN_E2E);
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();

    await user.click(unit);
    await waitFor(() => expect(window.location.hash).not.toContain('kind=e2e'));
    expect(screen.getByTestId('tests-kind-unit')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent('Testleri çalıştır');
  });

  it('deep link ?framework=angular_e2e opens the Angular tab with the E2E kind selected', async () => {
    const { mock } = await readyAngular('/tests?framework=angular_e2e');
    expect(screen.getByRole('tab', { name: 'Angular' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('tests-kind-e2e')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent(TESTS_RUN_E2E);
    expect(mock.getState().testRuns).toHaveLength(0);
  });
});

describe('#17 E-30 Angular e2e — manual run, results, cancel and history', () => {
  it('runs existing e2e tests with live progress and shows results (failed first, skipped separate, note)', async () => {
    const { mock, user } = await readyAngular();
    await screen.findByText(TESTS_NOT_RUN_YET);

    await user.click(screen.getByTestId('tests-run-button'));
    const line = await screen.findByTestId('test-running-line');
    expect(line).toHaveTextContent('Testler çalışıyor… 0/4');
    expect(screen.getByRole('heading', { level: 2, name: 'Angular e2e testleri çalışıyor' })).toBeInTheDocument();
    expect(screen.getByTestId('tests-angular-kind')).toBeInTheDocument();
    await act(async () => {
      mock.advanceTestRun();
    });
    await waitFor(() =>
      expect(screen.getByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 1/4'),
    );
    await act(async () => {
      mock.advanceTestRunAll();
    });

    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 2 · Kaldı 1 · Atlandı 1');
    expect(within(summary).getByText(TESTS_SUMMARY_NOTE)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'Angular e2e test sonuçları' })).toBeInTheDocument();
    expect(window.location.hash).toContain('framework=angular');
    expect(window.location.hash).toContain('kind=e2e');
    expect(window.location.hash).toContain('run=test-run-1');

    const results = await screen.findByTestId('test-results');
    const rows = within(results).getAllByRole('listitem');
    expect(rows).toHaveLength(4);
    // Failed first with message summary + location; passed/skipped are single groups (#34).
    expect(rows[0]).toHaveTextContent('Giriş yapıp sipariş listesini açar');
    expect(rows[0]).toHaveTextContent('kaldı');
    expect(rows[0]).toHaveTextContent('e2e/siparis-listesi.spec.ts:14');
    expect(rows[1]).toHaveTextContent('geçti');
    expect(rows[3]).toHaveTextContent('Rapor indirme akışı');
    expect(rows[3]).toHaveTextContent('atlandı');
    expect(within(results).getAllByText('geçti')).toHaveLength(2);
    expect(within(results).getAllByText('kaldı')).toHaveLength(1);
    expect(within(results).getAllByText('atlandı')).toHaveLength(1);
    // e2e results are not marked as generated unless they come from a generated run.
    expect(within(results).queryByTestId('test-generated-tag')).not.toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent('E2E testlerini yeniden çalıştır');

    // Filters keep skipped separate.
    const filterGroup = screen.getByRole('group', { name: 'Sonuç filtresi' });
    await user.click(within(filterGroup).getByRole('button', { name: 'Atlanan' }));
    const skipped = within(screen.getByRole('list', { name: 'Test sonuçları' })).getAllByRole('listitem');
    expect(skipped).toHaveLength(1);
    expect(skipped[0]).toHaveTextContent('Rapor indirme akışı');

    // Opening the failed e2e row goes to E-33 with the e2e facts.
    await user.click(within(filterGroup).getByRole('button', { name: 'Kaldı' }));
    const failedResults = await screen.findByTestId('test-results');
    await user.click(
      within(within(failedResults).getAllByRole('listitem')[0]!).getByRole('button'),
    );
    expect(await screen.findByRole('heading', { level: 1, name: 'Başarısız test ayrıntısı' })).toBeInTheDocument();
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Giriş yapıp sipariş listesini açar' }),
    ).toBeInTheDocument();
    expect(screen.getByText('Angular e2e (Playwright) • 21.12.2026 14:05')).toBeInTheDocument();
  });

  it('cancels an e2e run honestly with completed results kept', async () => {
    const { mock, user } = await readyAngular();
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRun();
      mock.advanceTestRun();
    });
    await waitFor(() =>
      expect(screen.getByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 2/4'),
    );
    await user.click(screen.getByTestId('test-cancel-button'));
    const state = await screen.findByTestId('test-run-state');
    expect(state).toHaveTextContent('Test çalıştırması iptal edildi — 2 test tamamlandı; kalan sonuçlar yok.');
    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 1 · Kaldı 1 · Atlandı 0');
    expect(mock.getState().testRuns[0]).toMatchObject({ status: 'cancelled', framework: 'angular_e2e' });
  });

  it('history ("Son çalıştırmalar") is per kind: e2e runs and unit runs are listed separately', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests?framework=angular&kind=e2e');
    await screen.findByTestId('tests-angular-kind');
    // e2e run
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    await screen.findByTestId('test-summary');
    const e2eSelect = await screen.findByLabelText(TESTS_HISTORY_LABEL);
    expect(within(e2eSelect).getAllByRole('option')).toHaveLength(1);
    expect(e2eSelect).toHaveValue('test-run-1');

    // switch to unit: no unit history yet; run unit twice? one unit run is enough.
    await user.click(screen.getByTestId('tests-kind-unit'));
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
    expect(screen.queryByLabelText(TESTS_HISTORY_LABEL)).not.toBeInTheDocument();
    await user.click(screen.getByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    await screen.findByTestId('test-summary');
    const unitSelect = await screen.findByLabelText(TESTS_HISTORY_LABEL);
    expect(within(unitSelect).getAllByRole('option')).toHaveLength(1);
    expect(unitSelect).toHaveValue('test-run-2');
    expect(screen.getByTestId('test-summary')).toHaveTextContent('Geçti 2 · Kaldı 1 · Atlandı 1');

    // back to e2e: only the e2e run is listed.
    await user.click(screen.getByTestId('tests-kind-e2e'));
    const e2eAgain = await screen.findByLabelText(TESTS_HISTORY_LABEL);
    expect(within(e2eAgain).getAllByRole('option')).toHaveLength(1);
    expect(e2eAgain).toHaveValue('test-run-1');
    expect(await screen.findByTestId('test-summary')).toHaveTextContent('Geçti 2 · Kaldı 1 · Atlandı 1');
  });
});

describe('#17 E-30 Angular e2e — unavailable reasons', () => {
  it('disables [E2E testlerini çalıştır] and explains when Playwright is missing (unit view stays usable)', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ e2e: 'no_playwright' });
    const { user } = renderApp(mock, '/tests?framework=angular&kind=e2e');
    await screen.findByTestId('tests-angular-kind');

    const reason = await screen.findByTestId('tests-e2e-reason');
    expect(reason).toHaveTextContent(TESTS_E2E_NO_PLAYWRIGHT);
    const runButton = screen.getByTestId('tests-run-button');
    expect(runButton).toBeDisabled();
    expect(runButton).toHaveTextContent(TESTS_RUN_E2E);
    expect(screen.getByTestId('tests-e2e-reason-note')).toHaveTextContent('E2E testleri üretmek için AI');
    // "Test üret" is still offered (AI-less → disabled with the invite, not "yakında").
    expect(screen.getByTestId('tests-generate-button')).toBeDisabled();
    expect(within(screen.getByRole('main')).queryByText(/yakında/)).not.toBeInTheDocument();
    expect(mock.getState().testRuns).toHaveLength(0);

    // The unit kind still runs when only Playwright is missing.
    await user.click(screen.getByTestId('tests-kind-unit'));
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeEnabled();
  });

  it('explains missing e2e configuration and missing e2e tests with fixed copy', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ e2e: 'no_config' });
    const first = renderApp(mock, '/tests?framework=angular&kind=e2e');
    await screen.findByTestId('tests-angular-kind');
    expect(await screen.findByTestId('tests-e2e-reason')).toHaveTextContent(TESTS_E2E_NO_CONFIG);
    expect(screen.getByTestId('tests-run-button')).toBeDisabled();
    first.unmount();

    const mock2 = await readyMock();
    mock2.setTestsScenario({ e2e: 'no_tests' });
    renderApp(mock2, '/tests?framework=angular&kind=e2e');
    await screen.findByTestId('tests-angular-kind');
    expect(await screen.findByTestId('tests-e2e-reason')).toHaveTextContent(TESTS_E2E_NO_TESTS);
    expect(screen.getByTestId('tests-run-button')).toBeDisabled();
  });

  it('runner_missing (Playwright unavailable at run time) shows the mapped error with retry', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ e2e: 'runner_missing' });
    const { user } = renderApp(mock, '/tests?framework=angular&kind=e2e');
    await screen.findByTestId('tests-angular-kind');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRun();
    });
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(TESTS_RUN_FAILED_TITLE);
    expect(alert).toHaveTextContent(
      'Test koşucusu çalıştırılamadı: Playwright bulunamadı. E2E testleri bu cihazda çalıştırılamaz.',
    );
    expect(within(alert).getByRole('button', { name: 'Yeniden dene' })).toBeEnabled();
  });
});
