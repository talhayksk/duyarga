/**
 * TanStack Query hooks over the typed IPC client. Server state is fetched as
 * BE wire payloads and transformed through the adapter layer (ipc/adapters.ts).
 */
import {
  useMutation,
  useQuery,
  useQueryClient,
  type UseQueryResult,
} from '@tanstack/react-query';
import { useNavigate, useLocation } from 'react-router-dom';
import { useCallback } from 'react';
import { useIpc } from './ipcContext';
import {
  buildShellData,
  errorCode,
  errorMessage,
  fetchAllFindings,
  toFixProposalView,
  toGitPrsView,
  toKbHistoryView,
  toKbUpdateOutcome,
  toPackageInventoryView,
  toPackageUpdateView,
  toReportPreviewView,
  toTestDiscoveryView,
  toTestHistoryView,
  toTestRunDetailView,
  toTestScreenshotView,
  type FixProposalView,
  type GitPrView,
  type KbUpdateOutcome,
  type KbUpdateRunView,
  type PackageInventoryView,
  type PackageUpdateView,
  type ReportContentView,
  type ShellData,
  type TestRunDetailView,
  type TestScreenshotView,
} from '../ipc/adapters';
import type { TestDiscoveryView, TestRunView } from '../domain/tests';
import type {
  ActiveRunDetail,
  ActiveRunListResult,
  AuthorizationGetResult,
  AutoPlan,
  Consent,
  ConsentsListResult,
  DStatus,
  FindingDetail,
  FindingsCounts,
  FindingListItem,
  GitAuthStatus,
  GitStatus,
  KbStatus,
  ScanStartResult,
  ScanSummary,
  TestFramework,
} from '../ipc/contract';
import { useAppStore } from '../state/appStore';
import { useKbStore } from '../state/kbStore';

export { errorCode, errorMessage };

/** Bootstraps the shell view model: app.bootstrap + settings.get + scan.list. */
export function useShellData(): UseQueryResult<ShellData> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['shell'],
    queryFn: async () => {
      const bootstrap = await client.request('app.bootstrap', {});
      const settings = await client.request('settings.get', {});
      const scans = bootstrap.consent_required
        ? null
        : await client.request('scan.list', { limit: 50 });
      return buildShellData(bootstrap, settings, scans);
    },
  });
}

export function useConsents(): UseQueryResult<ConsentsListResult> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['consents'],
    queryFn: () => client.request('consents.list', {}),
  });
}

/**
 * `d.status` for the shell summaries (Panel D card, top-bar D indicator, S5b).
 * Callers gate `enabled` so first-run and other flows keep their minimal
 * request set (the bootstrap D summary covers the disabled state).
 */
export function useDStatus(enabled: boolean): UseQueryResult<DStatus> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['d-status'],
    queryFn: () => client.request('d.status', {}),
    enabled,
  });
}

export function useScanSummary(scanId: string | null): UseQueryResult<ScanSummary> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['scan-summary', scanId],
    queryFn: () => client.request('scan.summary', { scan_id: scanId ?? '' }),
    enabled: scanId !== null,
  });
}

export function useFindingsCounts(sessionId: string | null): UseQueryResult<FindingsCounts> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['finding-counts', sessionId],
    queryFn: () => client.request('findings.counts', { session_id: sessionId ?? '' }),
    enabled: sessionId !== null,
  });
}

/**
 * Fetches every finding of the session (BE pages of up to 200, cursor-followed)
 * with the only server sort (`severity_rank:desc`). Search, alternate sorts
 * and the file/package filter are applied client-side in the report screen.
 */
export function useSessionFindings(
  sessionId: string | null,
): UseQueryResult<{ items: FindingListItem[]; total: number }> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['findings', sessionId],
    queryFn: () =>
      fetchAllFindings((params) => client.request('findings.list', params), sessionId ?? ''),
    enabled: sessionId !== null,
  });
}

export function useFindingDetail(findingId: string | null): UseQueryResult<FindingDetail> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['finding', findingId],
    queryFn: () => client.request('findings.get', { finding_id: findingId ?? '' }),
    enabled: findingId !== null,
  });
}

export function useGrantPrivacyConsent() {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (args: {
      text_id: string;
      text_version: string;
      text_sha256: string;
      subject_label: string;
    }): Promise<Consent> =>
      client.request('consents.grant', {
        kind: 'privacy_onboarding',
        ...args,
      }),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ['consents'] });
      await queryClient.refetchQueries({ queryKey: ['shell'] });
    },
  });
}

/**
 * Starts a passive scan. Navigates to E-15 immediately and records a 'starting'
 * scan in the flow store; the core emits `evt.scan.updated` running, progress
 * frames 1..6 of 6 and completed/cancelled while `scan.start` is still in
 * flight (BE runs the scan synchronously). The response resolves with the
 * terminal status; a rejection marks the scan failed with the mapped copy.
 */
export function useStartScan() {
  const { client } = useIpc();
  const navigate = useNavigate();
  const location = useLocation();
  const queryClient = useQueryClient();

  const start = useCallback(async () => {
    const store = useAppStore.getState();
    const current = store.activeScan;
    if (current && (current.status === 'starting' || current.status === 'running')) return;
    store.beginScanStart();
    if (location.pathname !== '/security/running') navigate('/security/running');

    try {
      const result: ScanStartResult = await client.request('scan.start', { kind: 'passive' });
      useAppStore.getState().applyScanStartResult(result);
      void queryClient.invalidateQueries({ queryKey: ['shell'] });
      void queryClient.invalidateQueries({ queryKey: ['scan-summary'] });
    } catch (error) {
      useAppStore.getState().applyScanStartError({
        code: errorCode(error),
        message: errorMessage(error),
      });
    }
  }, [client, location.pathname, navigate, queryClient]);

  return { start };
}

/* ------------------------------------------------------------------ */
/* Knowledge base updates (E-08, ticket #05)                           */
/* ------------------------------------------------------------------ */

/** Current KB status from `kb.status` (E-08 refresh; the shell also carries bootstrap.kb). */
export function useKbStatus(): UseQueryResult<KbStatus> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['kb-status'],
    queryFn: () => client.request('kb.status', {}),
  });
}

/** Update history (`kb.history`), newest first, mapped to the E-08 view model. */
export function useKbHistory(limit = 10): UseQueryResult<KbUpdateRunView[]> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['kb-history', limit],
    queryFn: async () => toKbHistoryView(await client.request('kb.history', { limit })),
  });
}

/**
 * Runs `kb.updateNow` (manual "Şimdi güncelle" / banner retry). The kbStore
 * phase turns 'updating' until the call settles; events, the result and the
 * error envelope all funnel into applyUpdateOutcome/applyUpdateFailure. Queries
 * (`shell`, `kb-status`, `kb-history`) are invalidated afterwards.
 */
export function useKbUpdateNow() {
  const { client } = useIpc();
  const queryClient = useQueryClient();

  const run = useCallback(async (): Promise<KbUpdateOutcome | null> => {
    if (useKbStore.getState().phase === 'updating') return null;
    useKbStore.getState().beginUpdate();
    let outcome: KbUpdateOutcome | null = null;
    try {
      const result = await client.request('kb.updateNow', {});
      outcome = toKbUpdateOutcome(result, null);
      useKbStore.getState().applyUpdateOutcome(outcome);
    } catch (error) {
      useKbStore.getState().applyUpdateFailure(errorCode(error));
    } finally {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['shell'] }),
        queryClient.invalidateQueries({ queryKey: ['kb-status'] }),
        queryClient.invalidateQueries({ queryKey: ['kb-history'] }),
      ]);
    }
    // When the update result does not echo the active version, read the fresh status.
    if (
      outcome &&
      (outcome.status === 'succeeded' || outcome.status === 'no_update') &&
      outcome.activeVersion === null
    ) {
      try {
        const status = await client.request('kb.status', {});
        outcome = { ...outcome, activeVersion: status.active_version };
      } catch {
        /* keep the outcome without a version */
      }
    }
    return outcome;
  }, [client, queryClient]);

  return { run };
}

/** Persists `auto_update_kb` through `settings.set` and refreshes the shell settings. */
export function useSetAutoUpdateKb() {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (enabled: boolean) =>
      client.request('settings.set', { key: 'auto_update_kb', value: enabled }),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ['shell'] });
    },
  });
}

/** Evidence report preview (`reports.preview`, E-12) mapped to the section view model (#10). */
export function useReportPreview(
  sessionId: string | null,
): UseQueryResult<ReportContentView | null> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['report-preview', sessionId],
    queryFn: async () =>
      toReportPreviewView(await client.request('reports.preview', { session_id: sessionId ?? '' })),
    enabled: sessionId !== null,
  });
}

/** KB status is part of the bootstrap; exported for completeness of the typed API. */
export type { KbStatus };

/* ------------------------------------------------------------------ */
/* Round 6 (#11/#12): authorized active test                          */
/* ------------------------------------------------------------------ */

/** `authorization.get` — written authorization for the active workspace + current statement version. */
export function useActiveAuthorization(
  workspaceId: string | null,
): UseQueryResult<AuthorizationGetResult> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['active-authorization', workspaceId],
    queryFn: () => client.request('authorization.get', { workspace_id: workspaceId ?? '' }),
    enabled: workspaceId !== null,
  });
}

/** `run.list` — recent active-test runs of one session (newest first; E-14/E-25 + shell indicator). */
export function useActiveRuns(sessionId: string | null): UseQueryResult<ActiveRunListResult> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['active-runs', sessionId],
    queryFn: () => client.request('run.list', { session_id: sessionId ?? '' }),
    enabled: sessionId !== null,
  });
}

/** `run.get` — one active-test run with its authorization snapshot and findings (E-24/E-25). */
export function useActiveRunDetail(runId: string | null): UseQueryResult<ActiveRunDetail> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['active-run', runId],
    queryFn: () => client.request('run.get', { run_id: runId ?? '' }),
    enabled: runId !== null && runId !== '',
  });
}

/* ------------------------------------------------------------------ */
/* Round 7 (#13/#15): existing .NET and Angular tests                 */
/* ------------------------------------------------------------------ */

export const TEST_HISTORY_LIMIT = 20;

/** `tests.discover` — detected test projects / supported frameworks for E-30 tabs. */
export function useTestsDiscovery(): UseQueryResult<TestDiscoveryView> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['tests-discovery'],
    queryFn: async () => toTestDiscoveryView(await client.request('tests.discover', {})),
  });
}

/** `tests.history` — recent test runs (newest first) for E-30 and the shell indicator. */
export function useTestsHistory(
  framework: TestFramework | null,
  options: { limit?: number; enabled?: boolean } = {},
): UseQueryResult<TestRunView[]> {
  const { client } = useIpc();
  const limit = options.limit ?? TEST_HISTORY_LIMIT;
  const enabled = options.enabled ?? framework !== null;
  return useQuery({
    queryKey: ['tests-history', framework, limit],
    queryFn: async () =>
      toTestHistoryView(
        await client.request(
          'tests.history',
          framework === null ? { limit } : { framework, limit },
        ),
      ),
    enabled,
  });
}

/** `tests.get` — one test run with its results (failed first), mapped for E-30/E-33. */
export function useTestRunDetail(runId: string | null): UseQueryResult<TestRunDetailView | null> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['test-run', runId],
    queryFn: async () =>
      toTestRunDetailView(await client.request('tests.get', { run_id: runId ?? '' })),
    enabled: runId !== null && runId !== '',
  });
}

/**
 * `tests.screenshot` (#17) — failure-moment screenshot of one test result as a
 * data URL (E-33). Disabled until a result with a screenshot path is open;
 * a missing/unreadable screenshot surfaces as an error state.
 */
export function useTestScreenshot(
  testResultId: string | null,
): UseQueryResult<TestScreenshotView | null> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['test-screenshot', testResultId],
    queryFn: async () =>
      toTestScreenshotView(
        await client.request('tests.screenshot', { test_result_id: testResultId ?? '' }),
      ),
    enabled: testResultId !== null && testResultId !== '',
    retry: false,
    staleTime: Infinity,
  });
}

/* ------------------------------------------------------------------ */
/* Round 10 (#18/#19/#20): package inventory, update, post-update fix  */
/* ------------------------------------------------------------------ */

/** E-28 live step polling interval while the update is running (#19). */
export const PACKAGE_UPDATE_POLL_MS = 800;

/** `packages.inventory.latest` — latest stored inventory or null (E-26). */
export function usePackageInventoryLatest(): UseQueryResult<PackageInventoryView | null> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['package-inventory', 'latest'],
    queryFn: async () =>
      toPackageInventoryView(await client.request('packages.inventory.latest', {})),
  });
}

/**
 * `packages.update.get` — live steps and result of one update (E-28). While the
 * update is running/verifying the query polls every ~800 ms in addition to
 * `evt.packages.updated` invalidations.
 */
export function usePackageUpdate(
  updateId: string | null,
): UseQueryResult<PackageUpdateView | null> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['package-update', updateId],
    queryFn: async () =>
      toPackageUpdateView(
        await client.request('packages.update.get', { update_id: updateId ?? '' }),
      ),
    enabled: updateId !== null && updateId !== '',
    refetchInterval: (query) => {
      const state = query.state.data?.state ?? '';
      return state === 'proposed' || state === 'approved' || state === 'running' || state === 'applied'
        ? PACKAGE_UPDATE_POLL_MS
        : false;
    },
  });
}

/** `fix.get` for an `ai_update_fix` proposal of an update (E-29); polls while the rerun settles. */
export function usePackageUpdateFix(
  fixId: string | null,
  active: boolean,
): UseQueryResult<FixProposalView | null> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['package-update-fix', fixId],
    queryFn: async () =>
      toFixProposalView(await client.request('fix.get', { fix_id: fixId ?? '' })),
    enabled: fixId !== null && fixId !== '',
    refetchInterval: (query) => {
      if (!active) return false;
      const fix = query.state.data;
      if (!fix) return PACKAGE_UPDATE_POLL_MS;
      return fix.state === 'applied' && fix.rescanOutcome === null ? PACKAGE_UPDATE_POLL_MS : false;
    },
  });
}

/* ------------------------------------------------------------------ */
/* Round 11 (#21/#22/#23): Git/CI + auto select plan                  */
/* ------------------------------------------------------------------ */

/** E-39 CI poll period while the plan's `ci_watch` step is running (#23). */
export const AUTO_PLAN_CI_POLL_MS = 15_000;

/** `git.status` — read-only git snapshot of the active workspace (E-35). */
export function useGitStatus(workspaceId: string | null): UseQueryResult<GitStatus> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['git-status', workspaceId],
    queryFn: () => client.request('git.status', { workspace_id: workspaceId ?? '' }),
    enabled: workspaceId !== null && workspaceId !== '',
    // E-35: manual [Yenile], evt.git.updated invalidation and window focus refresh.
    refetchOnWindowFocus: true,
  });
}

/** `git.auth.status` — GitHub connection state (E-35 connect dialog). */
export function useGitAuthStatus(): UseQueryResult<GitAuthStatus> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['git-auth'],
    queryFn: () => client.request('git.auth.status', {}),
  });
}

/** `git.prs.list` — stored PR records with last known CI state (E-35 PR list, E-39). */
export function useGitPrs(workspaceId: string | null): UseQueryResult<GitPrView[]> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['git-prs', workspaceId],
    queryFn: async () =>
      toGitPrsView(await client.request('git.prs.list', { workspace_id: workspaceId ?? '' })),
    enabled: workspaceId !== null && workspaceId !== '',
    refetchOnWindowFocus: true,
  });
}

/** `autoPlan.get` — one auto-select plan restored by id (E-40; reload recovery). */
export function useAutoPlan(planId: string | null, enabled: boolean): UseQueryResult<AutoPlan> {
  const { client } = useIpc();
  return useQuery({
    queryKey: ['auto-plan', planId],
    queryFn: () => client.request('autoPlan.get', { plan_id: planId ?? '' }),
    enabled: enabled && planId !== null && planId !== '',
  });
}
