/**
 * E-30 — Testler ana ekranı (UX F6a, #13/#15): tabs, discovery states
 * (unsupported project, no project, karma, zero tests), empty state, running
 * with live counters + [İptal], result summary with skipped kept separate,
 * failed-first ordering, row labels/location, filters, history selection,
 * non-completed run states (build_failed / runner_missing / crashed) and
 * error + retry paths. No AI call is made.
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';
import {
  TESTS_BUILD_FAILED_GENERIC,
  TESTS_BUILD_FAILED_TITLE,
  TESTS_FILTER_LABEL,
  TESTS_HISTORY_LABEL,
  TESTS_INTRO,
  TESTS_KARMA_UNSUPPORTED,
  TESTS_NO_TESTS,
  TESTS_NOT_RUN_YET,
  TESTS_PROGRESS_LABEL,
  TESTS_RUN_FAILED_TITLE,
  TESTS_SUMMARY_NOTE,
  TESTS_TABS_LABEL,
  TESTS_UNSUPPORTED_PROJECT,
  TEST_DETAIL_TITLE,
} from '../../domain/tests';
import { TEST_GEN_AI_INVITE } from '../../domain/testAi';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

function readyMock(workspacePath: string = MOCK_PATHS.siparis) {
  const mock = createMock();
  return seedReady(mock, { workspacePath, completedScan: true }).then(() => mock);
}

describe('E-30 Testler — navigation, tabs and empty states', () => {
  it('enables "Testler" in the shell nav, shows .NET / Angular tabs and the not-run-yet state', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    await user.click(within(nav).getByRole('link', { name: 'Testler' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Testler' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Testler' })).toHaveAttribute(
      'aria-current',
      'page',
    );

    expect(screen.getByText(TESTS_INTRO)).toBeInTheDocument();
    const tablist = screen.getByRole('tablist', { name: TESTS_TABS_LABEL });
    const dotnetTab = within(tablist).getByRole('tab', { name: '.NET' });
    const angularTab = within(tablist).getByRole('tab', { name: 'Angular' });
    expect(dotnetTab).toHaveAttribute('aria-selected', 'true');
    expect(angularTab).toHaveAttribute('aria-selected', 'false');

    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
    const runButton = screen.getByTestId('tests-run-button');
    expect(runButton).toBeEnabled();
    expect(runButton).toHaveTextContent('Testleri çalıştır');
    // #14: without an AI key "Test üret" is disabled with the "AI anahtarı bağla" invite.
    const generate = screen.getByRole('button', { name: 'Test üret' });
    expect(generate).toBeDisabled();
    expect(screen.getByText(TEST_GEN_AI_INVITE)).toBeInTheDocument();
    expect(
      within(screen.getByRole('main')).getByRole('button', { name: 'AI anahtarı bağla' }),
    ).toBeInTheDocument();

    await user.click(angularTab);
    await waitFor(() => expect(window.location.hash).toContain('framework=angular'));
    expect(angularTab).toHaveAttribute('aria-selected', 'true');
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeEnabled();
  });

  it('does not run tests for an unsupported project and spells out the supported first set', async () => {
    const mock = await readyMock(MOCK_PATHS.pythonOnly);
    const { user } = renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });

    expect(await screen.findByText(TESTS_UNSUPPORTED_PROJECT)).toBeInTheDocument();
    expect(screen.getByText(/Desteklenen ilk set: \.NET\/C# \+ Angular\/TypeScript\./)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeDisabled();

    await user.click(screen.getByRole('tab', { name: 'Angular' }));
    expect(await screen.findByText(TESTS_UNSUPPORTED_PROJECT)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeDisabled();
    expect(mock.getState().testRuns).toHaveLength(0);
  });

  it('shows the framework empty message when that framework has no project (Angular on a .NET-only workspace)', async () => {
    const mock = await readyMock(MOCK_PATHS.cleanApi);
    const { user } = renderApp(mock, '/tests?framework=angular');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });

    expect(await screen.findByText('Bu projede Angular testi bulunamadı.')).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeDisabled();

    await user.click(screen.getByRole('tab', { name: '.NET' }));
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeEnabled();
  });

  it('refuses an unsupported Angular runner (Karma) with the supported set message', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ angular: 'karma' });
    renderApp(mock, '/tests?framework=angular');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });

    expect(await screen.findByText(TESTS_KARMA_UNSUPPORTED)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeDisabled();
    expect(mock.getState().testRuns).toHaveLength(0);
  });

  it('shows "Bu projede test bulunamadı." when a run completes with zero tests', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ dotnet: 'empty' });
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    expect(screen.getByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor…');
    await act(async () => {
      mock.advanceTestRun();
    });

    expect(await screen.findByText(TESTS_NO_TESTS)).toBeInTheDocument();
    expect(await screen.findByTestId('test-summary')).toHaveTextContent('Geçti 0 · Kaldı 0 · Atlandı 0');
    expect(screen.getByTestId('tests-run-button')).toBeEnabled();
  });
});

describe('E-30 Testler — running and cancelling', () => {
  it('streams live counters from evt.tests.progress and cancels honestly with completed results kept', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests');
    await screen.findByText(TESTS_NOT_RUN_YET);

    await user.click(screen.getByTestId('tests-run-button'));
    const line = await screen.findByTestId('test-running-line');
    expect(line).toHaveAttribute('role', 'status');
    expect(line).toHaveTextContent('Testler çalışıyor… 0/5');
    const bar = screen.getByRole('progressbar', { name: TESTS_PROGRESS_LABEL });
    expect(bar).toHaveAttribute('aria-valuenow', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '5');
    expect(screen.getByTestId('test-live-counters')).toHaveTextContent('Geçti 0 · Kaldı 0 · Atlandı 0');
    const cancel = screen.getByTestId('test-cancel-button');
    expect(cancel).toHaveTextContent('İptal');
    expect(cancel).toHaveAttribute('aria-keyshortcuts', 'Control+Shift+X Meta+Shift+X');
    // Top bar mirrors the running counters.
    const indicator = await screen.findByTestId('test-run-indicator');
    expect(indicator).toHaveTextContent('Testler çalışıyor: 0/5');

    await act(async () => {
      mock.advanceTestRun();
    });
    await waitFor(() =>
      expect(screen.getByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 1/5'),
    );
    expect(screen.getByTestId('test-live-counters')).toHaveTextContent('Geçti 1 · Kaldı 0 · Atlandı 0');
    expect(screen.getByRole('progressbar', { name: TESTS_PROGRESS_LABEL })).toHaveAttribute(
      'aria-valuenow',
      '1',
    );
    await waitFor(() =>
      expect(screen.getByTestId('test-run-indicator')).toHaveTextContent('Testler çalışıyor: 1/5'),
    );

    await act(async () => {
      mock.advanceTestRun();
    });
    await waitFor(() =>
      expect(screen.getByTestId('test-live-counters')).toHaveTextContent('Geçti 1 · Kaldı 1 · Atlandı 0'),
    );

    await user.click(screen.getByTestId('test-cancel-button'));
    const state = await screen.findByTestId('test-run-state');
    expect(state).toHaveAttribute('role', 'status');
    expect(state).toHaveTextContent(
      'Test çalıştırması iptal edildi — 2 test tamamlandı; kalan sonuçlar yok.',
    );
    await waitFor(() =>
      expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument(),
    );

    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 1 · Kaldı 1 · Atlandı 0');
    expect(within(summary).getByText(TESTS_SUMMARY_NOTE)).toBeInTheDocument();

    const results = await screen.findByTestId('test-results');
    const rows = within(results).getAllByRole('listitem');
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent('Import_Json_Dosyasi_Siparis_Uretir');
    expect(rows[0]).toHaveTextContent('kaldı');
    expect(rows[0]).toHaveTextContent('Assert.Equal() Failure: Values differ');
    expect(rows[0]).toHaveTextContent('tests/Siparis.Api.Tests/OrderImportServiceTests.cs:48');
    expect(rows[1]).toHaveTextContent('Musteri_VergiNo_Bos_Ise_Hata_Dondurur');
    expect(rows[1]).toHaveTextContent('geçti');

    const run = mock.getState().testRuns[0]!;
    expect(run.status).toBe('cancelled');
    expect(run.totals_passed).toBe(1);
    expect(run.totals_failed).toBe(1);
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent('Testleri yeniden çalıştır');
  });
});

describe('E-30 Testler — completed results (E-30 dolu)', () => {
  it('shows summary counts with the skipped note, failed first, exact status labels, message + location, and filters', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');

    await act(async () => {
      mock.advanceTestRunAll();
    });

    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 3 · Kaldı 1 · Atlandı 1');
    expect(within(summary).getByText(TESTS_SUMMARY_NOTE)).toBeInTheDocument();

    const results = await screen.findByTestId('test-results');
    const rows = within(results).getAllByRole('listitem');
    expect(rows).toHaveLength(5);
    // #34: failed tests grouped by test class first, with message summary + location (no AI needed).
    expect(rows[0]).toHaveTextContent('Import_Json_Dosyasi_Siparis_Uretir');
    expect(rows[0]).toHaveTextContent('kaldı');
    expect(rows[0]).toHaveTextContent('128 ms');
    expect(rows[0]).toHaveTextContent('Assert.Equal() Failure: Values differ');
    expect(rows[0]).toHaveTextContent('tests/Siparis.Api.Tests/OrderImportServiceTests.cs:48');
    expect(
      within(results).getByRole('button', { name: /OrderImportServiceTests\.cs — 1 kaldı/ }),
    ).toHaveAttribute('aria-expanded', 'true');
    // Passed and skipped are single groups ("Geçti (N)" / "Atlandı (N)"); skipped keeps its own label.
    expect(within(results).getByRole('button', { name: /^Geçti \(3\)/ })).toBeInTheDocument();
    expect(within(results).getByRole('button', { name: /^Atlandı \(1\)/ })).toBeInTheDocument();
    expect(rows[1]).toHaveTextContent('geçti');
    // Skipped has its own label and is not counted as passed.
    expect(rows[4]).toHaveTextContent('WindowsSelfTest');
    expect(rows[4]).toHaveTextContent('atlandı');
    expect(within(results).getAllByText('geçti')).toHaveLength(3);
    expect(within(results).getAllByText('kaldı')).toHaveLength(1);
    expect(within(results).getAllByText('atlandı')).toHaveLength(1);

    const filterGroup = screen.getByRole('group', { name: TESTS_FILTER_LABEL });
    await user.click(within(filterGroup).getByRole('button', { name: 'Kaldı' }));
    expect(within(screen.getByTestId('test-results')).getAllByRole('listitem')).toHaveLength(1);
    await user.click(within(filterGroup).getByRole('button', { name: 'Atlanan' }));
    const skippedOnly = within(screen.getByRole('list', { name: 'Test sonuçları' })).getAllByRole('listitem');
    expect(skippedOnly).toHaveLength(1);
    expect(skippedOnly[0]).toHaveTextContent('WindowsSelfTest');
    await user.click(within(filterGroup).getByRole('button', { name: 'Tümü' }));
    const allResults = await screen.findByTestId('test-results');
    expect(within(allResults).getAllByRole('listitem')).toHaveLength(5);

    // Clicking a row opens E-33.
    await user.click(
      within(within(allResults).getAllByRole('listitem')[0]!).getByRole('button'),
    );
    expect(await screen.findByRole('heading', { level: 1, name: TEST_DETAIL_TITLE })).toBeInTheDocument();
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Import_Json_Dosyasi_Siparis_Uretir' }),
    ).toBeInTheDocument();
    expect(screen.getByTestId('test-detail-status')).toHaveTextContent('kaldı');
    expect(screen.getByTestId('test-failure-message')).toHaveTextContent('Assert.Equal() Failure');
    expect(screen.getByTestId('test-location')).toHaveTextContent(
      'tests/Siparis.Api.Tests/OrderImportServiceTests.cs:48',
    );
  });

  it('opens the Angular failure detail with remaining steps, output excerpt and screenshot path', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests?framework=angular');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });

    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 2 · Kaldı 1 · Atlandı 1');
    const results = await screen.findByTestId('test-results');
    const rows = within(results).getAllByRole('listitem');
    expect(rows).toHaveLength(4);
    expect(rows[0]).toHaveTextContent('liste yüklenirken yükleme göstergesi görünür');
    expect(rows[0]).toHaveTextContent('kaldı');
    expect(rows[1]).toHaveTextContent('geçti');
    expect(rows[3]).toHaveTextContent('sipariş formu doğrular');
    expect(rows[3]).toHaveTextContent('atlandı');

    await user.click(within(rows[0]!).getByRole('button'));
    await screen.findByRole('heading', { level: 1, name: TEST_DETAIL_TITLE });
    expect(
      screen.getByRole('heading', { level: 2, name: 'liste yüklenirken yükleme göstergesi görünür' }),
    ).toBeInTheDocument();
    expect(screen.getByTestId('test-detail-status')).toHaveTextContent('kaldı');
    expect(screen.getByTestId('test-failure-message')).toHaveTextContent(
      "expected 'Yükleniyor…' to be visible",
    );
    expect(screen.getByTestId('test-location')).toHaveTextContent(
      'src/Siparis.Web/src/app/siparis/siparis-list.component.spec.ts:63',
    );
    const steps = screen.getByTestId('test-remaining-steps');
    expect(within(steps).getAllByRole('listitem')).toHaveLength(4);
    expect(steps).toHaveTextContent('Adım 4/7 kaldı: Sipariş listesi yüklenir');
    expect(screen.getByTestId('test-output')).toHaveTextContent('Kayıt yok');
    expect(screen.getByTestId('test-screenshot-note')).toHaveTextContent(
      'Ekran görüntüsü kaydedildi: siparis-listesi.png',
    );
    expect(screen.getByTestId('test-screenshot-path')).toHaveTextContent(
      'runs/test-run/shots/siparis-listesi.png',
    );
    expect(screen.getByTestId('test-screenshot-note').closest('div')).toHaveTextContent(
      'Hata anı ekran görüntüsü çalıştırma klasöründe saklanır.',
    );
    // #17: the screenshot is shown as an image loaded through tests.screenshot.
    expect(await screen.findByTestId('test-screenshot-image')).toHaveAttribute(
      'alt',
      'Hata anı ekran görüntüsü: liste yüklenirken yükleme göstergesi görünür',
    );
  });

  it('views an older run selected from "Son çalıştırmalar"', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    await screen.findByTestId('test-summary');
    expect(await screen.findByLabelText(TESTS_HISTORY_LABEL)).toHaveValue('test-run-1');

    // Second run: cancel after one test.
    await user.click(screen.getByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRun();
    });
    await user.click(screen.getByTestId('test-cancel-button'));
    await screen.findByTestId('test-run-state');
    await waitFor(() =>
      expect(screen.queryByTestId('test-run-indicator')).not.toBeInTheDocument(),
    );
    const select = await screen.findByLabelText(TESTS_HISTORY_LABEL);
    await waitFor(() => expect(within(select).getAllByRole('option')).toHaveLength(2));
    expect(select).toHaveValue('test-run-2');
    expect(await screen.findByTestId('test-summary')).toHaveTextContent('Geçti 1 · Kaldı 0 · Atlandı 0');

    await user.selectOptions(select, 'test-run-1');
    await waitFor(() =>
      expect(screen.getByTestId('test-summary')).toHaveTextContent('Geçti 3 · Kaldı 1 · Atlandı 1'),
    );
    const results = await screen.findByTestId('test-results');
    expect(within(results).getAllByRole('listitem')).toHaveLength(5);
  });

  it('runs and lists existing tests without any AI call (AI-less)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const seen: string[] = [];
    const originalCall = mock.call.bind(mock);
    mock.call = (request) => {
      seen.push(request.method);
      return originalCall(request);
    };
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    await screen.findByTestId('test-summary');
    expect(seen).toContain('tests.run');
    expect(seen).toContain('tests.get');
    expect(seen.some((method) => method.startsWith('ai.') || method.startsWith('fix.'))).toBe(false);
  });
});

describe('E-30 Testler — non-completed run states and errors', () => {
  it('build_failed shows the build errors + retry, and retrying runs the tests successfully', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ dotnet: 'build_failed' });
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRun();
    });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(TESTS_BUILD_FAILED_TITLE);
    expect(alert).toHaveTextContent(TESTS_BUILD_FAILED_GENERIC);
    expect(await screen.findByTestId('test-build-output')).toHaveTextContent('error CS1061');
    expect(screen.queryByTestId('test-summary')).not.toBeInTheDocument();

    mock.setTestsScenario({ dotnet: 'ok' });
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByTestId('test-running-line');
    expect(screen.getByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 0/5');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    expect(await screen.findByTestId('test-summary')).toHaveTextContent('Geçti 3 · Kaldı 1 · Atlandı 1');
  });

  it('runner_missing explains the missing .NET SDK with a retry action', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ dotnet: 'runner_missing' });
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRun();
    });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(TESTS_RUN_FAILED_TITLE);
    expect(alert).toHaveTextContent(
      'Test koşucusu çalıştırılamadı: .NET SDK bulunamadı veya test çerçevesi projede yok. Testler çalıştırılmadı.',
    );
    expect(within(alert).getByRole('button', { name: 'Yeniden dene' })).toBeEnabled();
    expect(screen.queryByTestId('tests-run-button')).not.toBeInTheDocument();
  });

  it('crashed keeps the completed results and states how many finished', async () => {
    const mock = await readyMock();
    mock.setTestsScenario({ dotnet: 'crashed' });
    const { user } = renderApp(mock, '/tests');
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });

    const state = await screen.findByTestId('test-run-state');
    expect(state).toHaveTextContent(
      'Test çalıştırması yarıda kesildi (koşucu kapandı). Tamamlanan testler: 2.',
    );
    expect(await screen.findByTestId('test-summary')).toHaveTextContent('Geçti 1 · Kaldı 1 · Atlandı 0');
    const results = await screen.findByTestId('test-results');
    expect(within(results).getAllByRole('listitem')).toHaveLength(2);
    expect(screen.getByTestId('tests-run-button')).toBeEnabled();
  });

  it('maps a start failure (already running) to Turkish copy and retries on demand', async () => {
    const mock = await readyMock();
    const { user } = renderApp(mock, '/tests');
    mock.failNext('tests.run', { code: 'TEST_RUN_ALREADY_RUNNING', message: 'already running' });
    await user.click(await screen.findByTestId('tests-run-button'));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Zaten sürmekte olan bir test çalıştırması var. Önce onu iptal edin.');
    expect(alert).not.toHaveTextContent('already running');
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(await screen.findByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 0/5');
  });

  it('shows a retryable error when discovery fails', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.failNext('tests.discover', { code: 'DB_ERROR', message: 'boom' });
    const { user } = renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Yerel veritabanı okunamadı veya yazılamadı. Yeniden deneyin.');
    expect(alert).not.toHaveTextContent('boom');
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
  });
});
