/**
 * Centered modal dialog built on React Aria Modal/Dialog (shared approval
 * pattern, UX §2.3 / B-01):
 *  - focus starts on the heading (`tabIndex={-1}`), never on the primary button;
 *  - Tab/Shift+Tab stay inside the dialog (React Aria modality);
 *  - Esc / overlay dismiss calls `onClose` (the caller maps it to "Vazgeç");
 *  - no timeout, never closes on its own;
 *  - `aria-modal="true"` is set explicitly for the ARIA dialog pattern.
 */
import { useEffect, useRef, type ReactNode } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import styles from './components.module.css';
import { cx } from './cx';

/**
 * Remembers the last focused element outside any dialog so a chain of modals
 * (E-13 → preparing → E-20 → E-21) restores focus to the original trigger
 * when the flow closes, instead of a heading from a dialog that unmounted.
 */
let lastDialogTrigger: HTMLElement | null = null;

function captureReturnFocus(): HTMLElement | null {
  const active =
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
  if (active && !active.closest('[role="dialog"]')) {
    lastDialogTrigger = active;
    return active;
  }
  return lastDialogTrigger;
}

export function ModalDialog({
  title,
  eyebrow,
  children,
  footer,
  onClose,
  dismissable = true,
  className,
  describedBy,
}: {
  title: string;
  eyebrow?: string;
  children: ReactNode;
  footer?: ReactNode;
  onClose: () => void;
  /** When false, Esc/outside click do not call onClose (e.g. while an approval is in flight). */
  dismissable?: boolean;
  className?: string;
  /** Optional ids of describing content (e.g. E-13 destination line + CLI note). */
  describedBy?: string;
}) {
  const headingRef = useRef<HTMLHeadingElement>(null);
  const dialogRef = useRef<HTMLElement | null>(null);
  // Captured during the first render, before React Aria moves focus into the dialog.
  const returnFocusRef = useRef<HTMLElement | null>(captureReturnFocus());

  useEffect(() => {
    dialogRef.current?.setAttribute('aria-modal', 'true');
    headingRef.current?.focus();
    return () => {
      const target = returnFocusRef.current;
      if (target && target.isConnected) target.focus();
    };
  }, []);

  return (
    <ModalOverlay
      className={styles.modalOverlay}
      isOpen
      isDismissable={dismissable}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Modal className={cx(styles.modal, className)}>
        <Dialog ref={dialogRef} aria-describedby={describedBy} className={styles.modalDialog}>
          <div className={styles.modalHeader}>
            {eyebrow ? <p className={styles.modalEyebrow}>{eyebrow}</p> : null}
            <Heading slot="title" level={2} tabIndex={-1} ref={headingRef} className={styles.modalTitle}>
              {title}
            </Heading>
          </div>
          <div className={styles.modalBody}>{children}</div>
          {footer ? <div className={styles.modalFooter}>{footer}</div> : null}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
