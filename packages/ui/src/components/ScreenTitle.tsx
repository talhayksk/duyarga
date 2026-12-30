import { useEffect, useRef, type ReactNode } from 'react';
import styles from './components.module.css';

/**
 * Screen heading. Focus moves to the heading when a screen appears so screen
 * readers announce the new screen (UX §6.1 "Sayfa/ekran değişimi").
 *
 * `level={2}` is used by screens nested under a layout heading (Ayarlar h1 →
 * tab → screen h2, #38 UX-15); the heading keeps the same focus target role.
 */
export function ScreenTitle({
  children,
  className,
  id,
  level = 1,
  focus = true,
}: {
  children: ReactNode;
  className?: string;
  /** Optional id so a screen can move focus back to its heading (e.g. after a destructive action). */
  id?: string;
  level?: 1 | 2;
  focus?: boolean;
}) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focus) ref.current?.focus({ preventScroll: true });
  }, [focus]);
  const classes = [styles.screenTitle, level === 2 ? styles.screenTitleSecondary : null, className]
    .filter(Boolean)
    .join(' ');
  if (level === 2) {
    return (
      <h2 ref={ref} id={id} tabIndex={-1} className={classes}>
        {children}
      </h2>
    );
  }
  return (
    <h1 ref={ref} id={id} tabIndex={-1} className={classes}>
      {children}
    </h1>
  );
}
