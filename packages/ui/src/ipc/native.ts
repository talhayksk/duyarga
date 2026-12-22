/**
 * Native shell operations that are only available inside Tauri: picking a
 * working folder, picking a save location for the evidence report (#10) and
 * closing the window on "Kabul etmiyorum, çık". Browser preview and tests use
 * the no-op bridge, which keeps the labelled path input (E-02 / E-12) and the
 * local exit screen (E-01).
 */
import { open, save } from '@tauri-apps/plugin-dialog';
import { getCurrentWindow } from '@tauri-apps/api/window';

export interface SaveFileOptions {
  /** Suggested full path or bare file name shown by the OS save dialog. */
  defaultPath: string;
  filters: Array<{ name: string; extensions: string[] }>;
}

export interface NativeBridge {
  /** True inside the Tauri shell where the OS folder dialog and window control exist. */
  available: boolean;
  /** Opens the OS folder picker; resolves to the chosen path or null when cancelled. */
  openDirectory(): Promise<string | null>;
  /** Opens the OS save dialog; resolves to the chosen absolute path or null when cancelled. */
  saveFile?(options: SaveFileOptions): Promise<string | null>;
  /** Closes the main window. */
  closeWindow(): Promise<void>;
}

export interface NativeDialogDeps {
  openDirectoryDialog?: (options: { directory: true }) => Promise<string | string[] | null>;
  saveFileDialog?: (options: SaveFileOptions) => Promise<string | null>;
  closeCurrentWindow?: () => Promise<void>;
}

/** No-op bridge for browser preview and tests. */
export const browserNativeBridge: NativeBridge = {
  available: false,
  openDirectory: async () => null,
  saveFile: async () => null,
  closeWindow: async () => {},
};

export function createTauriNativeBridge(deps: NativeDialogDeps = {}): NativeBridge {
  const openDialog =
    deps.openDirectoryDialog ?? ((options: { directory: true }) => open(options) as Promise<string | string[] | null>);
  const saveDialog =
    deps.saveFileDialog ??
    ((options: SaveFileOptions) =>
      save({ defaultPath: options.defaultPath, filters: options.filters }) as Promise<string | null>);
  const closeWindow = deps.closeCurrentWindow ?? (() => getCurrentWindow().close());

  return {
    available: true,
    async openDirectory() {
      const picked = await openDialog({ directory: true });
      if (Array.isArray(picked)) return picked[0] ?? null;
      return picked ?? null;
    },
    async saveFile(options: SaveFileOptions) {
      const picked = await saveDialog(options);
      return typeof picked === 'string' && picked !== '' ? picked : null;
    },
    async closeWindow() {
      await closeWindow();
    },
  };
}
