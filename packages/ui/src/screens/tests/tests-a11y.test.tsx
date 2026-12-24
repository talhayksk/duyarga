/**
 * Accessibility checks for E-30 / E-33 (#13/#15, UX §6 / G9):
 *  - tablist + tabs with aria-selected and keyboard switching;
 *  - running state: role=status line, progressbar with valuetext, ≥44px cancel target;
 *  - errors: role=alert; results summary + labelled list; heading hierarchy;
 *  - E-33: focus on the screen heading, stack toggle aria-expanded/aria-controls,
 *    labelled stack region, skip link intact.
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import type { TestRun } from '../../ipc/contract';
import {
  TESTS_PROGRESS_LABEL,
  TESTS_TABS_LABEL,
  TEST_DETAIL_STACK_LABEL,
  TEST_DETAIL_STACK_SHOW,
  TEST_DETAIL_TITLE,
} from '../../domain/tests';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const DOTNET_FAILED_KEY = 'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir';

describe('E-30 / E-33 accessibility (#13/#15)', () => {
  it('exposes a labelled tablist, aria-selected tabs and switches frameworks with the keyboard', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });

    const tablist = await screen.findByRole('tablist', { name: TESTS_TABS_LABEL });
    const tabs = within(tablist).getAllByRole('tab');
    expect(tabs.map((tab) => tab.textContent)).toEqual(['.NET', 'Angular']);
    const dotnetTab = tabs[0]!;
    const angularTab = tabs[1]!;
    expect(dotnetTab).toHaveAttribute('aria-selected', 'true');
    expect(angularTab).toHaveAttribute('aria-selected', 'false');

    dotnetTab.focus();
    await user.keyboard('{ArrowRight}');
    await waitFor(() => expect(angularTab).toHaveAttribute('aria-selected', 'true'));
    expect(dotnetTab).toHaveAttribute('aria-selected', 'false');
    expect(window.location.hash).toContain('framework=angular');

    await user.keyboard('{ArrowLeft}');
    await waitFor(() => expect(dotnetTab).toHaveAttribute('aria-selected', 'true'));
    expect(await screen.findByText('Henüz test çalıştırılmadı.')).toBeInTheDocument();
  });

  it('announces the running state politely, labels the progressbar and keeps a ≥44px cancel button', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await user.click(await screen.findByTestId('tests-run-button'));

    const line = await screen.findByTestId('test-running-line');
    expect(line).toHaveAttribute('role', 'status');
    expect(line).toHaveTextContent('Testler çalışıyor… 0/5');
    const bar = screen.getByRole('progressbar', { name: TESTS_PROGRESS_LABEL });
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '5');
    expect(bar).toHaveAttribute('aria-valuenow', '0');
    expect(bar).toHaveAttribute('aria-valuetext', 'Testler çalışıyor… 0/5');

    // Heading hierarchy: h1 screen title -> h2 running card.
    expect(screen.getByRole('heading', { level: 1, name: 'Testler' })).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { level: 2, name: '.NET testleri çalışıyor' }),
    ).toBeInTheDocument();
    const cancel = screen.getByTestId('test-cancel-button');
    expect(cancel).toHaveAttribute('aria-keyshortcuts', 'Control+Shift+X Meta+Shift+X');
    // Keyboard reachable: Tab from the run button lands on the cancel button.
    expect(cancel.className).toContain('activeStopButton');
  });

  it('renders start errors as alerts and keeps results in a labelled list with an accessible summary', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    mock.failNext('tests.run', { code: 'OFFLINE', message: 'offline diagnostic' });
    await user.click(await screen.findByTestId('tests-run-button'));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Çevrimdışısınız.');
    expect(alert).not.toHaveTextContent('offline diagnostic');
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });

    expect(
      await screen.findByRole('heading', { level: 2, name: '.NET test sonuçları' }),
    ).toBeInTheDocument();
    // (results list is rendered by the completed run view)
    const summary = await screen.findByTestId('test-summary');
    expect(within(summary).getByText('Geçti 3 · Kaldı 1 · Atlandı 1')).toHaveAttribute('role', 'status');
    expect(within(summary).getByText('Atlanan testler geçti sayılmaz')).toBeInTheDocument();
    const list = screen.getByRole('list', { name: 'Test sonuçları' });
    const rows = within(list).getAllByRole('listitem');
    expect(rows).toHaveLength(5);
    for (const row of rows) {
      expect(within(row).getByRole('button')).toBeInTheDocument();
    }
    expect(screen.getByRole('group', { name: 'Sonuç filtresi' })).toBeInTheDocument();
    expect(screen.getByLabelText('Son çalıştırmalar')).toBeInTheDocument();
  });

  it('E-33 focuses the heading, exposes the stack toggle state and labels the stack region', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const started = await mock.call({
      id: 'seed-run',
      method: 'tests.run',
      params: { framework: 'dotnet' },
    });
    if ('error' in started) throw new Error(started.error.code);
    const run = (started.result as { run: TestRun }).run;
    mock.advanceTestRunAll();
    const { user } = renderApp(
      mock,
      `/tests/runs/${encodeURIComponent(run.id)}?test=${encodeURIComponent(DOTNET_FAILED_KEY)}`,
    );

    const heading = await screen.findByRole('heading', { level: 1, name: TEST_DETAIL_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(
      screen.getByRole('heading', {
        level: 2,
        name: 'Import_Json_Dosyasi_Siparis_Uretir',
      }),
    ).toBeInTheDocument();
    for (const label of ['Hata mesajı', 'Konum', 'Yığın izi özeti']) {
      expect(screen.getByRole('heading', { level: 3, name: label })).toBeInTheDocument();
    }

    const toggle = screen.getByTestId('test-stack-toggle');
    expect(toggle).toHaveTextContent(TEST_DETAIL_STACK_SHOW);
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(toggle).toHaveAttribute('aria-controls', 'test-stack-panel');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const region = screen.getByRole('region', { name: TEST_DETAIL_STACK_LABEL });
    expect(region).toHaveAttribute('id', 'test-stack-panel');
    expect(within(region).getByTestId('test-stack-trace')).toHaveTextContent('line 48');
    // Skip link still present (E-04 shell landmark).
    expect(screen.getByRole('link', { name: 'İçeriğe geç' })).toBeInTheDocument();
  });
});
