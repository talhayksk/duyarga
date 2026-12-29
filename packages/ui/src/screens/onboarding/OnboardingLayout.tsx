import type { ReactNode } from 'react';
import { BrandMark } from '../../components/Brand';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';

/** Onboarding flow steps (E-01 -> E-02 -> E-03, UX-16). */
export const ONBOARDING_STEPS = ['Gizlilik onayı', 'Çalışma klasörü', 'Proje tanıma'] as const;

export type OnboardingStep = 1 | 2 | 3;

/**
 * 3-step indicator: the current step carries `aria-current="step"` and bold
 * weight; completed steps are marked with a text check glyph (not colour).
 * Under 479 px only "Adım N/3 - <ad>" is shown.
 */
export function OnboardingSteps({ current }: { current: OnboardingStep }) {
  const currentLabel = ONBOARDING_STEPS[current - 1]!;
  return (
    <div className={styles.stepper}>
      <p className={styles.stepperCompact}>{`Adım ${current}/3 - ${currentLabel}`}</p>
      <ol className={styles.stepperList} aria-label="Kurulum adımları">
        {ONBOARDING_STEPS.map((label, index) => {
          const step = (index + 1) as OnboardingStep;
          const done = step < current;
          const active = step === current;
          return (
            <li
              key={label}
              className={cx(
                styles.stepperItem,
                done && styles.stepperDone,
                active && styles.stepperCurrent,
              )}
              aria-current={active ? 'step' : undefined}
            >
              <span className={styles.stepperNumber} aria-hidden="true">
                {done ? '✓' : step}
              </span>
              <span>{label}</span>
              {step < ONBOARDING_STEPS.length ? (
                <span className={styles.stepperArrow} aria-hidden="true">
                  →
                </span>
              ) : null}
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** Full-screen layout for onboarding screens (E-01..E-03): header + step indicator + main landmark. */
export function OnboardingLayout({
  children,
  step,
}: {
  children: ReactNode;
  step?: OnboardingStep;
}) {
  return (
    <div className={styles.onboarding}>
      <header className={styles.onboardingHeader}>
        <BrandMark size={28} />
        {step ? <OnboardingSteps current={step} /> : null}
      </header>
      <main id="main" tabIndex={-1} className={styles.onboardingMain}>
        {children}
      </main>
    </div>
  );
}
