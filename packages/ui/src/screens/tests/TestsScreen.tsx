/**
 * E-30 — Testler ana ekranı (UX F6a/F6b, backlog #13/#15/#17).
 *
 * Top tabs **.NET** / **Angular**; the Angular tab holds a kind filter
 * "Birim" (Vitest unit) / "E2E" (Playwright e2e, `?kind=e2e`). Discovery state
 * comes from `tests.discover`; runs use `tests.run`; live counters from
 * `evt.tests.progress` via testsStore; [İptal] calls `tests.cancel`. Results:
 * summary counts with skipped kept separate ("Atlanan testler geçti sayılmaz"),
 * failed tests first, per-row status (geçti / kaldı / atlandı), failed rows
 * show message + location; opening a row goes to E-33
 * (`/tests/runs/:runId?test=<key>`). Run-level non-completed states use honest
 * copy. "Test üret" opens E-31: the .NET form for the .NET tab and the Angular
 * e2e form for the Angular tab (#17); without AI it is disabled with the
 * "AI anahtarı bağla" invite. Angular e2e runs are blocked with the discovery
 * reason when Playwright is unavailable.
 */
import { useEffect, useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useNavigate, useSearchParams } from 'react-router-dom';
import type {
  TestFramework,
  TestGenerationTarget,
  TestOutcome,
  TestRun,
} from '../../ipc/contract';
import type { ShellData } from '../../ipc/adapters';
import {
  errorCode,
  errorMessage,
  readTestRunWire,
  testRunStateMessage,
  testResultFilterLabel,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { TEST_HISTORY_LIMIT, useTestRunDetail, useTestsDiscovery, useTestsHistory } from '../../app/queries';
import { formatDateTime, formatDuration } from '../../domain/format';
import {
  TESTS_BUILD_FAILED_GENERIC,
  TESTS_BUILD_FAILED_TITLE,
  TESTS_CANCELLING,
  TESTS_CANCEL,
  TESTS_ELAPSED_LABEL,
  TESTS_E2E_TARGET_NOTE,
  TESTS_FILTER_LABEL,
  TESTS_FILTER_EMPTY,
  TESTS_FRAMEWORK_UNSUPPORTED,
  TESTS_HISTORY_CURRENT,
  TESTS_HISTORY_LABEL,
  TESTS_INTRO,
  TESTS_KARMA_UNSUPPORTED,
  TESTS_KIND_E2E,
  TESTS_KIND_LABEL,
  TESTS_KIND_UNIT,
  TESTS_LOADING,
  TESTS_NO_TESTS,
  TESTS_NOT_RUN_YET,
  TESTS_PROGRESS_LABEL,
  TESTS_RETRY,
  TESTS_RUN_FAILED_GENERIC,
  TESTS_RUN_FAILED_TITLE,
  TESTS_SCREEN_TITLE,
  TESTS_STARTING,
  TESTS_SUMMARY_NOTE,
  TESTS_TABS_LABEL,
  TESTS_UNSUPPORTED_PROJECT,
  TESTS_UNSUPPORTED_RUNNER,
  TEST_FRAMEWORKS,
  TEST_FRAMEWORK_TABS,
  testGroupStartsCollapsed,
  filterTestResults,
  formatTestDuration,
  formatTestLocation,
  groupFailedTestsByClass,
  isTestRunRunning,
  testE2eUnavailableReason,
  testFailureSummary,
  testFrameworkEmptyMessage,
  testHistoryOptionLabel,
  testOutcomeLabel,
  testClassGroupHeading,
  testPassedGroupLabel,
  testRunActionLabel,
  testRunDurationLabel,
  testRunElapsedMs,
  testRunStatusLabel,
  testRunViewToWire,
  testRunningLine,
  testSkippedGroupLabel,
  testSummaryLine,
  type TestResultFilter,
  type TestResultView,
  type TestRunView,
} from '../../domain/tests';
import { FindingGroupSection } from '../security/FindingGroupSection';
import {
  TEST_GEN_AI_INVITE,
  TEST_GEN_AI_LOCKED_NOTE,
  TEST_GEN_ANGULAR_NO_PROJECT_NOTE,
  TEST_GEN_BUTTON,
  TEST_GEN_CLOSE,
  TEST_GEN_ERROR_TITLE,
  TEST_GEN_EYEBROW,
  TEST_GEN_NO_PROJECT_NOTE,
  TEST_GEN_PREPARING_PROPOSAL,
  TEST_GEN_RETRY,
  TEST_GEN_TARGET_ANGULAR_E2E,
  TEST_GEN_WAITING,
  TEST_WRITE_CANCEL,
  TEST_WRITE_EYEBROW,
  TEST_WRITE_GENERATED_TAG,
  TEST_WRITE_TITLE,
} from '../../domain/testAi';
import { useTestsStore } from '../../state/testsStore';
import {
  approveTestGenContext,
  approveTestWrite,
  cancelTestWrite,
  closeTestGenError,
  closeTestGenForm,
  denyTestGenContext,
  openTestGenForm,
  requestNewGeneration,
  submitTestGen,
  useTestGenStore,
} from '../../state/testGenStore';
import { AiKeyLink } from '../../components/AiKeyLink';
import { AiContextDialog } from '../security/AiContextDialog';
import { Button } from '../../components/Button';
import { cx } from '../../components/cx';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { ScreenTitle } from '../../components/ScreenTitle';
import { AngularE2eGenDialog } from './AngularE2eGenDialog';
import { TestGenDialog } from './TestGenDialog';
import { TestWriteDialog } from './TestWriteDialog';
import { useTestAiFlow } from './useTestAiFlow';
import styles from '../screens.module.css';

function outcomeClass(outcome: TestOutcome): string | undefined {
  if (outcome === 'failed') return styles.testStatusFailed;
  if (outcome === 'skipped') return styles.testStatusSkipped;
  return styles.testStatusPassed;
}

type TabFramework = 'dotnet' | 'angular';
type AngularKind = 'unit' | 'e2e';

function defaultTab(supported: readonly TestFramework[], requested: TabFramework | null): TabFramework {
  if (requested !== null) return requested;
  if (supported.includes('dotnet')) return 'dotnet';
  if (supported.includes('angular') || supported.includes('angular_e2e')) return 'angular';
  return 'dotnet';
}

/** URL search params for a framework view (keeps Angular e2e under `framework=angular&kind=e2e`). */
function frameworkParams(
  framework: TestFramework,
  runId?: string | null,
): Record<string, string> {
  const base: Record<string, string> =
    framework === 'angular_e2e'
      ? { framework: 'angular', kind: 'e2e' }
      : { framework };
  if (runId) base.run = runId;
  return base;
}

export function TestsScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [searchParams, setSearchParams] = useSearchParams();

  useTestAiFlow();
  const genStep = useTestGenStore((s) => s.step);
  const genTarget = useTestGenStore((s) => s.target);
  const genAiCall = useTestGenStore((s) => s.aiCall);
  const genContextPhase = useTestGenStore((s) => s.contextPhase);
  const genContextError = useTestGenStore((s) => s.contextError);
  const genContextBusy = useTestGenStore((s) => s.contextBusy);
  const genPayload = useTestGenStore((s) => s.payload);
  const genContextChanged = useTestGenStore((s) => s.contextChangedMessage);
  const genTargetChanged = useTestGenStore((s) => s.targetChangedMessage);
  const genWriting = useTestGenStore((s) => s.writing);
  const genWriteError = useTestGenStore((s) => s.writeError);
  const genError = useTestGenStore((s) => s.error);
  const genSelection = useTestGenStore((s) => s.selection);

  const discoveryQuery = useTestsDiscovery();
  const discovery = discoveryQuery.data ?? null;

  const rawFramework = searchParams.get('framework');
  const requestedTab: TabFramework | null =
    rawFramework === 'angular' || rawFramework === 'angular_e2e'
      ? 'angular'
      : rawFramework === 'dotnet'
        ? 'dotnet'
        : null;
  const tabFramework = defaultTab(discovery?.supportedFrameworks ?? [], requestedTab);
  const requestedKind: AngularKind =
    rawFramework === 'angular_e2e' || searchParams.get('kind') === 'e2e' ? 'e2e' : 'unit';
  const kind: AngularKind = tabFramework === 'angular' ? requestedKind : 'unit';
  const framework: TestFramework =
    tabFramework === 'angular' && kind === 'e2e'
      ? TEST_GEN_TARGET_ANGULAR_E2E
      : tabFramework;
  const isE2e = framework === 'angular_e2e';

  const frameworkProject = discovery?.projects.find((project) => project.framework === framework) ?? null;
  const angularUnitProject =
    discovery?.projects.find((project) => project.framework === 'angular') ?? null;
  const angularE2eProject =
    discovery?.projects.find((project) => project.framework === 'angular_e2e') ?? null;
  // Angular e2e readiness comes from the e2e project info (runner `playwright`,
  // supported / reason `NO_PLAYWRIGHT` | `NO_E2E_CONFIG`), #17.
  const frameworkSupported = isE2e
    ? angularE2eProject !== null && angularE2eProject.supported
    : (discovery?.supportedFrameworks.includes(framework) ?? false);
  const unsupportedWorkspace =
    shell.activeWorkspace?.kind === 'unsupported' ||
    (discovery !== null && discovery.supportedFrameworks.length === 0 && discovery.projects.length === 0);
  const projectSupported = frameworkProject !== null && frameworkProject.supported;
  const zeroTests = frameworkProject !== null && frameworkProject.testCount === 0;
  const projectReady = frameworkSupported && projectSupported && !zeroTests;

  const historyEnabled = discovery !== null && !unsupportedWorkspace && frameworkSupported && frameworkProject !== null;
  const historyQuery = useTestsHistory(framework, { enabled: historyEnabled, limit: TEST_HISTORY_LIMIT });
  const historyList = historyQuery.data ?? [];

  const trackedRun = useTestsStore((s) => s.run);
  const trackedForFramework = trackedRun && trackedRun.framework === framework ? trackedRun : null;
  const trackedRunningView = trackedForFramework && isTestRunRunning(trackedForFramework.status)
    ? (() => {
        const view = trackedForFramework;
        return {
          run: view,
          view: {
            passed: view.totals_passed,
            failed: view.totals_failed,
            skipped: view.totals_skipped,
            completed: view.totals_passed + view.totals_failed + view.totals_skipped,
            total: Math.max(
              view.totals_total,
              view.totals_passed + view.totals_failed + view.totals_skipped,
            ),
            startedAt: view.started_at,
          },
        };
      })()
    : null;

  const runParam = searchParams.get('run');
  const latestHistoryRun = historyList[0] ?? null;
  const effectiveRunId = trackedRunningView
    ? trackedRunningView.run.id
    : (runParam ?? latestHistoryRun?.id ?? null);
  const detailQuery = useTestRunDetail(effectiveRunId);

  // A running run reported by history (reload recovery on /tests) is adopted.
  useEffect(() => {
    if (!historyEnabled) return;
    const runningRow = historyList.find((item) => isTestRunRunning(item.status));
    if (!runningRow) return;
    const stored = useTestsStore.getState().run;
    if (!stored || stored.id !== runningRow.id) {
      useTestsStore.getState().adoptRun(testRunViewToWire(runningRow));
    }
  }, [historyEnabled, historyList]);

  // Hydrate the tracked run from `tests.get` (merge keeps live counters).
  useEffect(() => {
    if (!detailQuery.data) return;
    useTestsStore.getState().adoptRun(testRunViewToWire(detailQuery.data.run));
  }, [detailQuery.data]);

  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [cancelError, setCancelError] = useState<string | null>(null);
  const [filter, setFilter] = useState<TestResultFilter>('all');
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [groupOpenOverride, setGroupOpenOverride] = useState<Record<string, boolean>>({});

  useEffect(() => {
    if (!trackedRunningView) return;
    const timer = setInterval(() => setNowMs(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [trackedRunningView]);

  useEffect(() => {
    setGroupOpenOverride({});
  }, [filter, effectiveRunId]);

  function isGroupOpen(key: string, defaultOpen: boolean): boolean {
    const override = groupOpenOverride[key];
    return override === undefined ? defaultOpen : override;
  }

  function toggleGroupOpen(key: string, defaultOpen: boolean) {
    setGroupOpenOverride((prev) => ({
      ...prev,
      [key]: !(prev[key] === undefined ? defaultOpen : prev[key]),
    }));
  }

  if (discoveryQuery.isPending) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{TESTS_SCREEN_TITLE}</ScreenTitle>
        <p role="status">{TESTS_LOADING}</p>
      </div>
    );
  }

  if (discoveryQuery.isError) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{TESTS_SCREEN_TITLE}</ScreenTitle>
        <ErrorBox
          message={errorMessage(discoveryQuery.error)}
          actionLabel={TESTS_RETRY}
          onAction={() => void discoveryQuery.refetch()}
        />
      </div>
    );
  }

  const anyRunning = trackedRun !== null && isTestRunRunning(trackedRun.status);
  const canRun = projectReady && !anyRunning && !starting;
  const aiConnected = shell.ai.connected;
  const isAngularTab = tabFramework === 'angular';
  const generateTarget: TestGenerationTarget = isAngularTab ? 'angular_e2e' : 'dotnet';
  // .NET: needs a supported .NET test project. Angular: needs an Angular project
  // (unit or e2e); the AI form generates Playwright e2e tests (#17).
  const canGenerateProject = isAngularTab
    ? !unsupportedWorkspace && (angularUnitProject !== null || angularE2eProject !== null)
    : !unsupportedWorkspace && frameworkProject !== null && projectSupported && !zeroTests;
  const generateNoProjectNote = isAngularTab ? TEST_GEN_ANGULAR_NO_PROJECT_NOTE : TEST_GEN_NO_PROJECT_NOTE;

  function renderGenerateButton() {
    if (!canGenerateProject) {
      return (
        <Button
          variant="secondary"
          disabled
          title={generateNoProjectNote}
          data-testid="tests-generate-button"
        >
          {TEST_GEN_BUTTON}
        </Button>
      );
    }
    if (!aiConnected) {
      return (
        <Button
          variant="secondary"
          disabled
          title={TEST_GEN_AI_LOCKED_NOTE}
          data-testid="tests-generate-button"
        >
          {TEST_GEN_BUTTON}
        </Button>
      );
    }
    return (
      <Button
        variant="secondary"
        onClick={() => openTestGenForm(generateTarget)}
        disabled={anyRunning || starting}
        data-testid="tests-generate-button"
      >
        {TEST_GEN_BUTTON}
      </Button>
    );
  }

  function renderGenerateNote(): ReactNode {
    if (!canGenerateProject) {
      return <p className={styles.small}>{generateNoProjectNote}</p>;
    }
    if (!aiConnected) {
      return (
        <>
          <p className={styles.small}>{TEST_GEN_AI_INVITE}</p>
          <div>
            <AiKeyLink />
          </div>
        </>
      );
    }
    if (isAngularTab) {
      return <p className={styles.small}>{TESTS_E2E_TARGET_NOTE}</p>;
    }
    return null;
  }

  function renderTestGenDialogs(): ReactNode {
    if (genStep === 'form' || genStep === 'preparing') {
      if (genTarget === TEST_GEN_TARGET_ANGULAR_E2E) {
        return (
          <AngularE2eGenDialog
            busy={genStep === 'preparing'}
            onCancel={closeTestGenForm}
            onSubmit={(selection) =>
              void submitTestGen(client, queryClient, selection, TEST_GEN_TARGET_ANGULAR_E2E)
            }
          />
        );
      }
      return (
        <TestGenDialog
          busy={genStep === 'preparing'}
          onCancel={closeTestGenForm}
          onSubmit={(selection) => void submitTestGen(client, queryClient, selection, 'dotnet')}
        />
      );
    }
    if (genStep === 'context' && genAiCall) {
      return (
        <AiContextDialog
          call={genAiCall}
          phase={genContextPhase}
          busy={genContextBusy}
          error={genContextError}
          waitingLabel={TEST_GEN_WAITING}
          onApprove={() => void approveTestGenContext(client, queryClient)}
          onDeny={() => void denyTestGenContext(client, queryClient)}
          onCloseError={closeTestGenError}
        />
      );
    }
    if (genStep === 'loading_proposal') {
      return (
        <ModalDialog
          title={TEST_WRITE_TITLE}
          eyebrow={TEST_WRITE_EYEBROW}
          onClose={() => void cancelTestWrite(client, queryClient)}
          footer={
            <Button variant="secondary" onClick={() => void cancelTestWrite(client, queryClient)}>
              {TEST_WRITE_CANCEL}
            </Button>
          }
        >
          <p role="status">{TEST_GEN_PREPARING_PROPOSAL}</p>
        </ModalDialog>
      );
    }
    if (genStep === 'approval' && genPayload) {
      return (
        <TestWriteDialog
          payload={genPayload}
          contextChangedMessage={genContextChanged}
          targetChangedMessage={genTargetChanged}
          busy={genWriting}
          error={genWriteError}
          onApprove={(confirmations) => {
            void (async () => {
              const result = await approveTestWrite(client, queryClient, confirmations);
              if (result.runId) {
                setFilter('all');
                setStartError(null);
                setCancelError(null);
                setSearchParams(
                  frameworkParams(
                    result.target === TEST_GEN_TARGET_ANGULAR_E2E ? 'angular_e2e' : 'dotnet',
                    result.runId,
                  ),
                  { replace: true },
                );
              }
            })();
          }}
          onCancel={() => void cancelTestWrite(client, queryClient)}
          onRequestNew={() => void requestNewGeneration(client, queryClient)}
        />
      );
    }
    if (genStep === 'error') {
      return (
        <ModalDialog
          title={TEST_GEN_ERROR_TITLE}
          eyebrow={TEST_GEN_EYEBROW}
          onClose={closeTestGenError}
          footer={
            <>
              <Button variant="secondary" onClick={closeTestGenError}>
                {TEST_GEN_CLOSE}
              </Button>
              {genSelection ? (
                <Button
                  variant="primary"
                  onClick={() => void submitTestGen(client, queryClient, genSelection, genTarget)}
                >
                  {TEST_GEN_RETRY}
                </Button>
              ) : null}
            </>
          }
        >
          <ErrorBox message={genError ?? errorMessage({ code: 'TEST_GENERATION_BAD_RESPONSE' })} />
        </ModalDialog>
      );
    }
    return null;
  }

  function handleTabChange(key: string | number) {
    const next: TabFramework = key === 'angular' ? 'angular' : 'dotnet';
    setFilter('all');
    setStartError(null);
    setCancelError(null);
    setSearchParams({ framework: next }, { replace: true });
  }

  function handleKindChange(next: AngularKind) {
    if (next === kind) return;
    setFilter('all');
    setStartError(null);
    setCancelError(null);
    setSearchParams(
      next === 'e2e' ? { framework: 'angular', kind: 'e2e' } : { framework: 'angular' },
      { replace: true },
    );
  }

  function selectRun(runId: string) {
    setFilter('all');
    setStartError(null);
    setCancelError(null);
    setSearchParams(frameworkParams(framework, runId), { replace: false });
  }

  async function runTests() {
    if (starting || !projectReady) return;
    setStarting(true);
    setStartError(null);
    setCancelError(null);
    setFilter('all');
    try {
      const result = await client.request('tests.run', { framework });
      const wire = readTestRunWire(result);
      if (wire) useTestsStore.getState().adoptRun(wire as unknown as TestRun);
      const startedId = typeof wire?.id === 'string' ? wire.id : null;
      setSearchParams(frameworkParams(framework, startedId), { replace: true });
      void queryClient.invalidateQueries({ queryKey: ['tests-history'] });
      void queryClient.invalidateQueries({ queryKey: ['test-run'] });
    } catch (error) {
      setStartError(errorMessage(error));
    } finally {
      setStarting(false);
    }
  }

  async function cancelRun(runId: string) {
    if (cancelling) return;
    setCancelling(true);
    setCancelError(null);
    try {
      const result = await client.request('tests.cancel', { run_id: runId });
      // `tests.cancel` returns { run_id, cancelled, status }: reflect the terminal
      // status on the tracked run immediately (the event bridge also applies it).
      const current = useTestsStore.getState().run;
      if (current && current.id === runId) {
        useTestsStore.getState().adoptRun({
          ...current,
          status: result.status,
          finished_at: current.finished_at ?? new Date().toISOString(),
        });
      }
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['tests-history'] }),
        queryClient.invalidateQueries({ queryKey: ['test-run', runId] }),
      ]);
    } catch (error) {
      setCancelError(errorMessage(error));
    } finally {
      setCancelling(false);
    }
  }

  function openResult(runId: string, testKey: string) {
    navigate(`/tests/runs/${encodeURIComponent(runId)}?test=${encodeURIComponent(testKey)}`);
  }

  function renderRunningPanel(
    running: NonNullable<typeof trackedRunningView>,
  ) {
    const { view } = running;
    const percent = view.total > 0 ? Math.min(100, Math.round((view.completed / view.total) * 100)) : 0;
    const elapsed = formatDuration(testRunElapsedMs({ startedAt: view.startedAt, finishedAt: null }, nowMs));
    return (
      <section className={styles.card} aria-labelledby="tests-running-title">
        <h2 id="tests-running-title" className={styles.cardTitle}>
          {TEST_FRAMEWORK_TABS[framework]} testleri çalışıyor
        </h2>
        <p role="status" className={styles.activeCounter} data-testid="test-running-line">
          {testRunningLine(view)}
        </p>
        <div
          role="progressbar"
          aria-label={TESTS_PROGRESS_LABEL}
          aria-valuemin={0}
          aria-valuemax={Math.max(view.total, view.completed)}
          aria-valuenow={view.completed}
          aria-valuetext={testRunningLine(view)}
          className={styles.progressTrack}
        >
          <div className={styles.progressFill} style={{ width: `${percent}%` }} aria-hidden="true" />
        </div>
        <p className={styles.small} data-testid="test-live-counters">
          Geçti {view.passed} · Kaldı {view.failed} · Atlandı {view.skipped}
        </p>
        <p className={styles.small}>
          {TESTS_ELAPSED_LABEL}: {elapsed}
        </p>
        {cancelError ? (
          <ErrorBox
            message={cancelError}
            actionLabel={TESTS_RETRY}
            onAction={() => void cancelRun(running.run.id)}
          />
        ) : null}
        <div className={styles.activeStopArea}>
          <Button
            variant="danger"
            className={styles.activeStopButton}
            onClick={() => void cancelRun(running.run.id)}
            disabled={cancelling}
            aria-keyshortcuts="Control+Shift+X Meta+Shift+X"
            data-testid="test-cancel-button"
          >
            {cancelling ? TESTS_CANCELLING : TESTS_CANCEL}
          </Button>
          <p className={styles.small}>
            Klavye kısayolu: Ctrl+Shift+X (⌘⇧X) çalışan işleri durdurur. İptal tek işlemdir; onay
            sormaz.
          </p>
        </div>
      </section>
    );
  }

  function renderHistorySelect(selectedId: string | null) {
    if (historyList.length === 0) return null;
    const missingSelected =
      selectedId !== null && !historyList.some((item) => item.id === selectedId);
    return (
      <div className={styles.testHistoryRow}>
        <label htmlFor="tests-history-select" className={styles.testHistoryLabel}>
          {TESTS_HISTORY_LABEL}
        </label>
        <select
          id="tests-history-select"
          className={styles.cardSelect}
          value={selectedId ?? ''}
          onChange={(event) => selectRun(event.target.value)}
          disabled={trackedRunningView !== null}
        >
          {missingSelected ? (
            <option value={selectedId}>{TESTS_HISTORY_CURRENT}</option>
          ) : null}
          {historyList.map((item) => (
            <option key={item.id} value={item.id}>
              {testHistoryOptionLabel(item, formatDateTime(item.startedAt))}
            </option>
          ))}
        </select>
      </div>
    );
  }

  function renderRunView(run: TestRunView, results: TestResultView[]) {
    const stateMessage = testRunStateMessage(run);
    const runFailed =
      run.status === 'build_failed' ||
      run.status === 'runner_missing' ||
      run.status === 'unsupported' ||
      run.status === 'failed';

    if (runFailed) {
      if (run.status === 'build_failed') {
        return (
          <div className={styles.stack}>
            <ErrorBox
              title={TESTS_BUILD_FAILED_TITLE}
              message={TESTS_BUILD_FAILED_GENERIC}
              actionLabel={canRun ? TESTS_RETRY : undefined}
              onAction={canRun ? () => void runTests() : undefined}
            >
              {run.errorMessage ? (
                <pre className={styles.testStackTrace} data-testid="test-build-output">
                  {run.errorMessage}
                </pre>
              ) : null}
            </ErrorBox>
            {renderHistorySelect(run.id)}
          </div>
        );
      }
      return (
        <div className={styles.stack}>
          <ErrorBox
            title={TESTS_RUN_FAILED_TITLE}
            message={stateMessage ?? TESTS_RUN_FAILED_GENERIC}
            actionLabel={canRun ? TESTS_RETRY : undefined}
            onAction={canRun ? () => void runTests() : undefined}
          />
          {renderHistorySelect(run.id)}
        </div>
      );
    }

    const showResults =
      results.length > 0 ||
      run.status === 'completed' ||
      run.status === 'cancelled' ||
      run.status === 'crashed';
    const filtered = filterTestResults(results, filter);
    const failedGroups = groupFailedTestsByClass(results);
    const passedResults = results.filter((result) => result.outcome === 'passed');
    const skippedResults = results.filter((result) => result.outcome === 'skipped');

    function renderResultRow(runId: string, result: TestResultView) {
      const failureSummary =
        result.outcome === 'failed' ? testFailureSummary(result.failureMessage) : null;
      const location =
        result.outcome === 'failed'
          ? formatTestLocation(result.locationFile, result.locationLine)
          : null;
      return (
        <li key={result.id} className={styles.testResultRow}>
          <button
            type="button"
            className={styles.testResultButton}
            onClick={() => openResult(runId, result.testKey)}
          >
            <span className={styles.testResultName}>{result.name}</span>
            <span className={cx(styles.testStatus, outcomeClass(result.outcome))}>
              {testOutcomeLabel(result.outcome)}
            </span>
            {result.isGenerated ? (
              <span className={styles.testGeneratedTag} data-testid="test-generated-tag">
                {TEST_WRITE_GENERATED_TAG}
              </span>
            ) : null}
            <span className={styles.testDuration}>{formatTestDuration(result.durationMs)}</span>
          </button>
          {failureSummary ? <p className={styles.testResultMessage}>{failureSummary}</p> : null}
          {location ? (
            <p className={styles.testResultLocation}>
              <code className={styles.inlineCode}>{location}</code>
            </p>
          ) : null}
          {result.outcome === 'skipped' && result.skipReason ? (
            <p className={styles.testResultMessage}>“{result.skipReason}”</p>
          ) : null}
        </li>
      );
    }

    return (
      <div className={styles.stack}>
        <section className={styles.card} aria-labelledby="tests-result-title">
          <h2 id="tests-result-title" className={styles.cardTitle}>
            {TEST_FRAMEWORK_TABS[framework]} test sonuçları
          </h2>
          <p className={styles.small}>
            {formatDateTime(run.startedAt)} • Durum: {testRunStatusLabel(run.status)} • Süre:{' '}
            {testRunDurationLabel(run)}
          </p>

          {run.status !== 'completed' && stateMessage ? (
            <p role="status" className={styles.noticeStatus} data-testid="test-run-state">
              {stateMessage}
            </p>
          ) : null}

          {showResults ? (
            <>
              <div data-testid="test-summary">
                <p role="status" className={styles.testSummaryLine}>
                  {testSummaryLine(run.passed, run.failed, run.skipped)}
                </p>
                <p className={styles.testSummaryNote}>{TESTS_SUMMARY_NOTE}</p>
              </div>

              {results.length === 0 ? (
                <EmptyState>
                  <p>{TESTS_NO_TESTS}</p>
                </EmptyState>
              ) : (
                <>
                  <div role="group" aria-label={TESTS_FILTER_LABEL} className={styles.testFilters}>
                    {(['all', 'failed', 'skipped'] as const).map((option) => (
                      <button
                        key={option}
                        type="button"
                        className={cx(styles.chip, filter === option && styles.chipActive)}
                        aria-pressed={filter === option}
                        onClick={() => setFilter(option)}
                      >
                        {testResultFilterLabel(option)}
                      </button>
                    ))}
                  </div>
                  {filtered.length === 0 ? (
                    <p className={styles.small}>{TESTS_FILTER_EMPTY}</p>
                  ) : filter === 'skipped' ? (
                    <ul className={styles.testResultList} aria-label="Test sonuçları">
                      {filtered.map((result) => renderResultRow(run.id, result))}
                    </ul>
                  ) : (
                    <div className={styles.groups} data-testid="test-results">
                      {failedGroups.map((group) => {
                        const open = isGroupOpen(group.key, true);
                        const heading = testClassGroupHeading(group.title, group.count);
                        return (
                          <FindingGroupSection
                            key={group.key}
                            idPrefix="test-group"
                            group={{
                              key: group.key,
                              title: group.title,
                              count: group.count,
                              highestSeverity: null,
                            }}
                            expanded={open}
                            onToggle={() => toggleGroupOpen(group.key, true)}
                            showDistribution={false}
                            showStatusSummary={false}
                            countLabel={`— ${group.count} kaldı`}
                            accessibleName={`${heading}, ${open ? 'açık' : 'daraltılmış'}`}
                          >
                            <ul className={styles.testResultList} aria-label="Test sonuçları">
                              {group.items.map((result) => renderResultRow(run.id, result))}
                            </ul>
                          </FindingGroupSection>
                        );
                      })}
                      {filter === 'all' && passedResults.length > 0 ? (
                        <FindingGroupSection
                          idPrefix="test-group"
                          group={{
                            key: 'passed',
                            title: 'Geçti',
                            count: passedResults.length,
                            highestSeverity: null,
                          }}
                          expanded={isGroupOpen(
                            'passed',
                            !testGroupStartsCollapsed(passedResults.length),
                          )}
                          onToggle={() =>
                            toggleGroupOpen(
                              'passed',
                              !testGroupStartsCollapsed(passedResults.length),
                            )
                          }
                          showDistribution={false}
                          showStatusSummary={false}
                          countLabel={testPassedGroupLabel(passedResults.length).replace('Geçti ', '')}
                          accessibleName={`${testPassedGroupLabel(passedResults.length)}, ${
                            isGroupOpen('passed', !testGroupStartsCollapsed(passedResults.length))
                              ? 'açık'
                              : 'daraltılmış'
                          }`}
                        >
                          <ul className={styles.testResultList} aria-label="Test sonuçları">
                            {passedResults.map((result) => renderResultRow(run.id, result))}
                          </ul>
                        </FindingGroupSection>
                      ) : null}
                      {filter === 'all' && skippedResults.length > 0 ? (
                        <FindingGroupSection
                          idPrefix="test-group"
                          group={{
                            key: 'skipped',
                            title: 'Atlandı',
                            count: skippedResults.length,
                            highestSeverity: null,
                          }}
                          expanded={isGroupOpen(
                            'skipped',
                            !testGroupStartsCollapsed(skippedResults.length),
                          )}
                          onToggle={() =>
                            toggleGroupOpen(
                              'skipped',
                              !testGroupStartsCollapsed(skippedResults.length),
                            )
                          }
                          showDistribution={false}
                          showStatusSummary={false}
                          countLabel={testSkippedGroupLabel(skippedResults.length).replace('Atlandı ', '')}
                          accessibleName={`${testSkippedGroupLabel(skippedResults.length)}, ${
                            isGroupOpen('skipped', !testGroupStartsCollapsed(skippedResults.length))
                              ? 'açık'
                              : 'daraltılmış'
                          }`}
                        >
                          <ul className={styles.testResultList} aria-label="Test sonuçları">
                            {skippedResults.map((result) => renderResultRow(run.id, result))}
                          </ul>
                        </FindingGroupSection>
                      ) : null}
                    </div>
                  )}
                </>
              )}
            </>
          ) : null}

          <div className={styles.consentActions}>
            <Button
              variant="primary"
              onClick={() => void runTests()}
              disabled={!canRun}
              data-testid="tests-run-button"
            >
              {starting
                ? TESTS_STARTING
                : testRunActionLabel(framework, run.status === 'completed' || results.length > 0)}
            </Button>
            {renderGenerateButton()}
          </div>
          {renderGenerateNote()}
        </section>
        {renderHistorySelect(run.id)}
      </div>
    );
  }

  function renderFrameworkPanel() {
    const runAction = testRunActionLabel(framework, false);
    if (unsupportedWorkspace) {
      return (
        <EmptyState
          actions={
            <>
              <Button variant="primary" disabled data-testid="tests-run-button">
                {runAction}
              </Button>
              {renderGenerateButton()}
            </>
          }
        >
          <p className={styles.lead}>{TESTS_UNSUPPORTED_PROJECT}</p>
          {renderGenerateNote()}
        </EmptyState>
      );
    }
    if (frameworkProject === null) {
      return (
        <EmptyState
          actions={
            <>
              <Button variant="primary" disabled data-testid="tests-run-button">
                {runAction}
              </Button>
              {renderGenerateButton()}
            </>
          }
        >
          <p className={styles.lead}>{testFrameworkEmptyMessage(framework)}</p>
          {renderGenerateNote()}
        </EmptyState>
      );
    }
    if (!projectSupported) {
      const message = isE2e
        ? testE2eUnavailableReason(frameworkProject.reasonCode)
        : frameworkProject.reasonCode === 'KARMA_UNSUPPORTED'
          ? TESTS_KARMA_UNSUPPORTED
          : frameworkProject.reasonCode === 'UNSUPPORTED_RUNNER'
            ? TESTS_UNSUPPORTED_RUNNER
            : TESTS_FRAMEWORK_UNSUPPORTED;
      return (
        <EmptyState
          actions={
            <>
              <Button
                variant="primary"
                disabled
                title={message}
                data-testid="tests-run-button"
              >
                {runAction}
              </Button>
              {renderGenerateButton()}
            </>
          }
        >
          <p
            className={styles.lead}
            data-testid={isE2e ? 'tests-e2e-reason' : undefined}
          >
            {message}
          </p>
          {isE2e ? (
            <p className={styles.small} data-testid="tests-e2e-reason-note">
              E2E testleri üretmek için AI ile test üretebilirsiniz; çalıştırma için Playwright
              gerekir.
            </p>
          ) : null}
          {renderGenerateNote()}
        </EmptyState>
      );
    }
    if (zeroTests) {
      return (
        <EmptyState
          actions={
            <>
              <Button variant="primary" disabled data-testid="tests-run-button">
                {runAction}
              </Button>
              {renderGenerateButton()}
            </>
          }
        >
          <p className={styles.lead}>{TESTS_NO_TESTS}</p>
          {renderGenerateNote()}
        </EmptyState>
      );
    }

    if (trackedRunningView) {
      return (
        <div className={styles.stack}>
          {startError ? <ErrorBox message={startError} /> : null}
          {renderRunningPanel(trackedRunningView)}
        </div>
      );
    }

    const detail = detailQuery.data ?? null;
    const detailMatches = detail !== null && effectiveRunId !== null && detail.run.id === effectiveRunId;
    const trackedTerminalView =
      trackedForFramework && !isTestRunRunning(trackedForFramework.status)
        ? {
            id: trackedForFramework.id,
            sessionId: trackedForFramework.session_id,
            workspaceId: trackedForFramework.workspace_id,
            framework: trackedForFramework.framework,
            target: trackedForFramework.target ?? null,
            status: trackedForFramework.status,
            passed: trackedForFramework.totals_passed,
            failed: trackedForFramework.totals_failed,
            skipped: trackedForFramework.totals_skipped,
            total: Math.max(
              trackedForFramework.totals_total,
              trackedForFramework.totals_passed +
                trackedForFramework.totals_failed +
                trackedForFramework.totals_skipped,
            ),
            completed:
              trackedForFramework.totals_passed +
              trackedForFramework.totals_failed +
              trackedForFramework.totals_skipped,
            startedAt: trackedForFramework.started_at,
            finishedAt: trackedForFramework.finished_at ?? null,
            durationMs: trackedForFramework.duration_ms ?? null,
            errorCode: trackedForFramework.error_code ?? null,
            errorMessage: trackedForFramework.error_message ?? null,
          }
        : null;

    if (effectiveRunId !== null && detailQuery.isPending) {
      return (
        <div className={styles.stack}>
          {startError ? <ErrorBox message={startError} /> : null}
          <p role="status">Çalıştırma sonucu yükleniyor…</p>
        </div>
      );
    }

    if (effectiveRunId !== null && detailQuery.isError && !detail) {
      const notFound = errorCode(detailQuery.error) === 'TEST_RUN_NOT_FOUND';
      return (
        <div className={styles.stack}>
          {startError ? <ErrorBox message={startError} /> : null}
          <ErrorBox
            message={errorMessage(detailQuery.error)}
            actionLabel={TESTS_RETRY}
            onAction={() => {
              if (notFound) {
                setFilter('all');
                setSearchParams({ framework }, { replace: true });
              } else {
                void detailQuery.refetch();
              }
            }}
          />
          {renderHistorySelect(effectiveRunId)}
        </div>
      );
    }

    if (historyQuery.isError && historyList.length === 0) {
      return (
        <div className={styles.stack}>
          {startError ? <ErrorBox message={startError} /> : null}
          <ErrorBox
            message={errorMessage(historyQuery.error)}
            actionLabel={TESTS_RETRY}
            onAction={() => void historyQuery.refetch()}
          />
        </div>
      );
    }

    if (detailMatches && detail) {
      const run = trackedTerminalView && detail.run.id === trackedTerminalView.id ? trackedTerminalView : detail.run;
      return (
        <div className={styles.stack}>
          {startError ? (
            <ErrorBox
              message={startError}
              actionLabel={canRun ? TESTS_RETRY : undefined}
              onAction={canRun ? () => void runTests() : undefined}
            />
          ) : null}
          {renderRunView(run, detail.results)}
        </div>
      );
    }

    if (trackedTerminalView && effectiveRunId === trackedTerminalView.id) {
      return (
        <div className={styles.stack}>
          {startError ? <ErrorBox message={startError} /> : null}
          {renderRunView(trackedTerminalView, detail?.results ?? [])}
        </div>
      );
    }

    return (
      <div className={styles.stack}>
        {startError ? (
          <ErrorBox
            message={startError}
            actionLabel={canRun ? TESTS_RETRY : undefined}
            onAction={canRun ? () => void runTests() : undefined}
          />
        ) : null}
        <EmptyState
          actions={
            <>
              <Button
                variant="primary"
                onClick={() => void runTests()}
                disabled={!canRun}
                data-testid="tests-run-button"
              >
                {starting ? TESTS_STARTING : runAction}
              </Button>
              {renderGenerateButton()}
            </>
          }
        >
          <p className={styles.lead}>{TESTS_NOT_RUN_YET}</p>
          {renderGenerateNote()}
        </EmptyState>
        {renderHistorySelect(effectiveRunId)}
      </div>
    );
  }

  function renderKindFilter(): ReactNode {
    return (
      <div
        role="group"
        aria-label={TESTS_KIND_LABEL}
        className={styles.testKindRow}
        data-testid="tests-angular-kind"
      >
        <span className={styles.filterGroupLabel} aria-hidden="true">
          Tür:
        </span>
        <div className={styles.segmented}>
          <button
            type="button"
            className={cx(styles.segment, kind === 'unit' && styles.segmentActive)}
            aria-pressed={kind === 'unit'}
            onClick={() => handleKindChange('unit')}
            data-testid="tests-kind-unit"
          >
            {TESTS_KIND_UNIT}
          </button>
          <button
            type="button"
            className={cx(styles.segment, kind === 'e2e' && styles.segmentActive)}
            aria-pressed={kind === 'e2e'}
            onClick={() => handleKindChange('e2e')}
            data-testid="tests-kind-e2e"
          >
            {TESTS_KIND_E2E}
          </button>
        </div>
      </div>
    );
  }

  const activePanel = renderFrameworkPanel();

  return (
    <>
    <div className={styles.page}>
      <ScreenTitle>{TESTS_SCREEN_TITLE}</ScreenTitle>
      <p className={styles.activeIntro}>{TESTS_INTRO}</p>

      <Tabs
        selectedKey={tabFramework}
        onSelectionChange={handleTabChange}
        className={styles.stack}
      >
        <TabList aria-label={TESTS_TABS_LABEL} className={styles.tabList}>
          <Tab id="dotnet" className={styles.tab}>
            {TEST_FRAMEWORK_TABS.dotnet}
          </Tab>
          <Tab id="angular" className={styles.tab}>
            {TEST_FRAMEWORK_TABS.angular}
          </Tab>
        </TabList>
        {TEST_FRAMEWORKS.map((item) => (
          <TabPanel key={item} id={item} className={styles.tabPanel}>
            {item === tabFramework ? (
              <>
                {isAngularTab ? renderKindFilter() : null}
                {activePanel}
              </>
            ) : null}
          </TabPanel>
        ))}
      </Tabs>
    </div>
    {renderTestGenDialogs()}
    </>
  );
}


