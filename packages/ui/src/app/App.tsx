import { useEffect, useState } from 'react';
import { HashRouter, Navigate, Route, Routes } from 'react-router-dom';
import { QueryClient, QueryClientProvider, useQueryClient } from '@tanstack/react-query';
import type {
  ActiveProgressEvent,
  ActiveUpdatedEvent,
  AppUpdateEvent,
  ScanProgressEvent,
  ScanUpdatedEvent,
  TestsProgressEvent,
  TestsUpdatedEvent,
  Transport,
} from '../ipc/contract';
import { EVENTS, PACKAGES_PROGRESS_EVENT, PACKAGES_UPDATED_EVENT } from '../ipc/contract';
import { createIpcBundle, MockTransport } from '../ipc';
import { IpcClient } from '../ipc/client';
import { browserNativeBridge, type NativeBridge } from '../ipc/native';
import { resetAppStore, useAppStore } from '../state/appStore';
import { resetKbStore, useKbStore } from '../state/kbStore';
import { resetFixFlowStore } from '../state/fixFlowStore';
import { resetTestGenStore } from '../state/testGenStore';
import { resetTestFixStore } from '../state/testFixStore';
import { resetPackageFixStore } from '../state/packageUpdateStore';
import { resetActiveStore, useActiveStore } from '../state/activeStore';
import { resetTestsStore, useTestsStore } from '../state/testsStore';
import { resetUpdateStore, useUpdateStore } from '../state/updateStore';
import { toKbUpdatedEvent } from '../ipc/adapters';
import { IpcContext, useIpc, type IpcContextValue } from './ipcContext';
import { errorMessage, useShellData } from './queries';
import { ErrorBox } from '../components/Feedback';
import { PrivacyConsentScreen } from '../screens/onboarding/PrivacyConsentScreen';
import { WorkspaceSelectScreen } from '../screens/onboarding/WorkspaceSelectScreen';
import { ProjectDetectionScreen } from '../screens/onboarding/ProjectDetectionScreen';
import { AppShell } from '../screens/shell/AppShell';
import { DashboardScreen } from '../screens/dashboard/DashboardScreen';
import { SettingsLayout } from '../screens/settings/SettingsLayout';
import { SettingsPrivacyScreen } from '../screens/settings/SettingsPrivacyScreen';
import { SettingsKbScreen } from '../screens/settings/SettingsKbScreen';
import { SettingsAiScreen } from '../screens/settings/SettingsAiScreen';
import { SecurityScreen } from '../screens/security/SecurityScreen';
import { ActiveRunApprovalScreen } from '../screens/security/ActiveRunApprovalScreen';
import { ActiveRunRunningScreen } from '../screens/security/ActiveRunRunningScreen';
import { ActiveRunResultScreen } from '../screens/security/ActiveRunResultScreen';
import { PackageUpdateResultScreen } from '../screens/security/PackageUpdateResultScreen';
import { ScanRunningScreen } from '../screens/security/ScanRunningScreen';
import { ScanSummaryScreen } from '../screens/security/ScanSummaryScreen';
import { FindingReportScreen } from '../screens/security/FindingReportScreen';
import { EvidenceReportScreen } from '../screens/reports/EvidenceReportScreen';
import { TestsScreen } from '../screens/tests/TestsScreen';
import { TestDetailScreen } from '../screens/tests/TestDetailScreen';
import { GitScreen } from '../screens/git/GitScreen';
import { PrResultScreen } from '../screens/git/PrResultScreen';
import { DScreen } from '../screens/d/DScreen';
import styles from '../screens/screens.module.css';

/** Forwards core events into the flow store and refreshes affected queries. */
function EventBridge() {
  const { client } = useIpc();
  const queryClient = useQueryClient();

  useEffect(() => {
    const offProgress = client.on(EVENTS.scanProgress, (payload) => {
      useAppStore.getState().applyProgress(payload as ScanProgressEvent);
    });
    const offUpdated = client.on(EVENTS.scanUpdated, (payload) => {
      const event = payload as ScanUpdatedEvent;
      useAppStore.getState().applyScanStatus(event);
      if (event.status !== 'running') {
        void queryClient.invalidateQueries({ queryKey: ['shell'] });
        void queryClient.invalidateQueries({ queryKey: ['scan-summary'] });
        void queryClient.invalidateQueries({ queryKey: ['findings'] });
        void queryClient.invalidateQueries({ queryKey: ['finding-counts'] });
        void queryClient.invalidateQueries({ queryKey: ['finding'] });
        void queryClient.invalidateQueries({ queryKey: ['report-preview'] });
      }
    });
    const offFindings = client.on(EVENTS.findingsUpdated, () => {
      void queryClient.invalidateQueries({ queryKey: ['findings'] });
      void queryClient.invalidateQueries({ queryKey: ['finding-counts'] });
      void queryClient.invalidateQueries({ queryKey: ['finding'] });
      void queryClient.invalidateQueries({ queryKey: ['report-preview'] });
      // Active-test runs count their findings live (E-24).
      void queryClient.invalidateQueries({ queryKey: ['active-run'] });
    });
    // `evt.kb.updated {state, active_version, error_code?}` (ticket #05): updates the
    // runtime KB state (banner/card/status bar) and refreshes the KB queries.
    const offKb = client.on(EVENTS.kbUpdated, (payload) => {
      const event = toKbUpdatedEvent(payload);
      if (event) useKbStore.getState().applyEvent(event);
      void queryClient.invalidateQueries({ queryKey: ['shell'] });
      void queryClient.invalidateQueries({ queryKey: ['kb-status'] });
      void queryClient.invalidateQueries({ queryKey: ['kb-history'] });
    });
    // Connection-level `evt.ai.updated` (keySet/keyRemove have no ai_call_id)
    // refreshes the E-07 status and the status bar; call-level events are
    // handled by the fix flow hook.
    const offAi = client.on(EVENTS.aiUpdated, (payload) => {
      const record =
        typeof payload === 'object' && payload !== null
          ? (payload as Record<string, unknown>)
          : {};
      if (typeof record.ai_call_id === 'string') return;
      void queryClient.invalidateQueries({ queryKey: ['ai-key-status'] });
      void queryClient.invalidateQueries({ queryKey: ['shell'] });
    });
    // Round 6 (#11/#12): live active-test progress and terminal status.
    const offActiveProgress = client.on(EVENTS.activeProgress, (payload) => {
      useActiveStore.getState().applyProgress(payload as ActiveProgressEvent);
    });
    const offActiveUpdated = client.on(EVENTS.activeUpdated, (payload) => {
      const event = payload as ActiveUpdatedEvent;
      useActiveStore.getState().applyUpdated(event);
      void queryClient.invalidateQueries({ queryKey: ['active-run', event.run_id] });
      void queryClient.invalidateQueries({ queryKey: ['active-run'] });
      void queryClient.invalidateQueries({ queryKey: ['active-runs'] });
      void queryClient.invalidateQueries({ queryKey: ['findings'] });
      void queryClient.invalidateQueries({ queryKey: ['finding-counts'] });
      void queryClient.invalidateQueries({ queryKey: ['finding'] });
      void queryClient.invalidateQueries({ queryKey: ['report-preview'] });
    });
    // Round 7 (#13/#15): live test-run counters and terminal status.
    const offTestsProgress = client.on(EVENTS.testsProgress, (payload) => {
      useTestsStore.getState().applyProgress(payload as TestsProgressEvent);
    });
    const offTestsUpdated = client.on(EVENTS.testsUpdated, (payload) => {
      const event = payload as TestsUpdatedEvent;
      useTestsStore.getState().applyUpdated(event);
      void queryClient.invalidateQueries({ queryKey: ['test-run', event.run_id] });
      void queryClient.invalidateQueries({ queryKey: ['test-run'] });
      void queryClient.invalidateQueries({ queryKey: ['tests-history'] });
      void queryClient.invalidateQueries({ queryKey: ['report-preview'] });
    });
    // Round 10 (#18/#19/#20): packages inventory / update rows changed.
    const invalidatePackages = () => {
      void queryClient.invalidateQueries({ queryKey: ['package-inventory'] });
      void queryClient.invalidateQueries({ queryKey: ['package-update'] });
      void queryClient.invalidateQueries({ queryKey: ['package-update-fix'] });
      void queryClient.invalidateQueries({ queryKey: ['report-preview'] });
    };
    const offPackagesUpdated = client.on(PACKAGES_UPDATED_EVENT, invalidatePackages);
    // BE emits `evt.packages.progress {update_id, step, status, inventory_id}` per step.
    const offPackagesProgress = client.on(PACKAGES_PROGRESS_EVENT, invalidatePackages);
    // Round 11 (#21/#22/#23): git state / CI status / auto-plan changes invalidate the git queries.
    const invalidateGit = () => {
      void queryClient.invalidateQueries({ queryKey: ['git-status'] });
      void queryClient.invalidateQueries({ queryKey: ['git-auth'] });
      void queryClient.invalidateQueries({ queryKey: ['git-prs'] });
      void queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
      void queryClient.invalidateQueries({ queryKey: ['report-preview'] });
    };
    const offGitUpdated = client.on(EVENTS.gitUpdated, invalidateGit);
    const offCiUpdated = client.on(EVENTS.ciUpdated, invalidateGit);
    const offAutoPlanUpdated = client.on(EVENTS.autoPlanUpdated, invalidateGit);
    // S5b: `evt.d.status` invalidates the D summaries (bootstrap DSummary + d.status).
    const offDStatus = client.on(EVENTS.dStatus, () => {
      void queryClient.invalidateQueries({ queryKey: ['d-status'] });
      void queryClient.invalidateQueries({ queryKey: ['shell'] });
    });
    // P3 (#32): `evt.appUpdate {state, latest_version?}` drives the E-10 banner.
    const offAppUpdate = client.on(EVENTS.appUpdate, (payload) => {
      useUpdateStore.getState().applyEvent(payload as AppUpdateEvent);
    });
    return () => {
      offProgress();
      offUpdated();
      offFindings();
      offKb();
      offAi();
      offActiveProgress();
      offActiveUpdated();
      offTestsProgress();
      offTestsUpdated();
      offPackagesUpdated();
      offPackagesProgress();
      offGitUpdated();
      offCiUpdated();
      offAutoPlanUpdated();
      offDStatus();
      offAppUpdate();
    };
  }, [client, queryClient]);

  return null;
}

/** Global polite live region for non-screen announcements (e.g. stop errors, AI link). */
function Announcer() {
  const announcement = useAppStore((s) => s.announcement);
  return (
    <div role="status" aria-live="polite" className="sr-only" data-testid="app-announcer">
      {announcement}
    </div>
  );
}

function BootSplash() {
  return (
    <div className={styles.onboarding}>
      <main id="main" tabIndex={-1} className={styles.onboardingMain}>
        <p role="status" className={styles.lead}>
          Hazırlanıyor…
        </p>
      </main>
    </div>
  );
}

function BootErrorScreen({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  return (
    <div className={styles.onboarding}>
      <main id="main" tabIndex={-1} className={styles.onboardingMain}>
        <h1 className={styles.sectionTitle}>Duyarga açılamadı</h1>
        <ErrorBox message={errorMessage(error)} actionLabel="Yeniden dene" onAction={onRetry} />
      </main>
    </div>
  );
}

function AppRoutes() {
  const { transport } = useIpc();
  const shellQuery = useShellData();

  if (shellQuery.isPending) return <BootSplash />;
  if (shellQuery.isError) {
    return (
      <BootErrorScreen error={shellQuery.error} onRetry={() => void shellQuery.refetch()} />
    );
  }
  const shell = shellQuery.data;

  if (shell.consentRequired) {
    return (
      <Routes>
        <Route path="/onboarding/privacy" element={<PrivacyConsentScreen shell={shell} />} />
        <Route path="*" element={<Navigate to="/onboarding/privacy" replace />} />
      </Routes>
    );
  }

  return (
    <Routes>
      <Route
        path="/onboarding/privacy"
        element={
          <Navigate to={shell.activeWorkspace ? '/' : '/onboarding/workspace'} replace />
        }
      />
      <Route path="/onboarding/workspace" element={<WorkspaceSelectScreen shell={shell} />} />
      <Route path="/onboarding/detect" element={<ProjectDetectionScreen shell={shell} />} />

      {shell.activeWorkspace === null ? (
        <Route path="*" element={<Navigate to="/onboarding/workspace" replace />} />
      ) : (
        <Route element={<AppShell shell={shell} />}>
          <Route path="/" element={<DashboardScreen shell={shell} />} />
          <Route path="/security" element={<SecurityScreen shell={shell} />} />
          <Route path="/security/active/run" element={<ActiveRunApprovalScreen shell={shell} />} />
          <Route path="/security/active/running/:runId" element={<ActiveRunRunningScreen />} />
          <Route
            path="/security/active/result/:runId"
            element={<ActiveRunResultScreen shell={shell} />}
          />
          <Route path="/tests" element={<TestsScreen shell={shell} />} />
          <Route path="/tests/runs/:runId" element={<TestDetailScreen shell={shell} />} />
          <Route path="/git" element={<GitScreen shell={shell} />} />
          <Route path="/git/prs/:prId" element={<PrResultScreen shell={shell} />} />
          <Route path="/monitoring" element={<DScreen transport={transport} />} />
          <Route
            path="/security/packages/updates/:updateId"
            element={<PackageUpdateResultScreen shell={shell} />}
          />
          <Route path="/security/running" element={<ScanRunningScreen shell={shell} />} />
          <Route path="/security/summary" element={<ScanSummaryScreen shell={shell} />} />
          <Route path="/security/report" element={<FindingReportScreen shell={shell} />} />
          <Route path="/reports" element={<EvidenceReportScreen shell={shell} />} />
          <Route path="/settings" element={<SettingsLayout />}>
            <Route index element={<Navigate to="/settings/privacy" replace />} />
            <Route path="privacy" element={<SettingsPrivacyScreen shell={shell} />} />
            <Route path="kb" element={<SettingsKbScreen shell={shell} />} />
            <Route path="ai" element={<SettingsAiScreen shell={shell} />} />
            <Route path="*" element={<Navigate to="/settings/privacy" replace />} />
          </Route>
          <Route path="*" element={<Navigate to="/" replace />} />
        </Route>
      )}
    </Routes>
  );
}

export interface AppProps {
  /** Controlled transport (tests / custom preview). Defaults to Tauri inside the shell, MockTransport in a browser. */
  transport?: Transport;
  /** Override native shell bridge (tests inject fakes for the folder dialog / window close). */
  native?: NativeBridge;
}

/**
 * App root. Without a transport prop the runtime selects TauriTransport inside
 * the desktop shell (real `ipc` invoke + `duyarga://event` bridge) and
 * MockTransport in a plain browser (preview/tests).
 */
export function App({ transport, native }: AppProps = {}) {
  const [bundle] = useState<IpcContextValue>(() => {
    resetAppStore();
    resetKbStore();
    resetFixFlowStore();
    resetTestGenStore();
    resetTestFixStore();
    resetPackageFixStore();
    resetActiveStore();
    resetTestsStore();
    resetUpdateStore();
    if (transport) {
      return {
        client: new IpcClient(transport),
        transport,
        mocked: transport instanceof MockTransport,
        native: native ?? browserNativeBridge,
        tauri: false,
      };
    }
    const created = createIpcBundle();
    return native ? { ...created, native } : created;
  });

  const [queryClient] = useState(
    () =>
      new QueryClient({
        defaultOptions: {
          queries: { retry: false, staleTime: 0, refetchOnWindowFocus: false },
        },
      }),
  );

  return (
    <IpcContext.Provider value={bundle}>
      <QueryClientProvider client={queryClient}>
        <EventBridge />
        <Announcer />
        <HashRouter>
          <AppRoutes />
        </HashRouter>
      </QueryClientProvider>
    </IpcContext.Provider>
  );
}
