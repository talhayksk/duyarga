/**
 * BE-shaped mock behaviour for round 11 (#21/#22/#23): git.status presets,
 * GitHub auth (device flow + PAT), prepare → decide for branch/commit/push/PR,
 * GITHUB_PR_EXISTS, PR list + CI refresh matrix, auto-select plan lifecycle
 * (generate/edit/prepare/approve/reject/fail/retry/rejectAll/close/ci_watch)
 * and the emitted events.
 */
import { describe, expect, it } from 'vitest';
import type { AutoPlan, EventListener, GitStatus, PullRequestRecord } from '../contract';
import { MockTransport, type MockCiOutcome, type MockGitPreset } from './MockTransport';
import { MOCK_GIT_FILES } from './fixtures';
import { seedReady } from '../../test/renderApp';

type Result = { result?: any; error?: { code: string; details?: Record<string, unknown> } };

async function setup(options: { preset?: MockGitPreset; connected?: boolean; autoSelect?: boolean } = {}) {
  const mock = new MockTransport({ latencyMs: 0 });
  const events: Array<{ event: string; payload: unknown }> = [];
  mock.subscribe(((event: string, payload: unknown) => events.push({ event, payload })) as EventListener);
  await seedReady(mock);
  if (options.preset) mock.setGitPreset(options.preset);
  if (options.connected) mock.connectGitHub();
  if (options.autoSelect) await ok(mock, 'settings.set', { key: 'auto_select_enabled', value: true });
  const ws = mock.getState().workspaces[0]!.id;
  return { mock, events, ws };
}

async function call(mock: MockTransport, method: string, params: Record<string, unknown> = {}): Promise<Result> {
  return (await mock.call({ id: `t-${method}`, method, params })) as unknown as Result;
}

async function ok<T = any>(mock: MockTransport, method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await call(mock, method, params);
  if (response.error) throw new Error(`${method} failed: ${response.error.code}`);
  return response.result as T;
}

async function fails(mock: MockTransport, method: string, params: Record<string, unknown> = {}) {
  const response = await call(mock, method, params);
  if (!response.error) throw new Error(`${method} unexpectedly succeeded`);
  return response.error;
}

async function commitAndPush(mock: MockTransport) {
  const commit = await ok(mock, 'git.prepareCommit', {
    files: [...MOCK_GIT_FILES],
    message: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
  });
  const committed = await ok(mock, 'approvals.decide', {
    approval_id: commit.approval_id,
    decision: 'approve',
  });
  const push = await ok(mock, 'git.preparePush', {});
  const pushed = await ok(mock, 'approvals.decide', {
    approval_id: push.approval_id,
    decision: 'approve',
  });
  return { commit, push, committed, pushed };
}

async function createPr(mock: MockTransport, args: { include_evidence?: boolean } = {}) {
  await commitAndPush(mock);
  const prepared = await ok(mock, 'git.preparePr', {
    title: 'fix(guvenlik): Siparis JSON ice aktarma (CWE-502)',
    body: 'gövde',
    include_evidence: args.include_evidence !== false,
  });
  const decided = await ok(mock, 'approvals.decide', {
    approval_id: prepared.approval_id,
    decision: 'approve',
  });
  return { prepared, decided };
}

describe('mock git.status and auth (#21)', () => {
  it('reports the default GitHub workspace state, blocked reasons and presets', async () => {
    const { mock, ws } = await setup();
    let status: GitStatus = await ok(mock, 'git.status', { workspace_id: ws });
    expect(status.is_repo).toBe(true);
    expect(status.remote).toMatchObject({
      name: 'origin',
      kind: 'github',
      owner: 'anadolulojistik',
      repo: 'siparis-yonetimi',
      host: 'github.com',
    });
    expect(status.branch).toBe('duzeltme/CWE-502-order-import');
    expect(status.default_branch).toBe('main');
    expect(status.is_protected_branch).toBe(false);
    expect(status.changes).toHaveLength(3);
    expect(status.changes[0]).toMatchObject({
      path: 'src/Siparis.Api/Services/OrderImportService.cs',
      status: 'modified',
      added: 12,
      removed: 4,
    });
    expect(status.diff_summary).toEqual({ files_changed: 3, added: 14, removed: 6 });
    expect(status.suggested_commit_message).toContain('CWE-502');
    expect(status.github_connected).toBe(false);
    expect(status.auto_select_enabled).toBe(false);
    expect(status.blocked_reason).toBe('github_not_connected');

    mock.connectGitHub();
    status = await ok(mock, 'git.status', { workspace_id: ws });
    expect(status.github_connected).toBe(true);
    expect(status.blocked_reason).toBeUndefined();

    await ok(mock, 'settings.set', { key: 'auto_select_enabled', value: true });
    status = await ok(mock, 'git.status', { workspace_id: ws });
    expect(status.auto_select_enabled).toBe(true);

    const presets: Array<[MockGitPreset, Partial<GitStatus>]> = [
      ['no_repo', { is_repo: false, blocked_reason: 'not_a_git_repo' }],
      ['other_remote', { blocked_reason: 'unsupported_remote_host' }],
      ['no_remote', { blocked_reason: 'no_remote' }],
      ['clean', { changes: [] as GitStatus['changes'] }],
      ['on_main', { branch: 'main', is_protected_branch: true }],
    ];
    for (const [preset, expected] of presets) {
      mock.setGitPreset(preset);
      const presetStatus: GitStatus = await ok(mock, 'git.status', { workspace_id: ws });
      expect(presetStatus).toMatchObject(expected);
    }
    mock.setGitPreset('other_remote');
    const other = await ok(mock, 'git.status', { workspace_id: ws });
    expect(other.remote.kind).toBe('other');
    expect(other.remote.url_sanitized).toContain('gitlab.com');

    expect((await fails(mock, 'git.status', { workspace_id: '' })).code).toBe('INVALID_PARAMS');
    expect((await fails(mock, 'git.status', { workspace_id: 'nope' })).code).toBe('WORKSPACE_NOT_FOUND');
  });

  it('runs the device flow (pending → authorized), handles slow_down/expired/denied/app-not-configured and cancels', async () => {
    const { mock, events } = await setup();
    expect(await ok(mock, 'git.auth.status')).toEqual({ connected: false, app_configured: true });

    const start = await ok(mock, 'git.auth.startDeviceFlow');
    expect(start).toEqual({
      user_code: 'WDJB-MJHT',
      verification_uri: 'https://github.com/login/device',
      expires_in: 900,
      interval: 1,
    });
    expect(await ok(mock, 'git.auth.pollDeviceFlow')).toEqual({ state: 'pending' });
    const authorized = await ok(mock, 'git.auth.pollDeviceFlow');
    expect(authorized).toEqual({ state: 'authorized', login: 'elif-kaya' });
    expect(await ok(mock, 'git.auth.status')).toEqual({
      connected: true,
      method: 'app',
      login: 'elif-kaya',
      app_configured: true,
    });
    expect(events.some((item) => item.event === 'evt.git.updated')).toBe(true);

    // Scripted flows.
    mock.queueDeviceFlowPolls([{ state: 'slow_down' }, { state: 'expired' }]);
    await ok(mock, 'git.auth.startDeviceFlow');
    expect(await ok(mock, 'git.auth.pollDeviceFlow')).toEqual({ state: 'slow_down' });
    expect(await ok(mock, 'git.auth.pollDeviceFlow')).toEqual({ state: 'expired' });
    expect(await ok(mock, 'git.auth.pollDeviceFlow')).toEqual({ state: 'expired' });

    mock.queueDeviceFlowPolls([{ state: 'denied' }]);
    await ok(mock, 'git.auth.startDeviceFlow');
    expect(await ok(mock, 'git.auth.pollDeviceFlow')).toEqual({ state: 'denied' });

    mock.queueDeviceFlowPolls([{ state: 'error', error_code: 'boom' }]);
    await ok(mock, 'git.auth.startDeviceFlow');
    expect(await ok(mock, 'git.auth.pollDeviceFlow')).toEqual({ state: 'error', error_code: 'boom' });

    mock.setGitAppConfigured(false);
    expect(await ok(mock, 'git.auth.status')).toMatchObject({ app_configured: false });
    expect((await fails(mock, 'git.auth.startDeviceFlow')).code).toBe('GITHUB_APP_NOT_CONFIGURED');
  });

  it('validates PATs, never stores or echoes the token and signs out', async () => {
    const { mock } = await setup();
    expect((await fails(mock, 'git.auth.setPat', { token: '   ' })).code).toBe('INVALID_PARAMS');
    expect((await fails(mock, 'git.auth.setPat', { token: 'short' })).code).toBe('GITHUB_AUTH_FAILED');
    expect((await fails(mock, 'git.auth.setPat', { token: 'invalid-token-1234567890' })).code).toBe(
      'GITHUB_AUTH_FAILED',
    );
    const token = 'ghp_1234567890abcdefghijklmnop';
    const status = await ok(mock, 'git.auth.setPat', { token });
    expect(status).toEqual({ connected: true, method: 'pat', login: 'elif-kaya', app_configured: true });
    // The token appears nowhere in the state or in the response.
    expect(JSON.stringify(status)).not.toContain(token);
    expect(JSON.stringify(mock.getState())).not.toContain(token);

    const signedOut = await ok(mock, 'git.auth.signOut');
    expect(signedOut).toEqual({ connected: false, app_configured: true });
  });
});

describe('mock git approvals (#21/#22)', () => {
  it('creates a branch through prepareBranch → decide; rejects leave everything untouched', async () => {
    const { mock, ws } = await setup({ connected: true });
    expect((await fails(mock, 'git.prepareBranch', { name: 'bad..name' })).code).toBe('GIT_BRANCH_INVALID');
    expect(
      (await fails(mock, 'git.prepareBranch', { name: 'duzeltme/CWE-502-order-import' })).code,
    ).toBe('GIT_BRANCH_INVALID');
    const prepared = await ok(mock, 'git.prepareBranch', { name: 'duzeltme/yeni-dal' });
    expect(prepared.payload.kind).toBe('git_branch_create');
    expect(prepared.payload.name).toBe('duzeltme/yeni-dal');
    expect(prepared.payload.from_branch).toBe('duzeltme/CWE-502-order-import');
    expect(prepared.payload.statements).toContain(
      'Yapılmayacaklar: dal silme, kuvvetli push, korumalı dala doğrudan push yok.',
    );
    const rejected = await ok(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'reject',
    });
    expect(rejected.approval.status).toBe('rejected');
    expect((await ok(mock, 'git.status', { workspace_id: ws })).branch).toBe(
      'duzeltme/CWE-502-order-import',
    );

    const again = await ok(mock, 'git.prepareBranch', { name: 'duzeltme/yeni-dal' });
    const decided = await ok(mock, 'approvals.decide', {
      approval_id: again.approval_id,
      decision: 'approve',
    });
    expect(decided.git_action_id).toBeTruthy();
    const status: GitStatus = await ok(mock, 'git.status', { workspace_id: ws });
    expect(status.branch).toBe('duzeltme/yeni-dal');
    expect(status.is_protected_branch).toBe(false);
  });

  it('commits approved files only, reports context changes and commit failures', async () => {
    const { mock, ws } = await setup({ connected: true });
    expect((await fails(mock, 'git.prepareCommit', { files: [], message: 'x' })).code).toBe(
      'GIT_NOTHING_TO_COMMIT',
    );
    expect((await fails(mock, 'git.prepareCommit', { files: [MOCK_GIT_FILES[0]], message: ' ' })).code).toBe(
      'INVALID_PARAMS',
    );
    const unknownFile = await fails(mock, 'git.prepareCommit', { files: ['nope.cs'], message: 'x' });
    expect(unknownFile.code).toBe('INVALID_PARAMS');
    expect(unknownFile.details).toMatchObject({ field: 'files', reason: 'file_not_changed', file: 'nope.cs' });

    // Partial commit: only the selected file is committed.
    const partial = await ok(mock, 'git.prepareCommit', {
      files: [MOCK_GIT_FILES[0]],
      message: 'fix(guvenlik): kismi commit',
    });
    expect(partial.payload.files).toEqual([MOCK_GIT_FILES[0]]);
    expect(partial.payload.changes).toHaveLength(1);
    expect(partial.payload.diff_summary).toEqual({ files_changed: 1, added: 12, removed: 4 });
    const decided = await ok(mock, 'approvals.decide', {
      approval_id: partial.approval_id,
      decision: 'approve',
    });
    expect(decided.commit_sha).toBe('a3f9c21');
    let status: GitStatus = await ok(mock, 'git.status', { workspace_id: ws });
    expect(status.changes.map((change) => change.path)).toEqual([
      MOCK_GIT_FILES[1],
      MOCK_GIT_FILES[2],
    ]);

    // Context change (files differ at approval time).
    const stale = await ok(mock, 'git.prepareCommit', {
      files: [MOCK_GIT_FILES[1], MOCK_GIT_FILES[2]],
      message: 'fix: bayat onay',
    });
    mock.queueGitContextChange();
    const contextError = await fails(mock, 'approvals.decide', {
      approval_id: stale.approval_id,
      decision: 'approve',
    });
    expect(contextError.code).toBe('APPROVAL_CONTEXT_CHANGED');
    expect(contextError.details?.files).toEqual([MOCK_GIT_FILES[1], MOCK_GIT_FILES[2]]);
    expect((await call(mock, 'approvals.get', { approval_id: stale.approval_id })).result.status).toBe(
      'invalidated',
    );
    expect((await ok(mock, 'git.status', { workspace_id: ws })).changes).toHaveLength(2);

    // Commit failure keeps the changes and reports git output.
    mock.queueGitCommitFailure('pre-commit hook reddetti');
    const failing = await ok(mock, 'git.prepareCommit', {
      files: [MOCK_GIT_FILES[1], MOCK_GIT_FILES[2]],
      message: 'fix: deneme',
    });
    const fail = await fails(mock, 'approvals.decide', { approval_id: failing.approval_id, decision: 'approve' });
    expect(fail.code).toBe('GIT_COMMIT_FAILED');
    expect(fail.details?.output_summary).toBe('pre-commit hook reddetti');
    expect((await call(mock, 'approvals.get', { approval_id: failing.approval_id })).result.status).toBe('failed');
    expect((await ok(mock, 'git.status', { workspace_id: ws })).changes).toHaveLength(2);
  });

  it('blocks push on a protected branch, reports push failures and refuses push without a connection', async () => {
    const { mock, ws } = await setup({ preset: 'on_main', connected: true });
    const commit = await ok(mock, 'git.prepareCommit', {
      files: [...MOCK_GIT_FILES],
      message: 'fix: main',
    });
    await ok(mock, 'approvals.decide', { approval_id: commit.approval_id, decision: 'approve' });
    // BE checks the protected branch before preparing the push approval.
    const blocked = await fails(mock, 'git.preparePush', {});
    expect(blocked.code).toBe('GITHUB_PROTECTED_BRANCH');
    expect(blocked.details).toMatchObject({ branch: 'main', reason: 'default_branch' });
    expect((await ok(mock, 'git.status', { workspace_id: ws })).branch).toBe('main');

    // Feature branch + connection required.
    const second = await setup({ connected: true });
    await ok(second.mock, 'git.prepareCommit', { files: [MOCK_GIT_FILES[0]], message: 'fix: a' }).then((prep) =>
      ok(second.mock, 'approvals.decide', { approval_id: prep.approval_id, decision: 'approve' }),
    );
    second.mock.queueGitPushFailure('non-fast-forward');
    const pushOk = await ok(second.mock, 'git.preparePush', {});
    const pushFail = await fails(second.mock, 'approvals.decide', {
      approval_id: pushOk.approval_id,
      decision: 'approve',
    });
    expect(pushFail.code).toBe('GIT_PUSH_FAILED');
    expect(pushFail.details?.output_summary).toBe('non-fast-forward');

    await ok(second.mock, 'git.auth.signOut');
    expect((await fails(second.mock, 'git.preparePush', {})).code).toBe('GITHUB_NOT_CONNECTED');
  });

  it('creates the PR, reports GITHUB_PR_EXISTS with details and lists PR records', async () => {
    const { mock, ws, events } = await setup({ connected: true });
    const pr = await createPr(mock);
    expect(pr.prepared.payload.kind).toBe('git_pr_create');
    expect(pr.prepared.payload.head).toBe('duzeltme/CWE-502-order-import');
    expect(pr.prepared.payload.base).toBe('main');
    expect(pr.prepared.payload.files).toEqual([...MOCK_GIT_FILES]);
    expect(pr.prepared.payload.include_evidence).toBe(true);
    expect(pr.prepared.payload.evidence_summary).toBe('6 bulgu, 2 doğrulandı, 1 açık');
    expect(pr.decided.pr_number).toBe(42);
    expect(pr.decided.pr_id).toBe('pr-1');
    expect(pr.decided.pr_url).toBe('https://github.com/anadolulojistik/siparis-yonetimi/pull/42');

    const list = await ok(mock, 'git.prs.list', { workspace_id: ws });
    expect(list.prs).toHaveLength(1);
    expect(list.prs[0]).toMatchObject({
      id: 'pr-1',
      number: 42,
      head_branch: 'duzeltme/CWE-502-order-import',
      base_branch: 'main',
      state: 'open',
      last_ci_status: 'pending',
    });
    expect(events.some((item) => item.event === 'evt.ci.updated')).toBe(true);

    // Same branch again → GITHUB_PR_EXISTS pointing at #42.
    const second = await ok(mock, 'git.preparePr', {
      title: 'ikinci',
      body: '',
      include_evidence: false,
    });
    const exists = await fails(mock, 'approvals.decide', { approval_id: second.approval_id, decision: 'approve' });
    expect(exists.code).toBe('GITHUB_PR_EXISTS');
    expect(exists.details).toMatchObject({ pr_id: 'pr-1', pr_number: 42 });
    expect(await ok(mock, 'git.prs.list', { workspace_id: ws })).toMatchObject({ prs: [{ number: 42 }] });

    // Forced existing PR (#41) on a fresh workspace.
    const fresh = await setup({ connected: true });
    fresh.mock.queuePrExists();
    await commitAndPush(fresh.mock);
    const prepared = await ok(fresh.mock, 'git.preparePr', {
      title: 'üçüncü',
      body: '',
      include_evidence: false,
    });
    const forced = await fails(fresh.mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
    });
    expect(forced.code).toBe('GITHUB_PR_EXISTS');
    expect(forced.details).toMatchObject({ pr_id: 'pr-existing', pr_number: 41 });
    const forcedList = await ok(fresh.mock, 'git.prs.list', { workspace_id: fresh.ws });
    expect(forcedList.prs[0]).toMatchObject({ id: 'pr-existing', number: 41 });
  });

  it('refreshes CI through the pending / passed / failed / unknown matrix and emits evt.ci.updated', async () => {
    const { mock, events } = await setup({ connected: true });
    const { decided } = await createPr(mock);
    const prId = decided.pr_id as string;

    const refresh = async (outcome: MockCiOutcome): Promise<PullRequestRecord> => {
      mock.queueCiOutcome(outcome);
      return ok<PullRequestRecord>(mock, 'git.pr.refreshCi', { pr_id: prId });
    };
    const pending = await refresh('pending');
    expect(pending.last_ci_status).toBe('pending');
    expect(pending.last_ci_summary?.overall).toBe('pending');

    const passed = await refresh('passed');
    expect(passed.last_ci_status).toBe('passed');
    expect(passed.last_ci_summary?.checks).toHaveLength(4);
    expect(passed.last_ci_summary?.checks.every((check) => check.conclusion === 'success')).toBe(true);

    const failed = await refresh('failed');
    expect(failed.last_ci_status).toBe('failed');
    expect(failed.last_ci_summary).toMatchObject({
      overall: 'failed',
      failed_step_name: 'Testleri çalıştır (.NET)',
      failed_step_url: 'https://github.com/anadolulojistik/siparis-yonetimi/actions/runs/1042/job/67890',
      failed_step_summary: '1 test kaldı: Import_Json_Dosyasi_Siparis_Uretir',
    });

    // 'unknown' keeps the last known status and records the error in the summary.
    const before = failed.last_ci_checked_at;
    const unknown = await refresh('unknown');
    expect(unknown.last_ci_status).toBe('failed');
    expect(unknown.last_ci_checked_at).toBe(before);
    expect(unknown.last_ci_summary?.overall).toBe('unknown');
    expect(unknown.last_ci_summary?.error).toContain('Bağlantı kurulamadı');

    const ciEvents = events.filter((item) => item.event === 'evt.ci.updated');
    expect(ciEvents.length).toBeGreaterThanOrEqual(5);
    expect(ciEvents.at(-1)?.payload).toEqual({ pr_id: prId, last_ci_status: 'failed' });

    expect((await fails(mock, 'git.pr.refreshCi', { pr_id: 'nope' })).code).toBe('NOT_FOUND');
    expect((await fails(mock, 'git.pr.refreshCi', { pr_id: '' })).code).toBe('INVALID_PARAMS');
  });
});

describe('mock auto-select plan (#23)', () => {
  it('is refused while the mode is off, generates without a connection like the BE and handles the clean tree', async () => {
    const off = await setup({ connected: true });
    expect((await fails(off.mock, 'autoPlan.generate', {})).code).toBe('AUTO_SELECT_DISABLED');

    // BE generates the plan from the workspace snapshot; GitHub is only needed at push/PR prepare time.
    const noConn = await setup({ autoSelect: true });
    const noConnPlan: AutoPlan = await ok(noConn.mock, 'autoPlan.generate', {});
    expect(noConnPlan.state).toBe('proposed');
    expect(noConnPlan.steps[1]?.state).toBe('awaiting_approval');

    const clean = await setup({ preset: 'clean', connected: true, autoSelect: true });
    const plan: AutoPlan = await ok(clean.mock, 'autoPlan.generate', {});
    expect(plan.state).toBe('completed');
    expect(plan.close_reason).toBe('nothing_to_do');
    expect(plan.steps.map((step) => step.kind)).toEqual([
      'branch_create',
      'commit',
      'push',
      'pr_create',
      'ci_watch',
    ]);
    expect(plan.steps.every((step) => step.state === 'skipped')).toBe(true);
    // Clean preset is on a feature branch: branch step says so, the rest are clean-tree skips.
    expect(plan.steps[0]?.params.reason).toBe('already_on_feature_branch');
    expect(plan.steps.slice(1).every((step) => step.params.reason === 'working_tree_clean')).toBe(true);
    expect(clean.events.some((item) => item.event === 'evt.autoPlan.updated')).toBe(true);
  });

  it('generates deterministic plans for a feature branch vs the protected main branch', async () => {
    const { mock, ws, events } = await setup({ connected: true, autoSelect: true });
    const plan: AutoPlan = await ok(mock, 'autoPlan.generate', {});
    expect(plan).toMatchObject({
      id: 'plan-1',
      workspace_id: ws,
      state: 'proposed',
      steps: expect.any(Array),
    });
    expect(plan.base_head_sha).toBe('base-0000000');
    expect(plan.steps).toHaveLength(5);
    expect(plan.steps.map((step) => step.ord)).toEqual([1, 2, 3, 4, 5]);
    // Step 1 skipped on a feature branch (BE machine reason code).
    expect(plan.steps[0]).toMatchObject({ kind: 'branch_create', state: 'skipped' });
    expect(plan.steps[0]?.params.reason).toBe('already_on_feature_branch');
    expect(plan.steps[1]).toMatchObject({ kind: 'commit', state: 'awaiting_approval' });
    expect(plan.steps[1]?.params.files).toEqual([...MOCK_GIT_FILES]);
    expect(plan.steps[1]?.params.message).toContain('CWE-502');
    expect(plan.steps[1]?.params.branch).toBeUndefined();
    expect(plan.steps[2]).toMatchObject({ kind: 'push', state: 'awaiting_approval' });
    expect(plan.steps[2]?.params).toMatchObject({
      branch: 'duzeltme/CWE-502-order-import',
      remote: 'origin',
    });
    expect(plan.steps[3]).toMatchObject({ kind: 'pr_create', state: 'awaiting_approval' });
    expect(plan.steps[3]?.params.include_evidence).toBe(true);
    expect(plan.steps[3]?.params.base).toBe('main');
    expect(plan.steps[3]?.params.branch).toBeUndefined();
    expect(plan.steps[4]).toMatchObject({ kind: 'ci_watch', state: 'awaiting_approval' });
    expect(events.some((item) => item.event === 'evt.autoPlan.updated')).toBe(true);

    expect(await ok(mock, 'autoPlan.get', { plan_id: 'plan-1' })).toEqual(plan);
    expect((await fails(mock, 'autoPlan.get', { plan_id: 'nope' })).code).toBe('AUTO_PLAN_NOT_FOUND');

    // Steps must be prepared in order: a later step cannot be prepared before an earlier one succeeded.
    expect((await fails(mock, 'autoPlan.prepareStep', { step_id: plan.steps[2]!.id })).code).toBe(
      'AUTO_PLAN_INVALID_STATE',
    );

    // On main the branch step is actionable.
    const main = await setup({ preset: 'on_main', connected: true, autoSelect: true });
    const mainPlan: AutoPlan = await ok(main.mock, 'autoPlan.generate', {});
    expect(mainPlan.steps[0]).toMatchObject({ kind: 'branch_create', state: 'awaiting_approval' });
    expect(mainPlan.steps[0]?.params.branch).toBe('duzeltme/cwe-502-siparis-json-ice-aktarma');
    expect(mainPlan.steps[2]?.params.branch).toBe('duzeltme/cwe-502-siparis-json-ice-aktarma');
    expect(
      (await fails(main.mock, 'autoPlan.editStep', {
        step_id: mainPlan.steps[0]!.id,
        params: { branch: 'bad..name' },
      })).code,
    ).toBe('GIT_BRANCH_INVALID');
  });

  it('edits step params, validates per kind and cancels a pending step approval on edit', async () => {
    const { mock } = await setup({ connected: true, autoSelect: true });
    const plan: AutoPlan = await ok(mock, 'autoPlan.generate', {});
    const commit = plan.steps[1]!;
    const ci = plan.steps[4]!;

    // Invalid edits.
    expect(
      (await fails(mock, 'autoPlan.editStep', { step_id: commit.id, params: { message: ' ' } })).code,
    ).toBe('INVALID_PARAMS');
    expect(
      (await fails(mock, 'autoPlan.editStep', { step_id: commit.id, params: { files: ['yok.cs'] } })).code,
    ).toBe('INVALID_PARAMS');
    // A skipped step cannot be edited.
    expect(
      (await fails(mock, 'autoPlan.editStep', { step_id: plan.steps[0]!.id, params: { branch: 'yeni-dal' } })).code,
    ).toBe('AUTO_PLAN_INVALID_STATE');
    expect(
      (await fails(mock, 'autoPlan.editStep', { step_id: ci.id, params: {} })).code,
    ).toBe('AUTO_PLAN_INVALID_STATE');
    expect(
      (await fails(mock, 'autoPlan.prepareStep', { step_id: ci.id })).code,
    ).toBe('AUTO_PLAN_INVALID_STATE');
    expect(
      (await fails(mock, 'autoPlan.editStep', { step_id: 'nope', params: {} })).code,
    ).toBe('AUTO_PLAN_NOT_FOUND');

    // Prepare, then edit → the pending approval is cancelled and params are updated.
    const prepared = await ok(mock, 'autoPlan.prepareStep', { step_id: commit.id });
    expect(prepared).toMatchObject({ step_id: commit.id, plan_id: plan.id, kind: 'commit' });
    // BE returns the updated step DTO from editStep.
    const editedStep = await ok(mock, 'autoPlan.editStep', {
      step_id: commit.id,
      params: { message: 'fix(guvenlik): yeni mesaj', files: [MOCK_GIT_FILES[0], MOCK_GIT_FILES[1]] },
    });
    expect(editedStep.id).toBe(commit.id);
    expect(editedStep.params_edited).toBe(true);
    expect(editedStep.state).toBe('awaiting_approval');
    expect(editedStep.params.message).toBe('fix(guvenlik): yeni mesaj');
    expect(editedStep.params.files).toEqual([MOCK_GIT_FILES[0], MOCK_GIT_FILES[1]]);
    expect(editedStep.approval_id).toBeUndefined();
    const cancelled = await call(mock, 'approvals.get', { approval_id: prepared.approval_id });
    expect(cancelled.result.status).toBe('cancelled');
  });

  it('runs the step-by-step approval flow and completes ci_watch after a failed CI refresh', async () => {
    const { mock } = await setup({ connected: true, autoSelect: true });
    const plan: AutoPlan = await ok(mock, 'autoPlan.generate', {});
    const [branch, commit, push, pr, ci] = plan.steps;

    // Approve commit.
    const commitPrep = await ok(mock, 'autoPlan.prepareStep', { step_id: commit!.id });
    expect(commitPrep.payload.kind).toBe('git_commit');
    expect(commitPrep.payload.files).toEqual([...MOCK_GIT_FILES]);
    const commitDecided = await ok(mock, 'approvals.decide', {
      approval_id: commitPrep.approval_id,
      decision: 'approve',
    });
    expect(commitDecided).toMatchObject({ plan_id: plan.id, step_id: commit!.id, commit_sha: 'a3f9c21' });
    let current: AutoPlan = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.state).toBe('in_progress');
    expect(current.steps[1]).toMatchObject({
      state: 'succeeded',
      result_summary: 'Commit oluşturuldu: a3f9c21 (duzeltme/CWE-502-order-import)',
    });
    expect(current.steps[0]!.state).toBe('skipped');

    // Approve push.
    const pushPrep = await ok(mock, 'autoPlan.prepareStep', { step_id: push!.id });
    expect(pushPrep.payload).toMatchObject({ kind: 'git_push', commit_sha: 'a3f9c21' });
    const pushDecided = await ok(mock, 'approvals.decide', {
      approval_id: pushPrep.approval_id,
      decision: 'approve',
    });
    expect(pushDecided.step_id).toBe(push!.id);
    current = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.steps[2]).toMatchObject({
      state: 'succeeded',
      result_summary: 'Push tamamlandı: duzeltme/CWE-502-order-import → origin',
    });

    // Approve PR → ci_watch starts running with the PR id.
    const prPrep = await ok(mock, 'autoPlan.prepareStep', { step_id: pr!.id });
    expect(prPrep.payload).toMatchObject({ kind: 'git_pr_create', include_evidence: true });
    const prDecided = await ok(mock, 'approvals.decide', {
      approval_id: prPrep.approval_id,
      decision: 'approve',
    });
    expect(prDecided).toMatchObject({ pr_number: 42, step_id: pr!.id });
    current = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.steps[3]).toMatchObject({ state: 'succeeded', result_summary: 'PR açıldı: #42 — https://github.com/anadolulojistik/siparis-yonetimi/pull/42' });
    expect(current.steps[4]).toMatchObject({ state: 'running' });
    expect(current.steps[4]?.params.pr_id).toBe('pr-1');
    expect(current.steps[4]?.id).toBe(ci!.id);

    // CI still pending keeps the plan in progress; failed completes the watch step.
    mock.queueCiOutcome('pending');
    await ok(mock, 'git.pr.refreshCi', { pr_id: 'pr-1' });
    current = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.steps[4]!.state).toBe('running');

    mock.queueCiOutcome('failed');
    await ok(mock, 'git.pr.refreshCi', { pr_id: 'pr-1' });
    current = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.state).toBe('completed');
    expect(current.steps[4]).toMatchObject({ state: 'succeeded' });
    expect(current.steps[4]?.result_summary).toContain('CI kaldı — Başarısız adım: Testleri çalıştır (.NET)');

    // ci_watch cannot be prepared for approval and no further steps are pending.
    expect((await fails(mock, 'autoPlan.prepareStep', { step_id: branch!.id })).code).toBe(
      'AUTO_PLAN_INVALID_STATE',
    );
  });

  it('stops the following steps when a step fails and lets retryStep request a new approval', async () => {
    const { mock } = await setup({ connected: true, autoSelect: true });
    const plan: AutoPlan = await ok(mock, 'autoPlan.generate', {});
    const commit = plan.steps[1]!;

    mock.queueGitCommitFailure('pre-commit hook reddetti');
    const prepared = await ok(mock, 'autoPlan.prepareStep', { step_id: commit.id });
    const failed = await fails(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
    });
    expect(failed.code).toBe('GIT_COMMIT_FAILED');
    let current: AutoPlan = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.state).toBe('stopped_failed');
    expect(current.steps[1]).toMatchObject({ state: 'failed', error_message: 'Commit oluşturulamadı: pre-commit hook reddetti' });
    for (const ord of [2, 3, 4]) expect(current.steps[ord]!.state).toBe('stopped');
    expect((await call(mock, 'approvals.get', { approval_id: prepared.approval_id })).result.status).toBe('failed');

    // Retry is only valid for a failed step.
    expect((await fails(mock, 'autoPlan.retryStep', { step_id: plan.steps[2]!.id })).code).toBe(
      'AUTO_PLAN_INVALID_STATE',
    );
    // BE returns the updated step DTO from retryStep.
    const retriedStep = await ok(mock, 'autoPlan.retryStep', { step_id: commit.id });
    expect(retriedStep).toMatchObject({ id: commit.id, state: 'awaiting_approval' });
    const retried: AutoPlan = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(retried.state).toBe('proposed');
    expect(retried.steps[1]).toMatchObject({ state: 'awaiting_approval' });
    expect(retried.steps[1]?.error_message).toBeUndefined();
    for (const ord of [2, 3, 4]) expect(retried.steps[ord]!.state).toBe('awaiting_approval');

    const second = await ok(mock, 'autoPlan.prepareStep', { step_id: commit.id });
    expect(second.approval_id).not.toBe(prepared.approval_id);
    const decided = await ok(mock, 'approvals.decide', {
      approval_id: second.approval_id,
      decision: 'approve',
    });
    expect(decided.step_id).toBe(commit.id);
    current = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    expect(current.steps[1]!.state).toBe('succeeded');
  });

  it('rejects a step (later steps stopped) and supports rejectAll / close terminal states', async () => {
    const { mock } = await setup({ connected: true, autoSelect: true });
    const plan: AutoPlan = await ok(mock, 'autoPlan.generate', {});
    const commit = plan.steps[1]!;

    const prepared = await ok(mock, 'autoPlan.prepareStep', { step_id: commit.id });
    const rejected = await ok(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'reject',
    });
    expect(rejected.approval.status).toBe('rejected');
    expect(rejected.plan_id).toBe(plan.id);
    expect(rejected.step_id).toBe(commit.id);
    let current: AutoPlan = await ok(mock, 'autoPlan.get', { plan_id: plan.id });
    // BE closes the plan (close_reason "step_rejected") when a single step is rejected.
    expect(current.state).toBe('closed');
    expect(current.close_reason).toBe('step_rejected');
    expect(current.steps[1]!.state).toBe('rejected');
    expect(current.steps[2]!.state).toBe('stopped');
    expect(current.steps[3]!.state).toBe('stopped');
    expect(current.steps[4]!.state).toBe('stopped');
    expect((await fails(mock, 'autoPlan.editStep', { step_id: commit.id, params: { message: 'x' } })).code).toBe(
      'AUTO_PLAN_INVALID_STATE',
    );

    // rejectAll on a fresh plan: awaiting steps rejected, plan rejected, pending approvals cancelled.
    const other = await setup({ connected: true, autoSelect: true });
    const plan2: AutoPlan = await ok(other.mock, 'autoPlan.generate', {});
    const pending = await ok(other.mock, 'autoPlan.prepareStep', { step_id: plan2.steps[1]!.id });
    const rejectedAll: AutoPlan = await ok(other.mock, 'autoPlan.rejectAll', { plan_id: plan2.id });
    expect(rejectedAll.state).toBe('rejected');
    expect(rejectedAll.steps.filter((step) => step.state === 'rejected')).toHaveLength(4);
    expect(rejectedAll.steps[0]!.state).toBe('skipped');
    expect((await call(other.mock, 'approvals.get', { approval_id: pending.approval_id })).result.status).toBe(
      'cancelled',
    );
    expect((await fails(other.mock, 'autoPlan.rejectAll', { plan_id: plan2.id })).code).toBe(
      'AUTO_PLAN_INVALID_STATE',
    );

    // close: awaiting steps stopped, plan closed; closing an already closed plan is idempotent (BE).
    const closing = await setup({ connected: true, autoSelect: true });
    const plan3: AutoPlan = await ok(closing.mock, 'autoPlan.generate', {});
    const closed: AutoPlan = await ok(closing.mock, 'autoPlan.close', { plan_id: plan3.id });
    expect(closed.state).toBe('closed');
    expect(closed.close_reason).toBe('user_closed');
    expect(closed.closed_at).toBeTruthy();
    expect(closed.steps[1]!.state).toBe('stopped');
    expect(closed.steps[4]!.state).toBe('stopped');
    const closedAgain: AutoPlan = await ok(closing.mock, 'autoPlan.close', { plan_id: plan3.id });
    expect(closedAgain.state).toBe('closed');
    expect((await fails(closing.mock, 'autoPlan.close', { plan_id: 'nope' })).code).toBe(
      'AUTO_PLAN_NOT_FOUND',
    );
  });
});
