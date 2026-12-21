/**
 * Severity and status badges: icon + text + border pattern; colour is never
 * the only carrier of meaning (UX §6.1). Status text is always the full fixed
 * dictionary label, never abbreviated.
 */
import type { FindingStatus, Severity } from '../ipc/contract';
import { FINDING_STATUS_LABELS, SEVERITY_LABELS } from '../domain/labels';
import styles from './components.module.css';
import { cx } from './cx';

const SEVERITY_CLASS: Record<Severity, string | undefined> = {
  critical: styles.sevCritical,
  high: styles.sevHigh,
  medium: styles.sevMedium,
  low: styles.sevLow,
  info: styles.sevInfo,
  unknown: styles.sevUnknown,
};

const STATUS_CLASS: Record<FindingStatus, string | undefined> = {
  open: styles.statusOpen,
  untouched_user_decision: styles.statusUntouched,
  risk_accepted: styles.statusRisk,
  fixed_unverified: styles.statusFixedUnverified,
  verified: styles.statusVerified,
};

function SeverityIcon({ severity }: { severity: Severity }) {
  const common = {
    width: 14,
    height: 14,
    viewBox: '0 0 16 16',
    'aria-hidden': true,
    focusable: false,
    className: styles.badgeIcon,
  } as const;
  switch (severity) {
    case 'critical':
      return (
        <svg {...common}>
          <path d="M8 1 L15 8 L8 15 L1 8 Z" fill="currentColor" />
        </svg>
      );
    case 'high':
      return (
        <svg {...common}>
          <path d="M8 2 L14.5 14 H1.5 Z" fill="none" stroke="currentColor" strokeWidth="1.8" />
        </svg>
      );
    case 'medium':
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="1.8" />
          <circle cx="8" cy="8" r="2.2" fill="currentColor" />
        </svg>
      );
    case 'low':
      return (
        <svg {...common}>
          <rect x="2.5" y="2.5" width="11" height="11" fill="none" stroke="currentColor" strokeWidth="1.8" />
        </svg>
      );
    case 'info':
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeDasharray="2 2" />
          <circle cx="8" cy="8" r="1.4" fill="currentColor" />
        </svg>
      );
    default:
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeDasharray="2 2" />
          <path d="M6 6 a2 2 0 1 1 3 1.7 v1.3" fill="none" stroke="currentColor" strokeWidth="1.4" />
          <circle cx="9" cy="11.5" r="0.9" fill="currentColor" />
        </svg>
      );
  }
}

function StatusIcon({ status }: { status: FindingStatus }) {
  const common = {
    width: 14,
    height: 14,
    viewBox: '0 0 16 16',
    'aria-hidden': true,
    focusable: false,
    className: styles.badgeIcon,
  } as const;
  switch (status) {
    case 'open':
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="1.6" />
          <circle cx="8" cy="8" r="2" fill="currentColor" />
        </svg>
      );
    case 'untouched_user_decision':
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="1.6" strokeDasharray="2.5 2" />
          <path d="M5 8 H11" stroke="currentColor" strokeWidth="1.8" />
        </svg>
      );
    case 'risk_accepted':
      return (
        <svg {...common}>
          <rect x="2" y="2" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.4" />
          <rect x="4.5" y="4.5" width="7" height="7" fill="none" stroke="currentColor" strokeWidth="1.4" />
        </svg>
      );
    case 'fixed_unverified':
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="1.4" strokeDasharray="1.5 2" />
          <path d="M5 8.2 L7.2 10.2 L11 6" fill="none" stroke="currentColor" strokeWidth="1.6" />
        </svg>
      );
    case 'verified':
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="6" fill="currentColor" />
          <path d="M5 8.2 L7.2 10.2 L11 6" fill="none" stroke="var(--color-paper)" strokeWidth="1.7" />
        </svg>
      );
  }
}

export function SeverityBadge({ severity }: { severity: Severity }) {
  return (
    <span
      className={cx(styles.badge, SEVERITY_CLASS[severity])}
      data-severity={severity}
    >
      <SeverityIcon severity={severity} />
      <span>{SEVERITY_LABELS[severity]}</span>
    </span>
  );
}

export function StatusBadge({ status }: { status: FindingStatus }) {
  return (
    <span className={cx(styles.badge, STATUS_CLASS[status])} data-status={status}>
      <StatusIcon status={status} />
      <span>{FINDING_STATUS_LABELS[status]}</span>
    </span>
  );
}
