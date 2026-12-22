/**
 * E-18 "Çöz" without an AI key: deterministic fix guidance panel (UX §8.5).
 * Nothing is sent and no file is touched; [AI anahtarı bağla] opens E-07,
 * [Kendi önerimi uygula] stays disabled ("yakında", ticket #09).
 */
import { useNavigate } from 'react-router-dom';
import type { FixGuidance } from '../../ipc/contract';
import {
  DECISION_LABELS,
  GUIDANCE_PANEL_TITLE,
  OWN_PROPOSAL_SOON,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import styles from '../screens.module.css';

export function GuidancePanel({
  guidance,
  onClose,
  idPrefix,
}: {
  guidance: FixGuidance | null;
  onClose: () => void;
  idPrefix: string;
}) {
  const navigate = useNavigate();
  const reasonId = `guidance-own-reason-${idPrefix}`;
  return (
    <section
      className={styles.guidancePanel}
      aria-label="Deterministik düzeltme yönlendirmesi"
      data-testid={`guidance-panel-${idPrefix}`}
    >
      <p className={styles.guidanceTitle}>{GUIDANCE_PANEL_TITLE}</p>
      {guidance ? (
        <>
          <p>{guidance.summary}</p>
          {guidance.steps.length > 0 ? (
            <ol className={styles.numberList}>
              {guidance.steps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          ) : null}
          {guidance.safe_example ? (
            <>
              <p className={styles.detailSubLabel}>Güvenli örnek</p>
              <pre className={styles.codeBlock} aria-label="Güvenli örnek">
                <code>{guidance.safe_example}</code>
              </pre>
            </>
          ) : null}
        </>
      ) : (
        <p>Bu bulgu için deterministik öneri yok.</p>
      )}
      <div className={styles.decisionButtons}>
        <Button variant="primary" small onClick={() => navigate('/settings/ai')}>
          AI anahtarı bağla
        </Button>
        <Button variant="secondary" small disabled aria-describedby={reasonId}>
          {DECISION_LABELS.applyOwn} <span className={styles.soonTag}>yakında</span>
        </Button>
        <Button variant="secondary" small onClick={onClose}>
          Kapat
        </Button>
      </div>
      <p id={reasonId} className={styles.small}>
        {OWN_PROPOSAL_SOON}
      </p>
    </section>
  );
}
