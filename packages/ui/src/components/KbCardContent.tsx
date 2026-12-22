/**
 * B-31 knowledge base status card content (shared by E-14 and E-08).
 * Renders the state-specific headline, version/date/source line, rule pack
 * versions with rule counts and (in the error state) the mapped error detail.
 */
import { kbRulePackListLine, type KbCardModel } from '../ipc/adapters';
import styles from './components.module.css';

export function KbCardContent({ model }: { model: KbCardModel }) {
  return (
    <div className={styles.visuallySpaced} data-kb-state={model.state}>
      <p className={styles.kbHeadline}>{model.headline}</p>
      <p>{model.versionLine}</p>
      <p>{model.rulePackLine}</p>
      <ul className={styles.kbRuleList} aria-label="Kural paketleri">
        {model.rulePackList.map((pack) => (
          <li key={pack.packId}>{kbRulePackListLine(pack)}</li>
        ))}
      </ul>
      {model.state === 'error' && model.errorMessage ? (
        <p className={styles.kbErrorDetail}>{model.errorMessage}</p>
      ) : null}
    </div>
  );
}
