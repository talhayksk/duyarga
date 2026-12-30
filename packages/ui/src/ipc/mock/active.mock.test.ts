import { describe, expect, it, vi } from 'vitest';
import { ACTIVE_STATEMENT_VERSION } from '../contract';
import type {
  ActiveProgressEvent,
  ActiveUpdatedEvent,
  Authorization,
  ActiveRunPrepareParams,
} from '../contract';
import { createMock, chooseWorkspace, grantConsent, TEST_NOW } from '../../test/renderApp';
import { MOCK_PATHS } from './fixtures';

const TARGET = 'https://staging.siparis.anadolulojistik.com.tr';
const CLEAN_TARGET = 'https://clean.example.com';

async function ready() {
  const mock = createMock();
  await grantConsent(mock);
  await chooseWorkspace(mock);
  return mock;
}

async function call(mock: ReturnType<typeof createMock>, method: string, params: Record<string, unknown>) {
  return mock.call({ id: `t-${method}`, method, params });
}

async function saveAuth(
  mock: ReturnType<typeof createMock>,
  targets: Array<{ origin: string; path_prefix: string }> = [{ origin: TARGET, path_prefix: '/' }],
): Promise<Authorization> {
  const res = await call(mock, 'authorization.save', {
    targets,
    statement_version: ACTIVE_STATEMENT_VERSION,
    confirm_ownership: true,
    confirm_terms: true,
  });
  if ('error' in res) throw new Error(`saveAuth failed: ${res.error.code}`);
  return res.result as Authorization;
}

async function prepare(
  mock: ReturnType<typeof createMock>,
  authorizationId: string,
  overrides: Partial<ActiveRunPrepareParams> = {},
) {
  const params: ActiveRunPrepareParams = {
    authorization_id: authorizationId,
    check_classes: ['security_headers_config'],
    budget_requests: 200,
    rate_limit_per_sec: 5,
    ...overrides,
  };
  return call(mock, 'run.prepare', params as unknown as Record<string, unknown>);
}

async function prepareAndApprove(
  mock: ReturnType<typeof createMock>,
  authorizationId: string,
  overrides: Partial<ActiveRunPrepareParams> = {},
): Promise<{ runId: string }> {
  const prepared = await prepare(mock, authorizationId, overrides);
  if ('error' in prepared) throw new Error(`prepare failed: ${prepared.error.code}`);
  const { approval_id } = prepared.result as { approval_id: string };
  const decided = await call(mock, 'approvals.decide', {
    approval_id,
    decision: 'approve',
  });
  if ('error' in decided) throw new Error(`decide failed: ${decided.error.code}`);
  const result = decided.result as { active_run_id?: string };
  if (!result.active_run_id) throw new Error('active_run_id missing');
  return { runId: result.active_run_id };
}

describe('mock active-test ring (#11/#12)', () => {
  it('authorization.get/save validate scope, statement version, confirmations and record who/when', async () => {
    const mock = await ready();
    const workspaceId = mock.getState().activeWorkspaceId!;
    const initial = await call(mock, 'authorization.get', { workspace_id: workspaceId });
    if ('error' in initial) throw new Error(initial.error.code);
    expect(initial.result).toEqual({ authorization: null, statement_version: ACTIVE_STATEMENT_VERSION });

    for (const [label, params] of [
      ['empty targets', { targets: [], statement_version: ACTIVE_STATEMENT_VERSION, confirm_ownership: true, confirm_terms: true }],
      ['bad url', { targets: [{ origin: 'ftp://x', path_prefix: '/' }], statement_version: ACTIVE_STATEMENT_VERSION, confirm_ownership: true, confirm_terms: true }],
      ['bad prefix', { targets: [{ origin: TARGET, path_prefix: 'api' }], statement_version: ACTIVE_STATEMENT_VERSION, confirm_ownership: true, confirm_terms: true }],
      ['stale statement', { targets: [{ origin: TARGET, path_prefix: '/' }], statement_version: 'old', confirm_ownership: true, confirm_terms: true }],
      ['ownership unchecked', { targets: [{ origin: TARGET, path_prefix: '/' }], statement_version: ACTIVE_STATEMENT_VERSION, confirm_ownership: false, confirm_terms: true }],
      ['terms unchecked', { targets: [{ origin: TARGET, path_prefix: '/' }], statement_version: ACTIVE_STATEMENT_VERSION, confirm_ownership: true, confirm_terms: false }],
    ] as Array<[string, Record<string, unknown>]>) {
      const res = await call(mock, 'authorization.save', params);
      expect(res, label).toMatchObject({ error: { code: 'INVALID_PARAMS' } });
    }

    const saved = await saveAuth(mock, [{ origin: TARGET, path_prefix: '/api' }]);
    expect(saved.workspace_id).toBe(workspaceId);
    expect(saved.targets).toEqual([{ origin: TARGET, path_prefix: '/api' }]);
    expect(saved.statement_version).toBe(ACTIVE_STATEMENT_VERSION);
    expect(saved.accepted_by).toBe('yerel kullanıcı');
    expect(saved.accepted_at).toBe(TEST_NOW.toISOString());
    expect(saved.scope_hash).toMatch(/^[0-9a-f]{64}$/);

    const fetched = await call(mock, 'authorization.get', { workspace_id: workspaceId });
    if ('error' in fetched) throw new Error(fetched.error.code);
    expect((fetched.result as { authorization: Authorization }).authorization).toEqual(saved);
  });

  it('scope changes invalidate the previous authorization for run.prepare', async () => {
    const mock = await ready();
    const first = await saveAuth(mock, [{ origin: TARGET, path_prefix: '/' }]);
    const second = await saveAuth(mock, [{ origin: TARGET, path_prefix: '/api' }]);
    expect(second.id).not.toBe(first.id);
    expect(second.scope_hash).not.toBe(first.scope_hash);

    const stale = await prepare(mock, first.id);
    expect(stale).toMatchObject({ error: { code: 'AUTHORIZATION_SCOPE_MISMATCH' } });
    const ok = await prepare(mock, second.id);
    expect('result' in ok).toBe(true);
  });

  it('run.prepare requires authorization and validates classes, budget, rate and conditional inputs', async () => {
    const mock = await ready();
    expect(await call(mock, 'run.prepare', { authorization_id: 'x', check_classes: ['security_headers_config'], budget_requests: 200, rate_limit_per_sec: 5 })).toMatchObject({
      error: { code: 'AUTHORIZATION_REQUIRED' },
    });

    const auth = await saveAuth(mock);
    const cases = [
      { check_classes: [], budget_requests: 200, rate_limit_per_sec: 5 },
      { check_classes: ['destructive'], budget_requests: 200, rate_limit_per_sec: 5 },
      { check_classes: ['security_headers_config'], budget_requests: 0, rate_limit_per_sec: 5 },
      { check_classes: ['security_headers_config'], budget_requests: 1001, rate_limit_per_sec: 5 },
      { check_classes: ['security_headers_config'], budget_requests: 200, rate_limit_per_sec: 0 },
      { check_classes: ['security_headers_config'], budget_requests: 200, rate_limit_per_sec: 21 },
      { check_classes: ['auth_required_probe'], budget_requests: 200, rate_limit_per_sec: 5 },
      { check_classes: ['input_reflection_probe'], budget_requests: 200, rate_limit_per_sec: 5 },
      {
        check_classes: ['auth_required_probe'],
        budget_requests: 200,
        rate_limit_per_sec: 5,
        protected_paths: ['no-slash'],
      },
      {
        check_classes: ['input_reflection_probe'],
        budget_requests: 200,
        rate_limit_per_sec: 5,
        reflection_probes: [{ path: '/a', param: '' }],
      },
    ];
    for (const params of cases) {
      expect(await prepare(mock, auth.id, params as Partial<ActiveRunPrepareParams>)).toMatchObject({
        error: { code: 'INVALID_PARAMS' },
      });
    }

    const prepared = await prepare(mock, auth.id, {
      check_classes: ['security_headers_config', 'auth_required_probe', 'input_reflection_probe'],
      protected_paths: ['/api/siparisler'],
      reflection_probes: [{ path: '/arama', param: 'q' }],
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const payload = (prepared.result as { payload: Record<string, unknown> }).payload;
    expect(payload).toMatchObject({
      authorization_id: auth.id,
      scope_hash: auth.scope_hash,
      check_classes: ['security_headers_config', 'auth_required_probe', 'input_reflection_probe'],
      budget_requests: 200,
      rate_limit_per_sec: 5,
      protected_paths: ['/api/siparisler'],
      reflection_probes: [{ path: '/arama', param: 'q' }],
      destructive_payloads: false,
      out_of_scope_requests: false,
      includes_plain_http_targets: false,
      statement_version: ACTIVE_STATEMENT_VERSION,
    });
  });

  it('approve creates a run; progress events, findings with evidence, budget stop and run.get/list', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock, [{ origin: TARGET, path_prefix: '/' }]);
    const progress: ActiveProgressEvent[] = [];
    const updates: ActiveUpdatedEvent[] = [];
    mock.subscribe((event, payload) => {
      if (event === 'evt.active.progress') progress.push(payload as ActiveProgressEvent);
      if (event === 'evt.active.updated') updates.push(payload as ActiveUpdatedEvent);
    });

    const prepared = await prepare(mock, auth.id, { budget_requests: 200 });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const { approval_id } = prepared.result as { approval_id: string };
    const decided = await call(mock, 'approvals.decide', { approval_id, decision: 'approve' });
    if ('error' in decided) throw new Error(decided.error.code);
    const runId = (decided.result as { active_run_id: string }).active_run_id;
    expect((decided.result as { approval: { kind: string; status: string } }).approval).toMatchObject({
      kind: 'active_run',
      status: 'executed',
    });
    expect(updates).toEqual([{ run_id: runId, status: 'running' }]);

    const got = await call(mock, 'run.get', { run_id: runId });
    if ('error' in got) throw new Error(got.error.code);
    const detail = got.result as {
      run: { status: string; requests_sent: number; budget_requests: number; findings_count: number; session_id: string };
      authorization: Authorization;
      findings: unknown[];
    };
    expect(detail.run).toMatchObject({
      status: 'running',
      requests_sent: 0,
      budget_requests: 200,
      findings_count: 0,
    });
    expect(detail.authorization.id).toBe(auth.id);
    expect(detail.findings).toEqual([]);

    const listed = await call(mock, 'run.list', { session_id: detail.run.session_id });
    if ('error' in listed) throw new Error(listed.error.code);
    expect((listed.result as { runs: Array<{ id: string }> }).runs.map((r) => r.id)).toEqual([runId]);
    const empty = await call(mock, 'run.list', { session_id: 'unknown-session' });
    expect((empty as { result: { runs: unknown[] } }).result.runs).toEqual([]);

    mock.advanceActiveRun();
    expect(progress).toEqual([
      {
        run_id: runId,
        requests_sent: 1,
        budget_requests: 200,
        last_request_summary: 'GET / → 200',
      },
    ]);
    expect(updates).toEqual([
      { run_id: runId, status: 'running' },
      { run_id: runId, status: 'completed' },
    ]);

    const done = await call(mock, 'run.get', { run_id: runId });
    if ('error' in done) throw new Error(done.error.code);
    const doneDetail = done.result as {
      run: { status: string; requests_sent: number; findings_count: number; last_request_summary?: string };
      findings: Array<{
        finding_id: string;
        rule_id: string;
        severity: string;
        origin: string;
        status: string;
        url: string;
        evidence: { check_class: string; method: string; reproduction_steps: string[]; request_summary: string };
      }>;
    };
    expect(doneDetail.run).toMatchObject({
      status: 'completed',
      requests_sent: 1,
      findings_count: 1,
      last_request_summary: 'GET / → 200',
    });
    expect(doneDetail.findings).toHaveLength(1);
    expect(doneDetail.findings[0]).toMatchObject({
      rule_id: 'DUY-ACT-001',
      severity: 'medium',
      origin: 'active',
      status: 'open',
      url: `${TARGET}/`,
      evidence: { check_class: 'security_headers_config', method: 'GET' },
    });
    expect(doneDetail.findings[0]!.evidence.reproduction_steps.length).toBeGreaterThanOrEqual(2);

    // The finding is in the session with additive active_evidence + url location variant
    const finding = await call(mock, 'findings.get', { finding_id: doneDetail.findings[0]!.finding_id });
    if ('error' in finding) throw new Error(finding.error.code);
    const detailFinding = finding.result as {
      origin: string;
      location: { url: string; host: string };
      active_evidence: { check_class: string };
      fix_guidance: { summary: string };
    };
    expect(detailFinding.origin).toBe('active');
    expect(detailFinding.location).toEqual({ url: `${TARGET}/`, host: 'staging.siparis.anadolulojistik.com.tr' });
    expect(detailFinding.active_evidence.check_class).toBe('security_headers_config');
    expect(detailFinding.fix_guidance.summary).toContain('Content-Security-Policy');
  });

  it('budget exhaustion completes the run with stop_reason budget_exhausted', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics'],
      budget_requests: 1,
      rate_limit_per_sec: 5,
    });
    mock.advanceActiveRun();
    const got = await call(mock, 'run.get', { run_id: runId });
    if ('error' in got) throw new Error(got.error.code);
    const run = (got.result as { run: { status: string; stop_reason?: string; requests_sent: number; budget_requests: number } }).run;
    expect(run).toMatchObject({
      status: 'completed',
      stop_reason: 'budget_exhausted',
      requests_sent: 1,
      budget_requests: 1,
    });
  });

  it('run.stop stops a running run once with stopped_by_user and is idempotent afterwards', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics'],
      budget_requests: 200,
    });
    const stopped = await call(mock, 'run.stop', { run_id: runId });
    if ('error' in stopped) throw new Error(stopped.error.code);
    const detail = stopped.result as {
      run: { status: string; stop_reason?: string; requests_sent: number; finished_at?: string };
      authorization: Authorization;
      findings: unknown[];
    };
    expect(detail.run).toMatchObject({ status: 'stopped', stop_reason: 'stopped_by_user', requests_sent: 0 });
    expect(detail.run.finished_at).toBe(TEST_NOW.toISOString());
    expect(detail.authorization.id).toBe(auth.id);

    // No further progress after stop.
    mock.advanceActiveRun();
    const again = await call(mock, 'run.stop', { run_id: runId });
    if ('error' in again) throw new Error(again.error.code);
    expect((again.result as { run: { status: string; requests_sent: number } }).run).toMatchObject({
      status: 'stopped',
      requests_sent: 0,
    });
    expect(await call(mock, 'run.stop', { run_id: 'missing' })).toMatchObject({
      error: { code: 'ACTIVE_RUN_NOT_FOUND' },
    });
    expect(await call(mock, 'run.get', { run_id: 'missing' })).toMatchObject({
      error: { code: 'ACTIVE_RUN_NOT_FOUND' },
    });
  });

  it('runtime.stopAll also stops a running active test', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics'],
    });
    const res = await call(mock, 'runtime.stopAll', {});
    if ('error' in res) throw new Error(res.error.code);
    // Round 7 (#13/#15): runtime.stopAll also reports cancelled_test_run_ids (empty here).
    expect(res.result).toEqual({
      cancelled_scan_ids: [],
      stopped_active_run_ids: [runId],
      cancelled_test_run_ids: [],
      d_stopped: false,
    });
    const got = await call(mock, 'run.get', { run_id: runId });
    if ('error' in got) throw new Error(got.error.code);
    expect((got.result as { run: { status: string; stop_reason?: string } }).run).toMatchObject({
      status: 'stopped',
      stop_reason: 'stopped_by_user',
    });
  });

  it('context change or a new authorization invalidates the pending approval', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock);
    const p1 = await prepare(mock, auth.id);
    if ('error' in p1) throw new Error(p1.error.code);
    mock.queueActiveContextChange();
    const changed = await call(mock, 'approvals.decide', {
      approval_id: (p1.result as { approval_id: string }).approval_id,
      decision: 'approve',
    });
    expect(changed).toMatchObject({ error: { code: 'APPROVAL_CONTEXT_CHANGED' } });

    const p2 = await prepare(mock, auth.id);
    if ('error' in p2) throw new Error(p2.error.code);
    await saveAuth(mock, [{ origin: TARGET, path_prefix: '/api' }]);
    const invalid = await call(mock, 'approvals.decide', {
      approval_id: (p2.result as { approval_id: string }).approval_id,
      decision: 'approve',
    });
    expect(invalid).toMatchObject({ error: { code: 'APPROVAL_CONTEXT_CHANGED' } });

    const state = mock.getState();
    expect(state.activeRuns).toEqual([]);
    expect(state.approvals.filter((a) => a.status === 'invalidated')).toHaveLength(2);
  });

  it('approvals.cancel cancels a prepared active_run approval without creating a run; reject does too', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock);
    const p1 = await prepare(mock, auth.id);
    if ('error' in p1) throw new Error(p1.error.code);
    const cancelled = await call(mock, 'approvals.cancel', {
      approval_id: (p1.result as { approval_id: string }).approval_id,
    });
    if ('error' in cancelled) throw new Error(cancelled.error.code);
    expect((cancelled.result as { approval: { status: string } }).approval.status).toBe('cancelled');
    expect(mock.getState().activeRuns).toEqual([]);
    expect(await call(mock, 'approvals.decide', {
      approval_id: (p1.result as { approval_id: string }).approval_id,
      decision: 'approve',
    })).toMatchObject({ error: { code: 'APPROVAL_ALREADY_DECIDED' } });
    expect(await call(mock, 'approvals.cancel', {
      approval_id: (p1.result as { approval_id: string }).approval_id,
    })).toMatchObject({ error: { code: 'APPROVAL_ALREADY_DECIDED' } });

    const p2 = await prepare(mock, auth.id);
    if ('error' in p2) throw new Error(p2.error.code);
    const rejected = await call(mock, 'approvals.decide', {
      approval_id: (p2.result as { approval_id: string }).approval_id,
      decision: 'reject',
    });
    if ('error' in rejected) throw new Error(rejected.error.code);
    expect((rejected.result as { approval: { status: string }; active_run_id?: string }).approval.status).toBe('rejected');
    expect((rejected.result as { active_run_id?: string }).active_run_id).toBeUndefined();
    expect(mock.getState().activeRuns).toEqual([]);
  });

  it('a clean target completes without false-positive findings; all four classes run', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock, [{ origin: CLEAN_TARGET, path_prefix: '/' }]);
    const { runId } = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics', 'auth_required_probe', 'input_reflection_probe'],
      protected_paths: ['/api/siparisler'],
      reflection_probes: [{ path: '/arama', param: 'q' }],
      budget_requests: 200,
    });
    mock.advanceActiveRunAll();
    const got = await call(mock, 'run.get', { run_id: runId });
    if ('error' in got) throw new Error(got.error.code);
    const detail = got.result as {
      run: { status: string; requests_sent: number; findings_count: number; check_classes: string[] };
      findings: unknown[];
    };
    expect(detail.run).toMatchObject({ status: 'completed', requests_sent: 4, findings_count: 0 });
    expect(detail.run.check_classes).toEqual([
      'security_headers_config',
      'tls_basics',
      'auth_required_probe',
      'input_reflection_probe',
    ]);
    expect(detail.findings).toEqual([]);
  });

  it('all four classes on the staging target produce evidenced findings with repro steps', async () => {
    const mock = await ready();
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics', 'auth_required_probe', 'input_reflection_probe'],
      protected_paths: ['/api/siparisler'],
      reflection_probes: [{ path: '/arama', param: 'q' }],
      budget_requests: 200,
    });
    mock.advanceActiveRunAll();
    const got = await call(mock, 'run.get', { run_id: runId });
    if ('error' in got) throw new Error(got.error.code);
    const detail = got.result as {
      run: { status: string; findings_count: number; requests_sent: number };
      findings: Array<{ rule_id: string; title: string; severity: string; evidence: { check_class: string; reproduction_steps: string[] } }>;
    };
    expect(detail.run).toMatchObject({ status: 'completed', findings_count: 4, requests_sent: 4 });
    expect(detail.findings.map((f) => f.rule_id)).toEqual([
      'DUY-ACT-001',
      'DUY-ACT-010',
      'DUY-ACT-020',
      'DUY-ACT-030',
    ]);
    for (const finding of detail.findings) {
      expect(finding.evidence.reproduction_steps.length).toBeGreaterThanOrEqual(2);
      expect(finding.evidence.reproduction_steps[0]).toMatch(/^1\. /);
    }
  });

  it('reports.preview/export include the active_test section with authorization, record and evidence', async () => {
    const mock = await ready();
    mock.seedCompletedScan({ workspacePath: MOCK_PATHS.siparis });
    const sessionId = mock.getState().scans[0]!.session_id;
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config'],
      budget_requests: 200,
    });
    mock.advanceActiveRun();
    expect(runId).toBeTruthy();

    const preview = await call(mock, 'reports.preview', { session_id: sessionId });
    if ('error' in preview) throw new Error(preview.error.code);
    const content = (preview.result as { content: { sections: Array<{ key: string; title: string; tables: Array<{ title: string }>; groups: Array<{ key: string; title: string; count: number; highest_severity?: string; severity_counts: Record<string, number>; status_counts?: Record<string, number>; items: Array<{ title: string; fields: Array<{ label: string; value: string }> }>; tables: unknown[] }>; items: Array<{ title: string; fields: Array<{ label: string; value: string }> }> }>; summary: { included_sections: string[]; omitted_sections: string[] } } }).content;
    const active = content.sections.find((section) => section.key === 'active_test');
    expect(active?.title).toBe('Aktif test');
    expect(content.summary.included_sections).toContain('active_test');
    expect(content.summary.omitted_sections).not.toContain('active_test');
    const runItem = active!.items[0]!;
    expect(runItem.title).toMatch(/^Aktif test: /);
    const labels = runItem.fields.map((f) => f.label);
    expect(labels).toEqual([
      'Yazılı yetki onayı',
      'Kapsam',
      'Kontrol sınıfları',
      'Bütçe kullanımı',
      'Durdurma durumu',
    ]);
    expect(runItem.fields[0]!.value).toContain('yerel kullanıcı');
    expect(runItem.fields[0]!.value).toContain('21.12.2026 14:05');
    expect(runItem.fields[1]!.value).toContain(TARGET);
    expect(runItem.fields[3]!.value).toBe('1/200');
    expect(runItem.fields[4]!.value).toBe('Tamamlandı');
    // #34/S0: the run record stays section-level; evidence items live in control-class groups.
    expect(active!.tables[0]!.title).toBe('Aktif test çalıştırmaları');
    expect(active!.groups).toHaveLength(1);
    const group = active!.groups[0]!;
    expect(group.key).toBe('active-security-headers-config');
    expect(group.title).toBe('Güvenlik başlıkları ve yapılandırma');
    expect(group.count).toBe(1);
    expect(group.highest_severity).toBe('medium');
    expect(group.severity_counts).toEqual({
      critical: 0,
      high: 0,
      medium: 1,
      low: 0,
      info: 0,
      unknown: 0,
    });
    expect(group.status_counts).toMatchObject({ open: 1 });
    expect(group.tables).toEqual([]);
    const evidenceItem = group.items[0]!;
    expect(evidenceItem.title).toContain('Kanıt:');
    const evLabels = evidenceItem.fields.map((f) => f.label);
    expect(evLabels).toEqual(
      expect.arrayContaining([
        'Önem',
        'Durum',
        'Adres',
        'Kontrol',
        'İstek özeti',
        'Yanıt özeti',
        'Yeniden üretim adımları',
      ]),
    );

    const exported = await call(mock, 'reports.export', {
      session_id: sessionId,
      format: 'markdown',
      target_path: 'C:\\Users\\kullanici\\Belgeler\\rapor.md',
    });
    if ('error' in exported) throw new Error(exported.error.code);
    const markdown = mock.getState().reportFiles.length;
    expect(markdown).toBe(1);
  });

  it('active findings can be decided in the same decision flow (leave, risk accepted, clear)', async () => {
    const mock = await ready();
    mock.seedCompletedScan({ workspacePath: MOCK_PATHS.siparis });
    const sessionId = mock.getState().scans[0]!.session_id;
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id);
    mock.advanceActiveRun();
    const detail = await call(mock, 'run.get', { run_id: runId });
    if ('error' in detail) throw new Error(detail.error.code);
    const findingId = (detail.result as { findings: Array<{ finding_id: string }> }).findings[0]!.finding_id;

    const leave = await call(mock, 'findings.decide', {
      finding_ids: [findingId],
      option: 'leave',
    });
    if ('error' in leave) throw new Error(leave.error.code);
    expect(mock.getFindingStatus(findingId)).toBe('untouched_user_decision');
    const risk = await call(mock, 'findings.decide', {
      finding_ids: [findingId],
      option: 'accept_risk',
      note: 'Kabul edildi',
    });
    if ('error' in risk) throw new Error(risk.error.code);
    expect(mock.getFindingStatus(findingId)).toBe('risk_accepted');
    const cleared = await call(mock, 'findings.clearDecision', { finding_id: findingId });
    if ('error' in cleared) throw new Error(cleared.error.code);
    expect(mock.getFindingStatus(findingId)).toBe('open');

    const counts = await call(mock, 'findings.counts', { session_id: sessionId });
    if ('error' in counts) throw new Error(counts.error.code);
    expect((counts.result as { by_origin: Record<string, number> }).by_origin.active).toBe(1);
  });

  it('AI fix without a file location returns FIX_NO_FILE_LOCATION for active findings', async () => {
    const mock = await ready();
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    const auth = await saveAuth(mock);
    const { runId } = await prepareAndApprove(mock, auth.id);
    mock.advanceActiveRun();
    const detail = await call(mock, 'run.get', { run_id: runId });
    if ('error' in detail) throw new Error(detail.error.code);
    const findingId = (detail.result as { findings: Array<{ finding_id: string }> }).findings[0]!.finding_id;
    const res = await call(mock, 'fix.prepareAi', { finding_id: findingId, mode: 'solve' });
    expect(res).toMatchObject({ error: { code: 'FIX_NO_FILE_LOCATION' } });
  });
});

describe('mock active-test deterministic clock', () => {
  it('run list ordering puts newest runs first', async () => {
    let tick = 0;
    const now = vi.fn(() => new Date(TEST_NOW.getTime() + tick * 60_000));
    const mock = createMock({ now });
    await grantConsent(mock);
    await chooseWorkspace(mock);
    const auth = await saveAuth(mock);
    const first = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics'],
    });
    await call(mock, 'run.stop', { run_id: first.runId });
    tick = 1;
    const second = await prepareAndApprove(mock, auth.id, {
      check_classes: ['security_headers_config', 'tls_basics'],
    });
    const detail = await call(mock, 'run.get', { run_id: second.runId });
    if ('error' in detail) throw new Error(detail.error.code);
    const sessionId = (detail.result as { run: { session_id: string } }).run.session_id;
    const listed = await call(mock, 'run.list', { session_id: sessionId });
    if ('error' in listed) throw new Error(listed.error.code);
    expect((listed.result as { runs: Array<{ id: string }> }).runs.map((r) => r.id)).toEqual([
      second.runId,
      first.runId,
    ]);
  });
});
