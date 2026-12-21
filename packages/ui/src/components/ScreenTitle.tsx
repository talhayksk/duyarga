import { useEffect, useRef, type ReactNode } from 'react';
import styles from './components.module.css';

/**
 * Screen heading. Focus moves to the heading when a screen appears so screen
 * readers announce the new screen (UX §6.1 "Sayfa/ekran değişimi").
 */
export function ScreenTitle({ children, className }: { children: ReactNode; className?: string }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
  }, []);
  return (
    <h1 ref={ref} tabIndex={-1} className={[styles.screenTitle, className].filter(Boolean).join(' ')}>
      {children}
    </h1>
  );
}
