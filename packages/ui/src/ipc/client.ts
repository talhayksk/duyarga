/**
 * IPC client: builds `{id, method, params}` envelopes, parses `{id, result}` /
 * `{id, error}` and exposes core events. Works over any Transport (the Tauri
 * invoke bridge in the desktop shell, the in-memory mock in browser preview and
 * tests) — both return the same generated wire shapes.
 */
import type {
  EventListener,
  IpcErrorPayload,
  IpcRequest,
  MethodMap,
  Transport,
} from './contract';

export class IpcClientError extends Error {
  readonly code: string;
  readonly details: unknown;
  /** English diagnostic from the core. For logs only — never render it. */
  readonly diagnostic: string;

  constructor(payload: IpcErrorPayload) {
    super(payload.message);
    this.name = 'IpcClientError';
    this.code = payload.code;
    this.details = payload.details ?? {};
    this.diagnostic = payload.message;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isErrorPayload(value: unknown): value is IpcErrorPayload {
  return isRecord(value) && typeof value.code === 'string' && typeof value.message === 'string';
}

let fallbackCounter = 0;
function defaultId(): string {
  const c = globalThis.crypto as Crypto | undefined;
  if (c && typeof c.randomUUID === 'function') return c.randomUUID();
  fallbackCounter += 1;
  return `req-${Date.now().toString(16)}-${fallbackCounter}`;
}

export class IpcClient {
  private readonly transport: Transport;
  private readonly idFactory: () => string;

  constructor(transport: Transport, idFactory: () => string = defaultId) {
    this.transport = transport;
    this.idFactory = idFactory;
  }

  async request<M extends keyof MethodMap>(
    method: M,
    params: MethodMap[M]['params'],
  ): Promise<MethodMap[M]['result']> {
    const request: IpcRequest = {
      id: this.idFactory(),
      method,
      params: params as Record<string, unknown>,
    };

    let raw: unknown;
    try {
      raw = await this.transport.call(request);
    } catch (thrown) {
      // Tauri (or a fake) may reject with the error payload directly.
      if (isErrorPayload(thrown)) throw new IpcClientError(thrown);
      throw new IpcClientError({
        code: 'INTERNAL_ERROR',
        message: thrown instanceof Error ? thrown.message : 'Transport failure',
      });
    }

    if (isRecord(raw)) {
      if (raw.error !== undefined && raw.error !== null) {
        if (isErrorPayload(raw.error)) throw new IpcClientError(raw.error);
        throw new IpcClientError({ code: 'INTERNAL_ERROR', message: 'Malformed IPC error payload' });
      }
      if ('result' in raw) {
        return raw.result as MethodMap[M]['result'];
      }
    }
    throw new IpcClientError({ code: 'INTERNAL_ERROR', message: 'Malformed IPC response envelope' });
  }

  /** Subscribe to a core -> UI event (e.g. EVENTS.scanProgress). Returns an unsubscribe fn. */
  on(event: string, handler: (payload: unknown) => void): () => void {
    return this.transport.subscribe((name, payload) => {
      if (name === event) handler(payload);
    });
  }
}

export type { EventListener };
