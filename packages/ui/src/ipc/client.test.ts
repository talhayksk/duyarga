import { describe, expect, it, vi } from 'vitest';
import { IpcClient, IpcClientError } from './client';
import type { IpcErrorPayload, IpcRequest, Transport } from './contract';

function fakeTransport(respond: (req: IpcRequest) => Promise<unknown> | unknown) {
  const calls: IpcRequest[] = [];
  const listeners = new Set<(event: string, payload: unknown) => void>();
  const transport: Transport = {
    async call(req) {
      calls.push(req);
      return respond(req);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
  return {
    transport,
    calls,
    emit(event: string, payload: unknown) {
      for (const l of listeners) l(event, payload);
    },
  };
}

describe('IpcClient', () => {
  it('builds the {id, method, params} envelope and returns result from {id, result}', async () => {
    const t = fakeTransport((req) => ({ id: req.id, result: { app_version: '0.1.0' } }));
    const client = new IpcClient(t.transport, () => 'fixed-id-1');
    const result = await client.request('app.info', {});
    expect(result).toEqual({ app_version: '0.1.0' });
    expect(t.calls).toHaveLength(1);
    expect(t.calls[0]).toEqual({ id: 'fixed-id-1', method: 'app.info', params: {} });
  });

  it('generates a unique id per request when no id factory is injected', async () => {
    const t = fakeTransport((req) => ({ id: req.id, result: { workspace: null } }));
    const client = new IpcClient(t.transport);
    await client.request('workspace.getActive', {});
    await client.request('workspace.getActive', {});
    expect(t.calls[0]!.id).not.toBe(t.calls[1]!.id);
    expect(t.calls[0]!.id.length).toBeGreaterThan(8);
  });

  it('maps the {id, error} envelope to IpcClientError with code, details and diagnostic', async () => {
    const t = fakeTransport((req) => ({
      id: req.id,
      error: {
        code: 'WORKSPACE_UNREADABLE',
        message: 'Permission denied: cannot read workspace root',
        details: { reason: 'permission_denied' },
      },
    }));
    const client = new IpcClient(t.transport);
    const err = await client.request('workspace.detect', { path: 'C:\\x' }).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('WORKSPACE_UNREADABLE');
    expect(err.details).toEqual({ reason: 'permission_denied' });
    expect(err.diagnostic).toBe('Permission denied: cannot read workspace root');
  });

  it('accepts a rejected error payload from the transport (Tauri Err form)', async () => {
    const t = fakeTransport(() => {
      throw {
        code: 'WORKSPACE_UNREADABLE',
        message: 'Permission denied',
        details: { reason: 'permission_denied' },
      } satisfies IpcErrorPayload;
    });
    const client = new IpcClient(t.transport);
    const err = await client.request('workspace.detect', { path: 'C:\\x' }).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('WORKSPACE_UNREADABLE');
    expect(err.details).toEqual({ reason: 'permission_denied' });
  });

  it('normalizes an unexpected transport exception to INTERNAL_ERROR', async () => {
    const t = fakeTransport(() => {
      throw new Error('transport exploded');
    });
    const client = new IpcClient(t.transport);
    const err = await client.request('app.bootstrap', {}).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('INTERNAL_ERROR');
  });

  it('treats a malformed envelope as INTERNAL_ERROR', async () => {
    const t = fakeTransport(() => ({ unexpected: true }));
    const client = new IpcClient(t.transport);
    const err = await client.request('app.bootstrap', {}).catch((e) => e);
    expect(err).toBeInstanceOf(IpcClientError);
    expect(err.code).toBe('INTERNAL_ERROR');
  });

  it('delivers only subscribed events and stops after unsubscribe', () => {
    const t = fakeTransport(() => ({ id: 'x', result: null }));
    const client = new IpcClient(t.transport);
    const progress = vi.fn();
    const unfocus = client.on('evt.scan.progress', progress);
    t.emit('evt.scan.updated', { scan_id: 's', status: 'completed' });
    t.emit('evt.scan.progress', { scan_id: 's', step: 'secrets', current: 4, total: 6 });
    expect(progress).toHaveBeenCalledTimes(1);
    expect(progress).toHaveBeenCalledWith({ scan_id: 's', step: 'secrets', current: 4, total: 6 });
    unfocus();
    t.emit('evt.scan.progress', { scan_id: 's', step: 'report', current: 6, total: 6 });
    expect(progress).toHaveBeenCalledTimes(1);
  });
});
