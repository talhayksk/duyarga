/**
 * Remembers that a test run was started in this window (`sessionStorage`,
 * #13/#15). Used only for reload recovery of the E-04 top-bar indicator:
 * `tests.history` is queried on boot only when a run was actually started in
 * this session, so apps that never ran tests issue no extra request.
 * No secrets or user content are stored here.
 */
const TEST_RUN_ACTIVE_KEY = 'duyarga.testRun.active';

function storage(): Storage | null {
  try {
    if (typeof window === 'undefined' || !window.sessionStorage) return null;
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export function rememberTestRunStarted(): void {
  try {
    storage()?.setItem(TEST_RUN_ACTIVE_KEY, '1');
  } catch {
    /* storage unavailable: the in-memory store still carries the run */
  }
}

export function recallTestRunStarted(): boolean {
  try {
    return storage()?.getItem(TEST_RUN_ACTIVE_KEY) === '1';
  } catch {
    return false;
  }
}

export function forgetTestRunStarted(): void {
  try {
    storage()?.removeItem(TEST_RUN_ACTIVE_KEY);
  } catch {
    /* ignore */
  }
}
