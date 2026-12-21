import { IpcClient } from './client';
import type { Transport } from './contract';
import { MockTransport } from './mock/MockTransport';
import { browserNativeBridge, createTauriNativeBridge, type NativeBridge } from './native';
import {
  TauriTransport,
  attachTauriEventBridge,
  getTauriInvoker,
  tauriListen,
  type TauriListenFn,
} from './transport';

export interface IpcBundle {
  client: IpcClient;
  transport: Transport;
  /** True when running against the in-memory mock (browser preview / tests). */
  mocked: boolean;
  /** Native shell operations (OS folder dialog, window close) or the browser no-op bridge. */
  native: NativeBridge;
  /** True when the bundle talks to the real Tauri shell. */
  tauri: boolean;
}

export interface CreateIpcBundleDeps {
  /** Override the Tauri event listener (tests inject a fake; desktop uses @tauri-apps/api/event). */
  listen?: TauriListenFn;
}

/**
 * Selects the transport at runtime:
 *  - inside the Tauri shell (`window.__TAURI_INTERNALS__.invoke` present):
 *    TauriTransport (`ipc` command + `duyarga://event` bridge) and the real
 *    native bridge (folder dialog + window close);
 *  - everywhere else (browser preview, tests): MockTransport + browser bridge.
 */
export function createIpcBundle(deps: CreateIpcBundleDeps = {}): IpcBundle {
  const invoker = getTauriInvoker();
  if (invoker) {
    const transport = new TauriTransport(invoker);
    const listenFn = deps.listen ?? tauriListen;
    void attachTauriEventBridge(listenFn, (name, payload) => transport.dispatchEvent(name, payload)).catch(
      () => {
        /* event channel unavailable: requests still work, only live progress is lost */
      },
    );
    return {
      client: new IpcClient(transport),
      transport,
      mocked: false,
      native: createTauriNativeBridge(),
      tauri: true,
    };
  }

  const transport = new MockTransport({ autoTick: true, tickMs: 400 });
  return {
    client: new IpcClient(transport),
    transport,
    mocked: true,
    native: browserNativeBridge,
    tauri: false,
  };
}

export { IpcClient, IpcClientError } from './client';
export { MockTransport } from './mock/MockTransport';
export {
  TauriTransport,
  attachTauriEventBridge,
  getTauriInvoker,
  isTauriRuntime,
} from './transport';
export { browserNativeBridge, createTauriNativeBridge } from './native';
export type { NativeBridge } from './native';
export { EVENTS } from './contract';
