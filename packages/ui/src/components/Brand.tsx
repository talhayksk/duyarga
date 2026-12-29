import lockupUrl from '../assets/duyarga-lockup-horizontal-brand.svg';
import symbolUrl from '../assets/duyarga-symbol-brand.svg';
import symbolReversedUrl from '../assets/duyarga-symbol-brand-reversed.svg';
import styles from './components.module.css';
import { cx } from './cx';

/**
 * Compact brand mark (VS-04): approved symbol A + real text "duyarga" in
 * Inter 600. Used in the shell sidebar / icon rail / drawer header and in the
 * onboarding header; never a shrunk horizontal lockup. On dark surfaces the
 * reversed symbol (paper body, amber core) and paper wordmark are used.
 * The symbol is decorative (aria-hidden); the wordmark text is the accessible
 * name "Duyarga" and stays in the accessibility tree even when visually hidden
 * in the 64 px icon rail.
 */
export function BrandMark({
  size = 24,
  tone = 'light',
  className,
}: {
  size?: number;
  tone?: 'light' | 'dark';
  className?: string;
}) {
  return (
    <span className={cx(styles.brandMark, tone === 'dark' && styles.brandMarkDark, className)}>
      <img
        src={tone === 'dark' ? symbolReversedUrl : symbolUrl}
        alt=""
        aria-hidden="true"
        width={size}
        height={size}
        className={styles.brandSymbol}
        style={{ width: size, height: size }}
      />
      <span className={styles.brandWordmark}>duyarga</span>
    </span>
  );
}

/**
 * Full horizontal lockup (symbol A + outlined wordmark C, brand kit v1.0).
 * Brand kit minimum: 240 px wide (62 px high at the 1004:256 ratio); smaller
 * surfaces use `BrandMark` instead.
 */
export function BrandLockup({ height = 64 }: { height?: number }) {
  const resolvedHeight = Math.max(height, 62);
  const width = Math.round((resolvedHeight * 1004) / 256);
  return (
    <img
      src={lockupUrl}
      alt="Duyarga"
      width={width}
      height={resolvedHeight}
      className={styles.brandLockup}
      style={{ height: resolvedHeight, width }}
    />
  );
}
