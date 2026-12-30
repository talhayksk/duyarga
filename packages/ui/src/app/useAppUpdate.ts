/**
 * E-10 application update actions (#32).
 *
 *  - `check()` -> `appUpdate.check {}` (never downloads);
 *  - `startInstall(version)` -> `appUpdate.prepareInstall {version}`: returns
 *    the single-use `confirm_token` and opens the approval step. Nothing is
 *    downloaded before the user confirms;
 *  - `confirmInstall()` -> `appUpdate.install {confirm_token}`: only called
 *    from the approval step's primary action.
 */
import { useCallback } from 'react';
import { useIpc } from './ipcContext';
import { errorCode } from '../ipc/adapters';
import { useUpdateStore } from '../state/updateStore';

export function useUpdateActions() {
  const { client } = useIpc();

  const check = useCallback(async () => {
    if (useUpdateStore.getState().checking) return;
    useUpdateStore.getState().beginCheck();
    try {
      const result = await client.request('appUpdate.check', {});
      useUpdateStore.getState().applyCheck(result, new Date().toISOString());
    } catch (error) {
      useUpdateStore.getState().failCheck(errorCode(error), new Date().toISOString());
    }
  }, [client]);

  const startInstall = useCallback(
    async (version: string) => {
      if (useUpdateStore.getState().preparing) return;
      useUpdateStore.getState().beginPrepare();
      try {
        const result = await client.request('appUpdate.prepareInstall', { version });
        useUpdateStore.getState().applyPrepared(version, result.confirm_token);
      } catch (error) {
        useUpdateStore.getState().failPrepare(errorCode(error));
      }
    },
    [client],
  );

  const confirmInstall = useCallback(async () => {
    const pending = useUpdateStore.getState().confirm;
    useUpdateStore.getState().beginInstall();
    if (!pending) return;
    try {
      const result = await client.request('appUpdate.install', {
        confirm_token: pending.token,
      });
      useUpdateStore.getState().applyInstalled(result.installed_version ?? null);
    } catch (error) {
      useUpdateStore.getState().failInstall(errorCode(error));
    }
  }, [client]);

  return { check, startInstall, confirmInstall };
}
