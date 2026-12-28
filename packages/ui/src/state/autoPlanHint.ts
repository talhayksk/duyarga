/**
 * Remembers the active "auto select" plan id in `sessionStorage` (#23). Used
 * only for reload recovery: the Git/CI screen restores the plan through
 * `autoPlan.get(plan_id)` after a reload. No secrets or user content are
 * stored here.
 */
const AUTO_PLAN_KEY = 'duyarga.git.autoPlanId';

function storage(): Storage | null {
  try {
    if (typeof window === 'undefined' || !window.sessionStorage) return null;
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export function rememberAutoPlanId(planId: string | null | undefined): void {
  if (!planId) return;
  try {
    storage()?.setItem(AUTO_PLAN_KEY, planId);
  } catch {
    /* storage unavailable: the in-memory state still carries the plan */
  }
}

export function recallAutoPlanId(): string | null {
  try {
    const value = storage()?.getItem(AUTO_PLAN_KEY);
    return value && value !== '' ? value : null;
  } catch {
    return null;
  }
}

export function clearAutoPlanId(): void {
  try {
    storage()?.removeItem(AUTO_PLAN_KEY);
  } catch {
    /* ignore */
  }
}
