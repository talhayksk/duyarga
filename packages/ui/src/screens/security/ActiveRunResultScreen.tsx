/**
 * E-25 — Aktif test sonucu ve kanıtlar (UX F4, #11/#12).
 *
 * Reads `run.get`: evidence cards (title, severity, URL, "Kontrol: <sınıf>",
 * status) with "Kanıtı gör" (request/response summary, numbered reproduction
 * steps, masking note), the run record (written authorization who/when/scope,
 * budget usage, stop reason, duration), [İnteraktif raporda aç] (E-17 where
 * active findings participate in the decision flow), [Yeni çalıştırma] (E-23)
 * and the zero-finding honest line.
 */
import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import type { ActiveRunFinding } from '../../ipc/contract';
import type { ShellData } from '../../ipc/adapters';
import {
  errorCode,
  errorMessage,
  toActiveRunRecordView,
  toFindingActiveEvidenceView,
} from '../../ipc/adapters';
import { useActiveRunDetail } from '../../app/queries';
import { groupActiveFindings } from './activeGrouping';
import { FindingGroupSection } from './FindingGroupSection';
import {
  ACTIVE_EVIDENCE_HIDE,
  ACTIVE_EVIDENCE_MASK_NOTE,
  ACTIVE_EVIDENCE_REQUEST_LABEL,
  ACTIVE_EVIDENCE_RESPONSE_LABEL,
  ACTIVE_EVIDENCE_SHOW,
  ACTIVE_EVIDENCE_STEPS_LABEL,
  ACTIVE_RECORD_AUTHORIZATION,
  ACTIVE_RECORD_BUDGET,
  ACTIVE_RECORD_CLASSES,
  ACTIVE_RECORD_DURATION,
  ACTIVE_RECORD_SCOPE,
  ACTIVE_RECORD_STOP,
  ACTIVE_RESULT_BACK,
  ACTIVE_RESULT_FINDINGS_TITLE,
  ACTIVE_RESULT_LOADING,
  ACTIVE_RESULT_NEW_RUN,
  ACTIVE_RESULT_NO_FINDINGS,
  ACTIVE_RESULT_OPEN_REPORT,
  ACTIVE_RESULT_RECORD_TITLE,
  ACTIVE_RESULT_RETRY,
  ACTIVE_RESULT_TITLE,
  ACTIVE_EVIDENCE_SECTION_TITLE,
  activeCheckClassLabel,
  activeResultMetaLine,
} from '../../domain/activeTest';
import { useAppStore } from '../../state/appStore';
import { useActiveStore } from '../../state/activeStore';
import { SeverityBadge, StatusBadge } from '../../components/Badges';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

export function ActiveRunResultScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const { runId: runIdParam } = useParams();
  const runId = runIdParam ?? '';
  const detailQuery = useActiveRunDetail(runId === '' ? null : runId);
  const notice = useActiveStore((s) => s.terminalNotice);
  const setTerminalNotice = useActiveStore((s) => s.setTerminalNotice);
  const adoptRun = useActiveStore((s) => s.adoptRun);
  const setReportTarget = useAppStore((s) => s.setReportTarget);
  const [openEvidence, setOpenEvidence] = useState<Set<string>>(() => new Set());
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(() => new Set());

  // The one-line stop notice belongs to the run just finished; clear it when
  // the result screen is left so a later visit does not repeat it.
  useEffect(() => () => setTerminalNotice(null), [setTerminalNotice]);

  // Hydrate the tracked run (session hint + reload recovery of E-14 history).
  useEffect(() => {
    if (detailQuery.data) adoptRun(detailQuery.data.run);
  }, [detailQuery.data, adoptRun]);

  function toggleEvidence(findingId: string) {
    setOpenEvidence((prev) => {
      const next = new Set(prev);
      if (next.has(findingId)) next.delete(findingId);
      else next.add(findingId);
      return next;
    });
  }

  function openInteractiveReport() {
    const detail = detailQuery.data;
    if (!detail) return;
    const sessionId = detail.run.session_id || shell.lastScan?.session_id || '';
    if (sessionId === '') return;
    const scan = shell.scans.find((item) => item.session_id === sessionId && item.status === 'completed')
      ?? shell.scans.find((item) => item.session_id === sessionId)
      ?? null;
    setReportTarget({ scanId: scan?.scan_id ?? '', sessionId });
    navigate('/security/report');
  }

  if (!runId) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_RESULT_TITLE}</ScreenTitle>
        <ErrorBox
          message={errorMessage({ code: 'ACTIVE_RUN_NOT_FOUND' })}
          actionLabel={ACTIVE_RESULT_BACK}
          onAction={() => navigate('/security?tab=active')}
        />
      </div>
    );
  }

  if (detailQuery.isPending) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_RESULT_TITLE}</ScreenTitle>
        <p role="status">{ACTIVE_RESULT_LOADING}</p>
      </div>
    );
  }

  if (detailQuery.isError || !detailQuery.data) {
    const notFound = errorCode(detailQuery.error) === 'ACTIVE_RUN_NOT_FOUND';
    return (
      <div className={styles.page}>
        <ScreenTitle>{ACTIVE_RESULT_TITLE}</ScreenTitle>
        <ErrorBox
          message={errorMessage(detailQuery.error)}
          actionLabel={notFound ? ACTIVE_RESULT_BACK : ACTIVE_RESULT_RETRY}
          onAction={() => {
            if (notFound) navigate('/security?tab=active');
            else void detailQuery.refetch();
          }}
        />
      </div>
    );
  }

  const detail = detailQuery.data;
  const run = detail.run;
  const record = toActiveRunRecordView(detail);
  const findings = detail.findings;
  const groups = groupActiveFindings(findings);

  function toggleGroup(key: string) {
    setCollapsedGroups((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }

  return (
    <div className={styles.page}>
      <ScreenTitle>{ACTIVE_RESULT_TITLE}</ScreenTitle>
      <p className={styles.muted}>{activeResultMetaLine(run)}</p>

      {notice ? (
        <p role="status" className={styles.noticeStatus} data-testid="active-result-notice">
          {notice}
        </p>
      ) : null}

      <div className={styles.consentActions}>
        <Button variant="primary" onClick={openInteractiveReport}>
          {ACTIVE_RESULT_OPEN_REPORT}
        </Button>
        <Button variant="secondary" onClick={() => navigate('/security/active/run')}>
          {ACTIVE_RESULT_NEW_RUN}
        </Button>
      </div>

      <section className={styles.card} aria-labelledby="active-result-record-title">
        <h2 id="active-result-record-title" className={styles.cardTitle}>
          {ACTIVE_RESULT_RECORD_TITLE}
        </h2>
        <dl className={styles.activeRecord}>
          <div className={styles.activeRecordRow}>
            <dt>{ACTIVE_RECORD_AUTHORIZATION}</dt>
            <dd>{record.authorizationLine}</dd>
          </div>
          <div className={styles.activeRecordRow}>
            <dt>{ACTIVE_RECORD_SCOPE}</dt>
            <dd>
              <ul className={styles.activeTargetViewList}>
                {record.scopeTargets.map((target) => (
                  <li key={target} className={styles.activeTargetViewRow}>
                    <code className={styles.inlineCode}>{target}</code>
                  </li>
                ))}
              </ul>
            </dd>
          </div>
          <div className={styles.activeRecordRow}>
            <dt>{ACTIVE_RECORD_CLASSES}</dt>
            <dd>{record.classLabels.length > 0 ? record.classLabels.join(', ') : '—'}</dd>
          </div>
          <div className={styles.activeRecordRow}>
            <dt>{ACTIVE_RECORD_BUDGET}</dt>
            <dd>{record.budgetUsage}</dd>
          </div>
          <div className={styles.activeRecordRow}>
            <dt>{ACTIVE_RECORD_STOP}</dt>
            <dd>{record.stopStateLabel}</dd>
          </div>
          <div className={styles.activeRecordRow}>
            <dt>{ACTIVE_RECORD_DURATION}</dt>
            <dd>{record.durationLabel}</dd>
          </div>
        </dl>
      </section>

      <section className={styles.stack} aria-labelledby="active-result-findings-title">
        <h2 id="active-result-findings-title" className={styles.groupTitle}>
          {ACTIVE_RESULT_FINDINGS_TITLE}
        </h2>
        {findings.length === 0 ? (
          <EmptyState>
            <p className={styles.lead}>{ACTIVE_RESULT_NO_FINDINGS}</p>
          </EmptyState>
        ) : (
          <div className={styles.groups}>
            {groups.map((group) => {
              const collapsible = group.count > 1;
              const expanded = collapsible ? !collapsedGroups.has(group.key) : true;
              return (
                <FindingGroupSection
                  key={group.key}
                  idPrefix="active-group"
                  group={group}
                  expanded={expanded}
                  onToggle={collapsible ? () => toggleGroup(group.key) : undefined}
                >
                  <ul className={styles.findingList}>
                    {group.items.map((finding) => {
                      const evidenceOpen = openEvidence.has(finding.finding_id);
                      return (
                        <li key={finding.finding_id}>
                          <ActiveResultFindingCard
                            finding={finding}
                            expanded={evidenceOpen}
                            onToggle={() => toggleEvidence(finding.finding_id)}
                          />
                        </li>
                      );
                    })}
                  </ul>
                </FindingGroupSection>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}

function ActiveResultFindingCard({
  finding,
  expanded,
  onToggle,
}: {
  finding: ActiveRunFinding;
  expanded: boolean;
  onToggle: () => void;
}) {
  const titleId = `active-result-title-${finding.finding_id}`;
  const evidenceId = `active-result-evidence-${finding.finding_id}`;
  const evidence = toFindingActiveEvidenceView(finding.evidence);
  return (
    <article className={styles.findingCard} aria-labelledby={titleId}>
      <div className={styles.findingBadges}>
        <SeverityBadge severity={finding.severity} />
        <StatusBadge status={finding.status} />
      </div>
      <h3 id={titleId} className={styles.findingTitle}>
        {finding.title}
      </h3>
      <p className={styles.findingMeta}>
        <span>
          <code className={styles.inlineCode}>{finding.url}</code>
        </span>
        <span>Kontrol: {activeCheckClassLabel(finding.evidence.check_class)}</span>
      </p>

      <div className={styles.decisionButtons}>
        <Button
          variant="secondary"
          small
          aria-expanded={expanded}
          aria-controls={evidenceId}
          onClick={onToggle}
        >
          {expanded ? ACTIVE_EVIDENCE_HIDE : ACTIVE_EVIDENCE_SHOW}
        </Button>
      </div>

      {expanded && evidence ? (
        <section
          id={evidenceId}
          className={styles.activeEvidencePanel}
          aria-label={`${ACTIVE_EVIDENCE_SECTION_TITLE}: ${finding.title}`}
        >
          <div className={styles.activeEvidenceRow}>
            <p className={styles.detailSubLabel}>{ACTIVE_EVIDENCE_REQUEST_LABEL}</p>
            <p className={styles.activeEvidenceCode}>
              <code>{evidence.requestSummary}</code>
            </p>
          </div>
          <div className={styles.activeEvidenceRow}>
            <p className={styles.detailSubLabel}>{ACTIVE_EVIDENCE_RESPONSE_LABEL}</p>
            <p className={styles.activeEvidenceCode}>
              <code>{evidence.responseSummary}</code>
            </p>
          </div>
          <div className={styles.activeEvidenceRow}>
            <p className={styles.detailSubLabel}>{ACTIVE_EVIDENCE_STEPS_LABEL}</p>
            <ol className={styles.activeStepList}>
              {evidence.reproductionSteps.map((step, index) => (
                <li key={`${step}-${index}`}>{step}</li>
              ))}
            </ol>
          </div>
          <p className={styles.small}>{ACTIVE_EVIDENCE_MASK_NOTE}</p>
        </section>
      ) : null}
    </article>
  );
}
