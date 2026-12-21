/**
 * Tauri transport: sends the contract envelope through the desktop shell's
 * `ipc` command and forwards `{name, payload}` events from the `duyarga://event`
 * channel. Command and channel names come from the generated contract barrel
 * (`TAURI_IPC_COMMAND`, `TAURI_EVENT_CHANNEL`) so they stay in sync with
 * crates/app + crates/contract.
 *
 * Importing this module is safe outside Tauri (browser preview, tests): nothing
 * touches `window.__TAURI_INTERNALS__` until a transport is constructed and used.
 */
import { listen } from '@tauri-apps/api/event';
import {
  TAURI_EVENT_CHANNEL,
  TAURI_IPC_COMMAND,
  type EventListener,
  type IpcErrorPayload,
  type IpcRequest,
  type Transport,
} from './contract';

export interface TauriInvoker {
  invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
}

export type TauriListenFn = (
  event: string,
  handler: (event: { payload: unknown }) => void,
) => Promise<() => void>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isErrorPayload(value: unknown): value is IpcErrorPayload {
  return isRecord(value) && typeof value.code === 'string' && typeof value.message === 'string';
}

/** Reads the Tauri 2 invoke bridge from the WebView global, if present. */
export function getTauriInvoker(): TauriInvoker | null {
  const candidate = (globalThis as { __TAURI_INTERNALS__?: Partial<TauriInvoker> })
    .__TAURI_INTERNALS__;
  if (candidate && typeof candidate.invoke === 'function') {
    return candidate as TauriInvoker;
  }
  return null;
}

export function isTauriRuntime(): boolean {
  return getTauriInvoker() !== null;
}

/**
 * Sends `invoke(TAURI_IPC_COMMAND, { request: JSON.stringify(envelope) })`.
 * The shell accepts the envelope as a JSON string (or object) and always
 * answers with the response envelope object `{id, result}` / `{id, error}`;
 * a JSON-string answer is parsed defensively.
 */
export class TauriTransport implements Transport {
  private readonly internals: TauriInvoker;
  private readonly listeners = new Set<EventListener>();

  constructor(internals: TauriInvoker) {
    this.internals = internals;
  }

  async call(request: IpcRequest): Promise<unknown> {
    try {
      const raw = await this.internals.invoke(TAURI_IPC_COMMAND, {
        request: JSON.stringify(request),
      });
      return typeof raw === 'string' ? JSON.parse(raw) : raw;
    } catch (thrown) {
      if (isErrorPayload(thrown)) throw thrown;
      const message =
        thrown instanceof Error
          ? thrown.message
          : typeof thrown === 'string'
            ? thrown
            : 'Tauri invoke failed';
      throw { code: 'INTERNAL_ERROR', message } satisfies IpcErrorPayload;
    }
  }

  subscribe(listener: EventListener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Entry point for the Tauri event bridge to forward `evt.*` payloads. */
  dispatchEvent(name: string, payload: unknown): void {
    for (const listener of this.listeners) listener(name, payload);
  }
}

/**
 * Subscribes to the shell's `duyarga://event` channel and forwards each
 * `{ name, payload }` body to `dispatch`; malformed bodies are ignored.
 * Returns the unlisten function.
 */
export async function attachTauriEventBridge(
  listenFn: TauriListenFn,
  dispatch: (name: string, payload: unknown) => void,
): Promise<() => void> {
  return listenFn(TAURI_EVENT_CHANNEL, (event) => {
    const body = event?.payload;
    if (isRecord(body) && typeof body.name === 'string') {
      dispatch(body.name, body.payload);
    }
  });
}

/** Default listener bound to `@tauri-apps/api/event`. */
export const tauriListen: TauriListenFn = (event, handler) => listen(event, handler);
