/**
 * #14 E-31 (.NET test generation form → E-13 → E-32) and E-32 generated files
 * approval → generated test run: AI invitation/disabled states, validation,
 * context manifest, deny/no writes, cancel/no writes, write + generated run,
 * TARGET_FILE_CHANGED, APPROVAL_CONTEXT_CHANGED re-prepare and error mapping.
 */
import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import {
  CONTEXT_DENIED_TOAST,
  CONTEXT_DIALOG_TITLE,
  CONTEXT_APPROVE,
} from '../../domain/decisions';
import {
  TEST_GEN_AI_INVITE,
  TEST_GEN_EMPTY_SELECTION_ERROR,
  TEST_GEN_ENDPOINT_PATH_ERROR,
  TEST_GEN_ENV_URL_INVALID_ERROR,
  TEST_GEN_ENV_URL_REQUIRED_ERROR,
  TEST_GEN_MODULE_NAME_ERROR,
  TEST_GEN_NO_PROJECT_NOTE,
  TEST_GEN_SUBMIT,
  TEST_GEN_TITLE,
  TEST_WRITE_APPROVE,
  TEST_WRITE_CANCEL,
  TEST_WRITE_CANCELLED_TOAST,
  TEST_WRITE_CONTEXT_CHANGED,
  TEST_WRITE_GENERATED_TAG,
  TEST_WRITE_NEW_PROPOSAL,
  TEST_WRITE_NEW_TAG,
  TEST_WRITE_MODIFY_TAG,
  TEST_WRITE_TARGET_CHANGED,
  TEST_WRITE_TITLE,
} from '../../domain/testAi';
import { TESTS_NOT_RUN_YET } from '../../domain/tests';
import type { MockTransport } from '../../ipc/mock/MockTransport';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const NEW_ENDPOINT_FILE = 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs';
const CSPROJ_FILE = 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj';

type User = ReturnType<typeof renderApp>['user'];

async function renderTestsAi(connect = true) {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  if (connect) mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  const rendered = renderApp(mock, '/tests');
  await screen.findByRole('heading', { level: 1, name: 'Testler' });
  await screen.findByText(TESTS_NOT_RUN_YET);
  return { mock, ...rendered };
}

async function openForm(user: User): Promise<HTMLElement> {
  await user.click(screen.getByTestId('tests-generate-button'));
  return screen.findByRole('dialog', { name: TEST_GEN_TITLE });
}

async function fillEndpoint(
  dialog: HTMLElement,
  user: User,
  options: { method?: string; path?: string; env?: string } = {},
): Promise<void> {
  if (options.method) {
    await user.selectOptions(within(dialog).getByLabelText('HTTP yöntemi 1'), options.method);
  }
  await user.type(within(dialog).getByLabelText('Yol 1'), options.path ?? '/api/siparisler');
  if (options.env !== undefined) {
    await user.type(within(dialog).getByLabelText('Test ortamı adresi'), options.env);
  }
}

async function submitForm(user: User): Promise<void> {
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: TEST_GEN_SUBMIT }));
}

async function reachContext(user: User): Promise<HTMLElement> {
  const dialog = await openForm(user);
  await fillEndpoint(dialog, user, { method: 'POST', env: 'http://localhost:5000' });
  await submitForm(user);
  return screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
}

async function reachApproval(_mock: MockTransport, user: User): Promise<HTMLElement> {
  const context = await reachContext(user);
  await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
  return screen.findByRole('dialog', { name: TEST_WRITE_TITLE });
}

describe('#14 E-31 .NET test generation — AI states and form validation', () => {
  it('without AI: "Test üret" is disabled with the "AI anahtarı bağla" invite (no form opens)', async () => {
    const { mock } = await renderTestsAi(false);
    const button = screen.getByTestId('tests-generate-button');
    expect(button).toBeDisabled();
    expect(button).toHaveTextContent('Test üret');
    expect(screen.getByText(TEST_GEN_AI_INVITE)).toBeInTheDocument();
    expect(
      within(screen.getByRole('main')).getByRole('button', { name: 'AI anahtarı bağla' }),
    ).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toBeEnabled();
    expect(mock.getState().aiCalls).toHaveLength(0);
  });

  it('shows the supported-project note (disabled) on an unsupported project', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.pythonOnly, completedScan: true });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    renderApp(mock, '/tests');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    expect(await screen.findByText(TEST_GEN_NO_PROJECT_NOTE)).toBeInTheDocument();
    expect(screen.getByTestId('tests-generate-button')).toBeDisabled();
  });

  it('validates empty selection, endpoint path, required/invalid env URL and module name inline', async () => {
    const { user } = await renderTestsAi();
    const dialog = await openForm(user);

    // Empty form → selection error; empty rows are not flagged.
    await submitForm(user);
    const alerts = within(dialog).getAllByRole('alert');
    expect(alerts.some((node) => node.textContent?.includes(TEST_GEN_EMPTY_SELECTION_ERROR))).toBe(true);
    expect(within(dialog).getByTestId('test-gen-form-errors')).toBeInTheDocument();

    // Invalid path + missing env URL.
    const pathInput = within(dialog).getByLabelText('Yol 1');
    await user.type(pathInput, 'api/siparisler');
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_ENDPOINT_PATH_ERROR)).toBeInTheDocument();
    expect(pathInput).toHaveAttribute('aria-invalid', 'true');

    await user.clear(pathInput);
    await user.type(pathInput, '/api/siparisler');
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_ENV_URL_REQUIRED_ERROR)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Test ortamı adresi')).toHaveAttribute('aria-invalid', 'true');

    const envInput = within(dialog).getByLabelText('Test ortamı adresi');
    await user.type(envInput, 'localhost:5000');
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_ENV_URL_INVALID_ERROR)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: TEST_GEN_SUBMIT })).toBeEnabled();

    // Module row with only a description → module name error; module-only selection needs no env URL.
    await user.click(within(dialog).getByRole('button', { name: 'Uç noktayı kaldır 1' }));
    await user.click(within(dialog).getByRole('button', { name: 'Modül ekle' }));
    await user.type(within(dialog).getByLabelText('Açıklama (isteğe bağlı) 1'), 'yalnız açıklama');
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_MODULE_NAME_ERROR)).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText('Modül adı 1'), 'SiparisService');
    await user.clear(envInput);
    await submitForm(user);
    expect(await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE })).toBeInTheDocument();
  });
});

describe('#14 E-31 → E-13 context approval → E-32', () => {
  it('prepare shows the E-13 manifest with selection, test env URL and project items; Esc denies and nothing is generated', async () => {
    const { mock, user } = await renderTestsAi();
    const dialog = await reachContext(user);

    expect(
      within(dialog).getByText(/Aşağıdaki içerik OpenAI sağlayıcısına gönderilecek/),
    ).toBeInTheDocument();
    const sent = within(dialog).getByRole('list', { name: 'Gönderilecek' });
    expect(sent.textContent).toContain('Seçim: 1 API uç noktası, 0 modül');
    expect(sent.textContent).toContain('Test ortamı adresi: http://localhost:5000');
    expect(sent.textContent).toContain('Test projesi: Siparis.Api.Tests');
    const notSent = within(dialog).getByRole('list', { name: 'Gönderilmeyecek' });
    expect(notSent.textContent).toContain('seçilmeyen dosyalar');
    expect(mock.getState().aiCalls).toHaveLength(1);
    expect(mock.getState().aiCalls[0]!.status).toBe('awaiting_approval');
    expect(mock.getState().generatedTests).toHaveLength(0);

    // Esc = Vazgeç: ai.decide deny; no generated row, no approval, no file.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls[0]!.status).toBe('denied');
    expect(mock.getState().generatedTests).toHaveLength(0);
    expect(mock.getState().approvals).toHaveLength(0);
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(CONTEXT_DENIED_TOAST);
  });

  it('approve → E-32 lists new/modified files with short SHA and the diff viewer (+ markers, spoken words); Vazgeç writes nothing', async () => {
    const { mock, user } = await renderTestsAi();
    const dialog = await reachApproval(mock, user);

    expect(within(dialog).getByTestId('test-write-summary')).toHaveTextContent(
      '1 yeni dosya yazılacak, 1 dosya değişecek; onaylarsan testler çalıştırılacak.',
    );
    expect(within(dialog).getByTestId('test-write-project')).toHaveTextContent(CSPROJ_FILE);
    expect(within(dialog).getByTestId('test-write-env-url')).toHaveTextContent('http://localhost:5000');
    const files = within(dialog).getByTestId('test-write-files');
    const rows = within(files).getAllByRole('listitem');
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent(NEW_ENDPOINT_FILE);
    expect(rows[0]).toHaveTextContent(TEST_WRITE_NEW_TAG);
    expect(rows[1]).toHaveTextContent(CSPROJ_FILE);
    expect(rows[1]).toHaveTextContent(TEST_WRITE_MODIFY_TAG);
    expect(rows[0]!.querySelector('[data-testid="test-write-sha"]')!.textContent).toMatch(/^[0-9a-f]{12}…$/);

    const diff = within(dialog).getByTestId('diff-viewer');
    expect(diff.querySelectorAll('[data-kind="add"]').length).toBeGreaterThan(0);
    expect(within(diff).getAllByText('Eklendi:').length).toBeGreaterThan(0);
    expect(diff.textContent).toContain('BaseAddress = new Uri("http://localhost:5000")');
    const addRow = diff.querySelector('[data-kind="add"]')!;
    expect(within(addRow as HTMLElement).getByText('Eklendi:')).toBeInTheDocument();

    // Vazgeç cancels the pending approval; no file is written and no run starts.
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_CANCEL }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().approvals[0]!.status).toBe('cancelled');
    expect(mock.getState().generatedTests[0]!.state).toBe('rejected');
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(TEST_WRITE_CANCELLED_TOAST);
  });

  it('approve writes the files, navigates to E-30 with the live generated run, then shows generated results with marking', async () => {
    const { mock, user } = await renderTestsAi();
    const dialog = await reachApproval(mock, user);
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_APPROVE }));

    const line = await screen.findByTestId('test-running-line');
    expect(line).toHaveTextContent('Testler çalışıyor… 0/1');
    expect(window.location.hash).toContain('framework=dotnet');
    expect(window.location.hash).toContain('run=test-run-1');
    expect(mock.getState().generatedTests[0]!.state).toBe('approved_written');
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toContain('class ApiEndpointTests');
    expect(mock.getMockFile(CSPROJ_FILE)).toContain('Generated\\ApiEndpointTests.cs');

    mock.advanceTestRunAll();
    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 1 · Kaldı 0 · Atlandı 0');
    const list = await screen.findByRole('list', { name: 'Test sonuçları' });
    const row = within(list).getAllByRole('listitem')[0]!;
    expect(row).toHaveTextContent('POST /api/siparisler döner');
    expect(within(row).getByTestId('test-generated-tag')).toHaveTextContent(TEST_WRITE_GENERATED_TAG);

    // Opening E-33 shows the generated marking too.
    await user.click(within(row).getByRole('button'));
    await screen.findByRole('heading', { level: 2, name: 'POST /api/siparisler döner' });
    expect(screen.getByTestId('test-generated-tag')).toHaveTextContent(TEST_WRITE_GENERATED_TAG);
  });

  it('TARGET_FILE_CHANGED shows the fixed message and only Vazgeç / Yeni öneri iste (re-runs generation)', async () => {
    const { mock, user } = await renderTestsAi();
    const dialog = await reachApproval(mock, user);
    mock.queueTestWriteTargetChanged(CSPROJ_FILE);
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_APPROVE }));

    const changed = await within(dialog).findByTestId('test-write-target-changed');
    expect(changed).toHaveTextContent(TEST_WRITE_TARGET_CHANGED);
    expect(within(dialog).queryByRole('button', { name: TEST_WRITE_APPROVE })).not.toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: TEST_WRITE_CANCEL })).toBeInTheDocument();
    expect(mock.getState().generatedTests[0]!.state).toBe('failed');
    expect(mock.getMockFile(NEW_ENDPOINT_FILE)).toBeNull();

    // "Yeni öneri iste" starts a fresh generation (E-13 again).
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_NEW_PROPOSAL }));
    const context2 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(within(context2).getByRole('button', { name: CONTEXT_APPROVE })).toBeEnabled();
    expect(mock.getState().aiCalls).toHaveLength(2);
  });

  it('APPROVAL_CONTEXT_CHANGED re-prepares a new approval and shows the refreshed content; approving then succeeds', async () => {
    const { mock, user } = await renderTestsAi();
    const dialog = await reachApproval(mock, user);
    mock.queueTestWriteContextChange(NEW_ENDPOINT_FILE);
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_APPROVE }));

    const changed = await screen.findByTestId('test-write-context-changed');
    expect(changed).toHaveTextContent(TEST_WRITE_CONTEXT_CHANGED);
    // Same generated proposal; a brand-new approval was prepared.
    expect(mock.getState().approvals).toHaveLength(2);
    expect(mock.getState().approvals[0]!.status).toBe('invalidated');
    expect(mock.getState().approvals[1]!.status).toBe('pending');
    const refreshed = screen.getByRole('dialog', { name: TEST_WRITE_TITLE });
    expect(within(refreshed).getByTestId('test-write-files')).toHaveTextContent(NEW_ENDPOINT_FILE);
    await user.click(within(refreshed).getByRole('button', { name: TEST_WRITE_APPROVE }));
    expect(await screen.findByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 0/1');
  });

  it('maps AI errors honestly: provider failure at E-13 and a failed prepare (retry works)', async () => {
    const { mock, user } = await renderTestsAi();
    // Prepare fails → error dialog with mapped copy and retry.
    mock.failNext('tests.generate.prepare', {
      code: 'AI_KEY_MISSING',
      message: 'No AI key is connected.',
    });
    const form = await openForm(user);
    await fillEndpoint(form, user, { method: 'POST', env: 'http://localhost:5000' });
    await submitForm(user);
    const errorDialog = await screen.findByRole('dialog', { name: 'Test üretilemedi' });
    const alert = within(errorDialog).getByRole('alert');
    expect(alert).toHaveTextContent('Bu işlem AI anahtarı gerektirir');
    expect(alert).not.toHaveTextContent('No AI key is connected');
    await user.click(within(errorDialog).getByRole('button', { name: 'Yeniden dene' }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });

    // Provider fails on approve → E-13 error state inside the dialog.
    mock.queueGenerationFailure('TEST_GENERATION_BAD_RESPONSE');
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const failedAlert = await within(screen.getByRole('dialog')).findByRole('alert');
    expect(failedAlert).toHaveTextContent('çalıştırılabilir test dosyası içermiyor');
    expect(within(screen.getByRole('dialog')).getByRole('button', { name: 'Kapat' })).toBeInTheDocument();
    expect(mock.getState().generatedTests).toHaveLength(0);
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
