/**
 * #34-FE E-30 failed-test class groups + "Geçti (N)" / "Atlandı (N)" groups,
 * and #38 UX-24/UX-29 visible kind label + chip/segment language.
 */
import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { TESTS_FILTER_LABEL, TESTS_KIND_LABEL, TESTS_SUMMARY_NOTE } from '../../domain/tests';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

describe('#34-FE E-30 failed-test class groups', () => {
  it('groups failed tests by class and collapses "Geçti (N)" / "Atlandı (N)" groups with toggles', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });

    const results = await screen.findByTestId('test-results');
    // Group heading "<Sınıf> — N kaldı" is a toggle with aria-expanded/controls.
    const failedGroup = within(results).getByRole('button', {
      name: /OrderImportServiceTests\.cs — 1 kaldı, açık/,
    });
    expect(failedGroup).toHaveAttribute('aria-expanded', 'true');
    expect(failedGroup).toHaveAttribute('aria-controls');
    expect(document.getElementById(failedGroup.getAttribute('aria-controls')!)).toBeInTheDocument();

    const passedGroup = within(results).getByRole('button', { name: /^Geçti \(3\), açık/ });
    const skippedGroup = within(results).getByRole('button', { name: /^Atlandı \(1\), açık/ });
    expect(within(results).getAllByRole('listitem')).toHaveLength(5);
    expect(screen.getByText(TESTS_SUMMARY_NOTE)).toBeInTheDocument();

    // Collapsing "Geçti (3)" removes its rows from the DOM; summary/note remain.
    await user.click(passedGroup);
    await waitFor(() => expect(passedGroup).toHaveAttribute('aria-expanded', 'false'));
    expect(passedGroup).toHaveAccessibleName(/^Geçti \(3\), daraltılmış/);
    expect(within(results).getAllByRole('listitem')).toHaveLength(2);
    expect(within(results).getByText('Import_Json_Dosyasi_Siparis_Uretir')).toBeInTheDocument();
    expect(within(results).getByText('WindowsSelfTest')).toBeInTheDocument();
    expect(screen.getByText(TESTS_SUMMARY_NOTE)).toBeInTheDocument();

    await user.click(skippedGroup);
    await waitFor(() => expect(within(results).getAllByRole('listitem')).toHaveLength(1));
    await user.click(passedGroup);
    await user.click(skippedGroup);
    expect(within(results).getAllByRole('listitem')).toHaveLength(5);
  });

  it('filters: "Kaldı" shows only failed groups, "Atlanan" renders a flat list', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    await screen.findByTestId('test-summary');

    const filterGroup = screen.getByRole('group', { name: TESTS_FILTER_LABEL });
    await user.click(within(filterGroup).getByRole('button', { name: 'Kaldı' }));
    const failedOnly = await screen.findByTestId('test-results');
    expect(within(failedOnly).getAllByRole('listitem')).toHaveLength(1);
    expect(within(failedOnly).queryByRole('button', { name: /^Geçti \(/ })).not.toBeInTheDocument();
    expect(within(failedOnly).queryByRole('button', { name: /^Atlandı \(/ })).not.toBeInTheDocument();

    await user.click(within(filterGroup).getByRole('button', { name: 'Atlanan' }));
    await waitFor(() => expect(screen.queryByTestId('test-results')).not.toBeInTheDocument());
    const flat = screen.getByRole('list', { name: 'Test sonuçları' });
    expect(within(flat).getAllByRole('listitem')).toHaveLength(1);
    expect(within(flat).getByText('WindowsSelfTest')).toBeInTheDocument();
  });
});

describe('#38 UX-24 / UX-29 E-30 filter language', () => {
  it('shows a visible "Tür:" label for the Angular kind filter and chip filters with aria-pressed', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/tests?framework=angular');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });

    const kindGroup = await screen.findByRole('group', { name: TESTS_KIND_LABEL });
    expect(within(kindGroup).getByText('Tür:')).toBeInTheDocument();
    const unit = within(kindGroup).getByRole('button', { name: 'Birim' });
    const e2e = within(kindGroup).getByRole('button', { name: 'E2E' });
    expect(unit).toHaveAttribute('aria-pressed', 'true');
    expect(e2e).toHaveAttribute('aria-pressed', 'false');
    await user.click(e2e);
    await waitFor(() => expect(e2e).toHaveAttribute('aria-pressed', 'true'));

    await user.click(screen.getByRole('tab', { name: '.NET' }));
    await user.click(await screen.findByTestId('tests-run-button'));
    await screen.findByTestId('test-running-line');
    await act(async () => {
      mock.advanceTestRunAll();
    });
    await screen.findByTestId('test-summary');
    const filterGroup = screen.getByRole('group', { name: TESTS_FILTER_LABEL });
    for (const label of ['Tümü', 'Kaldı', 'Atlanan']) {
      const chip = within(filterGroup).getByRole('button', { name: label });
      expect(chip).toHaveAttribute('aria-pressed', String(label === 'Tümü'));
    }
  });
});
