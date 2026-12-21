import { createContext, useContext } from 'react';
import type { IpcClient } from '../ipc/client';
import type { Transport } from '../ipc/contract';
import type { NativeBridge } from '../ipc/native';

export interface IpcContextValue {
  client: IpcClient;
  transport: Transport;
  /** True when running against MockTransport (browser preview / tests). */
  mocked: boolean;
  /** Native shell bridge: OS folder dialog + window close in Tauri; no-op in the browser. */
  native: NativeBridge;
  /** True when connected to the real Tauri shell. */
  tauri: boolean;
}

export const IpcContext = createContext<IpcContextValue | null>(null);

export function useIpc(): IpcContextValue {
  const value = useContext(IpcContext);
  if (!value) throw new Error('useIpc must be used inside <IpcContext.Provider>');
  return value;
}
