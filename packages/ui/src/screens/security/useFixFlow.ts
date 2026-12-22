/**
 * Wiring between the fix flow store, the typed IPC client and the core
 * events. Mounted by E-17 (FindingReportScreen); the async actions live in
 * `state/fixFlowStore.ts`.
 */
import { useEffect, useMemo } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useIpc } from '../../app/ipcContext';
import { EVENTS } from '../../ipc/contract';
import {
  approveContext,
  approveFixFlow,
  cancelRescanFlow,
  closeFixFlow,
  closeFlowError,
  denyContext,
  handleAiUpdatedEvent,
  handleFixUpdatedEvent,
  handleRescanProgressEvent,
  handleRescanScanUpdatedEvent,
  rejectFixFlow,
  requestNewProposal,
  revertFixFlow,
  startOwnProposalFlow,
  startSolveFlow,
  startUserDiffFlow,
} from '../../state/fixFlowStore';

export function useFixFlow() {
  const { client } = useIpc();
  const queryClient = useQueryClient();

  useEffect(() => {
    const offAi = client.on(EVENTS.aiUpdated, (payload) => {
      void handleAiUpdatedEvent(client, queryClient, payload);
    });
    const offFix = client.on(EVENTS.fixUpdated, (payload) => {
      void handleFixUpdatedEvent(client, queryClient, payload);
    });
    const offProgress = client.on(EVENTS.scanProgress, (payload) => {
      handleRescanProgressEvent(payload);
    });
    const offScan = client.on(EVENTS.scanUpdated, (payload) => {
      void handleRescanScanUpdatedEvent(client, queryClient, payload);
    });
    return () => {
      offAi();
      offFix();
      offProgress();
      offScan();
    };
  }, [client, queryClient]);

  return useMemo(
    () => ({
      startSolve: (findingId: string) => {
        void startSolveFlow(client, queryClient, findingId);
      },
      startOwnProposal: (findingId: string, instruction: string) => {
        void startOwnProposalFlow(client, queryClient, findingId, instruction);
      },
      startUserDiff: (findingId: string, file: { path: string; content_after: string }, instruction: string | null) =>
        startUserDiffFlow(client, queryClient, findingId, file, instruction),
      approveContext: () => {
        void approveContext(client, queryClient);
      },
      denyContext: () => {
        void denyContext(client, queryClient);
      },
      closeError: () => closeFlowError(),
      approveFix: (confirmations?: Record<string, boolean>) => {
        void approveFixFlow(client, queryClient, confirmations);
      },
      rejectFix: () => {
        void rejectFixFlow(client, queryClient);
      },
      requestNewProposal: () => {
        void requestNewProposal(client, queryClient);
      },
      cancelRescan: () => {
        void cancelRescanFlow(client);
      },
      revertFix: () => {
        void revertFixFlow(client, queryClient);
      },
      close: () => closeFixFlow(),
    }),
    [client, queryClient],
  );
}
