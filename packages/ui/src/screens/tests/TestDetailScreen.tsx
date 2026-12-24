/**
 * E-33 — Başarısız test ayrıntısı (UX F6d / E-33, backlog #13/#15, AI'sız).
 *
 * Deep-linkable view (`/tests/runs/:runId?test=<test_key>`). Shows the test
 * name, status (geçti / kaldı / atlandı) and duration; for failed tests the
 * failure message, location (file:line), collapsible stack trace, Angular
 * remaining steps, output excerpt and the saved screenshot path (text only —
 * no asset protocol / image embedding in this round). No AI action button:
 * without a key the "AI anahtarı bağla" invite links to Settings → AI; whether
 * or not a key is connected, explanation/fix is not implemented yet (#16) and
 * the honest "AI ile açıklama ve düzeltme yakında" note is shown.
 */
import { useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { errorCode, errorMessage } from '../../ipc/adapters';
import { useTestRunDetail } from '../../app/queries';
import { formatDateTime } from '../../domain/format';
import {
  TEST_DETAIL_AI_INVITE,
  TEST_DETAIL_AI_SOON,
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
  testOutcomeLabel,
  testScreenshotSavedLine,
} from '../../domain/tests';
import type { ShellData } from '../../ipc/adapters';
import { AiKeyLink } from '../../components/AiKeyLink';
import { Button } from '../../components/Button';
import { cx } from '../../components/cx';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

export function TestDetailScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const { runId: runIdParam } = useParams();
  const [searchParams] = useSearchParams();
  const runId = runIdParam ?? '';
  const testKey = searchParams.get('test');
  const detailQuery = useTestRunDetail(runId === '' ? null : runId);
  const [stackOpen, setStackOpen] = useState(false);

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

  return (
    <div className={styles.page}>
      <ScreenTitle>{TEST_DETAIL_TITLE}</ScreenTitle>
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
              <pre className={styles.testFailureMessage} data-testid="test-failure-message">
                {selected.failureMessage ?? '—'}
              </pre>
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

        <section className={styles.testAiPanel} aria-labelledby="test-ai-title">
          <h3 id="test-ai-title" className={styles.subTitle}>
            AI ile açıklama ve düzeltme
          </h3>
          {shell.ai.connected ? null : (
            <>
              <p className={styles.small}>{TEST_DETAIL_AI_INVITE}</p>
              <div>
                <AiKeyLink />
              </div>
            </>
          )}
          <p className={styles.small} data-testid="test-ai-soon">
            {TEST_DETAIL_AI_SOON}
          </p>
        </section>
      </section>

      <div className={styles.consentActions}>
        <Button variant="link" small onClick={goBack}>
          {TEST_DETAIL_BACK}
        </Button>
      </div>
    </div>
  );
}
