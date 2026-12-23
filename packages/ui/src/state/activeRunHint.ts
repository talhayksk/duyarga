/**
 * Remembers the session id of the most recent active-test run in
 * `sessionStorage` (#11/#12). Used only for reload recovery of the shell
 * indicator and E-14 "Son çalıştırmalar" when the workspace has no passive
 * scan yet (the contract scopes `run.list` to one session id). No secrets or
 * user content are stored here.
 */
const ACTIVE_RUN_SESSION_KEY = 'duyarga.activeRun.sessionId';

function storage(): Storage | null {
  try {
    if (typeof window === 'undefined' || !window.sessionStorage) return null;
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export function rememberActiveRunSession(sessionId: string | null | undefined): void {
  if (!sessionId) return;
  try {
    storage()?.setItem(ACTIVE_RUN_SESSION_KEY, sessionId);
  } catch {
    /* storage unavailable: the in-memory store still carries the session */
  }
}

export function recallActiveRunSession(): string | null {
  try {
    const value = storage()?.getItem(ACTIVE_RUN_SESSION_KEY);
    return value && value !== '' ? value : null;
  } catch {
    return null;
  }
}

export function forgetActiveRunSession(): void {
  try {
    storage()?.removeItem(ACTIVE_RUN_SESSION_KEY);
  } catch {
    /* ignore */
  }
}
