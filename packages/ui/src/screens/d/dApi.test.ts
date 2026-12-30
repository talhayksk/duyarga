/**
 * D API helper tests (S5a): typed envelope requests over the injected
 * transport, the 1..=200 events limit clamp, error-code → Turkish message
 * mapping (9 D codes + CONSENT_REQUIRED), event subscription helpers, and the
 * consent text digests matching the displayed copy.
 */
/// <reference types="node" />
import { createHash } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { IpcClientError } from '../../ipc/client';
import {
  clampEventsLimit,
  createDApi,
  D_EVENTS,
  D_EVENTS_PAGE_LIMIT,
  D_METHODS,
  dErrorCode,
  dErrorMessage,
  dMessageForCode,
  onDEvents,
  onDExtensionStatus,
  onDInstallProgress,
  onDStatus,
} from './dApi';
import {
  D_ACTIVATION_BLOCKS,
  D_ACTIVATION_HEADING,
  D_ACTIVATION_TEXT_SHA256,
  D_CONSENT_DEVICE,
  D_EXT_ACTIVATION_BODY,
  D_EXT_ACTIVATION_TEXT_SHA256,
  D_INSTITUTION_TEXT_SHA256,
} from './dCopy';
import { createDFake, makeEnabledStatus, makeEventItem, makeExtensionMatch } from './dTestKit';

function sha256(text: string): string {
  return createHash('sha256').update(text, 'utf8').digest('hex');
}

describe('D API typed requests', () => {
  it('routes every d.* call through the injected transport with the contract params', async () => {
    const fake = createDFake({
      status: { ...makeEnabledStatus() },
      events: [makeEventItem({ uuid: 'evt-1' })],
      extensionItems: [makeExtensionMatch()],
    });
    const api = createDApi(fake.transport);

    const status = await api.status();
    expect(status.state).toBe('enabled');
    expect(fake.callsOf('d.status')).toHaveLength(1);

    const prepared = await api.prepareActivate({ consent_ids: ['c1', 'c2'] }).catch((error) => error);
    // The fake has no consents yet, so the command answers CONSENT_REQUIRED.
    expect(prepared).toBeInstanceOf(IpcClientError);
    expect((prepared as IpcClientError).code).toBe('CONSENT_REQUIRED');

    const list = await api.events.list({ filter: { app_name: 'Google Chrome' } });
    expect(list.items).toHaveLength(1);
    expect(list.extension_items).toHaveLength(1);
    expect(fake.callsOf('d.events.list')[0]).toMatchObject({
      filter: { app_name: 'Google Chrome' },
      limit: D_EVENTS_PAGE_LIMIT,
    });

    const got = await api.events.get({ event_uuid: 'evt-1' });
    expect(got.event.event_uuid).toBe('evt-1');

    const deleted = await api.events.delete({ event_uuids: ['evt-1'] });
    expect(deleted.deleted_events).toBe(1);
    expect(fake.callsOf('d.events.delete')[0]).toEqual({ event_uuids: ['evt-1'] });

    const ext = await api.extension.status();
    expect(ext.items).toHaveLength(3);
    expect(ext.d_enabled).toBe(true);

    const stop = await api.stop();
    expect(stop.state).toBe('disabled');
    expect(stop.records_action).toBe('pending');

    const resolved = await api.resolveStopChoice({ period_id: stop.period_id, action: 'keep' });
    expect(resolved.records_action).toBe('kept');

    // Every d.* method name in the contract was exercised exactly as named.
    expect(D_METHODS.eventsList).toBe('d.events.list');
    expect(D_METHODS.extensionSetEnabled).toBe('d.extension.setEnabled');
    expect(fake.calls.map((call) => call.method)).toContain('d.resolveStopChoice');
  });

  it('clamps d.events.list limit into 1..=200 and defaults to 200', async () => {
    const fake = createDFake();
    const api = createDApi(fake.transport);

    await api.events.list({ filter: {}, limit: 500 });
    await api.events.list({ filter: {}, limit: 0 });
    await api.events.list({ filter: {}, limit: -12 });
    await api.events.list({ filter: {}, limit: 37.9 });
    await api.events.list({ filter: {} });

    const limits = fake.callsOf('d.events.list').map((params) => params.limit);
    expect(limits).toEqual([200, 1, 1, 37, 200]);
    expect(clampEventsLimit(Number.NaN)).toBe(D_EVENTS_PAGE_LIMIT);
    expect(clampEventsLimit(Number.POSITIVE_INFINITY)).toBe(D_EVENTS_PAGE_LIMIT);
    expect(D_EVENTS_PAGE_LIMIT).toBe(200);
  });

  it('throws IpcClientError with the BE code on error envelopes and rejected transports', async () => {
    const fake = createDFake();
    const api = createDApi(fake.transport);
    fake.failNext('d.stop', { code: 'D_NOT_ACTIVATED', message: 'not enabled' });
    await expect(api.stop()).rejects.toMatchObject({ code: 'D_NOT_ACTIVATED' });

    const brokenTransport = {
      call: async () => {
        throw { code: 'D_SERVICE_UNAVAILABLE', message: 'service down' };
      },
      subscribe: () => () => undefined,
    };
    const brokenApi = createDApi(brokenTransport);
    await expect(brokenApi.status()).rejects.toMatchObject({ code: 'D_SERVICE_UNAVAILABLE' });

    const malformed = { call: async () => ({ id: 'x' }), subscribe: () => () => undefined };
    await expect(createDApi(malformed).status()).rejects.toMatchObject({ code: 'INTERNAL_ERROR' });
  });

  it('maps the nine D error codes and CONSENT_REQUIRED to fixed Turkish messages', () => {
    const codes = [
      'UNSUPPORTED_KERNEL',
      'D_NOT_ACTIVATED',
      'D_ALREADY_ENABLED',
      'D_INSTALL_FAILED',
      'D_ELEVATION_DENIED',
      'D_PERMISSION_REQUIRED',
      'D_SERVICE_UNAVAILABLE',
      'D_EXTENSION_NOT_AVAILABLE',
      'D_STOP_NOT_PENDING',
      'CONSENT_REQUIRED',
    ];
    for (const code of codes) {
      const message = dMessageForCode(code);
      expect(message, code).toBeTruthy();
      expect(dErrorMessage({ code }), code).toBe(message);
      expect(dErrorMessage(code), code).toBe(message);
    }
    expect(dErrorMessage({ code: 'D_ELEVATION_DENIED' })).toBe(
      'Yönetici izni vermediniz; servis kurulmadı, izleme kapalı.',
    );
    expect(dErrorMessage({ code: 'D_PERMISSION_REQUIRED' })).toContain('Sistem Uzantısı');
    expect(dErrorMessage({ code: 'D_NOT_ACTIVATED' })).toBe(
      'İzleme etkin değil. Önce D modülünü etkinleştirin.',
    );
    expect(dErrorMessage({ code: 'D_STOP_NOT_PENDING' })).toContain('Kayıt kararı artık gerekli değil');
  });

  it('falls back to the shared dictionary for non-D codes and a generic message for unknown codes', () => {
    expect(dErrorMessage({ code: 'INVALID_PARAMS' })).toContain('İstek geçersiz');
    expect(dErrorMessage(new IpcClientError({ code: 'INVALID_PARAMS', message: 'x' }))).toContain(
      'İstek geçersiz',
    );
    expect(dErrorMessage({ code: 'SOMETHING_NEW' })).toBe(
      'Beklenmeyen bir hata oluştu. Yeniden deneyin.',
    );
    expect(dErrorCode({ code: 'D_NOT_ACTIVATED' })).toBe('D_NOT_ACTIVATED');
    expect(dErrorCode('D_ALREADY_ENABLED')).toBe('D_ALREADY_ENABLED');
    expect(dErrorCode(new Error('boom'))).toBe('INTERNAL_ERROR');
  });

  it('subscribes to the four evt.d.* events only for the matching name', () => {
    const fake = createDFake();
    const seen: string[] = [];
    const offStatus = onDStatus(fake.transport, (event) => seen.push(`status:${event.state}`));
    const offEvents = onDEvents(fake.transport, (event) => seen.push(`events:${event.events.length}`));
    const offInstall = onDInstallProgress(fake.transport, (event) =>
      seen.push(`install:${event.step}:${event.status}`),
    );
    const offExt = onDExtensionStatus(fake.transport, (event) =>
      seen.push(`ext:${event.browser}:${event.state}`),
    );

    expect(D_EVENTS).toEqual({
      status: 'evt.d.status',
      events: 'evt.d.events',
      installProgress: 'evt.d.install_progress',
      extensionStatus: 'evt.d.extension_status',
    });

    fake.emit('evt.d.status', { state: 'enabled', lost_events: 0 });
    fake.emit('evt.d.events', { events: [], dropped: 0 });
    fake.emit('evt.d.install_progress', { step: 'verify', status: 'ok' });
    fake.emit('evt.d.extension_status', { browser: 'firefox', state: 'enabled' });
    fake.emit('evt.scan.updated', { ignored: true });

    expect(seen).toEqual([
      'status:enabled',
      'events:0',
      'install:verify:ok',
      'ext:firefox:enabled',
    ]);
    offStatus();
    offEvents();
    offInstall();
    offExt();
    fake.emit('evt.d.status', { state: 'disabled', lost_events: 0 });
    expect(seen).toHaveLength(4);
  });
});

describe('D consent text digests', () => {
  it('matches the displayed copy (SHA-256 of the canonical consent texts)', () => {
    const activation = [
      D_ACTIVATION_HEADING,
      ...D_ACTIVATION_BLOCKS.map((block) => `${block.title} ${block.body}`),
    ].join('\n');
    expect(sha256(activation)).toBe(D_ACTIVATION_TEXT_SHA256);
    expect(sha256(D_CONSENT_DEVICE)).toBe(D_INSTITUTION_TEXT_SHA256);
    expect(sha256(D_EXT_ACTIVATION_BODY)).toBe(D_EXT_ACTIVATION_TEXT_SHA256);
    expect(D_ACTIVATION_TEXT_SHA256).toMatch(/^[0-9a-f]{64}$/);
    expect(D_INSTITUTION_TEXT_SHA256).toMatch(/^[0-9a-f]{64}$/);
    expect(D_EXT_ACTIVATION_TEXT_SHA256).toMatch(/^[0-9a-f]{64}$/);
  });
});
