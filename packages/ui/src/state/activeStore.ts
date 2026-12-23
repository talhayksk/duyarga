/**
 * Ephemeral active-test flow state (Zustand, #11/#12): the tracked run with
 * its live request counters and progress summary, the one-line terminal notice
 * shown on E-25 ("Durduruldu — N istek gönderildi; …") and the authorization
 * save notice carried from E-22 to E-23.
 *
 * Server state (authorization, run list/detail, reports) lives in TanStack
 * Query; core events (`evt.active.progress`, `evt.active.updated`) funnel into
 * this store through the App event bridge.
 */
import { create } from 'zustand';
import type {
  ActiveProgressEvent,
  ActiveRun,
  ActiveUpdatedEvent,
} from '../ipc/contract';
import { rememberActiveRunSession } from './activeRunHint';

function isTerminalStatus(status: string): boolean {
  return (
    status === 'completed' ||
    status === 'stopped' ||
    status === 'stopped_out_of_scope' ||
    status === 'failed'
  );
}

/** Merges two snapshots of the same run without losing live counters. */
export function mergeActiveRun(current: ActiveRun, incoming: ActiveRun): ActiveRun {
  const currentTerminal = isTerminalStatus(current.status);
  const incomingTerminal = isTerminalStatus(incoming.status);
  const base = currentTerminal ? current : incoming;
  const other = base === incoming ? current : incoming;
  return {
    ...other,
    ...base,
    requests_sent: Math.max(current.requests_sent, incoming.requests_sent),
    findings_count: Math.max(current.findings_count, incoming.findings_count),
    budget_requests: incoming.budget_requests > 0 ? incoming.budget_requests : current.budget_requests,
    stop_reason: base.stop_reason ?? other.stop_reason,
    finished_at: base.finished_at ?? other.finished_at,
    last_request_summary: base.last_request_summary ?? other.last_request_summary,
    status: currentTerminal ? current.status : incomingTerminal ? incoming.status : base.status,
  };
}

interface ActiveStore {
  /** Tracked active-test run (live counters + terminal state). */
  run: ActiveRun | null;
  /** Latest `last_request_summary` from `evt.active.progress` for the tracked run. */
  lastRequestSummary: string | null;
  /** One-line notice on E-25 (stop / budget / network). */
  terminalNotice: string | null;
  /** Success/error notice carried from E-22 to E-23. */
  authorizationNotice: string | null;
  adoptRun: (run: ActiveRun) => void;
  applyProgress: (event: ActiveProgressEvent) => void;
  applyUpdated: (event: ActiveUpdatedEvent) => void;
  markStopped: (run: ActiveRun | null, notice: string | null) => void;
  setTerminalNotice: (notice: string | null) => void;
  setAuthorizationNotice: (notice: string | null) => void;
  clearRun: () => void;
  reset: () => void;
}

const INITIAL = {
  run: null as ActiveRun | null,
  lastRequestSummary: null as string | null,
  terminalNotice: null as string | null,
  authorizationNotice: null as string | null,
};

export const useActiveStore = create<ActiveStore>((set) => ({
  ...INITIAL,

  adoptRun: (run) =>
    set((state) => {
      if (run.session_id) rememberActiveRunSession(run.session_id);
      const current = state.run;
      if (current && current.id === run.id) {
        return { run: mergeActiveRun(current, run) };
      }
      // Never let a stale list row override the run that is actively tracked.
      if (current && current.status === 'running' && run.status !== 'running') {
        return state;
      }
      return { run, lastRequestSummary: null, terminalNotice: null };
    }),

  applyProgress: (event) =>
    set((state) => {
      const run = state.run;
      if (!run || run.id !== event.run_id) return state;
      return {
        run: {
          ...run,
          requests_sent: Math.max(run.requests_sent, event.requests_sent),
          budget_requests: event.budget_requests > 0 ? event.budget_requests : run.budget_requests,
          status: isTerminalStatus(run.status) ? run.status : 'running',
          last_request_summary:
            event.last_request_summary !== '' ? event.last_request_summary : run.last_request_summary,
        },
        lastRequestSummary:
          event.last_request_summary !== '' ? event.last_request_summary : state.lastRequestSummary,
      };
    }),

  applyUpdated: (event) =>
    set((state) => {
      const run = state.run;
      if (!run || run.id !== event.run_id) return state;
      const terminal = isTerminalStatus(event.status);
      return {
        run: {
          ...run,
          status: event.status,
          finished_at: terminal ? (run.finished_at ?? new Date().toISOString()) : run.finished_at,
        },
      };
    }),

  markStopped: (run, notice) =>
    set((state) => ({
      run: run ?? state.run,
      terminalNotice: notice,
    })),

  setTerminalNotice: (terminalNotice) => set({ terminalNotice }),
  setAuthorizationNotice: (authorizationNotice) => set({ authorizationNotice }),
  clearRun: () => set({ run: null, lastRequestSummary: null, terminalNotice: null }),
  reset: () => set({ ...INITIAL }),
}));

/** Resets active-test flow state between tests / app instances. */
export function resetActiveStore(): void {
  useActiveStore.getState().reset();
}
