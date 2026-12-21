/**
 * Ephemeral UI flow state (Zustand): the active scan, scan notices, the report
 * target and the detection handed from E-02 to E-03. Server state lives in
 * TanStack Query, not here.
 *
 * Scan lifecycle mirrors the BE: `scan.start` is synchronous in the core and
 * emits events while the request is still in flight, so `activeScan` starts as
 * 'starting' (no scan id yet) and adopts the scan id from the first
 * `evt.scan.updated` / `evt.scan.progress` event.
 */
import { create } from 'zustand';
import type {
  ScanProgressEvent,
  ScanStartResult,
  ScanStatus,
  ScanUpdatedEvent,
  WorkspaceDetection,
} from '../ipc/contract';
import {
  SCAN_TOTAL_STEPS,
  progressEventToState,
  type ScanStepKey,
} from '../domain/scanProgress';

export const SCAN_TOTAL_UNITS = SCAN_TOTAL_STEPS;

export type ActiveScanStatus = 'starting' | ScanStatus;

export interface ActiveScanState {
  scanId: string | null;
  sessionId: string | null;
  status: ActiveScanStatus;
  step: ScanStepKey | null;
  current: number;
  total: number;
  errorCode: string | null;
  /** English diagnostic from the core; mapped through the error dictionary when rendered. */
  errorMessage: string | null;
  cancelling: boolean;
}

export interface ReportTarget {
  scanId: string;
  sessionId: string;
}

export const SCAN_CANCELLED_NOTICE = 'Tarama iptal edildi. Kısmi sonuç kaydedilmedi.';

function isTerminal(status: ActiveScanStatus): boolean {
  return status === 'completed' || status === 'cancelled' || status === 'failed' || status === 'interrupted';
}

interface AppStore {
  activeScan: ActiveScanState | null;
  scanNotice: string | null;
  reportTarget: ReportTarget | null;
  pendingDetection: WorkspaceDetection | null;
  announcement: string;
  beginScanStart: () => void;
  applyProgress: (payload: ScanProgressEvent) => void;
  applyScanStatus: (payload: ScanUpdatedEvent) => void;
  applyScanStartResult: (result: ScanStartResult) => void;
  applyScanStartError: (error: { code: string; message: string }) => void;
  markCancelling: (cancelling: boolean) => void;
  clearActiveScan: () => void;
  setScanNotice: (notice: string | null) => void;
  setReportTarget: (target: ReportTarget | null) => void;
  setPendingDetection: (detection: WorkspaceDetection | null) => void;
  setAnnouncement: (text: string) => void;
  reset: () => void;
}

const INITIAL = {
  activeScan: null as ActiveScanState | null,
  scanNotice: null as string | null,
  reportTarget: null as ReportTarget | null,
  pendingDetection: null as WorkspaceDetection | null,
  announcement: '',
};

export const useAppStore = create<AppStore>((set) => ({
  ...INITIAL,

  beginScanStart: () =>
    set({
      scanNotice: null,
      activeScan: {
        scanId: null,
        sessionId: null,
        status: 'starting',
        step: null,
        current: 0,
        total: SCAN_TOTAL_UNITS,
        errorCode: null,
        errorMessage: null,
        cancelling: false,
      },
    }),

  applyProgress: (payload) =>
    set((state) => {
      const scan = state.activeScan;
      if (!scan) return state;
      if (scan.scanId !== null && scan.scanId !== payload.scan_id) return state;
      if (isTerminal(scan.status)) {
        return scan.scanId === null ? { activeScan: { ...scan, scanId: payload.scan_id } } : state;
      }
      const next = progressEventToState(payload);
      return {
        activeScan: {
          ...scan,
          scanId: scan.scanId ?? payload.scan_id,
          status: scan.status === 'starting' ? 'running' : scan.status,
          step: next.step ?? scan.step,
          current: next.current,
          total: next.total,
        },
      };
    }),

  applyScanStatus: (payload) =>
    set((state) => {
      const scan = state.activeScan;
      if (!scan) return state;
      if (scan.scanId !== null && scan.scanId !== payload.scan_id) return state;
      const adoptedId = scan.scanId ?? payload.scan_id;
      if (isTerminal(scan.status)) {
        // A late 'running' event must not override a terminal state; keep the id if it was missing.
        return scan.scanId === null ? { activeScan: { ...scan, scanId: adoptedId } } : state;
      }
      if (payload.status === 'running' && scan.status !== 'starting') {
        return { activeScan: { ...scan, scanId: adoptedId } };
      }
      return {
        activeScan: {
          ...scan,
          scanId: adoptedId,
          status: payload.status,
          cancelling: payload.status === 'running' ? scan.cancelling : false,
        },
      };
    }),

  applyScanStartResult: (result) =>
    set((state) => {
      const scan = state.activeScan;
      if (!scan) return state;
      const scanId = scan.scanId ?? result.scan_id;
      const sessionId = scan.sessionId ?? result.session_id;
      let status: ActiveScanStatus = scan.status;
      if (!isTerminal(scan.status)) status = result.status;
      return {
        activeScan: {
          ...scan,
          scanId,
          sessionId,
          status,
          cancelling: false,
        },
      };
    }),

  applyScanStartError: ({ code, message }) =>
    set((state) => {
      const scan = state.activeScan;
      if (!scan) return state;
      return {
        activeScan: {
          ...scan,
          status: 'failed',
          errorCode: code,
          errorMessage: message,
          cancelling: false,
        },
      };
    }),

  markCancelling: (cancelling) =>
    set((state) => (state.activeScan ? { activeScan: { ...state.activeScan, cancelling } } : state)),

  clearActiveScan: () => set({ activeScan: null }),
  setScanNotice: (scanNotice) => set({ scanNotice }),
  setReportTarget: (reportTarget) => set({ reportTarget }),
  setPendingDetection: (pendingDetection) => set({ pendingDetection }),
  setAnnouncement: (announcement) => set({ announcement }),
  reset: () => set({ ...INITIAL }),
}));

/** Resets flow state between tests / app instances. */
export function resetAppStore(): void {
  useAppStore.getState().reset();
}
