/**
 * B-07 decision selector (E-17 card + E-18 drawer, #06/#09): "Çöz", "Öyle
 * kalsın / Dokunma", "Kendi önerimi uygula" (opens E-19, #09) and "Risk kabul
 * edildi olarak işaretle"; plus the inline status explanation and
 * [Kararı geri al] for file-non-changing decisions.
 */
import type { FindingListItem } from '../../ipc/contract';
import {
  DECISION_HINTS,
  DECISION_LABELS,
  LEAVE_EXPLANATION,
  RISK_ACCEPT_EXPLANATION,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import styles from '../screens.module.css';

export interface DecisionActionsProps {
  finding: Pick<FindingListItem, 'finding_id' | 'status'>;
  pending: boolean;
  onSolve: () => void;
  onLeave: () => void;
  onAcceptRisk: () => void;
  onApplyOwn: () => void;
  onUndo: () => void;
}

export function DecisionActions({
  finding,
  pending,
  onSolve,
  onLeave,
  onAcceptRisk,
  onApplyOwn,
  onUndo,
}: DecisionActionsProps) {
  const id = finding.finding_id;
  const hintsId = `decision-hints-${id}`;
  const showUndo =
    finding.status === 'untouched_user_decision' || finding.status === 'risk_accepted';

  return (
    <div className={styles.decisionBar} role="group" aria-label="Bulgu kararı">
      <div className={styles.decisionButtons}>
        <Button
          variant="primary"
          small
          onClick={onSolve}
          disabled={pending}
          aria-describedby={`decision-hint-solve-${id}`}
        >
          {DECISION_LABELS.solve}
        </Button>
        <Button
          variant="secondary"
          small
          onClick={onLeave}
          disabled={pending}
          aria-describedby={`decision-hint-leave-${id}`}
        >
          {DECISION_LABELS.leave}
        </Button>
        <Button
          variant="secondary"
          small
          onClick={onAcceptRisk}
          disabled={pending}
          aria-describedby={`decision-hint-risk-${id}`}
        >
          {DECISION_LABELS.acceptRisk}
        </Button>
        <Button
          variant="secondary"
          small
          onClick={onApplyOwn}
          disabled={pending}
          aria-describedby={`decision-hint-own-${id}`}
        >
          {DECISION_LABELS.applyOwn}
        </Button>
        {showUndo ? (
          <Button variant="secondary" small onClick={onUndo} disabled={pending}>
            {DECISION_LABELS.undo}
          </Button>
        ) : null}
      </div>

      {pending ? (
        <p role="status" className={styles.small}>
          Kaydediliyor…
        </p>
      ) : null}

      {finding.status === 'untouched_user_decision' ? (
        <p role="status" className={styles.small}>
          {LEAVE_EXPLANATION}
        </p>
      ) : null}
      {finding.status === 'risk_accepted' ? (
        <p className={styles.small}>{RISK_ACCEPT_EXPLANATION}</p>
      ) : null}

      {/* #38 UX-09: the four-line explanation stays as the buttons' accessible
          description (aria-describedby) instead of repeating on every card. */}
      <ul id={hintsId} className="sr-only" aria-label="Karar seçenekleri açıklamaları">
        <li id={`decision-hint-solve-${id}`}>
          <strong>{DECISION_LABELS.solve}:</strong> {DECISION_HINTS.solve}
        </li>
        <li id={`decision-hint-leave-${id}`}>
          <strong>{DECISION_LABELS.leave}:</strong> {DECISION_HINTS.leave}
        </li>
        <li id={`decision-hint-own-${id}`}>
          <strong>{DECISION_LABELS.applyOwn}:</strong> {DECISION_HINTS.applyOwn}
        </li>
        <li id={`decision-hint-risk-${id}`}>
          <strong>{DECISION_LABELS.acceptRisk}:</strong> {DECISION_HINTS.acceptRisk}
        </li>
      </ul>
    </div>
  );
}
