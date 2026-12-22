/**
 * B-03 — user diff editor (#09, no-AI path): "Düzeltmeyi kendim
 * düzenleyeceğim". Shows the finding's file (picker among the finding's file),
 * a read-only "before" textarea (current finding context) and an editable
 * "after" textarea starting from the current content.
 *
 * [Onaya geç] calls `fix.prepareUserDiff({finding_id, files:[{path,
 * content_after}]})` (via the parent) and continues to the shared E-20
 * approval; guard/path errors stay inline so the edit can be fixed. Leaving
 * with unsaved changes asks for confirmation ("Değişiklikler kaybolacak").
 */
import { useEffect, useState } from 'react';
import { useFindingDetail } from '../../app/queries';
import { errorMessage } from '../../ipc/adapters';
import {
  OWN_EDITOR_AFTER_LABEL,
  OWN_EDITOR_BEFORE_LABEL,
  OWN_EDITOR_EMPTY_ERROR,
  OWN_EDITOR_FILE_LABEL,
  OWN_EDITOR_HINT,
  OWN_EDITOR_LEAVE_BODY,
  OWN_EDITOR_LEAVE_CONFIRM,
  OWN_EDITOR_LEAVE_STAY,
  OWN_EDITOR_LEAVE_TITLE,
  OWN_EDITOR_NO_FILE,
  OWN_EDITOR_SAVING,
  OWN_EDITOR_SUBMIT,
  OWN_EDITOR_TITLE,
  OWN_EDITOR_UNCHANGED_ERROR,
  OWN_PROPOSAL_EYEBROW,
  ownInstructionLine,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { cx } from '../../components/cx';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

export type OwnEditSaveResult = { ok: true } | { ok: false; message: string };

export interface OwnDiffEditorProps {
  findingId: string;
  instruction: string | null;
  onCancel: () => void;
  onSave: (path: string, contentAfter: string) => Promise<OwnEditSaveResult>;
}

export function OwnDiffEditor({ findingId, instruction, onCancel, onSave }: OwnDiffEditorProps) {
  const detail = useFindingDetail(findingId);
  const finding = detail.data;
  const location = finding?.location ?? null;
  const hasFile = location !== null && 'file' in location;
  const filePath = location !== null && 'file' in location ? location.file : '';
  const beforeText = hasFile && finding ? (finding.snippet_masked ?? '') : '';

  const [after, setAfter] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmLeave, setConfirmLeave] = useState(false);

  // Start the editable content from the current (finding-context) content once loaded.
  useEffect(() => {
    if (finding !== undefined && after === null) {
      setAfter(beforeText);
    }
  }, [finding, after, beforeText]);

  if (detail.isPending) {
    return (
      <ModalDialog
        title={OWN_EDITOR_TITLE}
        eyebrow={OWN_PROPOSAL_EYEBROW}
        onClose={onCancel}
        footer={
          <Button variant="secondary" onClick={onCancel}>
            Vazgeç
          </Button>
        }
      >
        <p role="status">Bulgu yükleniyor…</p>
      </ModalDialog>
    );
  }

  if (detail.isError) {
    return (
      <ModalDialog
        title={OWN_EDITOR_TITLE}
        eyebrow={OWN_PROPOSAL_EYEBROW}
        onClose={onCancel}
        footer={
          <Button variant="secondary" onClick={onCancel}>
            Vazgeç
          </Button>
        }
      >
        <ErrorBox
          message={errorMessage(detail.error)}
          actionLabel="Yeniden dene"
          onAction={() => void detail.refetch()}
        />
      </ModalDialog>
    );
  }

  if (!hasFile) {
    return (
      <ModalDialog
        title={OWN_EDITOR_TITLE}
        eyebrow={OWN_PROPOSAL_EYEBROW}
        onClose={onCancel}
        footer={
          <Button variant="secondary" onClick={onCancel}>
            Vazgeç
          </Button>
        }
      >
        {instruction ? <p className={styles.small}>{ownInstructionLine(instruction)}</p> : null}
        <p>{OWN_EDITOR_NO_FILE}</p>
      </ModalDialog>
    );
  }

  function requestClose() {
    if (saving) return;
    if (after !== null && after !== beforeText) {
      setConfirmLeave(true);
      return;
    }
    onCancel();
  }

  if (confirmLeave) {
    return (
      <ModalDialog
        title={OWN_EDITOR_LEAVE_TITLE}
        eyebrow={OWN_PROPOSAL_EYEBROW}
        onClose={() => setConfirmLeave(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setConfirmLeave(false)}>
              {OWN_EDITOR_LEAVE_STAY}
            </Button>
            <Button variant="primary" onClick={onCancel}>
              {OWN_EDITOR_LEAVE_CONFIRM}
            </Button>
          </>
        }
      >
        <p>{OWN_EDITOR_LEAVE_BODY}</p>
      </ModalDialog>
    );
  }

  const afterValue = after ?? beforeText;
  const describedBy = ['own-edit-hint', error ? 'own-edit-error' : null]
    .filter(Boolean)
    .join(' ');

  async function submit() {
    if (saving) return;
    if (afterValue.trim() === '') {
      setError(OWN_EDITOR_EMPTY_ERROR);
      return;
    }
    if (afterValue === beforeText) {
      setError(OWN_EDITOR_UNCHANGED_ERROR);
      return;
    }
    setError(null);
    setSaving(true);
    const result = await onSave(filePath, afterValue);
    if (result.ok) return;
    setSaving(false);
    setError(result.message);
  }

  return (
    <ModalDialog
      title={OWN_EDITOR_TITLE}
      eyebrow={OWN_PROPOSAL_EYEBROW}
      onClose={requestClose}
      dismissable={!saving}
      footer={
        <>
          <Button variant="secondary" onClick={requestClose} disabled={saving}>
            Vazgeç
          </Button>
          <Button variant="primary" onClick={() => void submit()} disabled={saving}>
            {saving ? OWN_EDITOR_SAVING : OWN_EDITOR_SUBMIT}
          </Button>
        </>
      }
    >
      {finding ? (
        <p className={styles.small}>
          Bulgu: <strong>{finding.title}</strong>
        </p>
      ) : null}
      {instruction ? <p className={styles.small}>{ownInstructionLine(instruction)}</p> : null}

      <div className={comp.field}>
        <label htmlFor="own-edit-file" className={comp.fieldLabel}>
          {OWN_EDITOR_FILE_LABEL}
        </label>
        <select
          id="own-edit-file"
          className={comp.select}
          value={filePath}
          onChange={() => {
            /* only the finding's file is editable */
          }}
        >
          <option value={filePath}>{filePath}</option>
        </select>
      </div>

      <div className={comp.field}>
        <label htmlFor="own-edit-before" className={comp.fieldLabel}>
          {OWN_EDITOR_BEFORE_LABEL}
        </label>
        <textarea
          id="own-edit-before"
          className={cx(comp.input, styles.codeTextarea)}
          rows={5}
          value={beforeText}
          readOnly
          spellCheck={false}
        />
      </div>

      <div className={comp.field}>
        <label htmlFor="own-edit-after" className={comp.fieldLabel}>
          {OWN_EDITOR_AFTER_LABEL}
        </label>
        <textarea
          id="own-edit-after"
          className={cx(comp.input, styles.codeTextarea)}
          rows={9}
          value={afterValue}
          onChange={(event) => {
            setAfter(event.target.value);
            if (error) setError(null);
          }}
          aria-describedby={describedBy}
          aria-invalid={error ? true : undefined}
          spellCheck={false}
          autoComplete="off"
        />
        <p id="own-edit-hint" className={styles.small}>
          {OWN_EDITOR_HINT}
        </p>
        {error ? (
          <p id="own-edit-error" role="alert" className={styles.small}>
            {error}
          </p>
        ) : null}
      </div>
    </ModalDialog>
  );
}
