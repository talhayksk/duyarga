/**
 * E-24 (running), shell indicator and E-25 (results + evidence) — #11/#12.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import type {
  ActiveCheckClass,
  ActiveRunPrepareParams,
  Authorization,
} from '../../ipc/contract';
import { ACTIVE_STATEMENT_VERSION } from '../../ipc/contract';
import {
  ACTIVE_EVIDENCE_HIDE,
  ACTIVE_EVIDENCE_MASK_NOTE,
  ACTIVE_EVIDENCE_STEPS_LABEL,
  ACTIVE_EVIDENCE_SHOW,
  ACTIVE_RESULT_BACK,
  ACTIVE_RESULT_NEW_RUN,
  ACTIVE_RESULT_NO_FINDINGS,
  ACTIVE_RESULT_OPEN_REPORT,
  ACTIVE_RESULT_RECORD_TITLE,
  ACTIVE_RESULT_TITLE,
  ACTIVE_RUNNING_ELAPSED_LABEL,
  ACTIVE_RUNNING_FINDINGS_LABEL,
  ACTIVE_RUNNING_KEYBOARD_HINT,
  ACTIVE_RUNNING_LAST_REQUEST_LABEL,
  ACTIVE_RUNNING_NO_REQUEST_YET,
  ACTIVE_RUNNING_STOP,
  ACTIVE_RUNNING_TITLE,
  activeRateWithinLine,
  activeStoppedMessage,
  activeTopbarLabel,
} from '../../domain/activeTest';
import { forgetActiveRunSession, rememberActiveRunSession } from '../../state/activeRunHint';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';
const CLEAN = 'https://clean.example.com';

interface StartOptions {
  targets?: Array<{ origin: string; path_prefix: string }>;
  checkClasses?: ActiveCheckClass[];
  budget?: number;
  rate?: number;
  protectedPaths?: string[];
  reflectionProbes?: Array<{ path: string; param: string }>;
  complete?: boolean;
}

async function startRun(mock: ReturnType<typeof createMock>, options: StartOptions = {}) {
  await seedReady(mock);
  const workspaceId = mock.getState().activeWorkspaceId!;
  const targets = options.targets ?? [{ origin: TARGET, path_prefix: '/' }];
  const saved = await mock.call({
    id: 'auth-save',
    method: 'authorization.save',
    params: {
      targets,
      statement_version: ACTIVE_STATEMENT_VERSION,
      confirm_ownership: true,
      confirm_terms: true,
    } as unknown as Record<string, unknown>,
  });
  if ('error' in saved) throw new Error(saved.error.code);
  const authorization = saved.result as Authorization;
  const params: ActiveRunPrepareParams = {
    authorization_id: authorization.id,
    check_classes: options.checkClasses ?? ['security_headers_config', 'tls_basics'],
    budget_requests: options.budget ?? 200,
    rate_limit_per_sec: options.rate ?? 5,
    ...(options.protectedPaths ? { protected_paths: options.protectedPaths } : {}),
    ...(options.reflectionProbes ? { reflection_probes: options.reflectionProbes } : {}),
  };
  const prepared = await mock.call({
    id: 'run-prepare',
    method: 'run.prepare',
    params: params as unknown as Record<string, unknown>,
  });
  if ('error' in prepared) throw new Error(prepared.error.code);
  const approvalId = (prepared.result as { approval_id: string }).approval_id;
  const decided = await mock.call({
    id: 'approve',
    method: 'approvals.decide',
    params: { approval_id: approvalId, decision: 'approve' },
  });
  if ('error' in decided) throw new Error(decided.error.code);
  const runId = (decided.result as { active_run_id: string }).active_run_id;
  const detail = await mock.call({ id: 'run-get', method: 'run.get', params: { run_id: runId } });
  if ('error' in detail) throw new Error(detail.error.code);
  const sessionId = (detail.result as { run: { session_id: string } }).run.session_id;
  if (options.complete) mock.advanceActiveRunAll();
  return { workspaceId, authorization, runId, sessionId };
}

beforeEach(() => {
  forgetActiveRunSession();
});

describe('E-24 Aktif test çalışıyor', () => {
  it('shows live targets, counters, rate note, elapsed, findings, last request and stops in one action', async () => {
    const mock = createMock();
    const { runId } = await startRun(mock, {
      targets: [
        { origin: TARGET, path_prefix: '/' },
        { origin: CLEAN, path_prefix: '/' },
      ],
      checkClasses: ['security_headers_config', 'tls_basics'],
    });
    const { user } = renderApp(mock, `/security/active/running/${runId}`);

    const heading = await screen.findByRole('heading', { level: 1, name: ACTIVE_RUNNING_TITLE });
    await waitFor(() => expect(heading).toHaveFocus());
    const counter = await screen.findByTestId('active-requests-line');
    expect(counter).toHaveAttribute('role', 'status');
    expect(counter).toHaveTextContent('Gönderilen istek: 0 / 200');
    expect(screen.getByText(activeRateWithinLine(5))).toBeInTheDocument();
    expect(screen.getByText(new RegExp(`^${ACTIVE_RUNNING_ELAPSED_LABEL}:`))).toBeInTheDocument();
    expect(screen.getByText(`${ACTIVE_RUNNING_FINDINGS_LABEL}: 0`)).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_RUNNING_LAST_REQUEST_LABEL)).toBeInTheDocument();
    expect(screen.getByText(ACTIVE_RUNNING_NO_REQUEST_YET)).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Aktif test istek ilerlemesi' })).toHaveAttribute(
      'aria-valuenow',
      '0',
    );
    // Both authorized targets are listed.
    expect(screen.getByText(TARGET)).toBeInTheDocument();
    expect(screen.getByText(CLEAN)).toBeInTheDocument();

    const stop = screen.getByTestId('active-stop-button');
    expect(stop).toHaveTextContent(ACTIVE_RUNNING_STOP);
    expect(stop).toHaveAttribute('aria-keyshortcuts', 'Control+Shift+X Meta+Shift+X');
    expect(screen.getByText(ACTIVE_RUNNING_KEYBOARD_HINT)).toBeInTheDocument();

    // Top-bar indicator is visible while running (same numbers).
    const indicator = await screen.findByTestId('active-run-indicator');
    expect(indicator).toHaveTextContent(activeTopbarLabel(0, 200));

    // Progress event: counters, findings count (via findings.updated refresh) and last request summary.
    await act(async () => {
      mock.advanceActiveRun();
    });
    await waitFor(() => expect(counter).toHaveTextContent('Gönderilen istek: 1 / 200'));
    await waitFor(() =>
      expect(screen.getByTestId('active-run-indicator')).toHaveTextContent(
        activeTopbarLabel(1, 200),
      ),
    );
    expect(await screen.findByText('GET / → 200')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByText(`${ACTIVE_RUNNING_FINDINGS_LABEL}: 1`)).toBeInTheDocument(),
    );
    expect(screen.getByRole('progressbar', { name: 'Aktif test istek ilerlemesi' })).toHaveAttribute(
      'aria-valuenow',
      '1',
    );

    // Second request is the clean target: no additional finding.
    await act(async () => {
      mock.advanceActiveRun();
    });
    await waitFor(() => expect(counter).toHaveTextContent('Gönderilen istek: 2 / 200'));
    await waitFor(() =>
      expect(screen.getByText(`${ACTIVE_RUNNING_FINDINGS_LABEL}: 1`)).toBeInTheDocument(),
    );

    // [Durdur] is a single action: run.stop, then the fixed message on E-25.
    await user.click(screen.getByTestId('active-stop-button'));
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
    const notice = await screen.findByTestId('active-result-notice');
    expect(notice).toHaveAttribute('role', 'status');
    expect(notice).toHaveTextContent(activeStoppedMessage(2));
    expect(notice).toHaveTextContent('Durduruldu — 2 istek gönderildi; sonrasında yeni istek gönderilmedi.');
    await waitFor(() =>
      expect(screen.queryByTestId('active-run-indicator')).not.toBeInTheDocument(),
    );
    const run = mock.getState().activeRuns[0]!;
    expect(run.status).toBe('stopped');
    expect(run.stop_reason).toBe('stopped_by_user');
    expect(run.requests_sent).toBe(2);

    // E-25 record reflects the authorization, budget, stop reason and duration.
    expect(screen.getByRole('heading', { level: 2, name: ACTIVE_RESULT_RECORD_TITLE })).toBeInTheDocument();
    const record = screen.getByRole('heading', { level: 2, name: ACTIVE_RESULT_RECORD_TITLE }).closest('section')!;
    expect(within(record).getByText(`yerel kullanıcı • ${TEST_NOW_DISPLAY} • 2 hedef`)).toBeInTheDocument();
    expect(within(record).getByText('2/200')).toBeInTheDocument();
    expect(within(record).getByText('Kullanıcı durdurdu')).toBeInTheDocument();
    expect(within(record).getByText(`${TARGET} (/)`)).toBeInTheDocument();
    expect(within(record).getByText(new RegExp('Güvenlik başlıkları ve yapılandırma, TLS temelleri'))).toBeInTheDocument();
  });

  it('completes on its own when the budget is exhausted and moves to E-25 with "Bütçe doldu"', async () => {
    const mock = createMock();
    const { runId } = await startRun(mock, {
      checkClasses: ['security_headers_config', 'tls_basics'],
      budget: 1,
    });
    renderApp(mock, `/security/active/running/${runId}`);
    await screen.findByRole('heading', { level: 1, name: ACTIVE_RUNNING_TITLE });
    await screen.findByTestId('active-requests-line');

    await act(async () => {
      mock.advanceActiveRun();
    });
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
    expect(screen.queryByTestId('active-result-notice')).not.toBeInTheDocument();
    const recordTitle = await screen.findByRole('heading', {
      level: 2,
      name: ACTIVE_RESULT_RECORD_TITLE,
    });
    const record = recordTitle.closest('section')!;
    expect(within(record).getByText('1/1')).toBeInTheDocument();
    expect(within(record).getByText('Bütçe doldu')).toBeInTheDocument();
    const run = mock.getState().activeRuns[0]!;
    expect(run.status).toBe('completed');
    expect(run.stop_reason).toBe('budget_exhausted');
    expect(screen.queryByTestId('active-run-indicator')).not.toBeInTheDocument();
  });

  it('shows a retryable error when run.stop fails and keeps the run running', async () => {
    const mock = createMock();
    const { runId } = await startRun(mock);
    const { user } = renderApp(mock, `/security/active/running/${runId}`);
    await screen.findByRole('heading', { level: 1, name: ACTIVE_RUNNING_TITLE });
    await screen.findByTestId('active-requests-line');
    mock.failNext('run.stop', { code: 'INTERNAL_ERROR', message: 'boom' });
    await user.click(screen.getByTestId('active-stop-button'));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Beklenmeyen bir hata oluştu. Yeniden deneyin.');
    expect(alert).not.toHaveTextContent('boom');
    expect(mock.getState().activeRuns[0]!.status).toBe('running');
    expect(screen.getByTestId('active-requests-line')).toBeInTheDocument();
    expect(screen.getByTestId('active-stop-button')).toBeEnabled();
    await user.click(screen.getByTestId('active-stop-button'));
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
  });

  it('recovers a running run on a reloaded E-24 route through run.get', async () => {
    const mock = createMock();
    const { runId } = await startRun(mock);
    renderApp(mock, `/security/active/running/${runId}`);
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RUNNING_TITLE })).toBeInTheDocument();
    expect(await screen.findByTestId('active-requests-line')).toHaveTextContent(
      'Gönderilen istek: 0 / 200',
    );
    expect(await screen.findByText(TARGET)).toBeInTheDocument();
  });

  it('shows ACTIVE_RUN_NOT_FOUND with a link back to the scope for an unknown run id', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security/active/running/missing-run');
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RUNNING_TITLE })).toBeInTheDocument();
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Aktif test çalıştırması bulunamadı.');
    await user.click(within(alert).getByRole('button', { name: 'Kapsam ve yetkiye git' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' })).toBeInTheDocument();
  });
});

describe('E-04 shell active-run indicator', () => {
  it('recovers a running active test via run.list, updates from progress events, and stops it from the top bar', async () => {
    const mock = createMock();
    const { runId, sessionId } = await startRun(mock, {
      targets: [
        { origin: TARGET, path_prefix: '/' },
        { origin: CLEAN, path_prefix: '/' },
      ],
      checkClasses: ['security_headers_config', 'tls_basics'],
    });
    // Simulate a page reload: the in-memory store is empty, the session hint survives.
    rememberActiveRunSession(sessionId);
    const { user } = renderApp(mock, '/');

    const indicator = await screen.findByTestId('active-run-indicator');
    expect(indicator).toHaveTextContent('Aktif test: 0/200 istek');

    await act(async () => {
      mock.advanceActiveRun();
    });
    await waitFor(() => expect(indicator).toHaveTextContent('Aktif test: 1/200 istek'));

    const stop = within(indicator).getByRole('button', { name: 'Durdur' });
    expect(stop).toHaveAttribute('aria-keyshortcuts', 'Control+Shift+X Meta+Shift+X');
    await user.click(stop);
    await waitFor(() =>
      expect(screen.queryByTestId('active-run-indicator')).not.toBeInTheDocument(),
    );
    const run = mock.getState().activeRuns.find((item) => item.id === runId)!;
    expect(run.status).toBe('stopped');
    expect(run.stop_reason).toBe('stopped_by_user');
    expect(run.requests_sent).toBe(1);
  });

  it('does not call run.list when no active run was ever started (no extra requests for other flows)', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const seen: string[] = [];
    const originalCall = mock.call.bind(mock);
    mock.call = (request) => {
      seen.push(request.method);
      return originalCall(request);
    };
    renderApp(mock, '/security');
    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    await screen.findByText(/Son tarama/);
    expect(seen).not.toContain('run.list');
    expect(screen.queryByTestId('active-run-indicator')).not.toBeInTheDocument();
  });
});

describe('E-25 Aktif test sonucu ve kanıtlar', () => {
  it('lists evidenced findings, toggles evidence with repro steps and opens E-17 with the active findings', async () => {
    const mock = createMock();
    const { runId } = await startRun(mock, {
      checkClasses: ['security_headers_config'],
      complete: true,
    });
    const { user } = renderApp(mock, `/security/active/result/${runId}`);
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();

    const article = await screen.findByRole('article', {
      name: 'Eksik güvenlik başlığı: Content-Security-Policy yok',
    });
    expect(within(article).getByText('Orta')).toBeInTheDocument();
    expect(within(article).getByText('açık')).toBeInTheDocument();
    expect(within(article).getByText(`${TARGET}/`)).toBeInTheDocument();
    expect(
      within(article).getByText('Kontrol: Güvenlik başlıkları ve yapılandırma'),
    ).toBeInTheDocument();

    const toggle = within(article).getByRole('button', { name: ACTIVE_EVIDENCE_SHOW });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(within(article).queryByText(ACTIVE_EVIDENCE_MASK_NOTE)).not.toBeInTheDocument();
    await user.click(toggle);

    expect(within(article).getByRole('button', { name: ACTIVE_EVIDENCE_HIDE })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
    const evidence = within(article).getByRole('region', {
      name: /Aktif test kanıtı: Eksik güvenlik başlığı/,
    });
    expect(within(evidence).getByText('İstek özeti')).toBeInTheDocument();
    expect(within(evidence).getByText(/GET \/ HTTP\/1\.1/)).toBeInTheDocument();
    expect(within(evidence).getByText('Yanıt özeti')).toBeInTheDocument();
    expect(within(evidence).getAllByText(/Content-Security-Policy/).length).toBeGreaterThanOrEqual(1);
    expect(within(evidence).getByText(ACTIVE_EVIDENCE_STEPS_LABEL)).toBeInTheDocument();
    const steps = within(evidence).getAllByRole('listitem');
    expect(steps.length).toBeGreaterThanOrEqual(2);
    expect(steps[0]).toHaveTextContent(/^1\. /);
    expect(within(evidence).getByText(ACTIVE_EVIDENCE_MASK_NOTE)).toBeInTheDocument();

    // Toggle closes the evidence again.
    await user.click(within(article).getByRole('button', { name: ACTIVE_EVIDENCE_HIDE }));
    expect(within(article).queryByText(ACTIVE_EVIDENCE_MASK_NOTE)).not.toBeInTheDocument();

    // Record: authorization who/when/scope, budget, status, duration.
    const recordTitle = screen.getByRole('heading', { level: 2, name: ACTIVE_RESULT_RECORD_TITLE });
    const record = recordTitle.closest('section')!;
    expect(within(record).getByText(`yerel kullanıcı • ${TEST_NOW_DISPLAY} • 1 hedef`)).toBeInTheDocument();
    expect(within(record).getByText('1/200')).toBeInTheDocument();
    expect(within(record).getByText('Tamamlandı')).toBeInTheDocument();
    expect(within(record).getByText('0 sn')).toBeInTheDocument();

    // [İnteraktif raporda aç] -> E-17 renders the active finding within the decision flow.
    await user.click(screen.getByRole('button', { name: ACTIVE_RESULT_OPEN_REPORT }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
    ).toBeInTheDocument();
    const reportArticle = await screen.findByRole('article', {
      name: 'Eksik güvenlik başlığı: Content-Security-Policy yok',
    });
    expect(within(reportArticle).getByTestId('finding-origin-active')).toHaveTextContent('Aktif test');

    // [Yeni çalıştırma] is also available from E-25.
    await user.click(screen.getByRole('link', { name: 'Güvenlik' }));
    await user.click(await screen.findByRole('tab', { name: 'Yetkili aktif test' }));
    const runLink = await screen.findByRole('button', { name: 'Sonucu gör' });
    await user.click(runLink);
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: ACTIVE_RESULT_NEW_RUN })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: ACTIVE_RESULT_NEW_RUN }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Çalıştırma onayı' })).toBeInTheDocument();
  });

  it('shows the honest zero-finding line and the record for a clean run', async () => {
    const mock = createMock();
    const { runId } = await startRun(mock, {
      targets: [{ origin: CLEAN, path_prefix: '/' }],
      checkClasses: ['security_headers_config'],
      budget: 10,
      complete: true,
    });
    renderApp(mock, `/security/active/result/${runId}`);
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
    expect(await screen.findByText(ACTIVE_RESULT_NO_FINDINGS)).toBeInTheDocument();
    expect(screen.queryByRole('article')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: ACTIVE_EVIDENCE_SHOW })).not.toBeInTheDocument();
    const record = screen
      .getByRole('heading', { level: 2, name: ACTIVE_RESULT_RECORD_TITLE })
      .closest('section')!;
    expect(within(record).getByText('1/10')).toBeInTheDocument();
    expect(within(record).getByText('Tamamlandı')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: ACTIVE_RESULT_OPEN_REPORT })).toBeInTheDocument();
  });

  it('shows ACTIVE_RUN_NOT_FOUND with a retry/back option for an unknown result id', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security/active/result/missing-run');
    expect(await screen.findByRole('heading', { level: 1, name: ACTIVE_RESULT_TITLE })).toBeInTheDocument();
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Aktif test çalıştırması bulunamadı.');
    await user.click(within(alert).getByRole('button', { name: ACTIVE_RESULT_BACK }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Kapsam ve yazılı yetki' })).toBeInTheDocument();
  });
});
