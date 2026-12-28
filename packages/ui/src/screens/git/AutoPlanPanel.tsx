/**
 * E-40 — "Otomatik seçim" planı (#23; UX F7-6 / G10).
 *
 * Only rendered while `auto_select_enabled` is ON; when the setting is off the
 * plan is hidden (and forgotten from the reload hint) and no plan is generated
 * automatically. The plan itself is an ordered 5-step stepper (B-18):
 * 1) Dal oluştur 2) Commit 3) Push 4) PR 5) CI durumunu izle.
 * Every actionable step needs its own approval: [Düzenle] (`autoPlan.editStep`),
 * [Onayla] (`autoPlan.prepareStep` → payload dialog → `approvals.decide`),
 * [Reddet] (`prepareStep` + `approvals.decide reject`: step rejected, later
 * steps stopped). A failed step stops the following steps ([Yeniden dene] /
 * [Planı kapat]); [Tümünü reddet] hides the plan; `ci_watch` auto-starts after
 * the PR exists and polls `git.pr.refreshCi` (+ evt.autoPlan.updated /
 * evt.ci.updated invalidations). Reload recovery: `autoPlan.get` with the
 * sessionStorage plan id hint.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { AutoPlanStep } from '../../ipc/contract';
import { errorCode, gitErrorMessage, toAutoPlanPrepareView, type AutoPlanPrepareView } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { AUTO_PLAN_CI_POLL_MS, useAutoPlan } from '../../app/queries';
import {
  AUTO_PLAN_CLOSED_STATUS,
  AUTO_PLAN_CLOSE,
  AUTO_PLAN_COMPLETED_STATUS,
  AUTO_PLAN_DISCLAIMER,
  AUTO_PLAN_EDIT,
  AUTO_PLAN_GENERATE,
  AUTO_PLAN_GENERATING,
  AUTO_PLAN_HEADING,
  AUTO_PLAN_INTRO,
  AUTO_PLAN_LOADING,
  AUTO_PLAN_NO_CHANGES,
  AUTO_PLAN_REGENERATE,
  AUTO_PLAN_REJECT,
  AUTO_PLAN_REJECTED_STATUS,
  AUTO_PLAN_REJECT_ALL,
  AUTO_PLAN_REJECT_BODY,
  AUTO_PLAN_REJECT_TITLE,
  AUTO_PLAN_RETRY,
  AUTO_PLAN_APPROVE,
  AUTO_PLAN_STEP_REJECTED_STATUS,
  GIT_CANCEL,
  autoPlanApprovalTitle,
  autoPlanCanClose,
  autoPlanCanRejectAll,
  autoPlanFailedLine,
  autoPlanIsHidden,
  autoPlanStateLabel,
  autoPlanStepAccessibleLabel,
  autoPlanStepActionLabel,
  autoPlanStepBlockedByEarlier,
  autoPlanStepKindLabel,
  autoPlanStepNeedsApproval,
  autoPlanStepParamLines,
  autoPlanStepRejectedClosed,
  autoPlanStepStateLabel,
  autoPlanWatchPrId,
} from '../../domain/git';
import { clearAutoPlanId, recallAutoPlanId, rememberAutoPlanId } from '../../state/autoPlanHint';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';
import {
  cancelPreparedApproval,
  gitFailureMessageWithOutput,
  invalidateGitQueries,
} from './gitFlow';
import { AutoPlanApprovalDialog } from './AutoPlanApprovalDialog';
import { StepEditDialog } from './StepEditDialog';

export interface AutoPlanPanelProps {
  /** False while the workspace has a clean tree (`Hazırlanacak değişiklik yok.`). */
  hasChanges: boolean;
  autoSelectEnabled: boolean;
}

export function AutoPlanPanel({ hasChanges, autoSelectEnabled }: AutoPlanPanelProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [planId, setPlanId] = useState<string | null>(() => recallAutoPlanId());
  const [generating, setGenerating] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [rejectAllOpen, setRejectAllOpen] = useState(false);
  const [rejectingAll, setRejectingAll] = useState(false);
  const [busyStepId, setBusyStepId] = useState<string | null>(null);
  const [editStep, setEditStep] = useState<AutoPlanStep | null>(null);
  const [approval, setApproval] = useState<{ step: AutoPlanStep; view: AutoPlanPrepareView } | null>(null);
  const [approvalBusy, setApprovalBusy] = useState(false);
  const [approvalError, setApprovalError] = useState<string | null>(null);
  const [approvalFailed, setApprovalFailed] = useState(false);

  const planQuery = useAutoPlan(autoSelectEnabled ? planId : null, autoSelectEnabled);
  const plan = autoSelectEnabled ? (planQuery.data ?? null) : null;

  // Mode off: no plan is shown (and no plan is generated); forget the hint.
  useEffect(() => {
    if (autoSelectEnabled) return;
    clearAutoPlanId();
    setPlanId(null);
  }, [autoSelectEnabled]);

  // Rejected / closed plans stay hidden; show the terminal status line instead.
  useEffect(() => {
    if (!plan) return;
    if (autoPlanIsHidden(plan)) {
      clearAutoPlanId();
      setPlanId(null);
      setStatusMessage(plan.state === 'rejected' ? AUTO_PLAN_REJECTED_STATUS : AUTO_PLAN_CLOSED_STATUS);
    }
  }, [plan]);

  // Plan vanished on the backend: drop the hint and fall back to "Planı hazırla".
  useEffect(() => {
    if (!planQuery.isError || planId === null) return;
    if (errorCode(planQuery.error) === 'AUTO_PLAN_NOT_FOUND') {
      clearAutoPlanId();
      setPlanId(null);
    }
  }, [planId, planQuery.error, planQuery.isError]);

  const watchPrId = useMemo(() => (plan && !autoPlanIsHidden(plan) ? autoPlanWatchPrId(plan) : null), [plan]);

  // E-40 ci_watch: once the PR exists the watch step auto-starts; refresh the
  // CI once immediately and then every 15 s while the step is still running.
  useEffect(() => {
    if (!planId || !watchPrId) return;
    let cancelled = false;
    const refresh = async (): Promise<void> => {
      try {
        await client.request('git.pr.refreshCi', { pr_id: watchPrId });
      } catch {
        /* the CI error state is shown on E-39; the plan keeps watching */
      }
      if (!cancelled) {
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: ['auto-plan', planId] }),
          queryClient.invalidateQueries({ queryKey: ['git-prs'] }),
        ]);
      }
    };
    void refresh();
    const timer = setInterval(() => void refresh(), AUTO_PLAN_CI_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [client, planId, queryClient, watchPrId]);

  const runGenerate = useCallback(async () => {
    if (generating) return;
    setGenerating(true);
    setError(null);
    setStatusMessage(null);
    try {
      const created = await client.request('autoPlan.generate', {});
      queryClient.setQueryData(['auto-plan', created.id], created);
      rememberAutoPlanId(created.id);
      setPlanId(created.id);
      await invalidateGitQueries(queryClient);
    } catch (caught) {
      setError(gitErrorMessage(caught));
    } finally {
      setGenerating(false);
    }
  }, [client, generating, queryClient]);

  async function handleApproveStep(step: AutoPlanStep): Promise<void> {
    if (busyStepId) return;
    setBusyStepId(step.id);
    setError(null);
    setApprovalError(null);
    setApprovalFailed(false);
    try {
      const prepared = await client.request('autoPlan.prepareStep', { step_id: step.id });
      const view = toAutoPlanPrepareView(prepared);
      if (!view || !view.payload) {
        setError('Onay içeriği hazırlanamadı. Yeniden deneyin.');
        return;
      }
      setApproval({ step, view });
    } catch (caught) {
      setError(gitErrorMessage(caught));
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    } finally {
      setBusyStepId(null);
    }
  }

  async function handleRejectStep(step: AutoPlanStep): Promise<void> {
    if (busyStepId) return;
    setBusyStepId(step.id);
    setError(null);
    try {
      const prepared = await client.request('autoPlan.prepareStep', { step_id: step.id });
      await client.request('approvals.decide', {
        approval_id: prepared.approval_id,
        decision: 'reject',
        client_request_id: `auto-step-reject-${prepared.approval_id}`,
      });
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
      await invalidateGitQueries(queryClient);
    } catch (caught) {
      setError(gitErrorMessage(caught));
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    } finally {
      setBusyStepId(null);
    }
  }

  async function handleRetryStep(step: AutoPlanStep): Promise<void> {
    if (busyStepId || !plan) return;
    setBusyStepId(step.id);
    setError(null);
    try {
      // BE returns the updated step DTO; invalidating refetches the whole plan.
      await client.request('autoPlan.retryStep', { step_id: step.id });
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    } catch (caught) {
      setError(gitErrorMessage(caught));
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    } finally {
      setBusyStepId(null);
    }
  }

  async function handleApprovalConfirm(): Promise<void> {
    if (!approval || approvalBusy) return;
    setApprovalBusy(true);
    setApprovalError(null);
    try {
      await client.request('approvals.decide', {
        approval_id: approval.view.approvalId,
        decision: 'approve',
        client_request_id: `auto-step-${approval.view.approvalId}`,
      });
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
      await invalidateGitQueries(queryClient);
      setApproval(null);
    } catch (caught) {
      const code = errorCode(caught);
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
      await invalidateGitQueries(queryClient);
      setApprovalError(
        await gitFailureMessageWithOutput(client, approval.view.approvalId, caught),
      );
      if (
        code === 'APPROVAL_CONTEXT_CHANGED' ||
        code === 'AUTO_PLAN_INVALID_STATE' ||
        code === 'APPROVAL_ALREADY_DECIDED' ||
        code === 'APPROVAL_NOT_FOUND' ||
        code === 'GIT_COMMIT_FAILED' ||
        code === 'GIT_PUSH_FAILED' ||
        code === 'GIT_NOTHING_TO_COMMIT' ||
        code === 'GITHUB_PROTECTED_BRANCH' ||
        code === 'GITHUB_PR_EXISTS' ||
        code === 'NOT_A_GIT_REPO'
      ) {
        setApprovalFailed(true);
      }
    } finally {
      setApprovalBusy(false);
    }
  }

  async function handleApprovalCancel(): Promise<void> {
    if (!approval || approvalBusy) return;
    await cancelPreparedApproval(client, approval.view.approvalId);
    await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    setApproval(null);
    setApprovalError(null);
    setApprovalFailed(false);
  }

  async function handleRejectAll(): Promise<void> {
    if (!plan || rejectingAll) return;
    setRejectingAll(true);
    setError(null);
    try {
      await client.request('autoPlan.rejectAll', { plan_id: plan.id });
      clearAutoPlanId();
      setRejectAllOpen(false);
      setPlanId(null);
      setStatusMessage(AUTO_PLAN_REJECTED_STATUS);
      await invalidateGitQueries(queryClient);
    } catch (caught) {
      setRejectAllOpen(false);
      setError(gitErrorMessage(caught));
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    } finally {
      setRejectingAll(false);
    }
  }

  async function handleClosePlan(): Promise<void> {
    if (!plan) return;
    setError(null);
    try {
      await client.request('autoPlan.close', { plan_id: plan.id });
      clearAutoPlanId();
      setPlanId(null);
      setStatusMessage(AUTO_PLAN_CLOSED_STATUS);
      await invalidateGitQueries(queryClient);
    } catch (caught) {
      setError(gitErrorMessage(caught));
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    }
  }

  function handleEdited(updated: AutoPlanStep): void {
    // `autoPlan.editStep` returns the updated step; the plan is refetched next.
    void updated;
    void queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    setEditStep(null);
  }

  if (!autoSelectEnabled) return null;

  const visiblePlan = plan && !autoPlanIsHidden(plan) ? plan : null;
  const canRejectAll = visiblePlan !== null && autoPlanCanRejectAll(visiblePlan);
  const canRegenerate =
    visiblePlan !== null && (visiblePlan.state === 'completed' || visiblePlan.state === 'closed');
  const loadingRestored = visiblePlan === null && planId !== null && planQuery.isPending;

  return (
    <section className={styles.card} aria-labelledby="auto-plan-heading" data-testid="auto-plan-panel">
      <div className={styles.gitSectionHead}>
        <h2 id="auto-plan-heading" className={styles.cardTitle}>
          {AUTO_PLAN_HEADING}
        </h2>
        {visiblePlan ? (
          <span className={styles.gitChip} data-testid="auto-plan-state">
            {autoPlanStateLabel(visiblePlan.state)}
          </span>
        ) : null}
      </div>

      {statusMessage ? (
        <p role="status" className={styles.noticeStatus} data-testid="auto-plan-status">
          {statusMessage}
        </p>
      ) : null}
      {error ? <ErrorBox message={error} /> : null}

      {visiblePlan ? (
        <>
          <p className={styles.gitDisclaimer} data-testid="auto-plan-disclaimer">
            {AUTO_PLAN_DISCLAIMER}
          </p>
          <p className={styles.small}>{AUTO_PLAN_INTRO}</p>

          <ol className={styles.gitSteps} aria-label="Plan adımları">
            {visiblePlan.steps.map((step) => {
              const lines = autoPlanStepParamLines(step);
              // BE prepares steps strictly in order; later steps stay visible but
              // only get action buttons once every earlier non-skipped step succeeded.
              const needsApproval =
                autoPlanStepNeedsApproval(step) && !autoPlanStepBlockedByEarlier(visiblePlan, step);
              const stepBusy = busyStepId === step.id;
              return (
                <li key={step.id} className={styles.gitStep} data-testid={`plan-step-${step.ord}`}>
                  <span className="sr-only" data-testid={`plan-step-a11y-${step.ord}`}>
                    {autoPlanStepAccessibleLabel(step, visiblePlan.steps.length)}
                  </span>
                  <div className={styles.gitStepHead}>
                    <span className={styles.gitStepTitle}>
                      {step.ord}. {autoPlanStepKindLabel(step.kind)}
                    </span>
                    <span className={styles.gitChip} data-testid={`plan-step-state-${step.ord}`}>
                      {autoPlanStepStateLabel(step)}
                    </span>
                    {step.params_edited ? <span className={styles.gitTag}>düzenlendi</span> : null}
                  </div>

                  {lines.length > 0 ? (
                    <dl className={styles.gitParamList}>
                      {lines.map((line) => (
                        <div key={line.label} className={styles.gitParamRow}>
                          <dt>{line.label}</dt>
                          <dd>{line.value}</dd>
                        </div>
                      ))}
                    </dl>
                  ) : null}

                  {step.result_summary ? (
                    <p className={styles.small} data-testid={`plan-step-result-${step.ord}`}>
                      {step.result_summary}
                    </p>
                  ) : null}
                  {step.error_message ? (
                    <p className={styles.gitErrorText} data-testid={`plan-step-error-${step.ord}`}>
                      {step.error_message}
                    </p>
                  ) : null}
                  {step.state === 'failed' ? (
                    <p className={styles.small} data-testid={`plan-step-stopped-${step.ord}`}>
                      {autoPlanFailedLine(step)}
                    </p>
                  ) : null}

                  {needsApproval || step.state === 'failed' ? (
                    <div className={styles.gitStepActions}>
                      {needsApproval ? (
                        <>
                          <Button
                            small
                            variant="secondary"
                            aria-label={autoPlanStepActionLabel(step, 'düzenle')}
                            onClick={() => setEditStep(step)}
                            disabled={stepBusy}
                          >
                            {AUTO_PLAN_EDIT}
                          </Button>
                          <Button
                            small
                            variant="primary"
                            aria-label={autoPlanStepActionLabel(step, 'onayla')}
                            onClick={() => void handleApproveStep(step)}
                            disabled={stepBusy}
                          >
                            {AUTO_PLAN_APPROVE}
                          </Button>
                          <Button
                            small
                            variant="secondary"
                            aria-label={autoPlanStepActionLabel(step, 'reddet')}
                            onClick={() => void handleRejectStep(step)}
                            disabled={stepBusy}
                          >
                            {AUTO_PLAN_REJECT}
                          </Button>
                        </>
                      ) : null}
                      {step.state === 'failed' ? (
                        <Button
                          small
                          variant="secondary"
                          aria-label={autoPlanStepActionLabel(step, 'yeniden dene')}
                          onClick={() => void handleRetryStep(step)}
                          disabled={stepBusy}
                        >
                          {AUTO_PLAN_RETRY}
                        </Button>
                      ) : null}
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ol>

          {visiblePlan.state === 'completed' ? (
            <p role="status" className={styles.noticeStatus} data-testid="auto-plan-completed">
              {AUTO_PLAN_COMPLETED_STATUS}
            </p>
          ) : null}
          {autoPlanStepRejectedClosed(visiblePlan) ? (
            <p role="status" className={styles.noticeStatus} data-testid="auto-plan-step-rejected">
              {AUTO_PLAN_STEP_REJECTED_STATUS}
            </p>
          ) : null}

          <div className={styles.consentActions}>
            {canRejectAll ? (
              <Button variant="secondary" onClick={() => setRejectAllOpen(true)}>
                {AUTO_PLAN_REJECT_ALL}
              </Button>
            ) : null}
            {autoPlanCanClose(visiblePlan) ? (
              <Button variant="secondary" onClick={() => void handleClosePlan()}>
                {AUTO_PLAN_CLOSE}
              </Button>
            ) : null}
            {canRegenerate ? (
              <Button variant="primary" onClick={() => void runGenerate()} disabled={generating}>
                {generating ? AUTO_PLAN_GENERATING : AUTO_PLAN_REGENERATE}
              </Button>
            ) : null}
          </div>
        </>
      ) : loadingRestored ? (
        <p role="status">{AUTO_PLAN_LOADING}</p>
      ) : (
        <div className={styles.stackSm}>
          {!hasChanges ? <p className={styles.small}>{AUTO_PLAN_NO_CHANGES}</p> : null}
          <div className={styles.consentActions}>
            <Button
              variant="primary"
              onClick={() => void runGenerate()}
              disabled={generating || (!hasChanges && statusMessage === null)}
            >
              {generating ? AUTO_PLAN_GENERATING : statusMessage ? AUTO_PLAN_REGENERATE : AUTO_PLAN_GENERATE}
            </Button>
          </div>
        </div>
      )}

      {editStep ? (
        <StepEditDialog step={editStep} onClose={() => setEditStep(null)} onSaved={handleEdited} />
      ) : null}

      {approval ? (
        <AutoPlanApprovalDialog
          title={autoPlanApprovalTitle(approval.step.kind)}
          eyebrow={`Adım ${approval.step.ord}: ${autoPlanStepKindLabel(approval.step.kind)} — onay`}
          payload={approval.view.payload}
          busy={approvalBusy}
          error={approvalError}
          failed={approvalFailed}
          onApprove={() => void handleApprovalConfirm()}
          onCancel={() => void handleApprovalCancel()}
        />
      ) : null}

      {rejectAllOpen && visiblePlan ? (
        <ModalDialog
          title={AUTO_PLAN_REJECT_TITLE}
          eyebrow="Otomatik seçim planı"
          onClose={() => {
            if (!rejectingAll) setRejectAllOpen(false);
          }}
          dismissable={!rejectingAll}
          footer={
            <>
              <Button variant="secondary" onClick={() => setRejectAllOpen(false)} disabled={rejectingAll}>
                {GIT_CANCEL}
              </Button>
              <Button variant="danger" onClick={() => void handleRejectAll()} disabled={rejectingAll}>
                {AUTO_PLAN_REJECT_ALL}
              </Button>
            </>
          }
        >
          <p>{AUTO_PLAN_REJECT_BODY}</p>
        </ModalDialog>
      ) : null}
    </section>
  );
}
