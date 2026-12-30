import { describe, expect, it } from 'vitest';
import type {
  Approval,
  DDeleteAllResult,
  DDeleteEventsResult,
  DEventItem,
  DEventsEvent,
  DEventsListResult,
  DExtensionStatusResult,
  DInstallProgressEvent,
  DPrepareActivateResult,
  DResolveStopChoiceResult,
  DStatus,
  DStatusEvent,
  DStopResult,
  ApprovalsDecideResult,
} from '../contract';
import { createMock, seedReady } from '../../test/renderApp';
import { D_SAMPLE_PERIOD_ID, dSampleEvents } from './fixtures';

async function call(
  mock: ReturnType<typeof createMock>,
  method: string,
  params: Record<string, unknown>,
) {
  return mock.call({ id: `t-${method}`, method, params });
}

async function ready(options?: Parameters<typeof createMock>[0]) {
  const mock = createMock(options);
  await seedReady(mock, { completedScan: true });
  return mock;
}

async function grantDConsents(mock: ReturnType<typeof createMock>) {
  const activation = await call(mock, 'consents.grant', {
    kind: 'd_activation',
    text_id: 'd-activation.v1',
    text_version: '1.0',
    text_sha256: 'a'.repeat(64),
    subject_label: 'yerel kullanıcı',
  });
  const statement = await call(mock, 'consents.grant', {
    kind: 'd_institution_statement',
    text_id: 'd-institution-statement.v1',
    text_version: '1.0',
    text_sha256: 'b'.repeat(64),
    subject_label: 'yerel kullanıcı',
  });
  if ('error' in activation || 'error' in statement) throw new Error('consent grant failed');
  return {
    activation: (activation.result as { id: string }).id,
    statement: (statement.result as { id: string }).id,
  };
}

async function activateD(mock: ReturnType<typeof createMock>) {
  const { activation, statement } = await grantDConsents(mock);
  const prepared = await call(mock, 'd.prepareActivate', {
    consent_ids: [activation, statement],
  });
  if ('error' in prepared) throw new Error(`prepareActivate failed: ${prepared.error.code}`);
  const approvalId = (prepared.result as DPrepareActivateResult).approval_id;
  const decided = await call(mock, 'approvals.decide', {
    approval_id: approvalId,
    decision: 'approve',
  });
  if ('error' in decided) throw new Error(`decide failed: ${decided.error.code}`);
  return decided.result as ApprovalsDecideResult;
}

describe('mock D module (#24-#28 / S5b)', () => {
  it('d.* commands are privacy-gated; default status is disabled with three extensions and no d_enabled', async () => {
    const mock = createMock();
    const blocked = await call(mock, 'd.status', {});
    expect('error' in blocked && blocked.error.code).toBe('CONSENT_REQUIRED');

    await seedReady(mock, { completedScan: true });
    const status = await call(mock, 'd.status', {});
    if ('error' in status) throw new Error(status.error.code);
    const view = status.result as DStatus;
    expect(view.state).toBe('disabled');
    expect(view.platform).toBe('windows');
    expect(view.supported).toBe(true);
    expect(view.service_installed).toBe(false);
    expect(view.retention_days).toBe(30);
    expect(view.extension.map((e) => e.browser)).toEqual(['chrome', 'edge', 'firefox']);
    expect(view.extension.every((e) => e.state === 'not_installed')).toBe(true);

    const ext = await call(mock, 'd.extension.status', {});
    if ('error' in ext) throw new Error(ext.error.code);
    const extResult = ext.result as DExtensionStatusResult;
    expect(extResult.d_enabled).toBe(false);
    expect(extResult.items).toHaveLength(3);

    // Bootstrap D summary mirrors the mock state (disabled by default).
    const boot = await call(mock, 'app.bootstrap', {});
    if ('error' in boot) throw new Error(boot.error.code);
    expect((boot.result as { d: { state: string } }).d.state).toBe('disabled');
  });

  it('prepareActivate requires both D consents and never creates an approval without them', async () => {
    const mock = await ready();
    const missing = await call(mock, 'd.prepareActivate', { consent_ids: [] });
    expect('error' in missing && missing.error.code).toBe('CONSENT_REQUIRED');

    const { activation } = await grantDConsents(mock);
    const single = await call(mock, 'd.prepareActivate', { consent_ids: [activation, activation] });
    expect('error' in single && single.error.code).toBe('CONSENT_REQUIRED');
    expect(mock.getState().approvals).toHaveLength(0);
  });

  it('activation: approval decide emits the four install steps + evt.d.status enabled and fills the active period', async () => {
    const mock = await ready();
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));

    const decided = await activateD(mock);
    expect(decided.approval.status).toBe('executed');
    expect(decided.approval.kind).toBe('d_activate');
    expect(decided.d_status?.state).toBe('enabled');
    expect(decided.d_status?.active_period?.id).toBe(D_SAMPLE_PERIOD_ID);
    expect(decided.d_status?.active_period?.event_count).toBe(3);
    expect(decided.d_status?.service_running).toBe(true);

    const steps = events
      .filter((e) => e.event === 'evt.d.install_progress')
      .map((e) => e.payload as DInstallProgressEvent);
    expect(steps.map((s) => `${s.step}:${s.status}`)).toEqual([
      'elevation:ok',
      'register:ok',
      'start:ok',
      'verify:ok',
    ]);
    const statusEvents = events
      .filter((e) => e.event === 'evt.d.status')
      .map((e) => e.payload as DStatusEvent);
    expect(statusEvents).toEqual([{ state: 'enabled', lost_events: 0 }]);

    const again = await grantDConsents(mock);
    const second = await call(mock, 'd.prepareActivate', {
      consent_ids: [again.activation, again.statement],
    });
    expect('error' in second && second.error.code).toBe('D_ALREADY_ENABLED');

    const status = await call(mock, 'd.status', {});
    if ('error' in status) throw new Error(status.error.code);
    expect((status.result as DStatus).consent_id).toBe(again.activation);
  });

  it.each([
    ['elevation_denied', 'D_ELEVATION_DENIED', 'elevation', 'denied'],
    ['permission_required', 'D_PERMISSION_REQUIRED', 'register', 'denied'],
    ['install_failed', 'D_INSTALL_FAILED', 'start', 'failed'],
    ['unsupported_kernel', 'UNSUPPORTED_KERNEL', 'register', 'failed'],
  ] as const)(
    'install outcome %s fails with %s and leaves D disabled with last_error_code',
    async (outcome, code, step, status) => {
      const mock = await ready({ d: { installOutcome: outcome } });
      const steps: DInstallProgressEvent[] = [];
      mock.subscribe((event, payload) => {
        if (event === 'evt.d.install_progress') steps.push(payload as DInstallProgressEvent);
      });
      const decided = await activateD(mock);
      expect(decided.d_status?.state).toBe('disabled');
      expect(decided.d_status?.last_error_code).toBe(code);
      const last = steps[steps.length - 1]!;
      expect(`${last.step}:${last.status}:${last.error_code}`).toBe(`${step}:${status}:${code}`);
    },
  );

  it('rejecting the activation approval reports D_ELEVATION_DENIED and emits denied progress', async () => {
    const mock = await ready();
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));
    const { activation, statement } = await grantDConsents(mock);
    const prepared = await call(mock, 'd.prepareActivate', {
      consent_ids: [activation, statement],
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const approvalId = (prepared.result as DPrepareActivateResult).approval_id;
    const decided = await call(mock, 'approvals.decide', {
      approval_id: approvalId,
      decision: 'reject',
    });
    if ('error' in decided) throw new Error(decided.error.code);
    const result = decided.result as ApprovalsDecideResult;
    expect(result.approval.status).toBe('rejected');
    expect(result.d_status?.state).toBe('disabled');
    expect(result.d_status?.last_error_code).toBe('D_ELEVATION_DENIED');
    expect(events.some((e) => e.event === 'evt.d.install_progress')).toBe(true);
  });

  it('cancelling a pending d_activate approval leaves D disabled', async () => {
    const mock = await ready();
    const { activation, statement } = await grantDConsents(mock);
    const prepared = await call(mock, 'd.prepareActivate', {
      consent_ids: [activation, statement],
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const approvalId = (prepared.result as DPrepareActivateResult).approval_id;
    const cancelled = await call(mock, 'approvals.cancel', { approval_id: approvalId });
    if ('error' in cancelled) throw new Error(cancelled.error.code);
    expect((cancelled.result as { approval: Approval }).approval.status).toBe('cancelled');
    const status = await call(mock, 'd.status', {});
    if ('error' in status) throw new Error(status.error.code);
    expect((status.result as DStatus).state).toBe('disabled');
  });

  it('d.events.list filters (AND), sorts newest first, pages with next_cursor and returns extension items', async () => {
    const mock = await ready();
    await activateD(mock);

    const all = await call(mock, 'd.events.list', { filter: {} });
    if ('error' in all) throw new Error(all.error.code);
    const page = all.result as DEventsListResult;
    expect(page.items.map((i) => i.event.event_uuid)).toEqual([
      'd-evt-0001',
      'd-evt-0002',
      'd-evt-0003',
    ]);
    expect(page.next_cursor).toBeNull();
    expect(page.extension_items).toHaveLength(1);

    const byApp = await call(mock, 'd.events.list', { filter: { app_name: 'Siparis.Web' } });
    if ('error' in byApp) throw new Error(byApp.error.code);
    expect((byApp.result as DEventsListResult).items.map((i) => i.event.event_uuid)).toEqual([
      'd-evt-0002',
    ]);

    const byHost = await call(mock, 'd.events.list', { filter: { dest_host: 'api.nuget.org' } });
    if ('error' in byHost) throw new Error(byHost.error.code);
    const hostPage = byHost.result as DEventsListResult;
    expect(hostPage.items.map((i) => i.event.event_uuid)).toEqual(['d-evt-0002']);
    expect(hostPage.extension_items).toHaveLength(0);

    const byPeriod = await call(mock, 'd.events.list', {
      filter: { period_id: D_SAMPLE_PERIOD_ID, dest_ip: '142.250.1.1' },
    });
    if ('error' in byPeriod) throw new Error(byPeriod.error.code);
    expect((byPeriod.result as DEventsListResult).items.map((i) => i.event.event_uuid)).toEqual([
      'd-evt-0001',
    ]);

    const timeWindow = await call(mock, 'd.events.list', {
      filter: { from_utc: '2030-01-01T00:00:00.000Z' },
    });
    if ('error' in timeWindow) throw new Error(timeWindow.error.code);
    expect((timeWindow.result as DEventsListResult).items).toEqual([]);

    // Paging: page size override caps the page and yields the next cursor.
    const small = createMock({ d: { pageSizeOverride: 2 } });
    await seedReady(small, { completedScan: true });
    await activateD(small);
    const first = await call(small, 'd.events.list', { filter: {}, limit: 200 });
    if ('error' in first) throw new Error(first.error.code);
    const firstPage = first.result as DEventsListResult;
    expect(firstPage.items).toHaveLength(2);
    expect(firstPage.next_cursor).toBe('cur-2');
    const second = await call(small, 'd.events.list', {
      filter: {},
      cursor: firstPage.next_cursor ?? undefined,
      limit: 200,
    });
    if ('error' in second) throw new Error(second.error.code);
    const secondPage = second.result as DEventsListResult;
    expect(secondPage.items.map((i) => i.event.event_uuid)).toEqual(['d-evt-0003']);
    expect(secondPage.next_cursor).toBeNull();

    // Limit is clamped to the 1..=200 contract range.
    const clamped = await call(mock, 'd.events.list', { filter: {}, limit: 500 });
    if ('error' in clamped) throw new Error(clamped.error.code);
    expect((clamped.result as DEventsListResult).items).toHaveLength(3);
  });

  it('d.events.get returns one item and NOT_FOUND for unknown uuids; delete/deleteAll remove records', async () => {
    const mock = await ready();
    await activateD(mock);

    const detail = await call(mock, 'd.events.get', { event_uuid: 'd-evt-0003' });
    if ('error' in detail) throw new Error(detail.error.code);
    expect((detail.result as DEventItem).event.app.name).toBe('Microsoft Edge');
    expect((detail.result as DEventItem).extension_match?.kind).toBe('form_submit');

    const missing = await call(mock, 'd.events.get', { event_uuid: 'nope' });
    expect('error' in missing && missing.error.code).toBe('NOT_FOUND');

    const deleted = await call(mock, 'd.events.delete', { event_uuids: ['d-evt-0002', 'nope'] });
    if ('error' in deleted) throw new Error(deleted.error.code);
    expect((deleted.result as DDeleteEventsResult).deleted_events).toBe(1);
    expect(mock.getState().dEvents.map((e) => e.event.event_uuid)).toEqual([
      'd-evt-0001',
      'd-evt-0003',
    ]);

    const cleared = await call(mock, 'd.events.deleteAll', {});
    if ('error' in cleared) throw new Error(cleared.error.code);
    expect((cleared.result as DDeleteAllResult).deleted_events).toBe(2);
    expect(mock.getState().dEvents).toHaveLength(0);
    expect(mock.getState().dExtensionItems).toHaveLength(0);
  });

  it('d.stop closes the period as pending, resolveStopChoice keeps or deletes its events', async () => {
    const mock = await ready();
    await activateD(mock);
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));

    const stopped = await call(mock, 'd.stop', {});
    if ('error' in stopped) throw new Error(stopped.error.code);
    const stopResult = stopped.result as DStopResult;
    expect(stopResult.state).toBe('disabled');
    expect(stopResult.event_count).toBe(3);
    expect(stopResult.records_action).toBe('pending');
    expect(events.some((e) => e.event === 'evt.d.status')).toBe(true);

    const status = await call(mock, 'd.status', {});
    if ('error' in status) throw new Error(status.error.code);
    expect((status.result as DStatus).pending_stop_period?.id).toBe(D_SAMPLE_PERIOD_ID);

    const stopAgain = await call(mock, 'd.stop', {});
    expect('error' in stopAgain && stopAgain.error.code).toBe('D_NOT_ACTIVATED');

    const keep = await call(mock, 'd.resolveStopChoice', {
      period_id: D_SAMPLE_PERIOD_ID,
      action: 'keep',
    });
    if ('error' in keep) throw new Error(keep.error.code);
    expect((keep.result as DResolveStopChoiceResult).records_action).toBe('kept');
    expect(mock.getState().dEvents).toHaveLength(3);

    const notPending = await call(mock, 'd.resolveStopChoice', {
      period_id: D_SAMPLE_PERIOD_ID,
      action: 'delete',
    });
    expect('error' in notPending && notPending.error.code).toBe('D_STOP_NOT_PENDING');

    // Second cycle: delete removes the period's events.
    const decided = await activateD(mock);
    expect(decided.d_status?.active_period?.event_count).toBe(3);
    await call(mock, 'd.stop', {});
    const remove = await call(mock, 'd.resolveStopChoice', {
      period_id: D_SAMPLE_PERIOD_ID,
      action: 'delete',
    });
    if ('error' in remove) throw new Error(remove.error.code);
    const removeResult = remove.result as DResolveStopChoiceResult;
    expect(removeResult.records_action).toBe('deleted');
    expect(removeResult.deleted_events).toBe(3);
    expect(mock.getState().dEvents).toHaveLength(0);
  });

  it('runtime.stopAll also stops an enabled D service (D6) and leaves the period pending', async () => {
    const mock = await ready();
    await activateD(mock);
    const stopAll = await call(mock, 'runtime.stopAll', {});
    if ('error' in stopAll) throw new Error(stopAll.error.code);
    expect((stopAll.result as { d_stopped: boolean }).d_stopped).toBe(true);
    const state = mock.getState();
    expect(state.d.state).toBe('disabled');
    expect(state.d.pending_stop_period?.id).toBe(D_SAMPLE_PERIOD_ID);
  });

  it('d.extension.setEnabled validates consent, activation and installation state and emits evt.d.extension_status', async () => {
    const mock = createMock({
      d: {
        status: {
          state: 'enabled',
          service_installed: true,
          service_running: true,
          extension: [
            { browser: 'chrome', state: 'installed_disabled' },
            { browser: 'edge', state: 'not_installed' },
            { browser: 'firefox', state: 'not_installed' },
          ],
        },
      },
    });
    await seedReady(mock, { completedScan: true });
    const events: Array<{ event: string; payload: unknown }> = [];
    mock.subscribe((event, payload) => events.push({ event, payload }));

    const noConsent = await call(mock, 'd.extension.setEnabled', {
      browser: 'chrome',
      enabled: true,
    });
    expect('error' in noConsent && noConsent.error.code).toBe('CONSENT_REQUIRED');

    const granted = await call(mock, 'consents.grant', {
      kind: 'extension_activation',
      text_id: 'extension-activation.v1',
      text_version: '1.0',
      text_sha256: 'c'.repeat(64),
      subject_label: 'yerel kullanıcı',
    });
    if ('error' in granted) throw new Error(granted.error.code);

    const consentId = (granted.result as { id: string }).id;
    const enabled = await call(mock, 'd.extension.setEnabled', {
      browser: 'chrome',
      enabled: true,
      consent_id: consentId,
    });
    if ('error' in enabled) throw new Error(enabled.error.code);
    expect((enabled.result as { state: string }).state).toBe('enabled');
    expect(events.some((e) => e.event === 'evt.d.extension_status')).toBe(true);

    const notInstalled = await call(mock, 'd.extension.setEnabled', {
      browser: 'edge',
      enabled: true,
      consent_id: consentId,
    });
    expect('error' in notInstalled && notInstalled.error.code).toBe('D_EXTENSION_NOT_AVAILABLE');

    // Disabling needs no consent.
    const disabled = await call(mock, 'd.extension.setEnabled', {
      browser: 'chrome',
      enabled: false,
    });
    if ('error' in disabled) throw new Error(disabled.error.code);
    expect((disabled.result as { state: string }).state).toBe('installed_disabled');

    const disabledMock = await ready();
    const disabledConsent = await call(disabledMock, 'consents.grant', {
      kind: 'extension_activation',
      text_id: 'extension-activation.v1',
      text_version: '1.0',
      text_sha256: 'c'.repeat(64),
      subject_label: 'yerel kullanıcı',
    });
    if ('error' in disabledConsent) throw new Error(disabledConsent.error.code);
    const notActivated = await call(disabledMock, 'd.extension.setEnabled', {
      browser: 'chrome',
      enabled: true,
      consent_id: (disabledConsent.result as { id: string }).id,
    });
    expect('error' in notActivated && notActivated.error.code).toBe('D_NOT_ACTIVATED');
  });

  it('emitDEvents stores and emits a bounded live batch with dropped count', async () => {
    const mock = await ready();
    await activateD(mock);
    const batches: DEventsEvent[] = [];
    mock.subscribe((event, payload) => {
      if (event === 'evt.d.events') batches.push(payload as DEventsEvent);
    });
    const extra = dSampleEvents('2026-12-21T11:05:00.000Z').map((item, index) => ({
      ...item,
      id: 200 + index,
      event: { ...item.event, event_uuid: `live-${index + 1}` },
    }));
    mock.emitDEvents(extra, 4);
    expect(batches).toHaveLength(1);
    expect(batches[0]!.events.map((e) => e.event.event_uuid)).toEqual([
      'live-1',
      'live-2',
      'live-3',
    ]);
    expect(batches[0]!.dropped).toBe(4);
    expect(mock.getState().dEvents).toHaveLength(6);
  });
});
