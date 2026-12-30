/**
 * E-12 — Kanıt raporu (evidence report) + export (#10, UX F9 / G4).
 *
 *  - Session selector derived from the existing scan list (`scan.list` via the
 *    shell); the session from navigation (`?session=<id>`) or the latest
 *    completed scan is preselected.
 *  - `reports.preview({session_id})` → table of contents + section preview.
 *    Only sections with real session data render; absent/empty sections are
 *    hidden (the adapter drops them too).
 *  - Trust note: report is generated on this device, never sent anywhere,
 *    secrets are masked and the AI key is never part of it.
 *  - Format select PDF / HTML / Markdown (a format the core reports
 *    unsupported is disabled with a visible reason).
 *  - [Dışa aktar]: inside Tauri the OS save dialog picks the location
 *    (`native.saveFile`), in browser/mock preview a labelled target-path input
 *    is shown; then `reports.export({session_id, format, target_path,
 *    overwrite?})`. Success shows "Rapor kaydedildi: <konum>"; target-exists
 *    asks before overwriting; write/generation errors are mapped to Turkish.
 *  - Empty state (no session yet) + [Taramayı başlat].
 */
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import type { ReportItemView, ReportTableView, ShellData } from '../../ipc/adapters';
import {
  errorCode,
  errorMessage,
  formatBytes,
  reportExportErrorMessage,
  toReportExportView,
} from '../../ipc/adapters';
import type { ReportFormat } from '../../ipc/contract';
import { useIpc } from '../../app/ipcContext';
import { useReportPreview, useStartScan } from '../../app/queries';
import { formatDateTime } from '../../domain/format';
import {
  REPORT_CHANGE_LOCATION,
  REPORT_EMPTY_COPY,
  REPORT_EXPORTING,
  REPORT_EXPORTING_BUTTON,
  REPORT_EXPORT_BUTTON,
  REPORT_FORMAT_LABEL,
  REPORT_PDF_UNSUPPORTED_NOTE,
  REPORT_FORMAT_UNSUPPORTED_NOTE,
  REPORT_PREVIEW_LABEL,
  REPORT_PREVIEW_LOADING,
  REPORT_RETRY,
  REPORT_SCREEN_TITLE,
  REPORT_SELECT_LABEL,
  REPORT_TARGET_LABEL,
  REPORT_TARGET_PLACEHOLDER,
  REPORT_TARGET_REQUIRED,
  REPORT_TOC_LABEL,
  REPORT_TRUST_NOTE,
  REPORT_OVERWRITE_CANCEL,
  REPORT_OVERWRITE_CONFIRM,
  REPORT_OVERWRITE_TITLE,
  REPORT_SAVE_CANCELLED,
  REPORT_FORMATS,
  formatGroupSummary,
  reportGroupHeading,
  reportTocCounts,
  buildReportFileStem,
  buildReportSessionOptions,
  defaultReportTargetPath,
  pickReportSession,
  reportFormatFilter,
  reportFormatOption,
  reportOverwriteBody,
  reportSavedMessage,
  replaceReportExtension,
  suggestedReportFileName,
} from '../../domain/report';
import { useAppStore } from '../../state/appStore';
import { Button } from '../../components/Button';
import { EmptyState, ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { ScreenTitle } from '../../components/ScreenTitle';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

type ExportStatus =
  | { phase: 'idle' }
  | { phase: 'exporting' }
  | { phase: 'saved'; location: string; bytes: number; fileName: string }
  | { phase: 'error'; message: string; kind: 'write' | 'target' | 'format' | 'generation' };

export function EvidenceReportScreen({ shell }: { shell: ShellData }) {
  const { client, native } = useIpc();
  const [searchParams] = useSearchParams();
  const requestedSession = searchParams.get('session');
  const { start: startScan } = useStartScan();
  const setAnnouncement = useAppStore((s) => s.setAnnouncement);

  const sessionOptions = useMemo(
    () => buildReportSessionOptions(shell.scans, shell.activeWorkspace),
    [shell.scans, shell.activeWorkspace],
  );
  const [sessionId, setSessionId] = useState<string | null>(() =>
    pickReportSession(requestedSession, shell.scans, sessionOptions),
  );
  const selectedSessionId =
    sessionId && sessionOptions.some((option) => option.sessionId === sessionId)
      ? sessionId
      : pickReportSession(null, shell.scans, sessionOptions);

  const previewQuery = useReportPreview(selectedSessionId);
  const preview = previewQuery.data ?? null;

  const [formatChoice, setFormatChoice] = useState<ReportFormat | null>(null);
  const [targetPath, setTargetPath] = useState<string | null>(null);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [status, setStatus] = useState<ExportStatus>({ phase: 'idle' });
  const [overwritePath, setOverwritePath] = useState<string | null>(null);
  const lastTargetRef = useRef<string | null>(null);
  const pathInputRef = useRef<HTMLInputElement>(null);

  // Reset export state when the selected session changes.
  useEffect(() => {
    setFormatChoice(null);
    setTargetPath(null);
    setFieldError(null);
    setNotice(null);
    setStatus({ phase: 'idle' });
    setOverwritePath(null);
    lastTargetRef.current = null;
  }, [selectedSessionId]);

  const useSaveDialog = native.available && typeof native.saveFile === 'function';

  if (sessionOptions.length === 0 || selectedSessionId === null) {
    return (
      <div className={styles.page}>
        <ScreenTitle>{REPORT_SCREEN_TITLE}</ScreenTitle>
        <EmptyState
          actions={
            <Button variant="primary" onClick={() => void startScan()}>
              Taramayı başlat
            </Button>
          }
        >
          <p className={styles.lead}>{REPORT_EMPTY_COPY}</p>
        </EmptyState>
      </div>
    );
  }

  const formats = preview?.formats ?? [];
  const supportedFormats = formats.filter((f) => f.supported);
  const defaultFormat: ReportFormat =
    formats.find((f) => f.format === 'pdf')?.supported === true
      ? 'pdf'
      : (supportedFormats[0]?.format ?? 'html');
  const format: ReportFormat =
    formatChoice !== null && formats.some((f) => f.format === formatChoice && f.supported)
      ? formatChoice
      : defaultFormat;

  const content = preview;
  const suggestedStem =
    content?.suggestedFileName ||
    buildReportFileStem(new Date(), content?.workspaceName || shell.activeWorkspace?.name || 'Proje');
  const suggestedFileName = suggestedReportFileName(suggestedStem, format);
  const defaultTargetPath = defaultReportTargetPath(suggestedFileName);
  const effectiveTargetPath = targetPath ?? defaultTargetPath;
  const exporting = status.phase === 'exporting';

  const unsupportedFormats = formats.filter((f) => !f.supported);
  const formatReasonIds = unsupportedFormats.map((f) => `report-format-reason-${f.format}`);
  const formatDescribedBy =
    formatReasonIds.length > 0 ? ['report-format-hint', ...formatReasonIds].join(' ') : 'report-format-hint';

  function handleFormatChange(next: ReportFormat) {
    setFormatChoice(next);
    if (targetPath !== null) setTargetPath(replaceReportExtension(targetPath, next));
    setFieldError(null);
    setNotice(null);
    if (status.phase !== 'exporting') setStatus({ phase: 'idle' });
  }

  async function exportTo(target: string, overwrite: boolean) {
    if (!content || !selectedSessionId) return;
    setNotice(null);
    setFieldError(null);
    setOverwritePath(null);
    setStatus({ phase: 'exporting' });
    try {
      const raw = await client.request('reports.export', {
        session_id: selectedSessionId,
        format,
        target_path: target,
        ...(overwrite ? { overwrite: true } : {}),
      });
      const result = toReportExportView(raw);
      if (!result) {
        setStatus({
          phase: 'error',
          message: errorMessage({ code: 'INTERNAL_ERROR' }),
          kind: 'generation',
        });
        return;
      }
      lastTargetRef.current = result.targetPath;
      setStatus({
        phase: 'saved',
        location: result.targetPath,
        bytes: result.bytes,
        fileName: result.fileName,
      });
    } catch (error) {
      const code = errorCode(error);
      if (code === 'REPORT_TARGET_EXISTS') {
        lastTargetRef.current = target;
        setStatus({ phase: 'idle' });
        setOverwritePath(target);
        return;
      }
      const kind: 'write' | 'target' | 'format' | 'generation' =
        code === 'REPORT_WRITE_FAILED'
          ? 'write'
          : code === 'REPORT_TARGET_INVALID'
            ? 'target'
            : code === 'REPORT_FORMAT_UNSUPPORTED'
              ? 'format'
              : 'generation';
      setStatus({ phase: 'error', message: reportExportErrorMessage(error), kind });
    }
  }

  async function beginExport() {
    if (!content || exporting) return;
    if (useSaveDialog && native.saveFile) {
      let picked: string | null = null;
      try {
        picked = await native.saveFile({
          defaultPath: suggestedFileName,
          filters: [reportFormatFilter(format)],
        });
      } catch {
        setStatus({
          phase: 'error',
          message: errorMessage({ code: 'INTERNAL_ERROR' }),
          kind: 'generation',
        });
        return;
      }
      if (picked === null) {
        setStatus({ phase: 'idle' });
        setNotice(REPORT_SAVE_CANCELLED);
        setAnnouncement(REPORT_SAVE_CANCELLED);
        return;
      }
      lastTargetRef.current = picked;
      await exportTo(picked, false);
      return;
    }
    const typed = effectiveTargetPath.trim();
    if (typed === '') {
      setFieldError(REPORT_TARGET_REQUIRED);
      pathInputRef.current?.focus();
      return;
    }
    await exportTo(typed, false);
  }

  async function retryExport() {
    if (useSaveDialog && native.saveFile) {
      const last = lastTargetRef.current;
      if (last) await exportTo(last, false);
      else await beginExport();
      return;
    }
    await beginExport();
  }

  async function changeLocation() {
    if (useSaveDialog && native.saveFile) {
      await beginExport();
      return;
    }
    pathInputRef.current?.focus();
  }

  return (
    <div className={styles.page}>
      <div className={styles.stackSm}>
        <ScreenTitle>{REPORT_SCREEN_TITLE}</ScreenTitle>
        <p className={styles.muted}>{REPORT_TRUST_NOTE}</p>
      </div>

      <div className={comp.field}>
        <label htmlFor="report-session" className={comp.fieldLabel}>
          {REPORT_SELECT_LABEL}
        </label>
        <select
          id="report-session"
          className={comp.select}
          value={selectedSessionId}
          onChange={(event) => setSessionId(event.target.value)}
        >
          {sessionOptions.map((option) => (
            <option key={option.sessionId} value={option.sessionId}>
              {option.label}
            </option>
          ))}
        </select>
      </div>

      {previewQuery.isPending ? (
        <p role="status">{REPORT_PREVIEW_LOADING}</p>
      ) : previewQuery.isError ? (
        <ErrorBox
          message={errorMessage(previewQuery.error)}
          actionLabel={REPORT_RETRY}
          onAction={() => void previewQuery.refetch()}
        />
      ) : preview === null ? (
        <ErrorBox message={errorMessage({ code: 'INTERNAL_ERROR' })} />
      ) : (
        <>
          <section aria-label={REPORT_PREVIEW_LABEL} className={styles.reportPreview}>
            <div className={styles.reportMeta}>
              <p className={styles.summaryHeadline}>{preview.sessionTitle}</p>
              <p className={styles.small}>
                Çalışma alanı: {preview.workspaceName} • Oluşturulma: {formatDateTime(preview.generatedAt)}
              </p>
              <p className={styles.small}>
                {preview.summary.findingsTotal} bulgu • {preview.summary.decisionsTotal} karar •{' '}
                {preview.summary.appliedChanges} uygulanan değişiklik
              </p>
            </div>

            <nav aria-label={REPORT_TOC_LABEL} className={styles.reportToc}>
              <h2 className={styles.subTitle}>{REPORT_TOC_LABEL}</h2>
              <ol className={styles.reportTocList}>
                {preview.sections.map((section) => {
                  const counts = reportTocCounts(section);
                  return (
                    <li key={section.key}>
                      <button
                        type="button"
                        className={styles.reportTocLink}
                        onClick={() =>
                          document
                            .getElementById(`report-section-${section.key}`)
                            ?.focus({ preventScroll: false })
                        }
                      >
                        <span>{section.title}</span>
                        {counts !== '' ? (
                          <span className={styles.reportTocCounts}> {counts}</span>
                        ) : null}
                      </button>
                      {section.groups.length > 0 ? (
                        <ol className={styles.reportTocSubList}>
                          {section.groups.map((group) => (
                            <li key={group.key}>
                              <button
                                type="button"
                                className={styles.reportTocLink}
                                onClick={() =>
                                  document
                                    .getElementById(
                                      `report-group-title-${section.key}-${group.key}`,
                                    )
                                    ?.focus({ preventScroll: false })
                                }
                              >
                                <span>{group.title}</span>
                                <span className={styles.reportTocCounts}>
                                  {' '}
                                  · {group.count} bulgu
                                </span>
                              </button>
                            </li>
                          ))}
                        </ol>
                      ) : null}
                    </li>
                  );
                })}
              </ol>
            </nav>

            <div className={styles.stack}>
              {preview.sections.map((section) => {
                const headingId = `report-section-title-${section.key}`;
                return (
                  <section
                    key={section.key}
                    id={`report-section-${section.key}`}
                    tabIndex={-1}
                    aria-labelledby={headingId}
                    className={styles.card}
                  >
                    <h2 id={headingId} className={styles.cardTitle}>
                      {section.title}
                    </h2>
                    {section.items.map((item, itemIndex) => (
                      <ReportItemBlock
                        key={`${section.key}-item-${itemIndex}`}
                        item={item}
                        sectionTitle={section.title}
                        headingLevel={3}
                      />
                    ))}
                    {section.tables.map((table, tableIndex) => (
                      <ReportTableBlock
                        key={`${section.key}-table-${tableIndex}`}
                        table={table}
                        headingLevel={3}
                      />
                    ))}
                    {section.groups.map((group) => {
                      const groupTitleId = `report-group-title-${section.key}-${group.key}`;
                      return (
                        <section
                          key={group.key}
                          className={styles.reportGroup}
                          aria-labelledby={groupTitleId}
                        >
                          <h3 id={groupTitleId} tabIndex={-1} className={styles.subTitle}>
                            {reportGroupHeading(group.title, group.count)}
                          </h3>
                          <p className={styles.small}>{formatGroupSummary(group)}</p>
                          {group.items.map((item, itemIndex) => (
                            <ReportItemBlock
                              key={`${group.key}-item-${itemIndex}`}
                              item={item}
                              sectionTitle={group.title}
                              headingLevel={4}
                            />
                          ))}
                          {group.tables.map((table, tableIndex) => (
                            <ReportTableBlock
                              key={`${group.key}-table-${tableIndex}`}
                              table={table}
                              headingLevel={4}
                            />
                          ))}
                        </section>
                      );
                    })}
                  </section>
                );
              })}
            </div>
          </section>

          <section className={styles.card} aria-labelledby="report-export-title">
            <h2 id="report-export-title" className={styles.cardTitle}>
              Dışa aktar
            </h2>

            <div className={comp.field}>
              <label htmlFor="report-format" className={comp.fieldLabel}>
                {REPORT_FORMAT_LABEL}
              </label>
              <select
                id="report-format"
                className={comp.select}
                value={format}
                onChange={(event) => handleFormatChange(event.target.value as ReportFormat)}
                disabled={exporting}
                aria-describedby={formatDescribedBy}
              >
                {REPORT_FORMATS.map((option) => {
                  const statusOf = formats.find((f) => f.format === option.id);
                  const supported = statusOf ? statusOf.supported : true;
                  return (
                    <option key={option.id} value={option.id} disabled={!supported}>
                      {`${option.label} (.${option.extension})${supported ? '' : ' — desteklenmiyor'}`}
                    </option>
                  );
                })}
              </select>
              <p id="report-format-hint" className={styles.small}>
                Önerilen dosya adı: {suggestedFileName}
              </p>
              {unsupportedFormats.map((unsupported) => (
                <p
                  key={unsupported.format}
                  id={`report-format-reason-${unsupported.format}`}
                  className={styles.small}
                >
                  {unsupported.format === 'pdf'
                    ? REPORT_PDF_UNSUPPORTED_NOTE
                    : REPORT_FORMAT_UNSUPPORTED_NOTE(unsupported.label)}
                </p>
              ))}
            </div>

            {!useSaveDialog ? (
              <div className={comp.field}>
                <label htmlFor="report-target" className={comp.fieldLabel}>
                  {REPORT_TARGET_LABEL}
                </label>
                <input
                  id="report-target"
                  ref={pathInputRef}
                  type="text"
                  className={comp.input}
                  value={effectiveTargetPath}
                  placeholder={REPORT_TARGET_PLACEHOLDER}
                  onChange={(event) => {
                    setTargetPath(event.target.value);
                    if (fieldError) setFieldError(null);
                  }}
                  disabled={exporting}
                  aria-invalid={fieldError ? true : undefined}
                  aria-describedby={fieldError ? 'report-target-error' : 'report-target-hint'}
                  autoComplete="off"
                  spellCheck={false}
                />
                <p id="report-target-hint" className={styles.small}>
                  Rapor yalnız bu konuma yazılır; önerilen ad: {suggestedFileName}
                </p>
                {fieldError ? (
                  <p id="report-target-error" role="alert" className={styles.small}>
                    {fieldError}
                  </p>
                ) : null}
              </div>
            ) : (
              <p className={styles.small}>
                Kaydetme konumu [Dışa aktar]'a bastığınızda işletim sistemi kaydetme penceresinde seçilir.
              </p>
            )}

            <div className={styles.consentActions}>
              <Button variant="primary" onClick={() => void beginExport()} disabled={exporting}>
                {exporting ? REPORT_EXPORTING_BUTTON : REPORT_EXPORT_BUTTON}
              </Button>
            </div>

            {notice ? (
              <p role="status" className={styles.small}>
                {notice}
              </p>
            ) : null}

            {status.phase === 'exporting' ? <p role="status">{REPORT_EXPORTING}</p> : null}

            {status.phase === 'saved' ? (
              <div role="status" className={styles.flowResult} data-testid="report-saved">
                <p className={styles.guidanceTitle}>{reportSavedMessage(status.location)}</p>
                <p className={styles.small}>
                  {reportFormatOption(format).label} • {status.fileName} • {formatBytes(status.bytes)}
                </p>
              </div>
            ) : null}

            {status.phase === 'error' ? (
              <ErrorBox message={status.message}>
                <div className={styles.decisionButtons}>
                  {status.kind === 'write' || status.kind === 'target' ? (
                    <Button variant="secondary" small onClick={() => void changeLocation()}>
                      {REPORT_CHANGE_LOCATION}
                    </Button>
                  ) : null}
                  {status.kind !== 'format' ? (
                    <Button variant="secondary" small onClick={() => void retryExport()}>
                      {REPORT_RETRY}
                    </Button>
                  ) : null}
                </div>
              </ErrorBox>
            ) : null}
          </section>
        </>
      )}

      {overwritePath ? (
        <ModalDialog
          title={REPORT_OVERWRITE_TITLE}
          eyebrow="Kanıt raporu"
          onClose={() => setOverwritePath(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setOverwritePath(null)}>
                {REPORT_OVERWRITE_CANCEL}
              </Button>
              <Button
                variant="primary"
                onClick={() => {
                  const target = overwritePath;
                  if (target) void exportTo(target, true);
                }}
              >
                {REPORT_OVERWRITE_CONFIRM}
              </Button>
            </>
          }
        >
          <p>{reportOverwriteBody(overwritePath)}</p>
        </ModalDialog>
      ) : null}
    </div>
  );
}

function ReportItemBlock({
  item,
  sectionTitle,
  headingLevel,
}: {
  item: ReportItemView;
  sectionTitle: string;
  headingLevel: 3 | 4;
}) {
  const HeadingTag = headingLevel === 3 ? 'h3' : 'h4';
  return (
    <article className={styles.reportItem}>
      {item.title ? (
        <HeadingTag className={headingLevel === 3 ? styles.subTitle : styles.reportTableTitle}>
          {item.title}
        </HeadingTag>
      ) : null}
      {item.fields.length > 0 ? (
        <dl className={styles.reportFields}>
          {item.fields.map((f, fieldIndex) => (
            <div key={`${f.label}-${fieldIndex}`} className={styles.reportFieldRow}>
              <dt>{f.label}</dt>
              <dd>{f.value}</dd>
            </div>
          ))}
        </dl>
      ) : null}
      {item.body ? (
        <pre
          className={cx(styles.codeBlock, styles.reportBody)}
          aria-label={`${item.title || sectionTitle} içeriği`}
        >
          <code>{item.body}</code>
        </pre>
      ) : null}
    </article>
  );
}

/**
 * #39: table title (`ReportTable.title`) is a visible heading above the table
 * and the table's accessible name via aria-labelledby; the caption no longer
 * repeats the section heading.
 */
function ReportTableBlock({
  table,
  headingLevel,
}: {
  table: ReportTableView;
  headingLevel: 3 | 4;
}) {
  const titleId = useId();
  const HeadingTag = headingLevel === 3 ? 'h3' : 'h4';
  return (
    <div className={styles.reportTableBlock}>
      {table.title ? (
        <HeadingTag id={titleId} className={styles.reportTableTitle}>
          {table.title}
        </HeadingTag>
      ) : null}
      <div className={styles.reportTableWrap}>
        <table
          className={styles.reportTable}
          aria-labelledby={table.title ? titleId : undefined}
        >
          <thead>
            <tr>
              {table.columns.map((column) => (
                <th key={column} scope="col">
                  {column}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {table.rows.map((row, rowIndex) => (
              <tr key={rowIndex}>
                {row.map((cell, cellIndex) => (
                  <td key={cellIndex}>{cell}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
