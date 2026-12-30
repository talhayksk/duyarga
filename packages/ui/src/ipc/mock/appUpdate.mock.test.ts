import { describe, expect, it } from 'vitest';
import type {
  AppUpdateCheckResult,
  AppUpdateEvent,
  AppUpdateInstallResult,
  AppUpdatePrepareInstallResult,
} from '../contract';
import { createMock, grantConsent, seedReady, TEST_NOW } from '../../test/renderApp';
import { APP_UPDATE_AVAILABLE_VERSION, APP_VERSION, D_SAMPLE_PERIOD_ID } from './fixtures';
import { MockTransport, type MockAppUpdateScenario } from './MockTransport';

async function call(
  mock: MockTransport,
  method: string,
  params: Record<string, unknown> = {},
) {
  return mock.call({ id: `t-${method}`, method, params });
}

async function ready(scenario: MockAppUpdateScenario, extra: Record<string, unknown> = {}) {
  const mock = createMock({ appUpdate: scenario, ...extra });
  await seedReady(mock, { completedScan: true });
  return mock;
}

function collectEvents(mock: MockTransport) {
  const events: Array<{ event: string; payload: unknown }> = [];
  mock.subscribe((event, payload) => events.push({ event, payload }));
  return events;
}

describe('mock appUpdate (#32 / P0 + P3)', () => {
  it('default up_to_date check reports the current version and channel without any event', async () => {
    const mock = await ready('up_to_date');
    const events = collectEvents(mock);
    const result = await call(mock, 'appUpdate.check');
    if ('error' in result) throw new Error(result.error.code);
    const check = result.result as AppUpdateCheckResult;
    expect(check.current_version).toBe(APP_VERSION);
    expect(check.channel).toBe('stable');
    expect(check.status).toBe('up_to_date');
    expect(check.latest_version).toBe(APP_VERSION);
    expect(check.error_code).toBeUndefined();
    expect(events).toHaveLength(0);
    expect(mock.getState().appUpdate.checkStatus).toBe('up_to_date');
  });

  it.each([
    ['offline', 'APP_UPDATE_NETWORK', 'offline'],
    ['check_error', 'APP_UPDATE_FAILED', 'error'],
  ] as const)('%s check is a result (not an error envelope) with error_code %s', async (scenario, code, status) => {
    const mock = await ready(scenario);
    const result = await call(mock, 'appUpdate.check');
    if ('error' in result) throw new Error(`unexpected envelope error ${result.error.code}`);
    const check = result.result as AppUpdateCheckResult;
    expect(check.status).toBe(status);
    expect(check.error_code).toBe(code);
    expect(check.current_version).toBe(APP_VERSION);
  });

  it('available: check emits evt.appUpdate, prepareInstall issues a 64-hex token without downloading, install consumes it once', async () => {
    const mock = await ready('available');
    const events = collectEvents(mock);

    const checked = await call(mock, 'appUpdate.check');
    if ('error' in checked) throw new Error(checked.error.code);
    expect((checked.result as AppUpdateCheckResult).status).toBe('available');
    expect((checked.result as AppUpdateCheckResult).latest_version).toBe(
      APP_UPDATE_AVAILABLE_VERSION,
    );
    const firstEvent = events[events.length - 1]!.payload as AppUpdateEvent;
    expect(firstEvent.state).toBe('idle');
    expect(firstEvent.latest_version).toBe(APP_UPDATE_AVAILABLE_VERSION);

    // prepareInstall never downloads; only the version from the last available check is accepted.
    const wrongVersion = await call(mock, 'appUpdate.prepareInstall', { version: '9.9.9' });
    expect('error' in wrongVersion && wrongVersion.error.code).toBe('APP_UPDATE_NOT_AVAILABLE');
    expect(mock.getState().appUpdate.pendingInstall).toBe(false);

    const prepared = await call(mock, 'appUpdate.prepareInstall', {
      version: APP_UPDATE_AVAILABLE_VERSION,
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const token = (prepared.result as AppUpdatePrepareInstallResult).confirm_token;
    expect(token).toMatch(/^[0-9a-f]{64}$/);
    expect(mock.getState().appUpdate.state).toBe('downloading');
    expect(mock.getState().appUpdate.pendingInstall).toBe(true);
    expect((events[events.length - 1]!.payload as AppUpdateEvent).state).toBe('downloading');

    // A mismatched token is rejected and does not consume the pending token.
    const mismatch = await call(mock, 'appUpdate.install', { confirm_token: '0'.repeat(64) });
    expect('error' in mismatch && mismatch.error.code).toBe('APP_UPDATE_NOT_AVAILABLE');
    expect(mock.getState().appUpdate.pendingInstall).toBe(true);

    const installed = await call(mock, 'appUpdate.install', { confirm_token: token });
    if ('error' in installed) throw new Error(installed.error.code);
    const installResult = installed.result as AppUpdateInstallResult;
    expect(installResult.state).toBe('installing');
    expect(installResult.installed_version).toBe(APP_UPDATE_AVAILABLE_VERSION);
    expect(mock.getState().appUpdate.state).toBe('installing');
    expect(mock.getState().appUpdate.pendingInstall).toBe(false);
    expect((events[events.length - 1]!.payload as AppUpdateEvent).state).toBe('installing');

    // Single use: the same token cannot install twice.
    const replay = await call(mock, 'appUpdate.install', { confirm_token: token });
    expect('error' in replay && replay.error.code).toBe('APP_UPDATE_NOT_AVAILABLE');
    expect((replay as { error: { details?: Record<string, unknown> } }).error.details?.reason).toBe(
      'no_pending_install',
    );

    // Already installing: a new prepareInstall fails with APP_UPDATE_FAILED.
    const whileInstalling = await call(mock, 'appUpdate.prepareInstall', {
      version: APP_UPDATE_AVAILABLE_VERSION,
    });
    expect('error' in whileInstalling && whileInstalling.error.code).toBe('APP_UPDATE_FAILED');
  });

  it('prepareInstall before any available check returns APP_UPDATE_NOT_AVAILABLE', async () => {
    const mock = await ready('available');
    const prepared = await call(mock, 'appUpdate.prepareInstall', {
      version: APP_UPDATE_AVAILABLE_VERSION,
    });
    expect('error' in prepared && prepared.error.code).toBe('APP_UPDATE_NOT_AVAILABLE');
    expect(mock.getState().appUpdate.state).toBe('idle');
  });

  it('the confirm token expires after 10 minutes and marks the state failed', async () => {
    let nowMs = TEST_NOW.getTime();
    const mock = new MockTransport({ now: () => new Date(nowMs), appUpdate: 'available' });
    await grantConsent(mock);
    await call(mock, 'appUpdate.check');
    const prepared = await call(mock, 'appUpdate.prepareInstall', {
      version: APP_UPDATE_AVAILABLE_VERSION,
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const token = (prepared.result as AppUpdatePrepareInstallResult).confirm_token;
    nowMs += 600_001;
    const events = collectEvents(mock);
    const expired = await call(mock, 'appUpdate.install', { confirm_token: token });
    expect('error' in expired && expired.error.code).toBe('APP_UPDATE_NOT_AVAILABLE');
    expect((expired as { error: { details?: Record<string, unknown> } }).error.details?.reason).toBe(
      'expired_token',
    );
    expect(mock.getState().appUpdate.state).toBe('failed');
    expect((events[events.length - 1]!.payload as AppUpdateEvent).state).toBe('failed');
  });

  it.each([
    ['network_error', 'APP_UPDATE_NETWORK', 'download'],
    ['signature_error', 'APP_UPDATE_SIGNATURE', 'verify'],
    ['not_available', 'APP_UPDATE_NOT_AVAILABLE', 'install'],
    ['install_failed', 'APP_UPDATE_FAILED', 'install'],
  ] as const)(
    'install failure %s returns %s, emits failed and keeps the current version',
    async (scenario, code, stage) => {
      const mock = await ready(scenario);
      await call(mock, 'appUpdate.check');
      const prepared = await call(mock, 'appUpdate.prepareInstall', {
        version: APP_UPDATE_AVAILABLE_VERSION,
      });
      if ('error' in prepared) throw new Error(prepared.error.code);
      const token = (prepared.result as AppUpdatePrepareInstallResult).confirm_token;
      const events = collectEvents(mock);
      const failed = await call(mock, 'appUpdate.install', { confirm_token: token });
      expect('error' in failed && failed.error.code).toBe(code);
      expect((failed as { error: { details?: Record<string, unknown> } }).error.details).toMatchObject({
        version: APP_UPDATE_AVAILABLE_VERSION,
        stage,
      });
      expect(mock.getState().appUpdate.state).toBe('failed');
      expect(mock.getState().appUpdate.errorCode).toBe(code);
      expect((events[events.length - 1]!.payload as AppUpdateEvent).state).toBe('failed');
      const info = await call(mock, 'app.info');
      if ('error' in info) throw new Error(info.error.code);
      expect((info.result as { app_version: string }).app_version).toBe(APP_VERSION);
    },
  );

  it('install stops an enabled D service first (period closed as upgrade/kept, no keep/delete prompt)', async () => {
    const mock = await ready('available', {
      d: {
        status: {
          state: 'enabled',
          service_installed: true,
          service_running: true,
          enabled_at: TEST_NOW.toISOString(),
          started_at: TEST_NOW.toISOString(),
          active_period: {
            id: D_SAMPLE_PERIOD_ID,
            started_at: TEST_NOW.toISOString(),
            records_action: 'pending',
            event_count: 3,
          },
        },
      },
    });
    const events = collectEvents(mock);
    await call(mock, 'appUpdate.check');
    const prepared = await call(mock, 'appUpdate.prepareInstall', {
      version: APP_UPDATE_AVAILABLE_VERSION,
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const token = (prepared.result as AppUpdatePrepareInstallResult).confirm_token;
    const installed = await call(mock, 'appUpdate.install', { confirm_token: token });
    if ('error' in installed) throw new Error(installed.error.code);
    const state = mock.getState();
    expect(state.d.state).toBe('disabled');
    expect(state.d.pending_stop_period).toBeUndefined();
    expect(state.d.active_period).toBeUndefined();
    expect(events.some((e) => e.event === 'evt.d.status')).toBe(true);
  });

  it('D disabled: install never emits evt.d.status', async () => {
    const mock = await ready('available');
    const events = collectEvents(mock);
    await call(mock, 'appUpdate.check');
    const prepared = await call(mock, 'appUpdate.prepareInstall', {
      version: APP_UPDATE_AVAILABLE_VERSION,
    });
    if ('error' in prepared) throw new Error(prepared.error.code);
    const token = (prepared.result as AppUpdatePrepareInstallResult).confirm_token;
    const installed = await call(mock, 'appUpdate.install', { confirm_token: token });
    if ('error' in installed) throw new Error(installed.error.code);
    expect(events.some((e) => e.event === 'evt.d.status')).toBe(false);
  });

  it('appUpdate.* is privacy-gated', async () => {
    const mock = createMock({ appUpdate: 'available' });
    const blocked = await call(mock, 'appUpdate.check');
    expect('error' in blocked && blocked.error.code).toBe('CONSENT_REQUIRED');
  });
});
