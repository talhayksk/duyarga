/**
 * B-04 finding card (read-only in #02): severity badge + status badge, title
 * (button that opens the E-18 drawer), CWE, location, short description and
 * "Deterministik öneri var". Dependency findings add package/version, advisory
 * id, KEV/EPSS (or "bilinmiyor") and the suggested fixed version.
 * No decision actions are rendered in this pass (#06 adds them).
 */
import type { FindingListItem } from '../../ipc/contract';
import {
  formatDependencyAdvisory,
  formatDependencyExploit,
  formatFindingLocation,
  formatSuggestedVersion,
} from '../../domain/labels';
import { SeverityBadge, StatusBadge } from '../../components/Badges';
import styles from '../screens.module.css';

export function FindingCard({
  finding,
  onOpen,
}: {
  finding: FindingListItem;
  onOpen: (findingId: string) => void;
}) {
  const titleId = `finding-title-${finding.finding_id}`;
  const dep = finding.dependency;
  const exploit = dep ? formatDependencyExploit(dep) : null;

  return (
    <article className={styles.findingCard} aria-labelledby={titleId}>
      <div className={styles.findingBadges}>
        <SeverityBadge severity={finding.severity} />
        <StatusBadge status={finding.status} />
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
    </article>
  );
}
