/**
 * Wiring between the #14/#16 flow stores, the typed IPC client and core
 * events. Mounted by the E-30 and E-33 screens; handlers ignore events that do
 * not belong to their current call/fix/run, so mounting it on both is safe.
 */
import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useIpc } from '../../app/ipcContext';
import { EVENTS } from '../../ipc/contract';
import {
  handleTestGenAiUpdated,
} from '../../state/testGenStore';
import {
  handleTestFixAiUpdated,
  handleTestFixTestsUpdated,
  handleTestFixUpdated,
} from '../../state/testFixStore';

export function useTestAiFlow(): void {
  const { client } = useIpc();
  const queryClient = useQueryClient();

  useEffect(() => {
    const offAi = client.on(EVENTS.aiUpdated, (payload) => {
      void handleTestGenAiUpdated(client, queryClient, payload);
      void handleTestFixAiUpdated(client, queryClient, payload);
    });
    const offTests = client.on(EVENTS.testsUpdated, (payload) => {
      void handleTestFixTestsUpdated(client, queryClient, payload);
    });
    const offFix = client.on(EVENTS.fixUpdated, (payload) => {
      void handleTestFixUpdated(client, queryClient, payload);
    });
    return () => {
      offAi();
      offTests();
      offFix();
    };
  }, [client, queryClient]);
}
