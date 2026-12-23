/**
 * E-23 — Yetkili aktif test: çalıştırma onayı (her çalıştırmada; UX F4).
 *
 * Shows the authorized targets, the closed control-class list (four
 * non-destructive classes with short descriptions; conditional protected
 * paths / reflection probes), request budget (default 200, 1–1000), rate limit
 * (default 5, 1–20) and the two fixed "what will not happen" lines.
 *
 * [Onayla ve başlat] -> `run.prepare` -> `approvals.decide(approve)` -> E-24.
 * [Vazgeç] cancels a prepared pending approval (`approvals.cancel`) and sends
 * no request. Double clicks are guarded; no request is sent without approval.
 */
import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import type {
  ActiveCheckClass,
  ActiveReflectionProbe,
  ActiveRunPrepareParams,
} from '../../ipc/contract';
import type { ShellData } from '../../ipc/adapters';
import {
  activePrepareErrorMessage,
  errorCode,
  errorField,
  errorMessage,
  readActiveRunId,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useActiveAuthorization } from '../../app/queries';
import {
  ACTIVE_CHECK_CLASSES,
  ACTIVE_DEFAULT_BUDGET,
  ACTIVE_DEFAULT_CLASSES,
  ACTIVE_DEFAULT_RATE,
  ACTIVE_PREPARE_BUDGET_ERROR,
  ACTIVE_PREPARE_BUDGET_HINT,
  ACTIVE_PREPARE_BUDGET_LABEL,
  ACTIVE_PREPARE_CANCEL,
  ACTIVE_PREPARE_CANCELLING,
  ACTIVE_PREPARE_CLASSES_ERROR,
  ACTIVE_PREPARE_CLASSES_HINT,
  ACTIVE_PREPARE_CLASSES_TITLE,
  ACTIVE_PREPARE_CONTEXT_CHANGED,
  ACTIVE_PREPARE_EYEBROW,
  ACTIVE_PREPARE_GO_SCOPE,
  ACTIVE_PREPARE_NO_APPROVAL_NOTE,
  ACTIVE_PREPARE_NO_DESTRUCTIVE,
  ACTIVE_PREPARE_OFFLINE,
  ACTIVE_PREPARE_PROTECTED_ERROR,
  ACTIVE_PREPARE_PROTECTED_HINT,
  ACTIVE_PREPARE_PROTECTED_LABEL,
  ACTIVE_PREPARE_RATE_ERROR,
  ACTIVE_PREPARE_RATE_HINT,
  ACTIVE_PREPARE_RATE_LABEL,
  ACTIVE_PREPARE_REFLECTION_ADD,
  ACTIVE_PREPARE_REFLECTION_ERROR,
  ACTIVE_PREPARE_REFLECTION_HINT,
  ACTIVE_PREPARE_REFLECTION_LABEL,
  ACTIVE_PREPARE_REFLECTION_PARAM_LABEL,
  ACTIVE_PREPARE_REFLECTION_PATH_LABEL,
  ACTIVE_PREPARE_REFLECTION_REMOVE,
  ACTIVE_PREPARE_REQUIRED_ERROR,
  ACTIVE_PREPARE_RETRY,
  ACTIVE_PREPARE_SCOPE_ONLY,
  ACTIVE_PREPARE_SUBMIT,
  ACTIVE_PREPARE_SUBMITTING,
  ACTIVE_PREPARE_TARGETS_TITLE,
  ACTIVE_PREPARE_TITLE,
  activeRateLine,
  formatAuthorizationLine,
  formatActiveScopeSummary,
  parsePathLines,
  parseBudgetInput,
  parseRateInput,
  validateProtectedPaths,
  validateReflectionProbes,
} from '../../domain/activeTest';
import { useActiveStore } from '../../state/activeStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

interface ProbeDraft {
  path: string;
  param: string;
}

type FieldKey =
  | 'check_classes'
  | 'protected_paths'
  | 'reflection_probes'
  | 'budget_requests'
  | 'rate_limit_per_sec';

export function ActiveRunApprovalScreen({ shell }: { shell: ShellData }) {
  const { client } = useIpc();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const workspaceId = shell.activeWorkspace?.id ?? null;
  const authQuery = useActiveAuthorization(workspaceId);
  const setAuthorizationNotice = useActiveStore((s) => s.setAuthorizationNotice);
  const authNotice = useActiveStore((s) => s.authorizationNotice);

  const [selected, setSelected] = useState<Set<ActiveCheckClass>>(
    () => new Set(ACTIVE_DEFAULT_CLASSES),
  );
  const [protectedText, setProtectedText] = useState('');
  const [probes, setProbes] = useState<ProbeDraft[]>([{ path: '', param: '' }]);
  const [budgetText, setBudgetText] = useState(String(ACTIVE_DEFAULT_BUDGET));
  const [rateText, setRateText] = useState(String(ACTIVE_DEFAULT_RATE));
  const [errors, setErrors] = useState<Partial<Record<FieldKey, string>>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [formErrorKind, setFormErrorKind] = useState<'offline' | 'scope' | 'generic'>('generic');
  const [submitting, setSubmitting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const approvalRef = useRef<string | null>(null);
  const formRef = useRef<HTMLFormElement>(null);

  const auth = authQuery.data?.authorization ?? null;

  // Leaving E-23 with a prepared-but-undecided approval (e.g. sidebar navigation
  // after an offline failure) cancels it so no orphan pending approval remains.
  useEffect(
    () => () => {
      const pending = approvalRef.current;
      if (!pending) return;
      approvalRef.current = null;
      void client.request('approvals.cancel', { approval_id: pending }).catch(() => {
        /* already decided/cancelled: nothing was sent */
      });
    },
    [client],
  );

  function focusField(key: FieldKey) {
    if (typeof document === 'undefined') return;
    document.getElementById(`active-prepare-${key}`)?.focus();
  }

  function toggleClass(id: ActiveCheckClass, checked: boolean) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (checked) next.add(id);
      else next.delete(id);
      return next;
    });
    setErrors((prev) => ({ ...prev, check_classes: undefined }));
  }

  function updateProbe(index: number, patch: Partial<ProbeDraft>) {
    setProbes((prev) => prev.map((row, i) => (i === index ? { ...row, ...patch } : row)));
    setErrors((prev) => ({ ...prev, reflection_probes: undefined }));
  }

  async function handleCancel() {
    if (cancelling) return;
    setCancelling(true);
    const approvalId = approvalRef.current;
    approvalRef.current = null;
    if (approvalId) {
      try {
        await client.request('approvals.cancel', { approval_id: approvalId });
      } catch {
        /* already decided / cancelled: nothing was sent */
      }
    }
    setAuthorizationNotice(null);
    await queryClient.invalidateQueries({ queryKey: ['active-runs'] });
    navigate('/security?tab=active', { replace: true });
  }

  async function handleSubmit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting || cancelling) return;
    setFormError(null);

    const nextErrors: Partial<Record<FieldKey, string>> = {};
    const classes = ACTIVE_CHECK_CLASSES.map((c) => c.id).filter((id) => selected.has(id));
    if (classes.length === 0) nextErrors.check_classes = ACTIVE_PREPARE_CLASSES_ERROR;

    let protectedPaths: string[] = [];
    if (selected.has('auth_required_probe')) {
      protectedPaths = parsePathLines(protectedText);
      const pathError = validateProtectedPaths(protectedPaths);
      if (pathError) nextErrors.protected_paths = pathError;
    }

    let reflectionProbes: ActiveReflectionProbe[] = [];
    if (selected.has('input_reflection_probe')) {
      reflectionProbes = probes.map((probe) => ({ path: probe.path.trim(), param: probe.param.trim() }));
      const probeError = validateReflectionProbes(reflectionProbes);
      if (probeError) nextErrors.reflection_probes = probeError;
    }

    const budget = parseBudgetInput(budgetText);
    if (budget === null) nextErrors.budget_requests = ACTIVE_PREPARE_BUDGET_ERROR;
    const rate = parseRateInput(rateText);
    if (rate === null) nextErrors.rate_limit_per_sec = ACTIVE_PREPARE_RATE_ERROR;

    if (Object.keys(nextErrors).length > 0) {
      setErrors(nextErrors);
      const first = (
        [
          'check_classes',
          'protected_paths',
          'reflection_probes',
          'budget_requests',
          'rate_limit_per_sec',
        ] as FieldKey[]
      ).find((key) => nextErrors[key]);
      if (first) focusField(first);
      return;
    }
    setErrors({});
    if (!auth) {
      setFormErrorKind('scope');
      setFormError(ACTIVE_PREPARE_REQUIRED_ERROR);
      return;
    }

    setSubmitting(true);
    const params: ActiveRunPrepareParams = {
      authorization_id: auth.id,
      check_classes: classes,
      budget_requests: budget as number,
      rate_limit_per_sec: rate as number,
      ...(selected.has('auth_required_probe') ? { protected_paths: protectedPaths } : {}),
      ...(selected.has('input_reflection_probe') ? { reflection_probes: reflectionProbes } : {}),
    };

    try {
      // A retry after an earlier failure cancels the stale prepared approval first.
      const previousApproval = approvalRef.current;
      approvalRef.current = null;
      if (previousApproval) {
        try {
          await client.request('approvals.cancel', { approval_id: previousApproval });
        } catch {
          /* already decided/cancelled */
        }
      }
      const prepared = await client.request('run.prepare', params);
      approvalRef.current = prepared.approval_id;
      const decided = await client.request('approvals.decide', {
        approval_id: prepared.approval_id,
        decision: 'approve',
      });
      let runId = readActiveRunId(decided);
      if (!runId) {
        const sessionId = shell.scans[0]?.session_id ?? null;
        if (sessionId !== null) {
          const list = await client.request('run.list', { session_id: sessionId });
          runId = list.runs.find((item) => item.status === 'running')?.id ?? null;
        }
      }
      if (!runId) {
        setFormErrorKind('generic');
        setFormError(errorMessage({ code: 'INTERNAL_ERROR' }));
        return;
      }
      approvalRef.current = null;
      useActiveStore.getState().clearRun();
      try {
        const detail = await client.request('run.get', { run_id: runId });
        useActiveStore.getState().adoptRun(detail.run);
      } catch {
        /* E-24 fetches run.get again; the route id is enough */
      }
      setAuthorizationNotice(null);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ['active-runs'] }),
        queryClient.invalidateQueries({ queryKey: ['active-run'] }),
      ]);
      navigate(`/security/active/running/${runId}`);
    } catch (error) {
      const code = errorCode(error);
      if (code === 'APPROVAL_CONTEXT_CHANGED') {
        approvalRef.current = null;
        await queryClient.invalidateQueries({ queryKey: ['active-authorization'] });
        setAuthorizationNotice(ACTIVE_PREPARE_CONTEXT_CHANGED);
        navigate('/security?tab=active', { replace: true });
        return;
      }
      if (code === 'OFFLINE' || code === 'ACTIVE_NETWORK') {
        setFormErrorKind('offline');
        setFormError(ACTIVE_PREPARE_OFFLINE);
        return;
      }
      if (code === 'AUTHORIZATION_REQUIRED' || code === 'AUTHORIZATION_SCOPE_MISMATCH') {
        approvalRef.current = null;
        setFormErrorKind('scope');
        setFormError(activePrepareErrorMessage(error));
        await queryClient.invalidateQueries({ queryKey: ['active-authorization'] });
        return;
      }
      if (code === 'INVALID_PARAMS') {
        const field = errorField(error);
        const message = errorMessage(error);
        if (field === 'check_classes') {
          setErrors({ check_classes: ACTIVE_PREPARE_CLASSES_ERROR });
          focusField('check_classes');
          return;
        }
        if (field === 'protected_paths') {
          setErrors({ protected_paths: ACTIVE_PREPARE_PROTECTED_ERROR });
          focusField('protected_paths');
          return;
        }
        if (field === 'reflection_probes') {
          setErrors({ reflection_probes: ACTIVE_PREPARE_REFLECTION_ERROR });
          focusField('reflection_probes');
          return;
        }
        if (field === 'budget_requests') {
          setErrors({ budget_requests: ACTIVE_PREPARE_BUDGET_ERROR });
          focusField('budget_requests');
          return;
        }
        if (field === 'rate_limit_per_sec') {
          setErrors({ rate_limit_per_sec: ACTIVE_PREPARE_RATE_ERROR });
          focusField('rate_limit_per_sec');
          return;
        }
        if (field === 'authorization_id') {
          approvalRef.current = null;
          setFormErrorKind('scope');
          setFormError(message);
          return;
        }
      }
      setFormErrorKind('generic');
      setFormError(activePrepareErrorMessage(error));
    } finally {
      setSubmitting(false);
    }
  }

  if (authQuery.isPending) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_PREPARE_TITLE}</ScreenTitle>
        <p role="status">Kapsam ve yazılı yetki yükleniyor…</p>
      </div>
    );
  }

  if (authQuery.isError) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_PREPARE_TITLE}</ScreenTitle>
        <ErrorBox
          message={errorMessage(authQuery.error)}
          actionLabel={ACTIVE_PREPARE_RETRY}
          onAction={() => void authQuery.refetch()}
        />
      </div>
    );
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>{ACTIVE_PREPARE_TITLE}</ScreenTitle>
      <p className={styles.eyebrow}>{ACTIVE_PREPARE_EYEBROW}</p>

      {authNotice ? (
        <p role="status" className={styles.noticeStatus}>
          {authNotice}
        </p>
      ) : null}

      {!auth ? (
        <ErrorBox
          title="Aktif test başlatılamadı"
          message={ACTIVE_PREPARE_REQUIRED_ERROR}
          actionLabel={ACTIVE_PREPARE_GO_SCOPE}
          onAction={() => navigate('/security?tab=active')}
        />
      ) : (
        <>
          <p className={styles.activeIntro}>{ACTIVE_PREPARE_NO_APPROVAL_NOTE}</p>

          <form ref={formRef} className={styles.stack} onSubmit={(event) => void handleSubmit(event)} noValidate>
            <section className={styles.card} aria-labelledby="active-prepare-targets-title">
              <h2 id="active-prepare-targets-title" className={styles.cardTitle}>
                {ACTIVE_PREPARE_TARGETS_TITLE}
              </h2>
              <p className={styles.summaryHeadline}>{formatAuthorizationLine(auth)}</p>
              <ul className={styles.activeTargetViewList} aria-label="Yetkili hedefler">
                {auth.targets.map((target) => (
                  <li key={`${target.origin}${target.path_prefix}`} className={styles.activeTargetViewRow}>
                    <code className={styles.inlineCode}>{target.origin}</code>
                    <span className={styles.small}>yol öneki: {target.path_prefix || '/'}</span>
                  </li>
                ))}
              </ul>
              <p className={styles.small}>{formatActiveScopeSummary(auth.targets)}</p>
            </section>

            <section className={styles.card} aria-labelledby="active-prepare-classes-title">
              <h2 id="active-prepare-classes-title" className={styles.cardTitle}>
                {ACTIVE_PREPARE_CLASSES_TITLE}
              </h2>
              <p className={styles.small}>{ACTIVE_PREPARE_CLASSES_HINT}</p>
              <div
                id="active-prepare-check_classes"
                tabIndex={-1}
                role="group"
                aria-label={ACTIVE_PREPARE_CLASSES_TITLE}
                aria-describedby={errors.check_classes ? 'active-prepare-check_classes-error' : undefined}
                className={styles.activeClassList}
              >
                {ACTIVE_CHECK_CLASSES.map((cls) => {
                  const checked = selected.has(cls.id);
                  const descId = `active-class-desc-${cls.id}`;
                  return (
                    <div key={cls.id} className={cx(styles.activeClassItem, checked && styles.activeClassSelected)}>
                      <input
                        id={`active-class-${cls.id}`}
                        type="checkbox"
                        className={styles.checkbox}
                        checked={checked}
                        disabled={submitting || cancelling}
                        aria-describedby={descId}
                        onChange={(event) => toggleClass(cls.id, event.target.checked)}
                      />
                      <div className={styles.activeClassText}>
                        <label htmlFor={`active-class-${cls.id}`} className={styles.activeClassLabel}>
                          {cls.label}
                        </label>
                        <p id={descId} className={styles.small}>
                          {cls.description}
                        </p>
                      </div>
                    </div>
                  );
                })}
              </div>
              {errors.check_classes ? (
                <p id="active-prepare-check_classes-error" role="alert" className={styles.fieldError}>
                  {errors.check_classes}
                </p>
              ) : null}

              {selected.has('auth_required_probe') ? (
                <div className={comp.field}>
                  <label htmlFor="active-prepare-protected_paths" className={comp.fieldLabel}>
                    {ACTIVE_PREPARE_PROTECTED_LABEL}
                  </label>
                  <textarea
                    id="active-prepare-protected_paths"
                    className={cx(comp.input, styles.activeTextarea)}
                    value={protectedText}
                    rows={3}
                    placeholder={'/api/siparisler\n/api/kullanicilar'}
                    disabled={submitting || cancelling}
                    aria-invalid={errors.protected_paths ? true : undefined}
                    aria-describedby={
                      errors.protected_paths
                        ? 'active-prepare-protected-hint active-prepare-protected_paths-error'
                        : 'active-prepare-protected-hint'
                    }
                    onChange={(event) => {
                      setProtectedText(event.target.value);
                      setErrors((prev) => ({ ...prev, protected_paths: undefined }));
                    }}
                  />
                  <p id="active-prepare-protected-hint" className={comp.fieldHint}>
                    {ACTIVE_PREPARE_PROTECTED_HINT}
                  </p>
                  {errors.protected_paths ? (
                    <p id="active-prepare-protected_paths-error" role="alert" className={styles.fieldError}>
                      {errors.protected_paths}
                    </p>
                  ) : null}
                </div>
              ) : null}

              {selected.has('input_reflection_probe') ? (
                <div className={styles.stackSm} id="active-prepare-reflection_probes" tabIndex={-1}>
                  <h3 className={styles.subTitle}>{ACTIVE_PREPARE_REFLECTION_LABEL}</h3>
                  <p id="active-prepare-reflection-hint" className={styles.small}>
                    {ACTIVE_PREPARE_REFLECTION_HINT}
                  </p>
                  <ul className={styles.activeProbeList} aria-label={ACTIVE_PREPARE_REFLECTION_LABEL}>
                    {probes.map((probe, index) => {
                      const pathId = `active-probe-path-${index}`;
                      const paramId = `active-probe-param-${index}`;
                      return (
                        <li key={index} className={styles.activeProbeRow}>
                          <div className={comp.field}>
                            <label htmlFor={pathId} className={comp.fieldLabel}>
                              {ACTIVE_PREPARE_REFLECTION_PATH_LABEL} {index + 1}
                            </label>
                            <input
                              id={pathId}
                              type="text"
                              className={comp.input}
                              value={probe.path}
                              placeholder="/arama"
                              autoComplete="off"
                              spellCheck={false}
                              disabled={submitting || cancelling}
                              onChange={(event) => updateProbe(index, { path: event.target.value })}
                            />
                          </div>
                          <div className={comp.field}>
                            <label htmlFor={paramId} className={comp.fieldLabel}>
                              {ACTIVE_PREPARE_REFLECTION_PARAM_LABEL} {index + 1}
                            </label>
                            <input
                              id={paramId}
                              type="text"
                              className={comp.input}
                              value={probe.param}
                              placeholder="q"
                              autoComplete="off"
                              spellCheck={false}
                              disabled={submitting || cancelling}
                              onChange={(event) => updateProbe(index, { param: event.target.value })}
                            />
                          </div>
                          <Button
                            variant="secondary"
                            small
                            disabled={submitting || cancelling}
                            aria-label={`${ACTIVE_PREPARE_REFLECTION_REMOVE}: test ${index + 1}`}
                            onClick={() => {
                              setProbes((prev) => prev.filter((_, i) => i !== index));
                              setErrors((prev) => ({ ...prev, reflection_probes: undefined }));
                            }}
                          >
                            {ACTIVE_PREPARE_REFLECTION_REMOVE}
                          </Button>
                        </li>
                      );
                    })}
                  </ul>
                  <div className={styles.consentActions}>
                    <Button
                      variant="secondary"
                      small
                      disabled={submitting || cancelling}
                      onClick={() => {
                        setProbes((prev) => [...prev, { path: '', param: '' }]);
                        setErrors((prev) => ({ ...prev, reflection_probes: undefined }));
                      }}
                    >
                      {ACTIVE_PREPARE_REFLECTION_ADD}
                    </Button>
                  </div>
                  {errors.reflection_probes ? (
                    <p id="active-prepare-reflection_probes-error" role="alert" className={styles.fieldError}>
                      {errors.reflection_probes}
                    </p>
                  ) : null}
                </div>
              ) : null}
            </section>

            <section className={styles.card} aria-labelledby="active-prepare-limits-title">
              <h2 id="active-prepare-limits-title" className={styles.cardTitle}>
                Bütçe ve hız sınırı
              </h2>
              <div className={styles.activeLimitsGrid}>
                <div className={comp.field}>
                  <label htmlFor="active-prepare-budget_requests" className={comp.fieldLabel}>
                    {ACTIVE_PREPARE_BUDGET_LABEL}
                  </label>
                  <input
                    id="active-prepare-budget_requests"
                    type="number"
                    inputMode="numeric"
                    min={1}
                    max={1000}
                    step={1}
                    className={comp.input}
                    value={budgetText}
                    disabled={submitting || cancelling}
                    aria-invalid={errors.budget_requests ? true : undefined}
                    aria-describedby={
                      errors.budget_requests
                        ? 'active-prepare-budget-hint active-prepare-budget_requests-error'
                        : 'active-prepare-budget-hint'
                    }
                    onChange={(event) => {
                      setBudgetText(event.target.value);
                      setErrors((prev) => ({ ...prev, budget_requests: undefined }));
                    }}
                  />
                  <p id="active-prepare-budget-hint" className={comp.fieldHint}>
                    {ACTIVE_PREPARE_BUDGET_HINT}
                  </p>
                  {errors.budget_requests ? (
                    <p id="active-prepare-budget_requests-error" role="alert" className={styles.fieldError}>
                      {errors.budget_requests}
                    </p>
                  ) : null}
                </div>
                <div className={comp.field}>
                  <label htmlFor="active-prepare-rate_limit_per_sec" className={comp.fieldLabel}>
                    {ACTIVE_PREPARE_RATE_LABEL}
                  </label>
                  <input
                    id="active-prepare-rate_limit_per_sec"
                    type="number"
                    inputMode="numeric"
                    min={1}
                    max={20}
                    step={1}
                    className={comp.input}
                    value={rateText}
                    disabled={submitting || cancelling}
                    aria-invalid={errors.rate_limit_per_sec ? true : undefined}
                    aria-describedby={
                      errors.rate_limit_per_sec
                        ? 'active-prepare-rate-hint active-prepare-rate_limit_per_sec-error'
                        : 'active-prepare-rate-hint'
                    }
                    onChange={(event) => {
                      setRateText(event.target.value);
                      setErrors((prev) => ({ ...prev, rate_limit_per_sec: undefined }));
                    }}
                  />
                  <p id="active-prepare-rate-hint" className={comp.fieldHint}>
                    {ACTIVE_PREPARE_RATE_HINT} Şu an:{' '}
                    {activeRateLine(parseRateInput(rateText) ?? ACTIVE_DEFAULT_RATE)}.
                  </p>
                  {errors.rate_limit_per_sec ? (
                    <p id="active-prepare-rate_limit_per_sec-error" role="alert" className={styles.fieldError}>
                      {errors.rate_limit_per_sec}
                    </p>
                  ) : null}
                </div>
              </div>
              <ul className={styles.activeFixedRules}>
                <li>{ACTIVE_PREPARE_NO_DESTRUCTIVE}</li>
                <li>{ACTIVE_PREPARE_SCOPE_ONLY}</li>
              </ul>
            </section>

            {formError ? (
              <ErrorBox
                title={formErrorKind === 'offline' ? 'İnternet bağlantısı yok' : ACTIVE_PREPARE_TITLE}
                message={formError}
              >
                {formErrorKind === 'scope' ? (
                  <div className={styles.consentActions}>
                    <Button variant="secondary" onClick={() => navigate('/security?tab=active')}>
                      {ACTIVE_PREPARE_GO_SCOPE}
                    </Button>
                  </div>
                ) : formErrorKind === 'offline' ? (
                  <div className={styles.consentActions}>
                    <Button
                      variant="secondary"
                      onClick={() => formRef.current?.requestSubmit()}
                      disabled={submitting}
                    >
                      {ACTIVE_PREPARE_RETRY}
                    </Button>
                  </div>
                ) : null}
              </ErrorBox>
            ) : null}

            <div className={styles.consentActions}>
              <Button type="submit" variant="primary" disabled={submitting || cancelling}>
                {submitting ? ACTIVE_PREPARE_SUBMITTING : ACTIVE_PREPARE_SUBMIT}
              </Button>
              <Button
                variant="secondary"
                disabled={submitting || cancelling}
                onClick={() => void handleCancel()}
              >
                {cancelling ? ACTIVE_PREPARE_CANCELLING : ACTIVE_PREPARE_CANCEL}
              </Button>
            </div>
          </form>
        </>
      )}
    </div>
  );
}
