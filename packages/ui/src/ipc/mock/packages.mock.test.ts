/**
 * Round 10 mock (#18/#19/#20): BE-shaped package inventory presets, update
 * approval lifecycle, deterministic step progression/outcomes, revert and the
 * post-update AI fix flow.
 */
import { describe, expect, it } from 'vitest';
import { PACKAGES_UPDATED_EVENT } from '../contract';
import type { MockPackageUpdateOutcome, MockTransport } from './MockTransport';
import { createMock, seedReady } from '../../test/renderApp';
import {
  PACKAGE_FIX_SERVICE_AFTER,
  PACKAGE_FIX_SERVICE_BEFORE,
  PACKAGE_FIX_SERVICE_FILE,
} from './fixtures';

async function call<T = any>(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  const response = await mock.call({ id: `t-${method}-${Math.random()}`, method, params });
  if ('error' in response) throw new Error(`${method}: ${response.error.code}`);
  return response.result as T;
}

async function callError(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
): Promise<{ code: string; details?: Record<string, unknown> }> {
  const response = await mock.call({ id: `t-${method}-${Math.random()}`, method, params });
  if (!('error' in response)) throw new Error(`${method}: expected error`);
  return response.error as { code: string; details?: Record<string, unknown> };
}

const NEWTONSOFT = 'inv-item-dotnet-newtonsoft';
const SQLCLIENT = 'inv-item-dotnet-sqlclient';
const LODASH = 'inv-item-npm-lodash';

async function readyMock(): Promise<MockTransport> {
  const mock = createMock();
  await seedReady(mock);
  return mock;
}

async function prepareAndApprove(
  mock: MockTransport,
  args: {
    itemId?: string;
    toVersion?: string;
    outcome?: MockPackageUpdateOutcome;
    confirmations?: Record<string, boolean>;
  } = {},
): Promise<{ approvalId: string; updateId: string }> {
  const latest = await call(mock, 'packages.inventory.latest', {});
  const inventoryId: string =
    latest.inventory?.id ?? (await call(mock, 'packages.inventory.refresh', {})).inventory.id;
  if (args.outcome) mock.queuePackageUpdateOutcome(args.outcome);
  const prepared = await call(mock, 'packages.prepareUpdate', {
    inventory_id: inventoryId,
    items: [
      {
        inventory_item_id: args.itemId ?? NEWTONSOFT,
        to_version: args.toVersion ?? '13.0.3',
      },
    ],
  });
  const hasMajor = Boolean(prepared.payload.has_major);
  await call(mock, 'approvals.decide', {
    approval_id: prepared.approval_id,
    decision: 'approve',
    ...(args.confirmations ?? (hasMajor ? { confirmations: { major_ack: true } } : {})),
  });
  return { approvalId: prepared.approval_id, updateId: prepared.payload.update_id };
}

describe('mock packages inventory (#18)', () => {
  it('latest returns null until refresh; refresh stores a BE-shaped .NET + Angular inventory', async () => {
    const mock = await readyMock();
    expect(await call(mock, 'packages.inventory.latest', {})).toEqual({ inventory: null });

    const refreshed = await call(mock, 'packages.inventory.refresh', {});
    const inventory = refreshed.inventory;
    expect(inventory.id).toBe('inv-1');
    expect(inventory.state).toBe('complete');
    expect(inventory.dotnet_tfm).toEqual([
      { project: 'src/Siparis.Api/Siparis.Api.csproj', tfms: ['net8.0'] },
    ]);
    expect(inventory.sdk_guidance.status).toBe('ok');
    expect(inventory.dotnet_sdk.installed_sdks.length).toBeGreaterThan(0);
    expect(inventory.angular_version).toBe('16.2.0');
    expect(inventory.items).toHaveLength(8);
    expect(inventory.summary).toEqual({ total_items: 8, vuln_items: 3, outdated_items: 7 });

    const latest = await call(mock, 'packages.inventory.latest', {});
    expect(latest.inventory.id).toBe('inv-1');
    const fetched = await call(mock, 'packages.inventory.get', { inventory_id: 'inv-1' });
    expect(fetched.inventory.id).toBe('inv-1');
    expect(await callError(mock, 'packages.inventory.get', { inventory_id: 'nope' })).toMatchObject({
      code: 'INVENTORY_NOT_FOUND',
    });
  });

  it('refresh emits evt.packages.updated and honours presets (sdk_missing, sdk_mismatch, empty, npm_only)', async () => {
    const mock = await readyMock();
    const events: unknown[] = [];
    mock.subscribe((event, payload) => {
      if (event === PACKAGES_UPDATED_EVENT) events.push(payload);
    });
    mock.setPackageInventoryPreset('sdk_missing');
    const missing = (await call(mock, 'packages.inventory.refresh', {})).inventory;
    expect(missing.sdk_guidance.status).toBe('missing');
    expect(missing.sdk_guidance.guidance).toContain('.NET 8 SDK');
    expect(events).toEqual([{ inventory_id: 'inv-1' }]);

    mock.setPackageInventoryPreset('sdk_mismatch');
    const mismatch = (await call(mock, 'packages.inventory.refresh', {})).inventory;
    expect(mismatch.sdk_guidance.status).toBe('mismatch');
    expect(mismatch.sdk_guidance.message).toBe('Proje .NET 8.0.8 istiyor; bu makinede 8.0.404 var.');

    mock.setPackageInventoryPreset('empty');
    const empty = (await call(mock, 'packages.inventory.refresh', {})).inventory;
    expect(empty.items).toHaveLength(0);
    expect(empty.dotnet_tfm).toEqual([]);
    expect(empty.angular_version).toBeUndefined();

    mock.setPackageInventoryPreset('npm_only');
    const npmOnly = (await call(mock, 'packages.inventory.refresh', {})).inventory;
    expect(npmOnly.items.every((item: { ecosystem: string }) => item.ecosystem === 'npm')).toBe(true);
    expect(npmOnly.dotnet_tfm).toEqual([]);

    mock.clearPackageInventories();
    expect(await call(mock, 'packages.inventory.latest', {})).toEqual({ inventory: null });
  });
});

describe('mock packages update (#19)', () => {
  it('prepareUpdate validates inventory/items and builds the approval payload (files, steps, statements)', async () => {
    const mock = await readyMock();
    expect(
      await callError(mock, 'packages.prepareUpdate', {
        inventory_id: 'inv-1',
        items: [{ inventory_item_id: NEWTONSOFT, to_version: '13.0.3' }],
      }),
    ).toMatchObject({ code: 'INVENTORY_NOT_FOUND' });

    await call(mock, 'packages.inventory.refresh', {});
    expect(
      await callError(mock, 'packages.prepareUpdate', { inventory_id: 'inv-1', items: [] }),
    ).toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'items' } });
    expect(
      await callError(mock, 'packages.prepareUpdate', {
        inventory_id: 'inv-1',
        items: [{ inventory_item_id: 'nope', to_version: '1.0.0' }],
      }),
    ).toMatchObject({ code: 'INVALID_PARAMS', details: { field: 'items' } });

    // A mixed .NET + Angular selection touches both ecosystems' files.
    const prepared = await call(mock, 'packages.prepareUpdate', {
      inventory_id: 'inv-1',
      items: [
        { inventory_item_id: NEWTONSOFT, to_version: '13.0.3' },
        { inventory_item_id: LODASH, to_version: '4.17.21' },
      ],
    });
    expect(prepared.approval_id).toBe('approval-1');
    expect(typeof prepared.payload_hash).toBe('string');
    const payload = prepared.payload;
    expect(payload.update_id).toBe('update-1');
    expect(payload.inventory_id).toBe('inv-1');
    expect(payload.has_major).toBe(true);
    expect(payload.items).toEqual([
      {
        inventory_item_id: NEWTONSOFT,
        package: 'Newtonsoft.Json',
        ecosystem: 'nuget',
        from_version: '12.0.3',
        to_version: '13.0.3',
        update_type: 'major',
      },
      {
        inventory_item_id: LODASH,
        package: 'lodash',
        ecosystem: 'npm',
        from_version: '4.17.15',
        to_version: '4.17.21',
        update_type: 'patch',
      },
    ]);
    expect(payload.files.map((file: { path: string }) => file.path)).toEqual([
      'src/Siparis.Api/Siparis.Api.csproj',
      'packages.lock.json',
      'package.json',
      'package-lock.json',
    ]);
    expect(payload.steps).toEqual([
      'Geri dönüş noktası',
      'Bağımlılık dosyaları',
      'Geri yükleme',
      'Derleme',
      'Mevcut testler',
      'Sonuç',
    ]);
    expect(payload.statements.length).toBeGreaterThan(0);
    expect(payload.reversibility_note).toContain('Geri alınabilir');
  });

  it('major updates require confirmations.major_ack; approvals.cancel cancels the update', async () => {
    const mock = await readyMock();
    await call(mock, 'packages.inventory.refresh', {});
    const prepared = await call(mock, 'packages.prepareUpdate', {
      inventory_id: 'inv-1',
      items: [{ inventory_item_id: NEWTONSOFT, to_version: '13.0.3' }],
    });
    const missing = await callError(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
    });
    expect(missing).toMatchObject({ code: 'APPROVAL_CONFIRMATION_REQUIRED' });
    expect(missing.details?.missing).toEqual(['major_ack']);
    // Still pending, update still proposed.
    expect((await call(mock, 'approvals.get', { approval_id: prepared.approval_id })).status).toBe(
      'pending',
    );
    expect((await call(mock, 'packages.update.get', { update_id: 'update-1' })).state).toBe('proposed');

    const cancelled = await call(mock, 'approvals.cancel', { approval_id: prepared.approval_id });
    expect(cancelled.approval.status).toBe('cancelled');
    expect((await call(mock, 'packages.update.get', { update_id: 'update-1' })).state).toBe('cancelled');
  });

  it('patch updates approve without confirmations; [reject] on the approval cancels the update', async () => {
    const mock = await readyMock();
    await call(mock, 'packages.inventory.refresh', {});
    const prepared = await call(mock, 'packages.prepareUpdate', {
      inventory_id: 'inv-1',
      items: [{ inventory_item_id: SQLCLIENT, to_version: '5.1.6' }],
    });
    const decided = await call(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
    });
    expect(decided.update_id).toBe('update-1');
    const update = await call(mock, 'packages.update.get', { update_id: 'update-1' });
    expect(update.state).toBe('running');
    expect(update.steps.map((s: { step: string }) => s.step)).toEqual([
      'snapshot',
      'edit',
      'restore',
      'build',
      'test',
    ]);
    expect(update.steps[0].status).toBe('running');
    expect(update.steps[1].status).toBe('pending');

    const second = await call(mock, 'packages.prepareUpdate', {
      inventory_id: 'inv-1',
      items: [{ inventory_item_id: SQLCLIENT, to_version: '5.1.6' }],
    });
    await call(mock, 'approvals.decide', {
      approval_id: second.approval_id,
      decision: 'reject',
    });
    expect((await call(mock, 'packages.update.get', { update_id: 'update-2' })).state).toBe('cancelled');
  });

  it('APPROVAL_CONTEXT_CHANGED invalidates the approval and rejects with the changed files', async () => {
    const mock = await readyMock();
    await call(mock, 'packages.inventory.refresh', {});
    const prepared = await call(mock, 'packages.prepareUpdate', {
      inventory_id: 'inv-1',
      items: [{ inventory_item_id: SQLCLIENT, to_version: '5.1.6' }],
    });
    mock.queuePackageContextChange();
    const err = await callError(mock, 'approvals.decide', {
      approval_id: prepared.approval_id,
      decision: 'approve',
    });
    expect(err.code).toBe('APPROVAL_CONTEXT_CHANGED');
    expect(err.details?.files).toEqual(['src/Siparis.Api/Siparis.Api.csproj', 'packages.lock.json']);
    expect((await call(mock, 'approvals.get', { approval_id: prepared.approval_id })).status).toBe(
      'invalidated',
    );
    expect((await call(mock, 'packages.update.get', { update_id: 'update-1' })).state).toBe('cancelled');
  });

  it.each([
    [
      'verified',
      'verified',
      { build_ok: true, test_summary: { passed: 38, failed: 0, skipped: 0, total: 38 } },
      ['done', 'done', 'done', 'done', 'done'],
    ],
    [
      'verified_no_tests',
      'verified',
      { build_ok: true, test_summary: { passed: 0, failed: 0, skipped: 0, total: 0 } },
      ['done', 'done', 'done', 'done', 'skipped'],
    ],
    [
      'unverified_build',
      'unverified',
      { build_ok: false },
      ['done', 'done', 'done', 'failed', 'skipped'],
    ],
    [
      'unverified_test',
      'unverified',
      { build_ok: true, test_summary: { passed: 36, failed: 2, skipped: 0, total: 38 } },
      ['done', 'done', 'done', 'done', 'failed'],
    ],
    [
      'unverified_skipped',
      'unverified',
      { build_ok: true, test_summary: { passed: 38, failed: 0, skipped: 2, total: 40 } },
      ['done', 'done', 'done', 'done', 'done'],
    ],
    ['failed', 'failed', {}, ['done', 'done', 'failed', 'skipped', 'skipped']],
    ['cancelled', 'cancelled', {}, ['done', 'skipped', 'skipped', 'skipped', 'skipped']],
  ] as Array<[MockPackageUpdateOutcome, string, Record<string, unknown>, string[]]>)(
    'update outcome %s advances step by step to state %s',
    async (outcome, state, expected, statuses) => {
      const mock = await readyMock();
      await call(mock, 'packages.inventory.refresh', {});
      const events: unknown[] = [];
      mock.subscribe((event, payload) => {
        if (event === PACKAGES_UPDATED_EVENT) events.push(payload);
      });
      const { updateId } = await prepareAndApprove(mock, { outcome });
      mock.advancePackageUpdateAll();
      const update = await call(mock, 'packages.update.get', { update_id: updateId });
      expect(update.state).toBe(state);
      expect(update.steps.map((s: { status: string }) => s.status)).toEqual(statuses);
      for (const [key, value] of Object.entries(expected)) {
        expect(update[key]).toEqual(value);
      }
      // At least the approval/running emit + each frame + the terminal emit.
      expect(events.length).toBeGreaterThanOrEqual(2);
      expect(update.finished_at).toBeDefined();
    },
  );

  it('unverified outcomes carry error_message/guidance; skipped keeps the honest guidance', async () => {
    const mock = await readyMock();
    await call(mock, 'packages.inventory.refresh', {});
    const build = await prepareAndApprove(mock, { outcome: 'unverified_build' });
    mock.advancePackageUpdateAll();
    const unverified = await call(mock, 'packages.update.get', { update_id: build.updateId });
    expect(unverified.error_message).toContain("'JObject' türünde 'ToObject' üyesi bulunamadı");
    expect(unverified.guidance).toContain('System.Text.Json');
    expect(unverified.diff).toContain('Version="13.0.3"');

    const skipped = await prepareAndApprove(mock, { outcome: 'unverified_skipped' });
    mock.advancePackageUpdateAll();
    const skippedUpdate = await call(mock, 'packages.update.get', { update_id: skipped.updateId });
    expect(skippedUpdate.state).toBe('unverified');
    expect(skippedUpdate.error_message).toBeUndefined();
    expect(skippedUpdate.guidance).toContain('Atlanan testler geçti sayılmaz');
  });

  it('revert: only terminal states can revert (UPDATE_INVALID_STATE while running), conflict copy, idempotent reverted', async () => {
    const mock = await readyMock();
    await call(mock, 'packages.inventory.refresh', {});
    const { updateId } = await prepareAndApprove(mock, { outcome: 'unverified_build' });
    expect(await callError(mock, 'packages.update.revert', { update_id: updateId })).toMatchObject({
      code: 'UPDATE_INVALID_STATE',
    });
    mock.advancePackageUpdateAll();
    mock.queuePackageRevertConflict();
    expect(await callError(mock, 'packages.update.revert', { update_id: updateId })).toMatchObject({
      code: 'UPDATE_REVERT_CONFLICT',
    });
    const reverted = await call(mock, 'packages.update.revert', { update_id: updateId });
    expect(reverted.state).toBe('reverted');
    expect(reverted.reverted_at).toBeDefined();
    expect((await call(mock, 'packages.update.revert', { update_id: updateId })).state).toBe('reverted');
    expect(await callError(mock, 'packages.update.get', { update_id: 'update-404' })).toMatchObject({
      code: 'UPDATE_NOT_FOUND',
    });
  });
});

describe('mock post-update AI fix (#20)', () => {
  async function unverifiedMock(outcome: MockPackageUpdateOutcome = 'unverified_build') {
    const mock = await readyMock();
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    await call(mock, 'packages.inventory.refresh', {});
    const { updateId } = await prepareAndApprove(mock, { outcome });
    mock.advancePackageUpdateAll();
    return { mock, updateId };
  }

  it('prepareAi validates AI key, update state and builds the E-13 manifest', async () => {
    const mock = await readyMock();
    await call(mock, 'packages.inventory.refresh', {});
    expect(await callError(mock, 'packages.fix.prepareAi', { update_id: 'x' })).toMatchObject({
      code: 'AI_KEY_MISSING',
    });
    mock.connectAi({ provider: 'openai', apiKey: 'sk-test-1234567890abcd' });
    expect(
      await callError(mock, 'packages.fix.prepareAi', { update_id: 'missing' }),
    ).toMatchObject({ code: 'UPDATE_NOT_FOUND' });

    const verified = await prepareAndApprove(mock, { outcome: 'verified' });
    mock.advancePackageUpdateAll();
    expect(
      await callError(mock, 'packages.fix.prepareAi', { update_id: verified.updateId }),
    ).toMatchObject({ code: 'UPDATE_FIX_NOT_APPLICABLE' });

    mock.clearPackageInventories();
    await call(mock, 'packages.inventory.refresh', {});
    const unverified = await prepareAndApprove(mock, { outcome: 'unverified_test' });
    mock.advancePackageUpdateAll();
    const prepared = await call(mock, 'packages.fix.prepareAi', { update_id: unverified.updateId });
    expect(prepared.update_id).toBe(unverified.updateId);
    expect(prepared.ai_call_id).toBeTruthy();
    expect(prepared.items.map((item: { label: string }) => item.label)).toEqual([
      'Güncelleme özeti',
      'Derleme/test hata çıktısı',
      `İlgili dosya kesiti: ${PACKAGE_FIX_SERVICE_FILE}`,
    ]);
    expect(prepared.items[0].preview).toContain('Newtonsoft.Json 12.0.3 → 13.0.3 (major)');
    expect(prepared.items[1].preview).toContain('2 test kaldı');
    expect(prepared.not_sent).toContain('projenin geri kalanı');
  });

  it('approve creates an ai_update_fix proposal; guard-blocked proposals reject with FIX_GUARD_BLOCKED', async () => {
    const { mock, updateId } = await unverifiedMock();
    const prepared = await call(mock, 'packages.fix.prepareAi', { update_id: updateId });
    const decided = await call(mock, 'ai.decide', {
      ai_call_id: prepared.ai_call_id,
      decision: 'approve',
    });
    expect(decided.status).toBe('succeeded');
    const fix = await call(mock, 'fix.get', { fix_id: decided.fix_id });
    expect(fix.origin).toBe('ai_update_fix');
    expect(fix.update_id).toBe(updateId);
    expect(fix.root_cause).toContain('JObject.ToObject<T>()');
    expect(fix.files[0].path).toBe(PACKAGE_FIX_SERVICE_FILE);

    mock.setNextPackageFixGuard('blocked');
    const second = await call(mock, 'packages.fix.prepareAi', { update_id: updateId });
    const blocked = await callError(mock, 'ai.decide', {
      ai_call_id: second.ai_call_id,
      decision: 'approve',
    });
    expect(blocked.code).toBe('FIX_GUARD_BLOCKED');
    expect(blocked.details?.guard_result).toBe('blocked_test_removal_or_skip');
    const blockedFix = await call(mock, 'fix.get', { fix_id: blocked.details?.fix_id });
    expect(blockedFix.guard_result).toBe('blocked_test_removal_or_skip');
    expect(await callError(mock, 'fix.prepareApply', { fix_id: blockedFix.fix_id })).toMatchObject({
      code: 'FIX_GUARD_BLOCKED',
    });
  });

  it('expectation changes need confirmations.test_expectation_change; approve re-runs and verified settles the update', async () => {
    const { mock, updateId } = await unverifiedMock();
    mock.setNextPackageFixGuard('expectation');
    const prepared = await call(mock, 'packages.fix.prepareAi', { update_id: updateId });
    const decided = await call(mock, 'ai.decide', {
      ai_call_id: prepared.ai_call_id,
      decision: 'approve',
    });
    const apply = await call(mock, 'fix.prepareApply', { fix_id: decided.fix_id });
    expect(apply.payload.update_id).toBe(updateId);
    expect(apply.requires_confirmations).toEqual(['test_expectation_change']);
    expect(
      await callError(mock, 'approvals.decide', {
        approval_id: apply.approval_id,
        decision: 'approve',
      }),
    ).toMatchObject({ code: 'APPROVAL_CONFIRMATION_REQUIRED' });

    await call(mock, 'approvals.decide', {
      approval_id: apply.approval_id,
      decision: 'approve',
      confirmations: { test_expectation_change: true },
    });
    const running = await call(mock, 'packages.update.get', { update_id: updateId });
    expect(running.state).toBe('running');
    expect(running.fix_id).toBe(decided.fix_id);
    expect(running.steps.map((s: { status: string }) => s.status)).toEqual([
      'done',
      'done',
      'done',
      'running',
      'pending',
    ]);
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_AFTER);

    mock.advancePackageUpdateAll();
    const done = await call(mock, 'packages.update.get', { update_id: updateId });
    expect(done.state).toBe('verified');
    expect(done.build_ok).toBe(true);
    expect(done.test_summary).toEqual({ passed: 38, failed: 0, skipped: 0, total: 38 });
    const fix = await call(mock, 'fix.get', { fix_id: decided.fix_id });
    expect(fix.state).toBe('applied');
    expect(fix.rescan_outcome).toBe('verified');
    expect(fix.test_expectation_changed).toBe(true);
  });

  it('rerun outcomes still_open / unverified are reported honestly', async () => {
    for (const [outcome, expectedRescan, expectedState] of [
      ['still_open', 'still_open', 'unverified'],
      ['unverified', 'unverified', 'unverified'],
    ] as const) {
      const { mock, updateId } = await unverifiedMock();
      mock.queuePackageFixOutcome(outcome);
      const prepared = await call(mock, 'packages.fix.prepareAi', { update_id: updateId });
      const decided = await call(mock, 'ai.decide', {
        ai_call_id: prepared.ai_call_id,
        decision: 'approve',
      });
      const apply = await call(mock, 'fix.prepareApply', { fix_id: decided.fix_id });
      await call(mock, 'approvals.decide', {
        approval_id: apply.approval_id,
        decision: 'approve',
      });
      mock.advancePackageUpdateAll();
      const update = await call(mock, 'packages.update.get', { update_id: updateId });
      expect(update.state).toBe(expectedState);
      const fix = await call(mock, 'fix.get', { fix_id: decided.fix_id });
      expect(fix.rescan_outcome).toBe(expectedRescan);
    }
  });

  it('fix.revert restores the file and keeps the update (unverified); packages.update.revert also reverts the applied fix', async () => {
    const { mock, updateId } = await unverifiedMock();
    const prepared = await call(mock, 'packages.fix.prepareAi', { update_id: updateId });
    const decided = await call(mock, 'ai.decide', {
      ai_call_id: prepared.ai_call_id,
      decision: 'approve',
    });
    const apply = await call(mock, 'fix.prepareApply', { fix_id: decided.fix_id });
    await call(mock, 'approvals.decide', {
      approval_id: apply.approval_id,
      decision: 'approve',
    });
    mock.advancePackageUpdateAll();
    expect((await call(mock, 'packages.update.get', { update_id: updateId })).state).toBe('verified');
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_AFTER);

    const revertedFix = await call(mock, 'fix.revert', { fix_id: decided.fix_id });
    expect(revertedFix.state).toBe('reverted');
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_BEFORE);
    const keptUpdate = await call(mock, 'packages.update.get', { update_id: updateId });
    expect(keptUpdate.state).toBe('unverified');
    expect(keptUpdate.fix_id).toBe(decided.fix_id);

    // To revert the update with an applied fix, start from a fresh proposal.
    mock.queuePackageFixOutcome('verified');
    const secondPrep = await call(mock, 'packages.fix.prepareAi', { update_id: updateId });
    const secondDecided = await call(mock, 'ai.decide', {
      ai_call_id: secondPrep.ai_call_id,
      decision: 'approve',
    });
    const secondApply = await call(mock, 'fix.prepareApply', { fix_id: secondDecided.fix_id });
    await call(mock, 'approvals.decide', {
      approval_id: secondApply.approval_id,
      decision: 'approve',
    });
    mock.advancePackageUpdateAll();
    expect((await call(mock, 'packages.update.get', { update_id: updateId })).state).toBe('verified');
    const revertedUpdate = await call(mock, 'packages.update.revert', { update_id: updateId });
    expect(revertedUpdate.state).toBe('reverted');
    expect((await call(mock, 'fix.get', { fix_id: secondDecided.fix_id })).state).toBe('reverted');
    expect(mock.getMockFile(PACKAGE_FIX_SERVICE_FILE)).toBe(PACKAGE_FIX_SERVICE_BEFORE);
  });
});
