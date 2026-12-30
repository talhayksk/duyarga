/**
 * #17 E-31 Angular e2e test generation: "Test üret" states (AI-less invite /
 * Angular project note / no "yakında"), form validation (URL + flows, add /
 * remove), E-13 manifest (flows + base URL + project) with deny, E-32 approval
 * (files, labels, diff) with cancel (no writes), approve → live generated e2e
 * run → results with "üretilen test" marking, TARGET_FILE_CHANGED,
 * APPROVAL_CONTEXT_CHANGED and mapped errors.
 */
import { describe, expect, it } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import {
  CONTEXT_APPROVE,
  CONTEXT_DENIED_TOAST,
  CONTEXT_DIALOG_TITLE,
} from '../../domain/decisions';
import {
  TEST_GEN_AI_INVITE,
  TEST_GEN_ANGULAR_NO_PROJECT_NOTE,
  TEST_GEN_E2E_ADD_FLOW,
  TEST_GEN_E2E_EMPTY_FLOWS_ERROR,
  TEST_GEN_E2E_FLOW_DESC_ERROR,
  TEST_GEN_E2E_FLOW_DESC_LABEL,
  TEST_GEN_E2E_FLOW_NAME_ERROR,
  TEST_GEN_E2E_FLOW_NAME_LABEL,
  TEST_GEN_E2E_TITLE,
  TEST_GEN_E2E_URL_INVALID_ERROR,
  TEST_GEN_E2E_URL_REQUIRED_ERROR,
  TEST_GEN_SUBMIT,
  TEST_WRITE_APPROVE,
  TEST_WRITE_CANCEL,
  TEST_WRITE_CANCELLED_TOAST,
  TEST_WRITE_CONTEXT_CHANGED,
  TEST_WRITE_E2E_BASE_URL_LABEL,
  TEST_WRITE_E2E_PROJECT_LABEL,
  TEST_WRITE_GENERATED_TAG,
  TEST_WRITE_NEW_PROPOSAL,
  TEST_WRITE_NEW_TAG,
  TEST_WRITE_TARGET_CHANGED,
  TEST_WRITE_TITLE,
} from '../../domain/testAi';
import { TESTS_NOT_RUN_YET } from '../../domain/tests';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';
import { createMock, renderApp, seedReady } from '../../test/renderApp';

const BASE_URL = 'http://localhost:4200';
const SPEC_1 = 'e2e/giris-yapip-siparis-listesini-acar.spec.ts';
const SPEC_2 = 'e2e/siparis-formu-dogrular.spec.ts';
const CONFIG_FILE = 'playwright.config.ts';
const FLOW_1 = 'Giriş yapıp sipariş listesini açar';
const DESC_1 = 'Kullanıcı giriş yapar, Siparişler menüsüne gider, liste yüklenir';
const FLOW_2 = 'Sipariş formu doğrular';
const DESC_2 = 'Form açılır, zorunlu alanlar doğrulanır';

type User = ReturnType<typeof renderApp>['user'];

async function renderAngularE2e(connect = true) {
  const mock = createMock();
  await seedReady(mock, { completedScan: true });
  if (connect) mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
  const rendered = renderApp(mock, '/tests?framework=angular&kind=e2e');
  await screen.findByRole('heading', { level: 1, name: 'Testler' });
  await screen.findByTestId('tests-angular-kind');
  return { mock, ...rendered };
}

async function openE2eForm(user: User): Promise<HTMLElement> {
  await user.click(screen.getByTestId('tests-generate-button'));
  return screen.findByRole('dialog', { name: TEST_GEN_E2E_TITLE });
}

/**
 * Long free-text values are set with a change event (keeps the jsdom suite fast).
 * #38 UX-22: each flow is a fieldset with legend "<N>. akış"; the field labels
 * are not repeated per row, so index selects the Nth fieldset's input.
 */
function flowField(
  dialog: HTMLElement,
  label: string,
  index: number,
): HTMLElement {
  return within(dialog).getAllByLabelText(label)[index - 1]!;
}

function fillFlow(dialog: HTMLElement, index: number, name: string, description: string): void {
  fireEvent.change(flowField(dialog, TEST_GEN_E2E_FLOW_NAME_LABEL, index), {
    target: { value: name },
  });
  fireEvent.change(flowField(dialog, TEST_GEN_E2E_FLOW_DESC_LABEL, index), {
    target: { value: description },
  });
}

async function fillValidForm(dialog: HTMLElement, user: User, flows = 2): Promise<void> {
  fireEvent.change(within(dialog).getByLabelText('Başlangıç adresi (URL)'), {
    target: { value: BASE_URL },
  });
  fillFlow(dialog, 1, FLOW_1, DESC_1);
  if (flows > 1) {
    await user.click(within(dialog).getByRole('button', { name: TEST_GEN_E2E_ADD_FLOW }));
    fillFlow(dialog, 2, FLOW_2, DESC_2);
  }
}

async function submitForm(user: User): Promise<void> {
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: TEST_GEN_SUBMIT }));
}

async function reachContext(user: User, flows = 2): Promise<HTMLElement> {
  const dialog = await openE2eForm(user);
  await fillValidForm(dialog, user, flows);
  await submitForm(user);
  return screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
}

async function reachApproval(user: User, flows = 2): Promise<HTMLElement> {
  const context = await reachContext(user, flows);
  await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
  return screen.findByRole('dialog', { name: TEST_WRITE_TITLE });
}

describe('#17 E-30 Angular tab — "Test üret" states', () => {
  it('without AI: "Test üret" is disabled with the "AI anahtarı bağla" invite (no "yakında" placeholder)', async () => {
    const { mock } = await renderAngularE2e(false);
    const button = screen.getByTestId('tests-generate-button');
    expect(button).toBeDisabled();
    expect(button).toHaveTextContent('Test üret');
    expect(button.textContent).not.toContain('yakında');
    expect(screen.getByText(TEST_GEN_AI_INVITE)).toBeInTheDocument();
    expect(
      within(screen.getByRole('main')).getByRole('button', { name: 'AI anahtarı bağla' }),
    ).toBeInTheDocument();
    expect(within(screen.getByRole('main')).queryByText(/yakında/)).not.toBeInTheDocument();
    expect(mock.getState().aiCalls).toHaveLength(0);
  });

  it('with AI connected it opens the E-31 Angular e2e form; a .NET-only workspace shows the no-project note', async () => {
    const { user, unmount } = await renderAngularE2e(true);
    const button = screen.getByTestId('tests-generate-button');
    expect(button).toBeEnabled();
    const dialog = await openE2eForm(user);
    expect(within(dialog).getByRole('heading', { level: 2, name: TEST_GEN_E2E_TITLE })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    unmount();

    const dotnetOnly = createMock();
    await seedReady(dotnetOnly, { workspacePath: MOCK_PATHS.cleanApi, completedScan: true });
    dotnetOnly.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    renderApp(dotnetOnly, '/tests?framework=angular');
    await screen.findByRole('heading', { level: 1, name: 'Testler' });
    await screen.findByTestId('tests-angular-kind');
    expect(await screen.findByText(TEST_GEN_ANGULAR_NO_PROJECT_NOTE)).toBeInTheDocument();
    expect(screen.getByTestId('tests-generate-button')).toBeDisabled();
  });
});

describe('#17 E-31 Angular e2e form validation', () => {
  it('validates URL and flows inline with role=alert, aria-invalid and aria-describedby; add/remove rows work', async () => {
    const { user } = await renderAngularE2e(true);
    const dialog = await openE2eForm(user);

    // Empty submit → URL required + at least one flow.
    await submitForm(user);
    const summary = within(dialog).getByTestId('test-gen-e2e-form-errors');
    expect(summary).toHaveAttribute('role', 'alert');
    expect(summary).toHaveTextContent('Başlangıç adresi eksik veya geçersiz.');
    expect(summary).toHaveTextContent(TEST_GEN_E2E_EMPTY_FLOWS_ERROR);
    const urlInput = within(dialog).getByLabelText('Başlangıç adresi (URL)');
    expect(urlInput).toHaveAttribute('aria-invalid', 'true');
    expect(urlInput.getAttribute('aria-describedby')).toContain('test-gen-e2e-url-error');
    const urlError = within(dialog).getByText(TEST_GEN_E2E_URL_REQUIRED_ERROR);
    expect(urlError).toHaveAttribute('id', 'test-gen-e2e-url-error');
    expect(urlError).toHaveAttribute('role', 'alert');

    // Invalid URL.
    await user.type(urlInput, 'localhost:4200');
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_E2E_URL_INVALID_ERROR)).toBeInTheDocument();
    expect(urlInput).toHaveAttribute('aria-invalid', 'true');
    await user.clear(urlInput);
    await user.type(urlInput, BASE_URL);

    // Touched flow with only a name → description error; name required when only description.
    const name1 = flowField(dialog, TEST_GEN_E2E_FLOW_NAME_LABEL, 1);
    const desc1 = flowField(dialog, TEST_GEN_E2E_FLOW_DESC_LABEL, 1);
    await user.type(name1, FLOW_1);
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_E2E_FLOW_DESC_ERROR)).toBeInTheDocument();
    expect(desc1).toHaveAttribute('aria-invalid', 'true');
    expect(desc1.getAttribute('aria-describedby')).toContain('test-gen-e2e-flow-0-desc-error');
    expect(within(dialog).getByTestId('test-gen-e2e-form-errors')).toHaveTextContent(
      `Akış 1: ${TEST_GEN_E2E_FLOW_DESC_ERROR}`,
    );

    await user.clear(name1);
    await user.type(desc1, DESC_1);
    await submitForm(user);
    expect(within(dialog).getByText(TEST_GEN_E2E_FLOW_NAME_ERROR)).toBeInTheDocument();
    expect(name1).toHaveAttribute('aria-invalid', 'true');
    expect(within(dialog).getByTestId('test-gen-e2e-form-errors')).toHaveTextContent(
      `Akış 1: ${TEST_GEN_E2E_FLOW_NAME_ERROR}`,
    );

    // Add a second row and remove it again; the first row keeps its values.
    await user.type(name1, FLOW_1);
    await user.click(within(dialog).getByRole('button', { name: TEST_GEN_E2E_ADD_FLOW }));
    const flowName = TEST_GEN_E2E_FLOW_NAME_LABEL;
    expect(within(dialog).getAllByLabelText(flowName)).toHaveLength(2);
    await user.type(flowField(dialog, flowName, 2), 'Silinecek akış');
    await user.click(within(dialog).getByRole('button', { name: 'Akışı kaldır 2' }));
    expect(within(dialog).getAllByLabelText(flowName)).toHaveLength(1);
    expect(flowField(dialog, flowName, 1)).toHaveValue(FLOW_1);

    // Removing the last row → empty flow error again.
    await user.click(within(dialog).getByRole('button', { name: 'Akışı kaldır 1' }));
    expect(within(dialog).queryAllByLabelText(TEST_GEN_E2E_FLOW_NAME_LABEL)).toHaveLength(0);
    await submitForm(user);
    expect(within(dialog).getByTestId('test-gen-e2e-form-errors')).toHaveTextContent(
      TEST_GEN_E2E_EMPTY_FLOWS_ERROR,
    );

    // Valid form → E-13 context dialog.
    await user.click(within(dialog).getByRole('button', { name: TEST_GEN_E2E_ADD_FLOW }));
    fillFlow(dialog, 1, FLOW_1, DESC_1);
    await submitForm(user);
    expect(await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE })).toBeInTheDocument();
  });
});

describe('#17 E-31 → E-13 context approval → E-32 (Angular e2e)', () => {
  it('prepare shows the E-13 manifest with flows, base URL and project; Esc denies and nothing is generated', async () => {
    const { mock, user } = await renderAngularE2e(true);
    const dialog = await reachContext(user);

    expect(
      within(dialog).getByText(/Aşağıdaki içerik OpenAI sağlayıcısına gönderilecek/),
    ).toBeInTheDocument();
    const sent = within(dialog).getByRole('list', { name: 'Gönderilecek' });
    expect(sent.textContent).toContain('Seçim: 2 kullanıcı akışı');
    expect(sent.textContent).toContain(`Başlangıç adresi: ${BASE_URL}`);
    expect(sent.textContent).toContain('E2E projesi: Siparis.Web');
    const notSent = within(dialog).getByRole('list', { name: 'Gönderilmeyecek' });
    expect(notSent.textContent).toContain('seçilmeyen dosyalar');
    expect(mock.getState().aiCalls).toHaveLength(1);
    expect(mock.getState().aiCalls[0]!.status).toBe('awaiting_approval');
    expect(mock.getState().generatedTests).toHaveLength(0);

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().aiCalls[0]!.status).toBe('denied');
    expect(mock.getState().generatedTests).toHaveLength(0);
    expect(mock.getState().approvals).toHaveLength(0);
    expect(mock.getMockFile(SPEC_1)).toBeNull();
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(CONTEXT_DENIED_TOAST);
  });

  it('approve → E-32 lists new e2e spec files + playwright.config.ts with SHA and diff; Vazgeç writes nothing', async () => {
    const { mock, user } = await renderAngularE2e(true);
    const dialog = await reachApproval(user);

    expect(within(dialog).getByTestId('test-write-summary')).toHaveTextContent(
      '3 yeni dosya yazılacak; onaylarsan testler çalıştırılacak.',
    );
    expect(within(dialog).getByTestId('test-write-project')).toHaveTextContent(TEST_WRITE_E2E_PROJECT_LABEL);
    expect(within(dialog).getByTestId('test-write-project')).toHaveTextContent(CONFIG_FILE);
    expect(within(dialog).getByTestId('test-write-env-url')).toHaveTextContent(TEST_WRITE_E2E_BASE_URL_LABEL);
    expect(within(dialog).getByTestId('test-write-env-url')).toHaveTextContent(BASE_URL);
    const files = within(dialog).getByTestId('test-write-files');
    const rows = within(files).getAllByRole('listitem');
    expect(rows).toHaveLength(3);
    expect(rows[0]).toHaveTextContent(SPEC_1);
    expect(rows[1]).toHaveTextContent(SPEC_2);
    expect(rows[2]).toHaveTextContent(CONFIG_FILE);
    for (const row of rows) expect(row).toHaveTextContent(TEST_WRITE_NEW_TAG);
    expect(rows[0]!.querySelector('[data-testid="test-write-sha"]')!.textContent).toMatch(/^[0-9a-f]{12}…$/);

    const diff = within(dialog).getByTestId('diff-viewer');
    expect(diff.querySelectorAll('[data-kind="add"]').length).toBeGreaterThan(0);
    expect(within(diff).getAllByText('Eklendi:').length).toBeGreaterThan(0);
    expect(diff.textContent).toContain(`baseURL: '${BASE_URL}'`);
    expect(diff.textContent).toContain("import { test, expect } from '@playwright/test';");

    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_CANCEL }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().approvals[0]!.status).toBe('cancelled');
    expect(mock.getState().generatedTests[0]!.state).toBe('rejected');
    expect(mock.getMockFile(SPEC_1)).toBeNull();
    expect(mock.getMockFile(CONFIG_FILE)).toBeNull();
    expect(mock.getState().testRuns).toHaveLength(0);
    expect(screen.getByTestId('app-announcer')).toHaveTextContent(TEST_WRITE_CANCELLED_TOAST);
  });

  it('approve writes the e2e files, shows the live run under Angular → E2E, then results with generated marking and failure detail', async () => {
    const { mock, user } = await renderAngularE2e(true);
    const dialog = await reachApproval(user);
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_APPROVE }));

    const line = await screen.findByTestId('test-running-line');
    expect(line).toHaveTextContent('Testler çalışıyor… 0/2');
    expect(window.location.hash).toContain('framework=angular');
    expect(window.location.hash).toContain('kind=e2e');
    expect(window.location.hash).toContain('run=test-run-1');
    expect(mock.getState().generatedTests[0]!.state).toBe('approved_written');
    expect(mock.getMockFile(SPEC_1)).toContain('test.describe');
    expect(mock.getMockFile(CONFIG_FILE)).toContain(`baseURL: '${BASE_URL}'`);

    mock.advanceTestRunAll();
    const summary = await screen.findByTestId('test-summary');
    expect(summary).toHaveTextContent('Geçti 1 · Kaldı 1 · Atlandı 0');
    const results = await screen.findByTestId('test-results');
    const rows = within(results).getAllByRole('listitem');
    expect(rows).toHaveLength(2);
    // Failed first, generated tag on the rows.
    expect(rows[0]).toHaveTextContent(FLOW_2);
    expect(rows[0]).toHaveTextContent('kaldı');
    expect(within(rows[0]!).getByTestId('test-generated-tag')).toHaveTextContent(TEST_WRITE_GENERATED_TAG);
    expect(rows[1]).toHaveTextContent(FLOW_1);
    expect(rows[1]).toHaveTextContent('geçti');
    expect(within(rows[1]!).getByTestId('test-generated-tag')).toHaveTextContent(TEST_WRITE_GENERATED_TAG);

    // Opening E-33 shows the e2e failure detail with remaining steps and the screenshot image.
    await user.click(within(rows[0]!).getByRole('button'));
    await screen.findByRole('heading', { level: 2, name: FLOW_2 });
    expect(screen.getByTestId('test-generated-tag')).toHaveTextContent(TEST_WRITE_GENERATED_TAG);
    expect(screen.getByTestId('test-remaining-steps')).toHaveTextContent(
      'Adım 2/2 kaldı: zorunlu alanlar doğrulanır',
    );
    expect(await screen.findByTestId('test-screenshot-image')).toHaveAttribute(
      'alt',
      `Hata anı ekran görüntüsü: ${FLOW_2}`,
    );
  });

  it('TARGET_FILE_CHANGED shows the fixed message and only Vazgeç / Yeni öneri iste (re-runs e2e generation)', async () => {
    const { mock, user } = await renderAngularE2e(true);
    const dialog = await reachApproval(user);
    mock.queueTestWriteTargetChanged(CONFIG_FILE);
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_APPROVE }));

    const changed = await within(dialog).findByTestId('test-write-target-changed');
    expect(changed).toHaveTextContent(TEST_WRITE_TARGET_CHANGED);
    expect(within(dialog).queryByRole('button', { name: TEST_WRITE_APPROVE })).not.toBeInTheDocument();
    expect(mock.getState().generatedTests[0]!.state).toBe('failed');
    expect(mock.getMockFile(CONFIG_FILE)).toBeNull();

    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_NEW_PROPOSAL }));
    const context2 = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });
    expect(within(context2).getByRole('button', { name: CONTEXT_APPROVE })).toBeEnabled();
    expect(mock.getState().aiCalls).toHaveLength(2);
    expect(mock.getState().aiCalls[1]!.status).toBe('awaiting_approval');
  });

  it('APPROVAL_CONTEXT_CHANGED re-prepares a new approval and shows the refreshed content', async () => {
    const { mock, user } = await renderAngularE2e(true);
    const dialog = await reachApproval(user);
    mock.queueTestWriteContextChange(SPEC_1);
    await user.click(within(dialog).getByRole('button', { name: TEST_WRITE_APPROVE }));

    const changed = await screen.findByTestId('test-write-context-changed');
    expect(changed).toHaveTextContent(TEST_WRITE_CONTEXT_CHANGED);
    expect(mock.getState().approvals).toHaveLength(2);
    expect(mock.getState().approvals[0]!.status).toBe('invalidated');
    expect(mock.getState().approvals[1]!.status).toBe('pending');
    const refreshed = screen.getByRole('dialog', { name: TEST_WRITE_TITLE });
    expect(within(refreshed).getByTestId('test-write-files')).toHaveTextContent(SPEC_1);
    await user.click(within(refreshed).getByRole('button', { name: TEST_WRITE_APPROVE }));
    expect(await screen.findByTestId('test-running-line')).toHaveTextContent('Testler çalışıyor… 0/2');
  });

  it('maps e2e prepare errors honestly (field-based INVALID_PARAMS, unsupported framework) and retry works', async () => {
    const { mock, user } = await renderAngularE2e(true);
    mock.failNext('tests.generate.prepare', {
      code: 'INVALID_PARAMS',
      message: 'base_url is required',
      details: { field: 'selection.base_url' },
    });
    const form = await openE2eForm(user);
    await fillValidForm(form, user, 1);
    await submitForm(user);
    const errorDialog = await screen.findByRole('dialog', { name: 'Test üretilemedi' });
    const alert = within(errorDialog).getByRole('alert');
    expect(alert).toHaveTextContent('Başlangıç adresi geçersiz veya eksik');
    expect(alert).not.toHaveTextContent('base_url is required');
    await user.click(within(errorDialog).getByRole('button', { name: 'Yeniden dene' }));
    const context = await screen.findByRole('dialog', { name: CONTEXT_DIALOG_TITLE });

    // Unsupported framework error → fixed e2e copy; provider failure at E-13 → error inside the dialog.
    mock.queueGenerationFailure('TEST_GENERATION_BAD_RESPONSE');
    await user.click(within(context).getByRole('button', { name: CONTEXT_APPROVE }));
    const failedAlert = await within(screen.getByRole('dialog')).findByRole('alert');
    expect(failedAlert).toHaveTextContent('çalıştırılabilir test dosyası içermiyor');
    expect(mock.getState().generatedTests).toHaveLength(0);
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Kapat' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    mock.failNext('tests.generate.prepare', {
      code: 'TEST_FRAMEWORK_UNSUPPORTED',
      message: 'No Angular project',
      details: { target: 'angular_e2e' },
    });
    const form2 = await openE2eForm(user);
    await fillValidForm(form2, user, 1);
    await submitForm(user);
    const unsupportedDialog = await screen.findByRole('dialog', { name: 'Test üretilemedi' });
    expect(within(unsupportedDialog).getByRole('alert')).toHaveTextContent(
      'Bu proje bir Angular projesi değil veya Angular test projesi bulunamadı.',
    );
    await user.click(within(unsupportedDialog).getByRole('button', { name: 'Kapat' }));
  });
});

describe('#17 E-30 Angular → E2E empty state', () => {
  it('shows the not-run-yet state with the E2E run button label', async () => {
    const { user } = await renderAngularE2e(true);
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
    expect(screen.getByTestId('tests-run-button')).toHaveTextContent('E2E testlerini çalıştır');
    expect(screen.getByRole('tab', { name: 'Angular' })).toHaveAttribute('aria-selected', 'true');
    expect(within(screen.getByTestId('tests-angular-kind')).getByRole('button', { name: 'E2E' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    // The E2E view still explains that generation writes Angular e2e tests.
    expect(screen.getByText(/Üretilen testler Playwright ile Angular e2e testleri/)).toBeInTheDocument();
    await user.click(screen.getByTestId('tests-kind-unit'));
    expect(await screen.findByText(TESTS_NOT_RUN_YET)).toBeInTheDocument();
  });
});
