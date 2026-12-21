import type { ReactNode } from 'react';
import { BrandLockup } from '../../components/Brand';
import styles from '../screens.module.css';

/** Full-screen layout for onboarding screens (E-01..E-03): header + main landmark. */
export function OnboardingLayout({ children }: { children: ReactNode }) {
  return (
    <div className={styles.onboarding}>
      <header className={styles.onboardingHeader}>
        <BrandLockup height={26} />
      </header>
      <main id="main" tabIndex={-1} className={styles.onboardingMain}>
        {children}
      </main>
    </div>
  );
}
