import { useEffect, useRef, type ReactNode } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { Button } from './Button';
import styles from './components.module.css';

/**
 * Right-side drawer built on React Aria Modal/Dialog: focus trap, Esc to close
 * (isDismissable), focus returns to the trigger on close, dialog labelled by its
 * heading. React Aria enforces modality by hiding outside content from assistive
 * tech; `aria-modal="true"` is added to the dialog element for the ARIA dialog
 * pattern as well.
 */
export function Drawer({
  title,
  eyebrow,
  onClose,
  children,
}: {
  title: string;
  eyebrow?: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const dialogRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    dialog?.setAttribute('aria-modal', 'true');
    // UX §8-6 / #38: opening the drawer focuses its heading (tabIndex=-1),
    // not the first focusable control ("Kapat").
    const heading = dialog?.querySelector('h2') as HTMLElement | null;
    if (heading) {
      heading.setAttribute('tabindex', '-1');
      heading.focus({ preventScroll: true });
    }
  }, []);

  return (
    <ModalOverlay
      className={styles.drawerOverlay}
      isOpen
      isDismissable
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Modal className={styles.drawerModal}>
        <Dialog ref={dialogRef} className={styles.drawerDialog}>
          {({ close }) => (
            <>
              <div className={styles.drawerHeader}>
                <div>
                  {eyebrow ? <p className={styles.drawerEyebrow}>{eyebrow}</p> : null}
                  <Heading slot="title" level={2} tabIndex={-1} className={styles.drawerTitle}>
                    {title}
                  </Heading>
                </div>
                <Button variant="secondary" small onClick={close}>
                  Kapat
                </Button>
              </div>
              <div className={styles.drawerBody}>{children}</div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
