import { beforeEach, describe, expect, it } from 'vitest';
import {
  isKbBannerVisible,
  kbErrorCodeOf,
  kbStatusRuntime,
  resetKbStore,
  useKbStore,
} from './kbStore';

beforeEach(() => {
  resetKbStore();
});

describe('kbStore runtime phases (#05)', () => {
  it('starts idle with no error and no banner', () => {
    const state = useKbStore.getState();
    expect(state.phase).toBe('idle');
    expect(kbErrorCodeOf(state)).toBeNull();
    expect(isKbBannerVisible(state)).toBe(false);
  });

  it('maps persisted kb.status runtime states', () => {
    expect(kbStatusRuntime({ state: 'up_to_date', last_error_code: null })).toEqual({
      phase: 'idle',
      errorCode: null,
    });
    expect(kbStatusRuntime({ state: 'update_available', last_error_code: null })).toEqual({
      phase: 'idle',
      errorCode: null,
    });
    expect(kbStatusRuntime({ state: 'updating', last_error_code: null })).toEqual({
      phase: 'updating',
      errorCode: null,
    });
    expect(kbStatusRuntime({ state: 'error', last_error_code: 'KB_NETWORK' })).toEqual({
      phase: 'failed',
      errorCode: 'KB_NETWORK',
    });
    expect(kbStatusRuntime({ state: 'error', last_error_code: null })).toEqual({
      phase: 'failed',
      errorCode: 'INTERNAL_ERROR',
    });
    expect(kbStatusRuntime({ state: 'offline', last_error_code: 'OFFLINE' })).toEqual({
      phase: 'offline',
      errorCode: 'OFFLINE',
    });
    expect(kbStatusRuntime({ state: 'offline', last_error_code: null })).toEqual({
      phase: 'offline',
      errorCode: 'OFFLINE',
    });
  });

  it('hydrates the boot state from kb.status until a live signal arrives', () => {
    useKbStore.getState().hydrateFromStatus({
      state: 'error',
      active_version: '2026.12.21',
      last_error_code: 'KB_NETWORK',
    });
    let state = useKbStore.getState();
    expect(state).toMatchObject({
      phase: 'failed',
      errorCode: 'KB_NETWORK',
      activeVersion: '2026.12.21',
      live: false,
    });
    expect(isKbBannerVisible(state)).toBe(true);

    // Re-hydrating with the same status is a no-op (same state object).
    const before = useKbStore.getState();
    before.hydrateFromStatus({
      state: 'error',
      active_version: '2026.12.21',
      last_error_code: 'KB_NETWORK',
    });
    expect(useKbStore.getState()).toBe(before);

    // A healthy persisted status replaces the failure (seed/up-to-date boot).
    before.hydrateFromStatus({
      state: 'up_to_date',
      active_version: '2026.12.21',
      last_error_code: null,
    });
    state = useKbStore.getState();
    expect(state).toMatchObject({ phase: 'idle', errorCode: null, activeVersion: '2026.12.21' });
    expect(isKbBannerVisible(state)).toBe(false);

    // Offline persisted state maps to the offline phase.
    useKbStore.getState().hydrateFromStatus({
      state: 'offline',
      active_version: '2026.12.21',
      last_error_code: 'OFFLINE',
    });
    expect(useKbStore.getState()).toMatchObject({ phase: 'offline', errorCode: 'OFFLINE' });

    // Once a live signal arrived, status hydration no longer overrides the runtime.
    useKbStore.getState().beginUpdate();
    useKbStore.getState().hydrateFromStatus({
      state: 'up_to_date',
      active_version: '2026.12.21',
      last_error_code: null,
    });
    expect(useKbStore.getState().phase).toBe('updating');
    expect(useKbStore.getState().live).toBe(true);
  });

  it('beginUpdate -> updating; succeeded/no_update outcome clears the error and records the version', () => {
    const store = useKbStore.getState();
    store.applyUpdateFailure('KB_NETWORK');
    expect(kbErrorCodeOf(useKbStore.getState())).toBe('KB_NETWORK');
    expect(isKbBannerVisible(useKbStore.getState())).toBe(true);

    useKbStore.getState().beginUpdate();
    expect(useKbStore.getState().phase).toBe('updating');
    expect(kbErrorCodeOf(useKbStore.getState())).toBeNull();
    expect(isKbBannerVisible(useKbStore.getState())).toBe(false);

    useKbStore.getState().applyUpdateOutcome({
      status: 'succeeded',
      activeVersion: '2026.12.22',
      previousVersion: '2026.12.21',
      errorCode: null,
    });
    expect(useKbStore.getState()).toMatchObject({
      phase: 'idle',
      errorCode: null,
      activeVersion: '2026.12.22',
      bannerDismissedCode: null,
    });

    useKbStore.getState().applyUpdateOutcome({
      status: 'no_update',
      activeVersion: '2026.12.22',
      previousVersion: '2026.12.22',
      errorCode: null,
    });
    expect(useKbStore.getState().phase).toBe('idle');
  });

  it('failed outcome keeps the previous active version and raises the banner; OFFLINE becomes the offline phase', () => {
    useKbStore.getState().applyUpdateOutcome({
      status: 'failed',
      activeVersion: '2026.12.21',
      previousVersion: '2026.12.21',
      errorCode: 'RULE_PACK_BAD_SIGNATURE',
    });
    let state = useKbStore.getState();
    expect(state.phase).toBe('failed');
    expect(kbErrorCodeOf(state)).toBe('RULE_PACK_BAD_SIGNATURE');
    expect(state.activeVersion).toBe('2026.12.21');
    expect(isKbBannerVisible(state)).toBe(true);

    useKbStore.getState().applyUpdateFailure('OFFLINE');
    state = useKbStore.getState();
    expect(state.phase).toBe('offline');
    expect(kbErrorCodeOf(state)).toBe('OFFLINE');
    expect(isKbBannerVisible(state)).toBe(true);
  });

  it('maps evt.kb.updated states: updating / error / offline / up_to_date / update_available', () => {
    useKbStore.getState().applyEvent({ state: 'updating', activeVersion: '2026.12.21', errorCode: null });
    expect(useKbStore.getState().phase).toBe('updating');

    useKbStore.getState().applyEvent({
      state: 'error',
      activeVersion: '2026.12.21',
      errorCode: 'KB_NETWORK',
    });
    expect(useKbStore.getState()).toMatchObject({ phase: 'failed', errorCode: 'KB_NETWORK' });
    expect(isKbBannerVisible(useKbStore.getState())).toBe(true);

    useKbStore.getState().applyEvent({ state: 'up_to_date', activeVersion: '2026.12.22', errorCode: null });
    expect(useKbStore.getState()).toMatchObject({
      phase: 'idle',
      errorCode: null,
      activeVersion: '2026.12.22',
    });
    expect(isKbBannerVisible(useKbStore.getState())).toBe(false);

    // A check result (`update_available`) is a healthy runtime state.
    useKbStore.getState().applyEvent({ state: 'update_available', activeVersion: '2026.12.22', errorCode: null });
    expect(useKbStore.getState()).toMatchObject({ phase: 'idle', errorCode: null });

    useKbStore.getState().applyEvent({ state: 'offline', activeVersion: '2026.12.22', errorCode: null });
    expect(useKbStore.getState()).toMatchObject({ phase: 'offline', errorCode: 'OFFLINE' });
  });

  it('dismissBanner hides the banner for the same error code; a new failure re-shows it', () => {
    useKbStore.getState().applyUpdateFailure('KB_NETWORK');
    useKbStore.getState().dismissBanner();
    expect(isKbBannerVisible(useKbStore.getState())).toBe(false);
    expect(kbErrorCodeOf(useKbStore.getState())).toBe('KB_NETWORK');

    useKbStore.getState().applyEvent({
      state: 'error',
      activeVersion: '2026.12.21',
      errorCode: 'KB_NETWORK',
    });
    expect(isKbBannerVisible(useKbStore.getState())).toBe(true);

    useKbStore.getState().applyUpdateFailure('RULE_PACK_BAD_SIGNATURE');
    expect(isKbBannerVisible(useKbStore.getState())).toBe(true);
  });

  it('reset returns to the initial state', () => {
    useKbStore.getState().applyUpdateFailure('KB_NETWORK');
    resetKbStore();
    expect(useKbStore.getState()).toMatchObject({
      phase: 'idle',
      errorCode: null,
      activeVersion: null,
      bannerDismissedCode: null,
      live: false,
    });
  });
});
