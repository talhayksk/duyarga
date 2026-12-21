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
  type ShellData,
} from '../ipc/adapters';
import type {
  Consent,
  ConsentsListResult,
  FindingDetail,
  FindingsCounts,
  FindingListItem,
  KbStatus,
  ScanStartResult,
  ScanSummary,
} from '../ipc/contract';
import { useAppStore } from '../state/appStore';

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

/** KB status is part of the bootstrap; exported for completeness of the typed API. */
export type { KbStatus };
