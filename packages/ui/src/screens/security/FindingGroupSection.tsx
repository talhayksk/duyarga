/**
 * Collapsible finding-family group header (architecture §14.1 / §14.3-b,
 * E-17 / E-18 / E-25; E-30 reuses the same header pattern).
 *
 * - `<section aria-labelledby>` + `<h2>` group heading; card headings stay h3.
 * - Expandable groups (count > 1) use a native `<button>` with
 *   `aria-expanded` + `aria-controls` and a fully spoken accessible name:
 *   "<aile>, N bulgu, en yüksek <Önem>, açık|daraltılmış".
 * - Single-finding groups have no toggle; the heading and the finding stay visible.
 * - Collapsed content is removed from the DOM (`hidden` wrapper, no children).
 * - Counts are carried by text, never by colour alone.
 * - Bulk selection: "Gruptakileri seç" checkbox with indeterminate support.
 */
import { useEffect, useId, useRef, type ReactNode } from 'react';
import type { FindingStatus, Severity } from '../../ipc/contract';
import { SeverityBadge } from '../../components/Badges';
import {
  findingCountLabel,
  formatSeverityDistribution,
  formatStatusDistribution,
  hasNonOpenStatus,
  type SeverityCounts,
} from '../../domain/findingFamilies';
import { GROUP_SELECT_ALL, groupToggleAccessibleName } from '../../domain/findings';
import styles from '../screens.module.css';

export interface GroupSectionData {
  key: string;
  title: string;
  count: number;
  highestSeverity: Severity | null;
  severityCounts?: SeverityCounts | null;
  statusCounts?: Record<FindingStatus, number> | null;
}

export interface GroupSelectProps {
  selectedCount: number;
  onToggle: (checked: boolean) => void;
}

export interface FindingGroupSectionProps {
  /** Prefix for DOM ids (`<prefix>-heading-<key>` can be focused by the screen). */
  idPrefix: string;
  group: GroupSectionData;
  expanded: boolean;
  /** Absent for single-finding / non-collapsible groups. */
  onToggle?: () => void;
  showStatusSummary?: boolean;
  showDistribution?: boolean;
  selectable?: GroupSelectProps;
  /** Overrides the visible count text (e.g. "2 kaldı" on E-30); default "N bulgu". */
  countLabel?: string;
  /** Overrides the spoken accessible name (E-30 style). */
  accessibleName?: string;
  children: ReactNode;
}

export function GroupSelectCheckbox({
  group,
  selectable,
}: {
  group: GroupSectionData;
  selectable: GroupSelectProps;
}) {
  const ref = useRef<HTMLInputElement>(null);
  const id = useId();
  const checked = selectable.selectedCount === group.count && group.count > 0;
  const partial = selectable.selectedCount > 0 && selectable.selectedCount < group.count;

  useEffect(() => {
    if (ref.current) ref.current.indeterminate = partial;
  }, [partial]);

  return (
    <label className={styles.groupSelect} htmlFor={id}>
      <input
        id={id}
        ref={ref}
        type="checkbox"
        className={styles.checkbox}
        checked={checked}
        onChange={(event) => selectable.onToggle(event.target.checked)}
        aria-label={`${GROUP_SELECT_ALL}: ${group.title}`}
      />
      <span aria-hidden="true">{GROUP_SELECT_ALL}</span>
    </label>
  );
}

export function FindingGroupSection({
  idPrefix,
  group,
  expanded,
  onToggle,
  showStatusSummary = true,
  showDistribution = true,
  selectable,
  countLabel,
  accessibleName,
  children,
}: FindingGroupSectionProps) {
  const headingId = `${idPrefix}-heading-${group.key}`;
  const contentId = `${idPrefix}-content-${group.key}`;
  const collapsible = typeof onToggle === 'function';
  const shownCount = countLabel ?? findingCountLabel(group.count);
  const severityDistribution =
    showDistribution && group.severityCounts ? formatSeverityDistribution(group.severityCounts) : '';
  const statusLine =
    showStatusSummary && hasNonOpenStatus(group.statusCounts ?? null)
      ? formatStatusDistribution(group.statusCounts ?? null)
      : '';
  const meta = [severityDistribution, statusLine].filter((part) => part !== '').join(' · ');
  const spokenName =
    accessibleName ??
    groupToggleAccessibleName(
      {
        key: group.key,
        title: group.title,
        count: group.count,
        highestSeverity: group.highestSeverity,
        severityCounts: group.severityCounts ?? {
          critical: 0,
          high: 0,
          medium: 0,
          low: 0,
          info: 0,
          unknown: 0,
        },
        statusCounts: group.statusCounts ?? {
          open: 0,
          untouched_user_decision: 0,
          risk_accepted: 0,
          fixed_unverified: 0,
          verified: 0,
        },
        items: [],
      },
      expanded,
    );
  const headerText = (
    <>
      {collapsible ? (
        <span className={styles.groupChevron} aria-hidden="true">
          {expanded ? '▾' : '▸'}
        </span>
      ) : null}
      <span className={styles.groupTitleText}>{group.title}</span>{' '}
      <span className={styles.groupCount}>{shownCount}</span>
      {group.highestSeverity ? <SeverityBadge severity={group.highestSeverity} /> : null}
    </>
  );

  return (
    <section className={styles.groupSection} aria-labelledby={headingId}>
      <div className={styles.groupHeader}>
        {collapsible ? (
          <h2 className={styles.groupHeading}>
            <button
              id={headingId}
              type="button"
              className={styles.groupToggle}
              aria-expanded={expanded}
              aria-controls={contentId}
              aria-label={spokenName}
              onClick={onToggle}
            >
              {headerText}
            </button>
          </h2>
        ) : (
          <h2
            id={headingId}
            className={`${styles.groupHeading} ${styles.groupHeadingStatic}`}
            tabIndex={-1}
          >
            {headerText}
          </h2>
        )}
        {selectable && group.count > 1 ? (
          <GroupSelectCheckbox group={group} selectable={selectable} />
        ) : null}
      </div>
      {meta !== '' ? <p className={styles.groupMeta}>{meta}</p> : null}
      <div id={contentId} hidden={collapsible ? !expanded : undefined}>
        {!collapsible || expanded ? children : null}
      </div>
    </section>
  );
}
