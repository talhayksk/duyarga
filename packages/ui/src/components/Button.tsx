import type { ButtonHTMLAttributes, ReactNode } from 'react';
import styles from './components.module.css';
import { cx } from './cx';

type Variant = 'primary' | 'secondary' | 'danger' | 'link';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  small?: boolean;
  children: ReactNode;
}

const VARIANT_CLASS: Record<Variant, string | undefined> = {
  primary: styles.btnPrimary,
  secondary: styles.btnSecondary,
  danger: styles.btnDanger,
  link: styles.btnLink,
};

/** Native button with the brand's target size (>=44px) and visible focus ring. */
export function Button({
  variant = 'secondary',
  small = false,
  className,
  type = 'button',
  children,
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cx(styles.btn, VARIANT_CLASS[variant], small && styles.btnSmall, className)}
      {...rest}
    >
      {children}
    </button>
  );
}
