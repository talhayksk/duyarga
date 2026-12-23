/**
 * E-14 "Yetkili aktif test" sekmesi içeriği (UX F4, #11/#12).
 *
 * States: loading / error / no written authorization (E-22 form) / authorized
 * summary (targets, who+when, scope summary, [Yeni çalıştırma] -> E-23,
 * [Kapsamı düzenle] -> E-22 form, recent runs -> E-25). The fixed F4 intro
 * explains that passive scans send no requests and active tests stay inside
 * the chosen scope, budget and rate limit with no destructive payloads.
 */
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import type { ShellData } from '../../ipc/adapters';
import { errorMessage, formatLastScanLine } from '../../ipc/adapters';
import { useActiveAuthorization, useActiveRuns } from '../../app/queries';
import { formatDateTime } from '../../domain/format';
import {
  ACTIVE_PREPARE_AUTH_LOADING,
  ACTIVE_SCOPE_EDIT,
  ACTIVE_SCOPE_SUMMARY_TITLE,
  ACTIVE_SCOPE_TARGETS_NOTE,
  ACTIVE_SCOPE_TARGETS_TITLE,
  ACTIVE_TAB_INTRO,
  formatAuthorizationLine,
  formatActiveScopeSummary,
  activeRunStatusLabel,
  activeRunTitle,
  activeStopReasonLabel,
} from '../../domain/activeTest';
import { useActiveStore } from '../../state/activeStore';
import { recallActiveRunSession } from '../../state/activeRunHint';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ActiveScopeForm } from './ActiveScopeForm';
import styles from '../screens.module.css';

export const ACTIVE_RUNS_TITLE = 'Son çalıştırmalar';
export const ACTIVE_RUNS_EMPTY = 'Henüz aktif test çalıştırması yok.';
export const ACTIVE_NEW_RUN = 'Yeni çalıştırma';
export const ACTIVE_BACK_TO_PASSIVE = 'Pasif taramaya dön';

export function ActiveTestPanel({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const workspaceId = shell.activeWorkspace?.id ?? null;
  const authQuery = useActiveAuthorization(workspaceId);
  const trackedSessionId = useActiveStore((s) => s.run?.session_id ?? null);
  const sessionId = trackedSessionId ?? shell.scans[0]?.session_id ?? recallActiveRunSession();
  const runsQuery = useActiveRuns(sessionId);
  const notice = useActiveStore((s) => s.authorizationNotice);
  const [editing, setEditing] = useState(false);

  const auth = authQuery.data?.authorization ?? null;
  const statementVersion = authQuery.data?.statement_version ?? '';
  const runs = runsQuery.data?.runs ?? [];

  if (authQuery.isPending) {
    return <p role="status">{ACTIVE_PREPARE_AUTH_LOADING}</p>;
  }
  if (authQuery.isError) {
    return (
      <ErrorBox
        message={errorMessage(authQuery.error)}
        actionLabel="Yeniden dene"
        onAction={() => void authQuery.refetch()}
      />
    );
  }
  if (!workspaceId) {
    return null;
  }

  if (!auth || editing) {
    return (
      <div className={styles.stack}>
        <p className={styles.activeIntro}>{ACTIVE_TAB_INTRO}</p>
        {notice ? (
          <p role="alert" className={styles.noticeStatus}>
            {notice}
          </p>
        ) : null}
        <ActiveScopeForm
          key={`${auth?.id ?? 'new'}-${editing ? 'edit' : 'new'}`}
          authorization={editing ? auth : null}
          statementVersion={statementVersion}
          workspaceId={workspaceId}
          onSaved={() => {
            setEditing(false);
            navigate('/security/active/run');
          }}
          onCancel={auth ? () => setEditing(false) : undefined}
        />
        {shell.lastScan ? (
          <p className={styles.small}>
            Son pasif tarama: {formatLastScanLine(shell.lastScan)}{' '}
            <Button variant="link" small onClick={() => navigate('/security')}>
              {ACTIVE_BACK_TO_PASSIVE}
            </Button>
          </p>
        ) : (
          <div>
            <Button variant="link" small onClick={() => navigate('/security')}>
              {ACTIVE_BACK_TO_PASSIVE}
            </Button>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className={styles.stack}>
      <p className={styles.activeIntro}>{ACTIVE_TAB_INTRO}</p>
      {notice ? (
        <p role="alert" className={styles.noticeStatus}>
          {notice}
        </p>
      ) : null}

      <section className={styles.card} aria-labelledby="active-auth-summary-title">
        <h2 id="active-auth-summary-title" className={styles.cardTitle}>
          {ACTIVE_SCOPE_SUMMARY_TITLE}
        </h2>
        <p className={styles.summaryHeadline}>{formatAuthorizationLine(auth)}</p>
        <p className={styles.small}>
          Onaylayan: {auth.accepted_by} • {formatDateTime(auth.accepted_at)}
        </p>
        <h3 className={styles.subTitle}>{ACTIVE_SCOPE_TARGETS_TITLE}</h3>
        <ul className={styles.activeTargetViewList} aria-label={ACTIVE_SCOPE_TARGETS_TITLE}>
          {auth.targets.map((target) => (
            <li key={`${target.origin}${target.path_prefix}`} className={styles.activeTargetViewRow}>
              <code className={styles.inlineCode}>{target.origin}</code>
              <span className={styles.small}>yol öneki: {target.path_prefix || '/'}</span>
              {target.origin.startsWith('http://') ? (
                <span className={styles.activeWarning}>şifresiz (http://)</span>
              ) : null}
            </li>
          ))}
        </ul>
        <p className={styles.small}>{ACTIVE_SCOPE_TARGETS_NOTE}</p>
        <p className={styles.small}>
          Kapsam özeti: <code className={styles.inlineCode}>{auth.scope_hash.slice(0, 16)}</code> •{' '}
          {formatActiveScopeSummary(auth.targets)}
        </p>
        <div className={styles.consentActions}>
          <Button variant="primary" onClick={() => navigate('/security/active/run')}>
            {ACTIVE_NEW_RUN}
          </Button>
          <Button variant="secondary" onClick={() => setEditing(true)}>
            {ACTIVE_SCOPE_EDIT}
          </Button>
        </div>
      </section>

      <section className={styles.card} aria-labelledby="active-runs-title">
        <h2 id="active-runs-title" className={styles.cardTitle}>
          {ACTIVE_RUNS_TITLE}
        </h2>
        {sessionId !== null && runsQuery.isPending ? (
          <p role="status">Çalıştırmalar yükleniyor…</p>
        ) : sessionId !== null && runsQuery.isError ? (
          <ErrorBox
            message={errorMessage(runsQuery.error)}
            actionLabel="Yeniden dene"
            onAction={() => void runsQuery.refetch()}
          />
        ) : runs.length === 0 ? (
          <EmptyState>
            <p>{ACTIVE_RUNS_EMPTY}</p>
          </EmptyState>
        ) : (
          <ul className={styles.activeRunList} aria-label={ACTIVE_RUNS_TITLE}>
            {runs.map((run) => {
              const stop = activeStopReasonLabel(run.stop_reason, run.status);
              return (
                <li key={run.id} className={styles.activeRunRow}>
                  <div className={styles.activeRunInfo}>
                    <p className={styles.activeRunTitle}>{activeRunTitle(run)}</p>
                    <p className={styles.small}>
                      {activeRunStatusLabel(run.status)} • {stop} • Bütçe: {run.requests_sent}/
                      {run.budget_requests} • Bulgu: {run.findings_count}
                    </p>
                  </div>
                  <Button
                    variant="secondary"
                    small
                    onClick={() => navigate(`/security/active/result/${run.id}`)}
                  >
                    Sonucu gör
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <div className={styles.consentActions}>
        {shell.lastScan ? (
          <span className={styles.small}>
            Son pasif tarama: {formatLastScanLine(shell.lastScan)}
          </span>
        ) : null}
        <Button variant="link" small onClick={() => navigate('/security')}>
          {ACTIVE_BACK_TO_PASSIVE}
        </Button>
      </div>
    </div>
  );
}
