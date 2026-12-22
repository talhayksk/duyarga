/**
 * B-02 diff viewer (E-20). Colour is never the only carrier of meaning (UX
 * §6.1): every line carries a `+`/`−`/space marker, a screen-reader word
 * ("Eklendi:", "Çıkarıldı:", "Bağlam:") and a border pattern; the table has a
 * caption and column headers.
 */
import type { FixFileView } from '../../ipc/adapters';
import { FIX_EMPTY_DIFF_COPY } from '../../domain/decisions';
import styles from '../screens.module.css';

function changeTypeLabel(changeType: string | null): string | null {
  if (changeType === 'new' || changeType === 'create' || changeType === 'add') return 'yeni dosya';
  if (changeType === 'delete' || changeType === 'remove') return 'dosya silme';
  if (changeType === 'modify' || changeType === 'edit') return 'değişiklik';
  return changeType;
}

export function DiffViewer({ files }: { files: FixFileView[] }) {
  if (files.length === 0) {
    return <p>{FIX_EMPTY_DIFF_COPY}</p>;
  }
  return (
    <div className={styles.diffFiles} data-testid="diff-viewer">
      {files.map((file) => {
        const typeLabel = changeTypeLabel(file.changeType);
        const lineLabel = (oldLine: number | null, newLine: number | null): string => {
          if (oldLine !== null) return `Eski ${oldLine}`;
          if (newLine !== null) return `Yeni ${newLine}`;
          return '';
        };
        return (
          <section
            key={file.path}
            className={styles.diffFile}
            aria-label={`${file.path} değişiklikleri`}
          >
            <div className={styles.diffFileHeader}>
              <code>{file.path}</code>
              {typeLabel ? <span>{typeLabel}</span> : null}
              <span className={styles.diffCounts}>{`+${file.added} −${file.removed}`}</span>
            </div>
            <table className={styles.diffTable}>
              <caption className="sr-only">{`${file.path} için satır satır diff`}</caption>
              <thead className="sr-only">
                <tr>
                  <th scope="col">İşaret</th>
                  <th scope="col">Satır</th>
                </tr>
              </thead>
              <tbody>
                {file.lines.map((line, index) => (
                  <tr
                    key={`${file.path}-${index}`}
                    data-kind={line.kind}
                    className={
                      line.kind === 'add'
                        ? styles.diffLineAdd
                        : line.kind === 'del'
                          ? styles.diffLineDel
                          : styles.diffLineContext
                    }
                  >
                    <th scope="row" className={styles.diffMarkerCell}>
                      <span aria-hidden="true">{line.marker}</span>
                      <span className="sr-only">{`${line.spokenKind}:`}</span>
                      <span className={styles.diffCounts}>
                        {' '}
                        {lineLabel(line.oldLine, line.newLine)}
                      </span>
                    </th>
                    <td className={styles.diffTextCell}>
                      <code>{line.text}</code>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        );
      })}
    </div>
  );
}
