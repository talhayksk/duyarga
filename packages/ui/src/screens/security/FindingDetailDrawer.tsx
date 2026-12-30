/**
 * E-18 — Bulgu ayrıntısı (drawer): Ne / Nerede (masked snippet) / Neden /
 * Kanıtlı? / Nasıl düzeltilir (deterministic fix_guidance) / Karar geçmişi
 * (decision_history: who/when/option/note/approval-ret) plus the B-07 decision
 * actions (#06). "Çöz" without an AI key opens the deterministic guidance
 * panel inside the drawer; with an AI key it starts the #08 flow (the report
 * screen closes the drawer while the approval dialogs are open).
 */
import { useState } from 'react';
import type { FindingDetail } from '../../ipc/contract';
import { errorMessage, toDecisionHistoryViews } from '../../ipc/adapters';
import { useFindingDetail } from '../../app/queries';
import {
  ORIGIN_LABELS,
  SEVERITY_LABELS,
  formatDependencyAdvisory,
  formatDependencyExploit,
  formatFindingLocation,
  formatSuggestedVersion,
} from '../../domain/labels';
import { findingFamily } from '../../domain/findingFamilies';
import {
  ACTIVE_EVIDENCE_MASK_NOTE,
  ACTIVE_EVIDENCE_REQUEST_LABEL,
  ACTIVE_EVIDENCE_RESPONSE_LABEL,
  ACTIVE_EVIDENCE_SECTION_TITLE,
  ACTIVE_EVIDENCE_STEPS_LABEL,
  toActiveEvidenceView,
} from '../../domain/activeTest';
import { SeverityBadge, StatusBadge } from '../../components/Badges';
import { Button } from '../../components/Button';
import { Drawer } from '../../components/Drawer';
import { ErrorBox } from '../../components/Feedback';
import { DecisionActions } from './DecisionActions';
import { GuidancePanel } from './GuidancePanel';
import styles from '../screens.module.css';

export interface FindingDrawerDecisionProps {
  aiConnected: boolean;
  pending: boolean;
  onSolve: (findingId: string) => void;
  onLeave: (findingId: string) => void;
  onAcceptRisk: (findingId: string) => void;
  onApplyOwn: (findingId: string) => void;
  onUndo: (findingId: string) => void;
}

export interface FindingFamilyContext {
  count: number;
  highestSeverity: FindingDetail['severity'] | null;
}

export function FindingDetailDrawer({
  findingId,
  onClose,
  decision,
  family,
  onShowGroup,
}: {
  findingId: string;
  onClose: () => void;
  decision?: FindingDrawerDecisionProps;
  /** Count/highest severity of the finding's family (same source as E-17 groups). */
  family?: FindingFamilyContext | null;
  /** Opens the family group in E-17 and focuses its heading (#34 E-18). */
  onShowGroup?: (findingId: string) => void;
}) {
  const detail = useFindingDetail(findingId);
  const title = detail.data?.title ?? 'Bulgu ayrıntısı';

  return (
    <Drawer title={title} eyebrow="Bulgu ayrıntısı" onClose={onClose}>
      {detail.isPending ? (
        <p role="status">Bulgu yükleniyor…</p>
      ) : detail.isError ? (
        <ErrorBox
          message={errorMessage(detail.error)}
          actionLabel="Yeniden dene"
          onAction={() => void detail.refetch()}
        />
      ) : (
        <FindingDetailContent
          finding={detail.data}
          decision={decision}
          family={family ?? null}
          onShowGroup={onShowGroup}
        />
      )}
    </Drawer>
  );
}

function FindingDetailContent({
  finding,
  decision,
  family,
  onShowGroup,
}: {
  finding: FindingDetail;
  decision?: FindingDrawerDecisionProps;
  family: FindingFamilyContext | null;
  onShowGroup?: (findingId: string) => void;
}) {
  const [guidanceOpen, setGuidanceOpen] = useState(false);
  const familyInfo = findingFamily({
    origin: finding.origin,
    rule_id: finding.rule_id,
    cwe_id: finding.cwe_id,
    cwe_title: finding.cwe_title,
    location: finding.location,
  });
  const familyLine = [
    `Aile: ${familyInfo.title}`,
    family ? `${family.count} bulgu` : null,
    family?.highestSeverity ? `En yüksek: ${SEVERITY_LABELS[family.highestSeverity]}` : null,
  ]
    .filter((part): part is string => part !== null)
    .join(' • ');
  const dep = finding.dependency;
  const exploit = dep ? formatDependencyExploit(dep) : null;
  const history = toDecisionHistoryViews(finding.decision_history);
  const stillOpen = finding.status === 'open' && finding.status_note === 'hâlâ açık';
  // #11/#12 additive evidence on FindingDetail (`active_evidence`).
  const rawEvidence = (finding as FindingDetail & { active_evidence?: unknown }).active_evidence;
  const activeEvidence =
    rawEvidence && typeof rawEvidence === 'object'
      ? toActiveEvidenceView(rawEvidence as Parameters<typeof toActiveEvidenceView>[0])
      : null;

  function handleSolve() {
    if (!decision) return;
    if (decision.aiConnected) {
      setGuidanceOpen(false);
      decision.onSolve(finding.finding_id);
    } else {
      setGuidanceOpen(true);
    }
  }

  function handleApplyOwn() {
    if (!decision) return;
    setGuidanceOpen(false);
    decision.onApplyOwn(finding.finding_id);
  }

  return (
    <>
      <div className={styles.stackSm}>
        <div className={styles.detailBadges}>
          <SeverityBadge severity={finding.severity} />
          <StatusBadge status={finding.status} />
          {stillOpen ? <span className={styles.statusNote}>hâlâ açık</span> : null}
        </div>
        <p className={styles.detailOrigin}>
          {ORIGIN_LABELS[finding.origin]}
          {finding.cwe_id ? (
            <>
              {' • '}
              <code className={styles.inlineCode}>{finding.cwe_id}</code>
            </>
          ) : null}
          {finding.rule_id ? ` • Kural: ${finding.rule_id}` : ''}
          {finding.rule_pack_version ? ` (kural paketi ${finding.rule_pack_version})` : ''}
        </p>
        <p className={styles.familyContext} data-testid="family-context">
          {familyLine}
        </p>
        {onShowGroup ? (
          <div className={styles.decisionButtons}>
            <Button
              variant="secondary"
              small
              onClick={() => onShowGroup(finding.finding_id)}
            >
              Gruptaki diğer bulgular
            </Button>
          </div>
        ) : null}
      </div>

      <section className={styles.detailSection} aria-labelledby="detail-ne">
        <h3 id="detail-ne" className={styles.detailHeading}>
          Ne
        </h3>
        <p>{finding.description}</p>
        {finding.cwe_id && finding.cwe_title ? (
          <p className={styles.muted}>
            {finding.cwe_id}: {finding.cwe_title}
          </p>
        ) : null}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-nerede">
        <h3 id="detail-nerede" className={styles.detailHeading}>
          Nerede
        </h3>
        <p>
          <code className={styles.inlineCode}>{formatFindingLocation(finding.location, 'full')}</code>
        </p>
        {finding.snippet_masked ? (
          <>
            <pre className={styles.codeBlock} aria-label="Kod kesiti (maskeli)">
              <code>{finding.snippet_masked}</code>
            </pre>
            <p className={styles.muted}>Kod kesiti maskeli gösterilir; sır değerleri gizlenir.</p>
          </>
        ) : null}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-neden">
        <h3 id="detail-neden" className={styles.detailHeading}>
          Neden
        </h3>
        <p>{finding.why ?? 'Bu bulgu için ek açıklama yok.'}</p>
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-kanit">
        <h3 id="detail-kanit" className={styles.detailHeading}>
          Kanıtlı?
        </h3>
        {activeEvidence ? (
          <>
            <p>{ACTIVE_EVIDENCE_SECTION_TITLE}: istek/yanıt özeti ve yeniden üretim adımları.</p>
            <div className={styles.activeEvidencePanel}>
              <div className={styles.activeEvidenceRow}>
                <p className={styles.detailSubLabel}>{ACTIVE_EVIDENCE_REQUEST_LABEL}</p>
                <p className={styles.activeEvidenceCode}>
                  <code>{activeEvidence.requestSummary}</code>
                </p>
              </div>
              <div className={styles.activeEvidenceRow}>
                <p className={styles.detailSubLabel}>{ACTIVE_EVIDENCE_RESPONSE_LABEL}</p>
                <p className={styles.activeEvidenceCode}>
                  <code>{activeEvidence.responseSummary}</code>
                </p>
              </div>
              <div className={styles.activeEvidenceRow}>
                <p className={styles.detailSubLabel}>{ACTIVE_EVIDENCE_STEPS_LABEL}</p>
                <ol className={styles.activeStepList}>
                  {activeEvidence.reproductionSteps.map((step, index) => (
                    <li key={`${step}-${index}`}>{step}</li>
                  ))}
                </ol>
              </div>
              <p className={styles.muted}>{ACTIVE_EVIDENCE_MASK_NOTE}</p>
            </div>
          </>
        ) : dep && exploit ? (
          <>
            <p>
              Pasif tarama bulgusudur; sömürü kanıtı (aktif test) yoktur. Bilinen açık:{' '}
              <code className={styles.inlineCode}>{formatDependencyAdvisory(dep)}</code>
            </p>
            <ul className={styles.numberList}>
              <li>{exploit.kev}</li>
              <li>{exploit.epss}</li>
              {dep.fixed_versions.length > 0 ? (
                <li>Düzeltilmiş sürümler: {dep.fixed_versions.join(', ')}</li>
              ) : null}
            </ul>
          </>
        ) : (
          <p>
            Pasif tarama bulgusudur; kural eşleşmesi dosya ve satırla gösterilir. Sömürü kanıtı
            (aktif test) yoktur.
          </p>
        )}
      </section>

      <section className={styles.detailSection} aria-labelledby="detail-cozum">
        <h3 id="detail-cozum" className={styles.detailHeading}>
          Nasıl düzeltilir
        </h3>
        {finding.fix_guidance ? (
          <>
            <p>{finding.fix_guidance.summary}</p>
            {dep ? <p>Önerilen sürüm: {formatSuggestedVersion(dep)}</p> : null}
            <ol className={styles.numberList}>
              {finding.fix_guidance.steps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
            {finding.fix_guidance.safe_example ? (
              <>
                <p className={styles.detailSubLabel}>Güvenli örnek</p>
                <pre className={styles.codeBlock} aria-label="Güvenli örnek">
                  <code>{finding.fix_guidance.safe_example}</code>
                </pre>
              </>
            ) : null}
          </>
        ) : (
          <p>Bu bulgu için deterministik öneri yok.</p>
        )}
      </section>

      {decision ? (
        <section className={styles.detailSection} aria-labelledby="detail-karar">
          <h3 id="detail-karar" className={styles.detailHeading}>
            Karar
          </h3>
          <DecisionActions
            finding={finding}
            pending={decision.pending}
            onSolve={handleSolve}
            onLeave={() => decision.onLeave(finding.finding_id)}
            onAcceptRisk={() => decision.onAcceptRisk(finding.finding_id)}
            onApplyOwn={handleApplyOwn}
            onUndo={() => decision.onUndo(finding.finding_id)}
          />
          {!decision.aiConnected && guidanceOpen ? (
            <GuidancePanel
              guidance={finding.fix_guidance}
              onClose={() => setGuidanceOpen(false)}
              onApplyOwn={handleApplyOwn}
              idPrefix={`drawer-${finding.finding_id}`}
            />
          ) : null}
        </section>
      ) : null}

      <section className={styles.detailSection} aria-labelledby="detail-gecmis">
        <h3 id="detail-gecmis" className={styles.detailHeading}>
          Karar geçmişi
        </h3>
        {history.length === 0 ? (
          <p className={styles.muted}>Henüz karar yok.</p>
        ) : (
          <ul className={styles.decisionList}>
            {history.map((record) => (
              <li key={record.id}>
                {record.line}
                {record.statusAfterLabel && record.statusAfterLabel !== record.optionLabel ? (
                  <span className={styles.muted}>
                    {' '}
                    → {record.statusAfterLabel}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  );
}
