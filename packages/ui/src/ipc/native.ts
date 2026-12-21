/**
 * Native shell operations that are only available inside Tauri: picking a
 * working folder (plugin-dialog) and closing the window on "Kabul etmiyorum,
 * çık". Browser preview and tests use the no-op bridge, which keeps the
 * labelled path input (E-02) and the local exit screen (E-01).
 */
import { open } from '@tauri-apps/plugin-dialog';
import { getCurrentWindow } from '@tauri-apps/api/window';

export interface NativeBridge {
  /** True inside the Tauri shell where the OS folder dialog and window control exist. */
  available: boolean;
  /** Opens the OS folder picker; resolves to the chosen path or null when cancelled. */
  openDirectory(): Promise<string | null>;
  /** Closes the main window. */
  closeWindow(): Promise<void>;
}

export interface NativeDialogDeps {
  openDirectoryDialog?: (options: { directory: true }) => Promise<string | string[] | null>;
  closeCurrentWindow?: () => Promise<void>;
}

/** No-op bridge for browser preview and tests. */
export const browserNativeBridge: NativeBridge = {
  available: false,
  openDirectory: async () => null,
  closeWindow: async () => {},
};

export function createTauriNativeBridge(deps: NativeDialogDeps = {}): NativeBridge {
  const openDialog =
    deps.openDirectoryDialog ?? ((options: { directory: true }) => open(options) as Promise<string | string[] | null>);
  const closeWindow = deps.closeCurrentWindow ?? (() => getCurrentWindow().close());

  return {
    available: true,
    async openDirectory() {
      const picked = await openDialog({ directory: true });
      if (Array.isArray(picked)) return picked[0] ?? null;
      return picked ?? null;
    },
    async closeWindow() {
      await closeWindow();
    },
  };
}
