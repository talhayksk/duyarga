/**
 * E-33 — Başarısız test ayrıntısı (UX F6d / E-33, backlog #13/#15/#17).
 *
 * Deep-linkable view (`/tests/runs/:runId?test=<test_key>`). Shows the test
 * name, status (geçti / kaldı / atlandı) and duration; for failed tests the
 * failure message, location (file:line), collapsible stack trace, Angular
 * remaining steps (numbered list), output excerpt and the failure-moment
 * screenshot (#17: image loaded via `tests.screenshot` as a data URL inside a
 * titled figure with loading/error states; the saved path line stays). AI
 * explanation/fix (#16) stays .NET-only: other frameworks show the honest
 * "yalnız .NET testleri" note; without a key the "AI anahtarı bağla" invite
 * links to Settings → AI.
 */
import { useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { errorCode, errorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useTestRunDetail } from '../../app/queries';
import { formatDateTime } from '../../domain/format';
import {
  TEST_DETAIL_AI_INVITE,
  TEST_DETAIL_BACK,
  TEST_DETAIL_DURATION_LABEL,
  TEST_DETAIL_LOCATION_LABEL,
  TEST_DETAIL_LOADING,
  TEST_DETAIL_MESSAGE_LABEL,
  TEST_DETAIL_NO_STACK,
  TEST_DETAIL_NOT_FOUND,
  TEST_DETAIL_OUTPUT_LABEL,
  TEST_DETAIL_PASSED_NOTE,
  TEST_DETAIL_RUN_NOT_FOUND,
  TEST_DETAIL_SCREENSHOT_LABEL,
  TEST_DETAIL_SCREENSHOT_NOTE,
  TEST_DETAIL_SKIPPED_NOTE,
  TEST_DETAIL_STACK_HIDE,
  TEST_DETAIL_STACK_LABEL,
  TEST_DETAIL_STACK_SHOW,
  TEST_DETAIL_STEPS_LABEL,
  TEST_DETAIL_TITLE,
  TEST_FRAMEWORK_LONG,
  formatTestDuration,
  formatTestLocation,
  testDetailMessageText,
  testDetailTitle,
  testOutcomeLabel,
  testScreenshotSavedLine,
} from '../../domain/tests';
import {
  TEST_FIX_ANGULAR_NOTE,
  TEST_FIX_BUTTON,
  TEST_FIX_CLOSE,
  TEST_FIX_ERROR_TITLE,
  TEST_FIX_EYEBROW,
  TEST_FIX_PREPARING,
  TEST_FIX_RETRY,
  TEST_FIX_TITLE,
  TEST_FIX_WAITING,
  TEST_WRITE_GENERATED_TAG,
} from '../../domain/testAi';
import type { ShellData } from '../../ipc/adapters';
import {
  approveTestFix,
  approveTestFixContext,
  closeTestFix,
  closeTestFixError,
  denyTestFixContext,
  rejectTestFix,
  requestNewTestFixProposal,
  revertTestFix,
  startTestFix,
  useTestFixStore,
} from '../../state/testFixStore';
import { AiKeyLink } from '../../components/AiKeyLink';
import { Button } from '../../components/Button';
import { cx } from '../../components/cx';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { ScreenTitle } from '../../components/ScreenTitle';
import { AiContextDialog } from '../security/AiContextDialog';
import { TestFixDialog } from './TestFixDialog';
import { TestFixOutcomeDialog } from './TestFixOutcomeDialog';
import { TestScreenshotFigure } from './TestScreenshotFigure';
import { useTestAiFlow } from './useTestAiFlow';
import styles from '../screens.module.css';

export function TestDetailScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { runId: runIdParam } = useParams();
  const [searchParams] = useSearchParams();
  const runId = runIdParam ?? '';
  const testKey = searchParams.get('test');
  const detailQuery = useTestRunDetail(runId === '' ? null : runId);
  const [stackOpen, setStackOpen] = useState(false);

  useTestAiFlow();
  const fixStep = useTestFixStore((s) => s.step);
  const fixAiCall = useTestFixStore((s) => s.aiCall);
  const fixContextPhase = useTestFixStore((s) => s.contextPhase);
  const fixContextError = useTestFixStore((s) => s.contextError);
  const fixContextBusy = useTestFixStore((s) => s.contextBusy);
  const fixProposal = useTestFixStore((s) => s.fix);
  const fixContextChanged = useTestFixStore((s) => s.contextChangedMessage);
  const fixDiffError = useTestFixStore((s) => s.diffError);
  const fixApplying = useTestFixStore((s) => s.applying);
  const fixRerunOutcome = useTestFixStore((s) => s.rerunOutcome);
  const fixRerunResult = useTestFixStore((s) => s.rerunResult);
  const fixRerunRun = useTestFixStore((s) => s.rerunRun);
  const fixReverting = useTestFixStore((s) => s.reverting);
  const fixReverted = useTestFixStore((s) => s.reverted);
  const fixResultError = useTestFixStore((s) => s.resultError);
  const fixError = useTestFixStore((s) => s.error);
  const fixTestName = useTestFixStore((s) => s.testName);
  const fixTestResultId = useTestFixStore((s) => s.testResultId);
  const fixTestKey = useTestFixStore((s) => s.testKey);
  const fixRunId = useTestFixStore((s) => s.runId);

  const detail = detailQuery.data ?? null;
  const backRoute = detail
    ? `/tests?framework=${detail.run.framework}&run=${encodeURIComponent(runId)}`
    : '/tests';
  const goBack = () => navigate(backRoute);

  if (detailQuery.isPending) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{TEST_DETAIL_TITLE}</ScreenTitle>
        <p role="status">{TEST_DETAIL_LOADING}</p>
        <div className={styles.consentActions}>
          <Button variant="secondary" onClick={() => navigate('/tests')}>
            {TEST_DETAIL_BACK}
          </Button>
        </div>
      </div>
    );
  }

  if (detailQuery.isError || !detail) {
    const notFound = errorCode(detailQuery.error) === 'TEST_RUN_NOT_FOUND';
    return (
      <div className={styles.page}>
        <ScreenTitle>{TEST_DETAIL_TITLE}</ScreenTitle>
        <ErrorBox
          message={notFound ? TEST_DETAIL_RUN_NOT_FOUND : errorMessage(detailQuery.error)}
          actionLabel={notFound ? TEST_DETAIL_BACK : 'Yeniden dene'}
          onAction={() => {
            if (notFound) navigate('/tests');
            else void detailQuery.refetch();
          }}
        />
      </div>
    );
  }

  const run = detail.run;
  const selected =
    testKey !== null
      ? (detail.results.find((result) => result.testKey === testKey) ?? null)
      : (detail.results.find((result) => result.outcome === 'failed') ?? detail.results[0] ?? null);

  if (!selected) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{TEST_DETAIL_TITLE}</ScreenTitle>
        <p className={styles.muted}>
          {TEST_FRAMEWORK_LONG[run.framework]} • {formatDateTime(run.startedAt)}
        </p>
        <ErrorBox
          message={TEST_DETAIL_NOT_FOUND}
          actionLabel={TEST_DETAIL_BACK}
          onAction={goBack}
        />
      </div>
    );
  }

  const location =
    selected.outcome === 'failed'
      ? formatTestLocation(selected.locationFile, selected.locationLine)
      : null;
  const statusClass =
    selected.outcome === 'failed'
      ? styles.testStatusFailed
      : selected.outcome === 'skipped'
        ? styles.testStatusSkipped
        : styles.testStatusPassed;

  const fixPreparing = fixStep === 'preparing_ai' || fixStep === 'preparing_fix';
  const outcomeDialogTestName = fixTestName ?? selected.name;

  const fixTarget = selected;
  function startFix() {
    if (fixStep === 'preparing_ai') return;
    void startTestFix(client, queryClient, {
      testResultId: fixTarget.id,
      testKey: fixTarget.testKey,
      testName: fixTarget.name,
      runId: run.id,
    });
  }

  function renderFixDialogs(): ReactNode {
    if (fixStep === 'context' && fixAiCall) {
      return (
        <AiContextDialog
          call={fixAiCall}
          phase={fixContextPhase}
          busy={fixContextBusy}
          error={fixContextError}
          waitingLabel={TEST_FIX_WAITING}
          onApprove={() => void approveTestFixContext(client, queryClient)}
          onDeny={() => void denyTestFixContext(client, queryClient)}
          onCloseError={closeTestFixError}
        />
      );
    }
    if (fixStep === 'preparing_fix') {
      return (
        <ModalDialog
          title={TEST_FIX_TITLE}
          eyebrow={TEST_FIX_EYEBROW}
          onClose={closeTestFix}
          footer={
            <Button variant="secondary" onClick={closeTestFix}>
              {TEST_FIX_CLOSE}
            </Button>
          }
        >
          <p role="status">{TEST_FIX_WAITING}</p>
        </ModalDialog>
      );
    }
    if (fixStep === 'approval' && fixProposal) {
      return (
        <TestFixDialog
          fix={fixProposal}
          testName={outcomeDialogTestName}
          contextChangedMessage={fixContextChanged}
          busy={fixApplying}
          error={fixDiffError}
          onApprove={(confirmations) => void approveTestFix(client, queryClient, confirmations)}
          onReject={() => void rejectTestFix(client, queryClient)}
          onRequestNew={() => void requestNewTestFixProposal(client, queryClient)}
        />
      );
    }
    if (fixStep === 'applying' || fixStep === 'rerun' || fixStep === 'result') {
      return (
        <TestFixOutcomeDialog
          step={fixStep}
          fix={fixProposal}
          testName={outcomeDialogTestName}
          outcome={fixRerunOutcome}
          rerunResult={fixRerunResult}
          rerunRun={fixRerunRun}
          reverting={fixReverting}
          reverted={fixReverted}
          resultError={fixResultError}
          onRevert={() => void revertTestFix(client, queryClient)}
          onBackToTests={() => {
            closeTestFix();
            navigate(backRoute);
          }}
          onOpenReport={() => {
            closeTestFix();
            navigate('/reports');
          }}
          onNewProposal={() => void requestNewTestFixProposal(client, queryClient)}
        />
      );
    }
    if (fixStep === 'error') {
      return (
        <ModalDialog
          title={TEST_FIX_ERROR_TITLE}
          eyebrow={TEST_FIX_EYEBROW}
          onClose={closeTestFixError}
          footer={
            <>
              <Button variant="secondary" onClick={closeTestFixError}>
                {TEST_FIX_CLOSE}
              </Button>
              {fixTestResultId && fixTestKey && fixTestName && fixRunId ? (
                <Button
                  variant="primary"
                  onClick={() =>
                    void startTestFix(client, queryClient, {
                      testResultId: fixTestResultId,
                      testKey: fixTestKey,
                      testName: fixTestName,
                      runId: fixRunId,
                    })
                  }
                >
                  {TEST_FIX_RETRY}
                </Button>
              ) : null}
            </>
          }
        >
          <ErrorBox message={fixError ?? errorMessage({ code: 'FIX_BAD_RESPONSE' })} />
        </ModalDialog>
      );
    }
    return null;
  }

  const failureMessageText = testDetailMessageText(selected.failureMessage);

  return (
    <>
    <div className={styles.page}>
      <ScreenTitle>{testDetailTitle(selected.outcome)}</ScreenTitle>
      <p className={styles.muted}>
        {TEST_FRAMEWORK_LONG[run.framework]} • {formatDateTime(run.startedAt)}
      </p>

      <div className={styles.consentActions}>
        <Button variant="secondary" onClick={goBack} data-testid="test-detail-back">
          {TEST_DETAIL_BACK}
        </Button>
      </div>

      <section className={styles.card} aria-labelledby="test-detail-name">
        <h2 id="test-detail-name" className={styles.cardTitle}>
          {selected.name}
        </h2>
        <p className={styles.findingMeta}>
          <span className={cx(styles.testStatus, statusClass)} data-testid="test-detail-status">
            {testOutcomeLabel(selected.outcome)}
          </span>
          {selected.isGenerated ? (
            <span className={styles.testGeneratedTag} data-testid="test-generated-tag">
              {TEST_WRITE_GENERATED_TAG}
            </span>
          ) : null}
          <span>
            {TEST_DETAIL_DURATION_LABEL}: {formatTestDuration(selected.durationMs)}
          </span>
        </p>
        <p className={styles.small}>
          <code className={styles.inlineCode}>{selected.testKey}</code>
        </p>

        {selected.outcome === 'passed' ? (
          <p role="status" className={styles.noticeStatus}>
            {TEST_DETAIL_PASSED_NOTE}
          </p>
        ) : null}

        {selected.outcome === 'skipped' ? (
          <>
            <p role="status" className={styles.noticeStatus}>
              {TEST_DETAIL_SKIPPED_NOTE}
            </p>
            {selected.skipReason ? (
              <p className={styles.small}>“{selected.skipReason}”</p>
            ) : null}
          </>
        ) : null}

        {selected.outcome === 'failed' ? (
          <>
            <div className={styles.testDetailBlock}>
              <h3 className={styles.subTitle}>{TEST_DETAIL_MESSAGE_LABEL}</h3>
              {failureMessageText !== null ? (
                <pre className={styles.testFailureMessage} data-testid="test-failure-message">
                  {failureMessageText}
                </pre>
              ) : (
                <p className={styles.small} data-testid="test-failure-message-empty">
                  Mesaj yok
                </p>
              )}
            </div>

            <div className={styles.testDetailBlock}>
              <h3 className={styles.subTitle}>{TEST_DETAIL_LOCATION_LABEL}</h3>
              {location ? (
                <p>
                  <code className={styles.inlineCode} data-testid="test-location">
                    {location}
                  </code>
                </p>
              ) : (
                <p className={styles.small}>—</p>
              )}
            </div>

            {selected.remainingSteps.length > 0 ? (
              <div className={styles.testDetailBlock}>
                <h3 className={styles.subTitle}>{TEST_DETAIL_STEPS_LABEL}</h3>
                <ol className={styles.testSteps} data-testid="test-remaining-steps">
                  {selected.remainingSteps.map((step, index) => (
                    <li key={`${step}-${index}`}>{step}</li>
                  ))}
                </ol>
              </div>
            ) : null}

            {selected.outputExcerpt ? (
              <div className={styles.testDetailBlock}>
                <h3 className={styles.subTitle}>{TEST_DETAIL_OUTPUT_LABEL}</h3>
                <pre className={styles.testOutput} data-testid="test-output">
                  {selected.outputExcerpt}
                </pre>
              </div>
            ) : null}

            {selected.screenshotPath ? (
              <div className={styles.testDetailBlock}>
                <h3 className={styles.subTitle}>{TEST_DETAIL_SCREENSHOT_LABEL}</h3>
                <TestScreenshotFigure resultId={selected.id} testName={selected.name} />
                <p data-testid="test-screenshot-note">
                  {testScreenshotSavedLine(selected.screenshotPath)}
                </p>
                <p className={styles.small}>
                  <code className={styles.inlineCode} data-testid="test-screenshot-path">
                    {selected.screenshotPath}
                  </code>
                </p>
                <p className={styles.small}>{TEST_DETAIL_SCREENSHOT_NOTE}</p>
              </div>
            ) : null}

            <div className={styles.testDetailBlock}>
              <h3 className={styles.subTitle}>{TEST_DETAIL_STACK_LABEL}</h3>
              {selected.stackTrace ? (
                <>
                  <div>
                    <Button
                      variant="secondary"
                      small
                      aria-expanded={stackOpen}
                      aria-controls="test-stack-panel"
                      onClick={() => setStackOpen((open) => !open)}
                      data-testid="test-stack-toggle"
                    >
                      {stackOpen ? TEST_DETAIL_STACK_HIDE : TEST_DETAIL_STACK_SHOW}
                    </Button>
                  </div>
                  {stackOpen ? (
                    <section
                      id="test-stack-panel"
                      className={styles.activeEvidencePanel}
                      aria-label={TEST_DETAIL_STACK_LABEL}
                    >
                      <pre className={styles.testStackTrace} data-testid="test-stack-trace">
                        {selected.stackTrace}
                      </pre>
                    </section>
                  ) : null}
                </>
              ) : (
                <p className={styles.small}>{TEST_DETAIL_NO_STACK}</p>
              )}
            </div>
          </>
        ) : null}

        {selected.outcome === 'failed' ? (
          <section className={styles.testAiPanel} aria-labelledby="test-ai-title">
            <h3 id="test-ai-title" className={styles.subTitle}>
              AI ile açıklama ve düzeltme
            </h3>
            {run.framework !== 'dotnet' ? (
              <p className={styles.small} data-testid="test-fix-angular-note">
                {TEST_FIX_ANGULAR_NOTE}
              </p>
            ) : shell.ai.connected ? (
              <>
                <div>
                  <Button
                    variant="primary"
                    onClick={startFix}
                    disabled={fixPreparing}
                    data-testid="test-fix-button"
                  >
                    {fixPreparing ? TEST_FIX_PREPARING : TEST_FIX_BUTTON}
                  </Button>
                </div>
                <p className={styles.small}>
                  AI hatanın kök nedenini açıklar ve diff biçiminde düzeltme önerir; dosyalar
                  onayınız olmadan değişmez.
                </p>
              </>
            ) : (
              <>
                <Button
                  variant="secondary"
                  disabled
                  title={TEST_DETAIL_AI_INVITE}
                  data-testid="test-fix-button"
                >
                  {TEST_FIX_BUTTON}
                </Button>
                <p className={styles.small}>{TEST_DETAIL_AI_INVITE}</p>
                <div>
                  <AiKeyLink />
                </div>
              </>
            )}
          </section>
        ) : null}
      </section>

      <div className={styles.consentActions}>
        <Button variant="link" small onClick={goBack}>
          {TEST_DETAIL_BACK}
        </Button>
      </div>
    </div>
    {renderFixDialogs()}
    </>
  );
}
