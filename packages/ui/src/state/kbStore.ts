/**
 * UI-side KB update runtime state (ticket #05).
 *
 * The core contract exposes the persisted KB status (`kb.status`/`app.bootstrap`),
 * `evt.kb.updated {state, active_version, error_code?}` and the update history
 * (`kb.history`). This store keeps the live runtime slice read by the global
 * banner (B-12), the top status bar and the B-31 cards (E-14/E-08):
 *  - boot: hydrated once from the persisted `kb.status.state` (so a failure
 *    from a previous session shows the banner and the error card right away);
 *  - live: driven by `evt.kb.updated`, `kb.updateNow` results/errors and the
 *    manual retry action.
 */
import { create } from 'zustand';
import {
  kbEventPhase,
  type KbRuntimePhase,
  type KbUpdateOutcome,
  type KbUpdatedEventView,
} from '../ipc/adapters';

/** Persisted runtime fields of `kb.status` used for the initial hydration. */
export interface KbStatusRuntimeView {
  state: string;
  active_version: string;
  last_error_code: string | null;
}

export interface KbStoreState {
  phase: KbRuntimePhase;
  /** Version reported by the last KB status/event (null until one arrives). */
  activeVersion: string | null;
  /** Error code of the last failed/offline update attempt (null when healthy). */
  errorCode: string | null;
  /** Error code the user dismissed in the global banner; a new failure shows the banner again. */
  bannerDismissedCode: string | null;
  /** True once a live signal (event / update call) arrived; status hydration stops overriding it. */
  live: boolean;
  beginUpdate: () => void;
  applyEvent: (event: KbUpdatedEventView) => void;
  applyUpdateOutcome: (outcome: KbUpdateOutcome) => void;
  applyUpdateFailure: (code: string, activeVersion?: string | null) => void;
  hydrateFromStatus: (status: KbStatusRuntimeView) => void;
  dismissBanner: () => void;
  reset: () => void;
}

const INITIAL = {
  phase: 'idle' as KbRuntimePhase,
  activeVersion: null as string | null,
  errorCode: null as string | null,
  bannerDismissedCode: null as string | null,
  live: false,
};

/** Maps BE `KbStatus.state` + `last_error_code` to the UI runtime phase. */
export function kbStatusRuntime(status: Pick<KbStatusRuntimeView, 'state' | 'last_error_code'>): {
  phase: KbRuntimePhase;
  errorCode: string | null;
} {
  if (status.state === 'updating') return { phase: 'updating', errorCode: null };
  if (status.state === 'error') {
    return { phase: 'failed', errorCode: status.last_error_code ?? 'INTERNAL_ERROR' };
  }
  if (status.state === 'offline') {
    return { phase: 'offline', errorCode: status.last_error_code ?? 'OFFLINE' };
  }
  return { phase: 'idle', errorCode: null };
}

export const useKbStore = create<KbStoreState>((set) => ({
  ...INITIAL,

  beginUpdate: () =>
    set({
      phase: 'updating',
      errorCode: null,
      bannerDismissedCode: null,
      live: true,
    }),

  applyEvent: (event) =>
    set((state) => {
      const phase = kbEventPhase(event.state);
      const activeVersion = event.activeVersion ?? state.activeVersion;
      if (phase === 'updating') {
        return { phase: 'updating', errorCode: null, activeVersion, live: true };
      }
      if (phase === 'failed') {
        return {
          phase: 'failed',
          errorCode: event.errorCode ?? 'INTERNAL_ERROR',
          bannerDismissedCode: null,
          activeVersion,
          live: true,
        };
      }
      if (phase === 'offline') {
        return {
          phase: 'offline',
          errorCode: event.errorCode ?? 'OFFLINE',
          bannerDismissedCode: null,
          activeVersion,
          live: true,
        };
      }
      return { phase: 'idle', errorCode: null, bannerDismissedCode: null, activeVersion, live: true };
    }),

  applyUpdateOutcome: (outcome) =>
    set((state) => {
      const activeVersion = outcome.activeVersion ?? state.activeVersion;
      if (outcome.status === 'succeeded' || outcome.status === 'no_update') {
        return { phase: 'idle', errorCode: null, bannerDismissedCode: null, activeVersion, live: true };
      }
      return {
        phase: outcome.status === 'offline' ? 'offline' : 'failed',
        errorCode: outcome.errorCode ?? (outcome.status === 'offline' ? 'OFFLINE' : 'INTERNAL_ERROR'),
        bannerDismissedCode: null,
        activeVersion,
        live: true,
      };
    }),

  applyUpdateFailure: (code, activeVersion) =>
    set((state) => ({
      phase: code === 'OFFLINE' ? 'offline' : 'failed',
      errorCode: code,
      bannerDismissedCode: null,
      activeVersion: activeVersion ?? state.activeVersion,
      live: true,
    })),

  hydrateFromStatus: (status) =>
    set((state) => {
      // Live events/results win; the persisted status only seeds the boot state.
      if (state.live) return state;
      const { phase, errorCode } = kbStatusRuntime(status);
      const activeVersion = status.active_version || state.activeVersion;
      const bannerDismissedCode =
        state.errorCode === errorCode ? state.bannerDismissedCode : null;
      if (
        state.phase === phase &&
        state.errorCode === errorCode &&
        state.activeVersion === activeVersion &&
        state.bannerDismissedCode === bannerDismissedCode
      ) {
        return state;
      }
      return { phase, errorCode, activeVersion, bannerDismissedCode };
    }),

  dismissBanner: () =>
    set((state) => ({ bannerDismissedCode: state.errorCode ?? 'DISMISSED' })),

  reset: () => set({ ...INITIAL }),
}));

/** Error code currently active for banner/card purposes (null when healthy or updating). */
export function kbErrorCodeOf(state: {
  phase: KbRuntimePhase;
  errorCode: string | null;
}): string | null {
  return (state.phase === 'failed' || state.phase === 'offline') && state.errorCode
    ? state.errorCode
    : null;
}

/** B-12 banner visibility: hidden while the same error code is dismissed; a new failure re-shows it. */
export function isKbBannerVisible(state: KbStoreState): boolean {
  const code = kbErrorCodeOf(state);
  return code !== null && state.bannerDismissedCode !== code;
}

export function resetKbStore(): void {
  useKbStore.getState().reset();
}
