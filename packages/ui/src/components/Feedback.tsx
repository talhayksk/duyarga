import type { ReactNode, Ref } from 'react';
import { Button } from './Button';
import styles from './components.module.css';
import { cx } from './cx';

/**
 * Error box (B-26): "what happened + what to do" with a named action.
 * role="alert" so blocking errors are announced assertively. `focusRef`
 * lets a screen move focus to the alert container after an async failure.
 */
export function ErrorBox({
  message,
  title,
  actionLabel,
  onAction,
  children,
  focusRef,
}: {
  message: string;
  title?: string;
  actionLabel?: string;
  onAction?: () => void;
  children?: ReactNode;
  focusRef?: Ref<HTMLDivElement>;
}) {
  return (
    <div ref={focusRef} role="alert" tabIndex={-1} className={styles.errorBox}>
      {title ? <p className={styles.errorTitle}>{title}</p> : null}
      <p>{message}</p>
      {children}
      {actionLabel && onAction ? (
        <div className={styles.btnRow}>
          <Button variant="secondary" onClick={onAction}>
            {actionLabel}
          </Button>
        </div>
      ) : null}
    </div>
  );
}

export function Callout({
  tone = 'info',
  label,
  children,
}: {
  tone?: 'info' | 'warning';
  label?: string;
  children: ReactNode;
}) {
  return (
    <div className={cx(styles.callout, tone === 'warning' ? styles.calloutWarning : styles.calloutInfo)}>
      {label ? <p className={styles.calloutLabel}>{label}</p> : null}
      {children}
    </div>
  );
}

export function EmptyState({
  title,
  actions,
  children,
}: {
  title?: string;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className={styles.emptyState}>
      {title ? <p className={styles.emptyTitle}>{title}</p> : null}
      {children}
      {actions ? <div className={styles.btnRow}>{actions}</div> : null}
    </div>
  );
}
