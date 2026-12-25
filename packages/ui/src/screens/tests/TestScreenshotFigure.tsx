/**
 * E-33 — failure-moment screenshot (#17, UX F6b/E-33).
 *
 * Loads the saved screenshot of a failed test result through
 * `tests.screenshot({test_result_id})` and renders it as a responsive image
 * inside a titled figure (data URL; no asset protocol/CSP change):
 *  - loading: role=status "Ekran görüntüsü yükleniyor…";
 *  - loaded: <img alt="Hata anı ekran görüntüsü: <test adı>"> + figcaption;
 *  - error: role=alert message; the saved path line stays below the figure.
 */
import { useTestScreenshot } from '../../app/queries';
import {
  TEST_DETAIL_SCREENSHOT_CAPTION,
  TEST_DETAIL_SCREENSHOT_ERROR,
  TEST_DETAIL_SCREENSHOT_LOADING,
  testScreenshotAlt,
} from '../../domain/tests';
import styles from '../screens.module.css';

export interface TestScreenshotFigureProps {
  resultId: string;
  testName: string;
}

export function TestScreenshotFigure({ resultId, testName }: TestScreenshotFigureProps) {
  const query = useTestScreenshot(resultId);

  return (
    <figure className={styles.testScreenshotFigure} data-testid="test-screenshot-figure">
      <figcaption className={styles.testScreenshotCaption}>
        {TEST_DETAIL_SCREENSHOT_CAPTION}
      </figcaption>
      {query.isPending ? (
        <p
          role="status"
          className={styles.small}
          data-testid="test-screenshot-loading"
        >
          {TEST_DETAIL_SCREENSHOT_LOADING}
        </p>
      ) : query.isError || !query.data ? (
        <p role="alert" className={styles.fieldError} data-testid="test-screenshot-error">
          {TEST_DETAIL_SCREENSHOT_ERROR}
        </p>
      ) : (
        <img
          className={styles.testScreenshotImage}
          src={query.data.dataUrl}
          alt={testScreenshotAlt(testName)}
          data-testid="test-screenshot-image"
        />
      )}
    </figure>
  );
}
