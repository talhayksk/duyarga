import lockupUrl from '../assets/duyarga-lockup-horizontal-brand.svg';
import styles from './components.module.css';

/** Brand lockup (symbol A + outlined wordmark C, brand kit v1.0). */
export function BrandLockup({ height = 28 }: { height?: number }) {
  const width = Math.round((height * 1004) / 256);
  return (
    <img
      src={lockupUrl}
      alt="Duyarga"
      width={width}
      height={height}
      className={styles.brandLockup}
      style={{ height, width }}
    />
  );
}
