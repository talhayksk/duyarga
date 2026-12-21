import { PRIVACY_BLOCKS } from '../domain/privacyText';
import styles from './components.module.css';
import { cx } from './cx';

/**
 * The four E-01 privacy blocks (fixed copy, UX §8.5). Used on E-01 and re-read
 * on E-06 (Ayarlar -> Gizlilik).
 */
export function PrivacyNotice({ blockLevel = 2 }: { blockLevel?: 2 | 3 }) {
  const HeadingTag = blockLevel === 2 ? 'h2' : 'h3';
  return (
    <div className={styles.privacyBlocks}>
      {PRIVACY_BLOCKS.map((block) => {
        const headingId = `privacy-block-${block.id}`;
        return (
          <section key={block.id} aria-labelledby={headingId} className={styles.privacyBlock}>
            <HeadingTag id={headingId} className={blockLevel === 2 ? styles.privacyBlockTitle : styles.privacyBlockSubTitle}>
              {block.title}
            </HeadingTag>
            {'paragraphs' in block
              ? block.paragraphs.map((paragraph) => <p key={paragraph}>{paragraph}</p>)
              : null}
            {'items' in block ? (
              <ul className={cx(styles.bulletList)}>
                {block.items.map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            ) : null}
          </section>
        );
      })}
    </div>
  );
}
