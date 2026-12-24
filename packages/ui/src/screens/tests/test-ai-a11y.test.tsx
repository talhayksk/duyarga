/**
 * Accessibility checks for the #14/#16 AI dialogs (E-31 form, E-32 files
 * approval, E-34 explanation/fix): initial focus on the heading, Tab kept
 * inside the modal, Esc dismisses (Vazgeç/İptal), labelled controls and
 * checkboxes, role=alert errors with aria-invalid/aria-describedby, diff rows
 * with markers + screen-reader words + captions (colour is never the only
 * carrier), and ≥44 px button targets (shared .btn class).
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { TestRun } from '../../ipc/contract';
import { CONTEXT_APPROVE, CONTEXT_DIALOG_TITLE } from '../../domain/decisions';
import {
  TEST_FIX_APPROVE,
  TEST_FIX_EXPECTATION_CHECKBOX,
  TEST_FIX_GUARD_BLOCKED,
  TEST_FIX_TITLE,
  TEST_GEN_EMPTY_SELECTION_ERROR,
  TEST_GEN_ENV_URL_REQUIRED_ERROR,
  TEST_GEN_SUBMIT,
  TEST_GEN_TITLE,
  TEST_WRITE_TITLE,
} from '../../domain/testAi';
import { TESTS_NOT_RUN_YET } from '../../domain/tests';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const DOTNET_FAILED_KEY =
  'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir';

async function openFixApproval(
  user: ReturnType<typeof userEvent.setup>,
  prepare?: (mock: ReturnType<typeof createMock>) => void,
) {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  const started = await mock.call({ id: 'seed', method: 'tests.run', params: { framework: 'dotnet' } });
  if ('error' in started) throw new Error(started.error.code);
  const run = (started.result as { run: TestRun }).run;
  mock.advanceTestRunAll();
  prepare?.(mock);
  renderApp(
    mock,
    `/tests/runs/${encodeURIComponent(run.id)}?test=${encodeURIComponent(DOTNET_FAILED_KEY)}`,
  );
  await screen.findByRole('heading', { level: 2, name: 'Import_Json_Dosyasi_Siparis_Uretir' });
  await user.click(screen.getByTestId('test-fix-button'));
  const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
  await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
  return { mock, dialog: await screen.findByRole('dialog', { name: TEST_FIX_TITLE }) };
}

describe('#14/#16 E-31/E-32/E-34 accessibility', () => {
  it('E-31: focus starts on the heading, controls labelled, inline validation, Tab trapped, Esc closes', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const { user } = renderApp(mock, '/tests');
    await screen.findByText(TESTS_NOT_RUN_YET);
    await user.click(screen.getByTestId('tests-generate-button'));
    const dialog = await screen.findByRole('dialog', { name: TEST_GEN_TITLE });

    const heading = within(dialog).getByRole('heading', { level: 2, name: TEST_GEN_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());

    // Labelled controls.
    expect(within(dialog).getByLabelText('HTTP yöntemi 1')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Yol 1')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Açıklama (isteğe bağlı) 1')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Test ortamı adresi')).toBeInTheDocument();
    expect(within(dialog).getByRole('heading', { level: 3, name: 'API uç noktaları' })).toBeInTheDocument();
    expect(within(dialog).getByRole('heading', { level: 3, name: 'Modüller' })).toBeInTheDocument();

    // Buttons keep the shared ≥44 px target class.
    for (const button of within(dialog).getAllByRole('button')) {
      expect(button.className).toMatch(/btn/);
    }

    // Inline validation: role=alert + aria-invalid + aria-describedby.
    await user.type(within(dialog).getByLabelText('Yol 1'), '/api/siparisler');
    await user.click(within(dialog).getByRole('button', { name: TEST_GEN_SUBMIT }));
    const envInput = within(dialog).getByLabelText('Test ortamı adresi');
    expect(envInput).toHaveAttribute('aria-invalid', 'true');
    expect(envInput.getAttribute('aria-describedby')).toContain('test-gen-env-error');
    const envError = within(dialog).getByText(TEST_GEN_ENV_URL_REQUIRED_ERROR);
    expect(envError).toHaveAttribute('id', 'test-gen-env-error');
    expect(envError).toHaveAttribute('role', 'alert');
    expect(within(dialog).getByTestId('test-gen-form-errors')).toHaveTextContent(
      'Test ortamı adresi eksik veya geçersiz.',
    );

    await user.clear(within(dialog).getByLabelText('Yol 1'));
    await user.click(within(dialog).getByRole('button', { name: TEST_GEN_SUBMIT }));
    const summary = within(dialog).getByTestId('test-gen-form-errors');
    expect(summary).toHaveAttribute('role', 'alert');
    expect(summary).toHaveTextContent(TEST_GEN_EMPTY_SELECTION_ERROR);

    // Tab stays inside the modal.
    for (let i = 0; i < 12; i += 1) {
      await user.tab();
      expect(dialog.contains(document.activeElement)).toBe(true);
    }
    // Esc closes (Vazgeç); no AI call is made.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls).toHaveLength(0);
  });

  it('E-32: focus starts on the heading, files/diff have captions + spoken words, Esc cancels', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const { user } = renderApp(mock, '/tests');
    await screen.findByText(TESTS_NOT_RUN_YET);
    await user.click(screen.getByTestId('tests-generate-button'));
    const form = await screen.findByRole('dialog', { name: TEST_GEN_TITLE });
    await user.type(within(form).getByLabelText('Yol 1'), '/api/siparisler');
    await user.type(within(form).getByLabelText('Test ortamı adresi'), 'http://localhost:5000');
    await user.click(within(form).getByRole('button', { name: TEST_GEN_SUBMIT }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const dialog = await screen.findByRole('dialog', { name: TEST_WRITE_TITLE });

    const heading = within(dialog).getByRole('heading', { level: 2, name: TEST_WRITE_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(within(dialog).getByRole('heading', { level: 3, name: 'Yazılacak dosyalar' })).toBeInTheDocument();
    expect(within(dialog).getByRole('heading', { level: 3, name: 'Dosya içerikleri ve diff' })).toBeInTheDocument();
    const diff = within(dialog).getByTestId('diff-viewer');
    const caption = diff.querySelector('caption')!;
    expect(caption.textContent).toContain('için satır satır diff');
    expect(caption.className).toContain('sr-only');
    const addRow = diff.querySelector('[data-kind="add"]') as HTMLElement;
    expect(addRow.querySelector('th')!.textContent).toContain('+');
    expect(within(addRow).getByText('Eklendi:')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().approvals[0]!.status).toBe('cancelled');
  });

  it('E-34 expectation dialog: heading focus, labelled checkbox, alert role, ≥44px buttons, Esc rejects', async () => {
    const user = userEvent.setup();
    const { mock, dialog } = await openFixApproval(user, (m) => m.setNextTestFixGuard('expectation'));
    const heading = within(dialog).getByRole('heading', { level: 2, name: TEST_FIX_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    const checkbox = within(dialog).getByLabelText(TEST_FIX_EXPECTATION_CHECKBOX);
    expect(checkbox).toHaveAttribute('type', 'checkbox');
    expect(within(dialog).getByTestId('test-fix-expectation')).toHaveAttribute('role', 'alert');
    for (const button of within(dialog).getAllByRole('button')) {
      expect(button.className).toMatch(/btn/);
    }
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().fixes.find((f) => f.fix_id === 'test-fix-1')!.state).toBe('rejected');
  });

  it('E-34 guard block variant: alert block with fixed copy and no apply button (only Vazgeç)', async () => {
    const user = userEvent.setup();
    const { dialog } = await openFixApproval(user, (m) => m.setNextTestFixGuard('blocked'));
    const block = within(dialog).getByTestId('test-fix-guard-blocked');
    expect(block).toHaveAttribute('role', 'alert');
    expect(block).toHaveTextContent(TEST_FIX_GUARD_BLOCKED);
    expect(within(dialog).queryByRole('button', { name: TEST_FIX_APPROVE })).not.toBeInTheDocument();
    // The diff table still uses markers + spoken words (non-colour).
    const diff = within(dialog).getByTestId('diff-viewer');
    expect(diff.querySelectorAll('tbody tr[data-kind="add"]').length).toBeGreaterThan(0);
    expect(diff.querySelector('tbody tr[data-kind="add"] th')!.textContent).toContain('+');
    expect(within(diff).getAllByText('Eklendi:').length).toBeGreaterThan(0);
  });
});
