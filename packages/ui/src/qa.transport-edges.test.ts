/**
 * QA edge-case tests for the FE IPC layer that were not covered elsewhere:
 *  - TauriTransport: rejected ApiError-shaped objects / envelopes without
 *    `details`, and non-Error rejections;
 *  - runtime selection when `__TAURI_INTERNALS__` exists but `invoke` is not
 *    callable (must fall back to the mock);
 *  - native bridge wrappers: dialog / window-close failures propagate as
 *    rejections (the screens catch them and fall back to the labelled input /
 *    local exit screen).
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { IpcClient, IpcClientError } from './ipc/client';
import { TauriTransport, getTauriInvoker, isTauriRuntime } from './ipc/transport';
import { createIpcBundle } from './ipc';
import { MockTransport } from './ipc/mock/MockTransport';
import { browserNativeBridge, createTauriNativeBridge } from './ipc/native';

function clearTauriGlobal() {
  delete (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
}

afterEach(() => {
  clearTauriGlobal();
});

describe('TauriTransport error-edge mapping', () => {
  it('keeps the canonical code and details when invoke rejects with an ApiError-shaped object', async () => {
    const invoke = vi.fn(async () => {
      throw { code: 'SCAN_ALREADY_RUNNING', message: 'Another scan is already running.', details: { scan_id: 's-1' } };
    });
    const client = new IpcClient(new TauriTransport({ invoke }));
    const err = await client.request('scan.start', { kind: 'passive' }).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('SCAN_ALREADY_RUNNING');
    expect(err.details).toEqual({ scan_id: 's-1' });
    expect(err.diagnostic).toBe('Another scan is already running.');
  });

  it('maps an error envelope without details to code + empty details (never undefined)', async () => {
    const invoke = vi.fn(async (_cmd: string, args?: Record<string, unknown>) => {
      const request = JSON.parse(String(args?.request)) as { id: string };
      return {
        id: request.id,
        error: { code: 'CONSENT_REQUIRED', message: 'Privacy onboarding consent has not been granted.' },
      };
    });
    const client = new IpcClient(new TauriTransport({ invoke }));
    const err = await client.request('scan.start', { kind: 'passive' }).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('CONSENT_REQUIRED');
    expect(err.details).toEqual({});
  });

  it('keeps a thrown Error message as the diagnostic while normalizing the code to INTERNAL_ERROR', async () => {
    const invoke = vi.fn(async () => {
      throw new Error('window closed mid-call');
    });
    const client = new IpcClient(new TauriTransport({ invoke }));
    const err = await client.request('app.bootstrap', {}).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('INTERNAL_ERROR');
    expect(err.diagnostic).toBe('window closed mid-call');
  });

  it('accepts a JSON-string response envelope and rejects a JSON-string that is not an envelope', async () => {
    const okInvoke = vi.fn(async () => JSON.stringify({ id: 'x', result: { workspace: null } }));
    await expect(new IpcClient(new TauriTransport({ invoke: okInvoke })).request('workspace.getActive', {})).resolves.toEqual({
      workspace: null,
    });

    const notEnvelope = vi.fn(async () => JSON.stringify([1, 2, 3]));
    const err = await new IpcClient(new TauriTransport({ invoke: notEnvelope }))
      .request('app.info', {})
      .catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('INTERNAL_ERROR');
  });
});

describe('runtime selection edge cases', () => {
  it('ignores a __TAURI_INTERNALS__ whose invoke is not callable and falls back to MockTransport', () => {
    (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke: 'not-a-function' };
    expect(getTauriInvoker()).toBeNull();
    expect(isTauriRuntime()).toBe(false);
    const bundle = createIpcBundle();
    expect(bundle.tauri).toBe(false);
    expect(bundle.mocked).toBe(true);
    expect(bundle.transport).toBeInstanceOf(MockTransport);
    expect(bundle.native).toBe(browserNativeBridge);
    (bundle.transport as MockTransport).dispose();
  });
});

describe('native bridge wrappers — failure propagation', () => {
  it('propagates a failed folder dialog as a rejection so the screen can fall back to the path input', async () => {
    const openDirectoryDialog = vi.fn(async () => {
      throw new Error('dialog permission denied');
    });
    const bridge = createTauriNativeBridge({
      openDirectoryDialog,
      closeCurrentWindow: async () => {},
    });
    await expect(bridge.openDirectory()).rejects.toThrow('dialog permission denied');
    expect(openDirectoryDialog).toHaveBeenCalledWith({ directory: true });
  });

  it('maps an empty array dialog result to null and propagates a failed window close', async () => {
    const close = vi.fn(async () => {
      throw new Error('window unavailable');
    });
    const bridge = createTauriNativeBridge({
      openDirectoryDialog: async () => [],
      closeCurrentWindow: close,
    });
    await expect(bridge.openDirectory()).resolves.toBeNull();
    await expect(bridge.closeWindow()).rejects.toThrow('window unavailable');
    expect(close).toHaveBeenCalledTimes(1);
  });
});
