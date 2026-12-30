/**
 * Application update runtime state (P3, E-10 / #32).
 *
 * Keeps the UI slice shared by the Panel banner and Settings → Gizlilik:
 *  - `check`: last `appUpdate.check` result (never an error envelope for
 *    network/parse failures; those come back as `offline`/`error`);
 *  - `confirm`: the single-use token returned by `appUpdate.prepareInstall`
 *    while the approval step is open (nothing is downloaded before approval);
 *  - `state` / `errorCode`: `evt.appUpdate` and `appUpdate.install` outcome.
 *
 * `appUpdate.check` is destructive-free but is only issued from an explicit
 * user action or from the Panel once the app is past first run, so the
 * cross-layer request fixtures of earlier rounds stay unchanged.
 */
import { create } from 'zustand';
import type { AppUpdateCheckResult, AppUpdateState } from '../ipc/contract';

export interface PendingInstallConfirm {
  version: string;
  token: string;
}

export interface UpdateStoreState {
  check: AppUpdateCheckResult | null;
  /** UI clock time of the last finished check (null until one ran). */
  checkedAt: string | null;
  checking: boolean;
  /** Error code when `appUpdate.check` itself rejected (privacy gate / params). */
  checkError: string | null;
  preparing: boolean;
  confirm: PendingInstallConfirm | null;
  state: AppUpdateState | null;
  /** True while `appUpdate.install` is in flight (download + verify + install). */
  installingCall: boolean;
  errorCode: string | null;
  installedVersion: string | null;
  /** Version the user dismissed with [Daha sonra] (hidden until a new check). */
  dismissedVersion: string | null;
  /** True once the Panel kicked off the session's automatic check. */
  autoCheckAttempted: boolean;

  markAutoCheck: () => void;
  beginCheck: () => void;
  applyCheck: (result: AppUpdateCheckResult, checkedAt: string) => void;
  failCheck: (code: string, checkedAt: string) => void;
  beginPrepare: () => void;
  applyPrepared: (version: string, token: string) => void;
  failPrepare: (code: string) => void;
  cancelConfirm: () => void;
  beginInstall: () => void;
  applyInstalled: (version: string | null) => void;
  failInstall: (code: string) => void;
  applyEvent: (event: { state: AppUpdateState; latest_version?: string | null }) => void;
  dismiss: (version: string) => void;
  reset: () => void;
}

const INITIAL = {
  check: null as AppUpdateCheckResult | null,
  checkedAt: null as string | null,
  checking: false,
  checkError: null as string | null,
  preparing: false,
  confirm: null as PendingInstallConfirm | null,
  state: null as AppUpdateState | null,
  installingCall: false,
  errorCode: null as string | null,
  installedVersion: null as string | null,
  dismissedVersion: null as string | null,
  autoCheckAttempted: false,
};

export const useUpdateStore = create<UpdateStoreState>((set) => ({
  ...INITIAL,

  markAutoCheck: () => set({ autoCheckAttempted: true }),

  beginCheck: () => set({ checking: true, checkError: null }),

  applyCheck: (result, checkedAt) =>
    set((state) => {
      // A fresh check ends a previous failure banner; installing/downloading
      // states are owned by `evt.appUpdate` and are not cleared here.
      const keepLive = state.state === 'downloading' || state.state === 'installing';
      if (result.status === 'up_to_date') {
        return {
          check: result,
          checkedAt,
          checking: false,
          checkError: null,
          confirm: null,
          errorCode: null,
          dismissedVersion: null,
          state: keepLive ? state.state : 'idle',
        };
      }
      return {
        check: result,
        checkedAt,
        checking: false,
        checkError: null,
        confirm: null,
        errorCode: result.status === 'available' ? null : state.errorCode,
        state: keepLive ? state.state : state.state === 'failed' ? 'idle' : state.state,
      };
    }),

  failCheck: (code, checkedAt) =>
    set({ checking: false, checkError: code, checkedAt }),

  beginPrepare: () => set({ preparing: true, errorCode: null }),

  applyPrepared: (version, token) =>
    set({ preparing: false, confirm: { version, token }, errorCode: null }),

  failPrepare: (code) => set({ preparing: false, confirm: null, errorCode: code }),

  cancelConfirm: () => set({ confirm: null, preparing: false }),

  beginInstall: () =>
    set({ preparing: false, confirm: null, errorCode: null, installingCall: true }),

  applyInstalled: (version) =>
    set((state) => ({
      installingCall: false,
      state: state.state === 'failed' ? 'failed' : 'installing',
      installedVersion: version ?? state.installedVersion,
      errorCode: state.state === 'failed' ? state.errorCode : null,
    })),

  failInstall: (code) =>
    set({ state: 'failed', errorCode: code, confirm: null, installingCall: false }),

  applyEvent: (event) =>
    set((state) => {
      if (event.state === 'installing' || event.state === 'downloading') {
        return {
          state: event.state,
          errorCode: null,
          confirm: event.state === 'downloading' ? state.confirm : null,
          check:
            event.latest_version && state.check
              ? { ...state.check, latest_version: event.latest_version }
              : state.check,
        };
      }
      if (event.state === 'failed') {
        return {
          state: 'failed',
          errorCode: state.errorCode ?? null,
          confirm: null,
          installingCall: false,
        };
      }
      return {
        state: event.state,
        errorCode: event.state === 'idle' ? null : state.errorCode,
        installingCall: event.state === 'idle' ? false : state.installingCall,
        check:
          event.latest_version && state.check
            ? { ...state.check, latest_version: event.latest_version }
            : state.check,
      };
    }),

  dismiss: (version) => set({ dismissedVersion: version, confirm: null }),

  reset: () => set({ ...INITIAL }),
}));

/**
 * True when the E-10 "available" banner may show. `state === 'downloading'`
 * alone is the BE marker after `prepareInstall` (token issued, nothing
 * downloaded yet); the component hides the banner while the approval step is
 * open or `appUpdate.install` is in flight.
 */
export function isUpdateBannerAvailable(state: UpdateStoreState): boolean {
  const check = state.check;
  if (!check || check.status !== 'available' || !check.latest_version) return false;
  if (state.state === 'installing' || state.state === 'failed') return false;
  return state.dismissedVersion !== check.latest_version;
}

export function resetUpdateStore(): void {
  useUpdateStore.getState().reset();
}
