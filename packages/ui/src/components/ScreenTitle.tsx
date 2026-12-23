import { useEffect, useRef, type ReactNode } from 'react';
import styles from './components.module.css';

/**
 * Screen heading. Focus moves to the heading when a screen appears so screen
 * readers announce the new screen (UX §6.1 "Sayfa/ekran değişimi").
 */
export function ScreenTitle({
  children,
  className,
  id,
}: {
  children: ReactNode;
  className?: string;
  /** Optional id so a screen can move focus back to its heading (e.g. after a destructive action). */
  id?: string;
}) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
  }, []);
  return (
    <h1
      ref={ref}
      id={id}
      tabIndex={-1}
      className={[styles.screenTitle, className].filter(Boolean).join(' ')}
    >
      {children}
    </h1>
  );
}
