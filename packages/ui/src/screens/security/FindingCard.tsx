/**
 * B-04 finding card: severity badge + status badge (+ "hâlâ açık" note),
 * optional bulk-selection checkbox, title (button that opens the E-18 drawer),
 * CWE, location, description, deterministic guidance hint and the B-07
 * decision actions (#06). "Çöz" without an AI key opens the deterministic
 * guidance panel inside the card (no file is touched).
 */
import { useState } from 'react';
import type { FindingListItem } from '../../ipc/contract';
import {
  ORIGIN_LABELS,
  formatDependencyAdvisory,
  formatDependencyExploit,
  formatFindingLocation,
  formatSuggestedVersion,
} from '../../domain/labels';
import { SeverityBadge, StatusBadge } from '../../components/Badges';
import { DecisionActions } from './DecisionActions';
import { GuidancePanel } from './GuidancePanel';
import styles from '../screens.module.css';

export interface FindingCardDecisionProps {
  aiConnected: boolean;
  pending: boolean;
  selected: boolean;
  onSelect: (findingId: string, selected: boolean) => void;
  onSolve: (findingId: string) => void;
  onLeave: (findingId: string) => void;
  onAcceptRisk: (findingId: string) => void;
  onApplyOwn: (findingId: string) => void;
  onUndo: (findingId: string) => void;
}

export function FindingCard({
  finding,
  onOpen,
  decision,
}: {
  finding: FindingListItem;
  onOpen: (findingId: string) => void;
  decision?: FindingCardDecisionProps;
}) {
  const [guidanceOpen, setGuidanceOpen] = useState(false);
  const titleId = `finding-title-${finding.finding_id}`;
  const dep = finding.dependency;
  const exploit = dep ? formatDependencyExploit(dep) : null;
  const stillOpen = finding.status === 'open' && finding.status_note === 'hâlâ açık';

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
    <article className={styles.findingCard} aria-labelledby={titleId}>
      <div className={styles.findingHeader} data-testid="finding-card-header">
        <div className={styles.findingBadges}>
          <SeverityBadge severity={finding.severity} />
          <StatusBadge status={finding.status} />
          {finding.origin === 'active' ? (
            <span className={styles.originTag} data-testid="finding-origin-active">
              {ORIGIN_LABELS.active}
            </span>
          ) : null}
          {stillOpen ? <span className={styles.statusNote}>hâlâ açık</span> : null}
        </div>
        {decision ? (
          <label className={styles.cardSelect}>
            <input
              type="checkbox"
              className={styles.checkbox}
              checked={decision.selected}
              onChange={(event) => decision.onSelect(finding.finding_id, event.target.checked)}
              aria-label={`Seç: ${finding.title}`}
            />
            <span aria-hidden="true">Seç</span>
          </label>
        ) : null}
      </div>

      <h3 id={titleId} className={styles.findingTitle}>
        <button
          type="button"
          className={styles.findingTitleButton}
          onClick={() => onOpen(finding.finding_id)}
          aria-haspopup="dialog"
        >
          {finding.title}
        </button>
      </h3>

      <p className={styles.findingMeta}>
        {finding.cwe_id ? (
          <span>
            <code className={styles.inlineCode}>{finding.cwe_id}</code>
          </span>
        ) : null}
        <span>{formatFindingLocation(finding.location, 'short')}</span>
        {dep ? <span>{formatDependencyAdvisory(dep)}</span> : null}
        {dep ? <span>önerilen {formatSuggestedVersion(dep)}</span> : null}
      </p>

      {exploit ? (
        <p className={styles.depExploit}>
          <span>{exploit.kev}</span>
          <span>{exploit.epss}</span>
        </p>
      ) : null}

      <p className={styles.findingDesc}>{finding.description}</p>

      {finding.fix_guidance ? (
        <p className={styles.findingHint}>Deterministik öneri var</p>
      ) : null}

      {decision ? (
        <DecisionActions
          finding={finding}
          pending={decision.pending}
          onSolve={handleSolve}
          onLeave={() => decision.onLeave(finding.finding_id)}
          onAcceptRisk={() => decision.onAcceptRisk(finding.finding_id)}
          onApplyOwn={handleApplyOwn}
          onUndo={() => decision.onUndo(finding.finding_id)}
        />
      ) : null}

      {decision && !decision.aiConnected && guidanceOpen ? (
        <GuidancePanel
          guidance={finding.fix_guidance}
          onClose={() => setGuidanceOpen(false)}
          onApplyOwn={handleApplyOwn}
          idPrefix={finding.finding_id}
        />
      ) : null}
    </article>
  );
}
