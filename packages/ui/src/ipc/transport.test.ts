import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  TAURI_EVENT_CHANNEL,
  TAURI_IPC_COMMAND,
  type IpcRequest,
} from './contract';
import {
  TauriTransport,
  attachTauriEventBridge,
  getTauriInvoker,
  isTauriRuntime,
  type TauriListenFn,
} from './transport';
import {
  browserNativeBridge,
  createTauriNativeBridge,
} from './native';
import { createIpcBundle } from './index';
import { IpcClient, IpcClientError } from './client';
import { MockTransport } from './mock/MockTransport';

function clearTauriGlobal() {
  delete (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
}

afterEach(() => {
  clearTauriGlobal();
});

describe('TauriTransport (BE shell: ipc command + duyarga://event)', () => {
  it('invokes the generated IPC command with the JSON envelope string and parses the response envelope', async () => {
    const invoke = vi.fn(async (_cmd: string, args?: Record<string, unknown>) => {
      const request = JSON.parse(String(args?.request)) as IpcRequest;
      return { id: request.id, result: { workspace: { id: 'ws-1' } } };
    });
    const transport = new TauriTransport({ invoke });
    const client = new IpcClient(transport, () => 'id-1');

    const result = await client.request('workspace.getActive', {});
    expect(result).toEqual({ workspace: { id: 'ws-1' } });
    expect(TAURI_IPC_COMMAND).toBe('ipc');
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith('ipc', {
      request: JSON.stringify({ id: 'id-1', method: 'workspace.getActive', params: {} }),
    });
  });

  it('accepts a JSON-string response envelope as well as an object', async () => {
    const invoke = vi.fn(async () =>
      JSON.stringify({ id: 'x', result: { app_version: '0.1.0', contract_version: 1, db_schema: 1, platform: 'windows' } }),
    );
    const client = new IpcClient(new TauriTransport({ invoke }));
    const info = await client.request('app.info', {});
    expect(info.app_version).toBe('0.1.0');
  });

  it('surfaces an error envelope returned by the shell as IpcClientError', async () => {
    const invoke = vi.fn(async (_cmd: string, args?: Record<string, unknown>) => {
      const request = JSON.parse(String(args?.request)) as IpcRequest;
      return {
        id: request.id,
        error: { code: 'CONSENT_REQUIRED', message: 'not granted', details: { consent_kind: 'privacy_onboarding' } },
      };
    });
    const client = new IpcClient(new TauriTransport({ invoke }));
    const err = await client.request('scan.list', {}).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('CONSENT_REQUIRED');
  });

  it('normalizes a rejected command (ACL / task failure) to INTERNAL_ERROR', async () => {
    const invoke = vi.fn(async () => {
      throw 'ipc not allowed. Permissions associated with this command: core:default';
    });
    const client = new IpcClient(new TauriTransport({ invoke }));
    const err = await client.request('app.bootstrap', {}).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('INTERNAL_ERROR');
    expect(err.diagnostic).toContain('ipc not allowed');
  });

  it('normalizes malformed JSON output to INTERNAL_ERROR', async () => {
    const invoke = vi.fn(async () => '{not json');
    const client = new IpcClient(new TauriTransport({ invoke }));
    const err = await client.request('app.bootstrap', {}).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('INTERNAL_ERROR');
  });
});

describe('duyarga://event bridge', () => {
  it('subscribes to the generated channel and dispatches {name, payload} bodies to transport listeners', async () => {
    type Handler = (event: { payload: unknown }) => void;
    let capturedChannel = '';
    let capturedHandler: Handler | null = null;
    const unlisten = vi.fn();
    const listen: TauriListenFn = vi.fn(async (channel, handler) => {
      capturedChannel = channel;
      capturedHandler = handler;
      return unlisten;
    });
    const transport = new TauriTransport({ invoke: vi.fn() });
    const progress = vi.fn();
    const updated = vi.fn();
    const client = new IpcClient(transport);
    const offProgress = client.on('evt.scan.progress', progress);
    const offUpdated = client.on('evt.scan.updated', updated);

    const detach = await attachTauriEventBridge(listen, (name, payload) =>
      transport.dispatchEvent(name, payload),
    );
    expect(listen).toHaveBeenCalledTimes(1);
    expect(capturedChannel).toBe(TAURI_EVENT_CHANNEL);
    expect(TAURI_EVENT_CHANNEL).toBe('duyarga://event');

    // BE ShellSink emits Event::to_json() = { name, payload } inside the Tauri event payload.
    capturedHandler!({
      payload: { name: 'evt.scan.progress', payload: { scan_id: 's1', step: 'secrets', current: 4, total: 6 } },
    });
    expect(progress).toHaveBeenCalledTimes(1);
    expect(progress).toHaveBeenCalledWith({ scan_id: 's1', step: 'secrets', current: 4, total: 6 });
    expect(updated).not.toHaveBeenCalled();

    capturedHandler!({ payload: { name: 'evt.scan.updated', payload: { scan_id: 's1', status: 'completed' } } });
    expect(updated).toHaveBeenCalledWith({ scan_id: 's1', status: 'completed' });

    // Malformed bodies are ignored without throwing.
    capturedHandler!({ payload: null });
    capturedHandler!({ payload: { name: 42, payload: {} } });
    capturedHandler!({ payload: 'text' });
    expect(progress).toHaveBeenCalledTimes(1);

    offProgress();
    capturedHandler!({ payload: { name: 'evt.scan.progress', payload: { scan_id: 's1', step: 'report', current: 6, total: 6 } } });
    expect(progress).toHaveBeenCalledTimes(1);

    offUpdated();
    await detach();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});

describe('runtime transport selection', () => {
  it('uses MockTransport + browser native bridge when no Tauri runtime is present', () => {
    expect(getTauriInvoker()).toBeNull();
    expect(isTauriRuntime()).toBe(false);
    const bundle = createIpcBundle();
    expect(bundle.mocked).toBe(true);
    expect(bundle.tauri).toBe(false);
    expect(bundle.transport).toBeInstanceOf(MockTransport);
    expect(bundle.native.available).toBe(false);
    expect(bundle.client).toBeInstanceOf(IpcClient);
    (bundle.transport as MockTransport).dispose();
  });

  it('uses TauriTransport + Tauri native bridge and attaches the event bridge when __TAURI_INTERNALS__ exists', async () => {
    const invoke = vi.fn(async () => ({ id: 'x', result: {} }));
    (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke };
    expect(isTauriRuntime()).toBe(true);
    expect(getTauriInvoker()?.invoke).toBe(invoke);

    let handler: ((event: { payload: unknown }) => void) | null = null;
    const listen: TauriListenFn = vi.fn(async (_channel, h) => {
      handler = h;
      return () => {};
    });
    const bundle = createIpcBundle({ listen });
    expect(bundle.tauri).toBe(true);
    expect(bundle.mocked).toBe(false);
    expect(bundle.transport).toBeInstanceOf(TauriTransport);
    expect(bundle.native.available).toBe(true);
    expect(listen).toHaveBeenCalledWith('duyarga://event', expect.any(Function));

    // Events delivered on the bridge reach the transport subscribers.
    const seen = vi.fn();
    bundle.transport.subscribe(seen);
    await Promise.resolve();
    handler!({ payload: { name: 'evt.findings.updated', payload: { session_id: 's1' } } });
    expect(seen).toHaveBeenCalledWith('evt.findings.updated', { session_id: 's1' });
  });
});

describe('native bridge wrappers (folder dialog + window close)', () => {
  it('browser bridge is a no-op and not available', async () => {
    expect(browserNativeBridge.available).toBe(false);
    await expect(browserNativeBridge.openDirectory()).resolves.toBeNull();
    await expect(browserNativeBridge.closeWindow()).resolves.toBeUndefined();
  });

  it('Tauri bridge opens the OS folder dialog with {directory:true} and returns the picked path', async () => {
    const openDirectoryDialog = vi.fn(async () => 'C:\\Projeler\\SiparisYonetimi' as string | string[] | null);
    const closeCurrentWindow = vi.fn(async () => {});
    const bridge = createTauriNativeBridge({ openDirectoryDialog, closeCurrentWindow });
    expect(bridge.available).toBe(true);
    await expect(bridge.openDirectory()).resolves.toBe('C:\\Projeler\\SiparisYonetimi');
    expect(openDirectoryDialog).toHaveBeenCalledWith({ directory: true });
    await bridge.closeWindow();
    expect(closeCurrentWindow).toHaveBeenCalledTimes(1);
  });

  it('maps a cancelled dialog to null and an array result to its first path', async () => {
    const cancelled = createTauriNativeBridge({ openDirectoryDialog: async () => null });
    await expect(cancelled.openDirectory()).resolves.toBeNull();
    const multiple = createTauriNativeBridge({
      openDirectoryDialog: async () => ['C:\\bir', 'C:\\iki'],
    });
    await expect(multiple.openDirectory()).resolves.toBe('C:\\bir');
  });
});
