/**
 * B-03 — user diff editor (#09, no-AI path): "Düzeltmeyi kendim
 * düzenleyeceğim". On open calls `fix.getUserEditBase({finding_id})` and shows
 * the complete, unmasked current file text (read-only "before") plus an
 * editable copy ("after") of the whole file. The finding's masked snippet
 * (`snippet_masked`) is never used as the editor base (QA-R4-01): BE
 * `fix.prepareUserDiff` treats `content_after` as the complete new file text.
 *
 * [Onaya geç] calls `fix.prepareUserDiff({finding_id, files:[{path,
 * content_after}], instruction?})` (via the parent) and continues to the
 * shared E-20 approval; guard/path errors stay inline so the edit can be
 * fixed. Leaving with unsaved changes asks for confirmation.
 */
import { useEffect, useState } from 'react';
import { useIpc } from '../../app/ipcContext';
import { useFindingDetail } from '../../app/queries';
import type { UserEditBase } from '../../ipc/contract';
import { errorCode, ownEditErrorMessage } from '../../ipc/adapters';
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
  OWN_EDITOR_LOADING,
  OWN_EDITOR_SAVING,
  OWN_EDITOR_SUBMIT,
  OWN_EDITOR_TITLE,
  OWN_EDITOR_UNCHANGED_ERROR,
  OWN_PROPOSAL_EYEBROW,
  ownEditorFileMeta,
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
  const { client } = useIpc();
  const detail = useFindingDetail(findingId);
  const finding = detail.data;

  const [base, setBase] = useState<UserEditBase | null>(null);
  const [baseLoading, setBaseLoading] = useState(true);
  const [baseError, setBaseError] = useState<unknown>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [after, setAfter] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmLeave, setConfirmLeave] = useState(false);

  // Load the real, complete, unmasked file text for the finding (read-only).
  useEffect(() => {
    let cancelled = false;
    setBaseLoading(true);
    setBaseError(null);
    client
      .request('fix.getUserEditBase', { finding_id: findingId })
      .then((result) => {
        if (cancelled) return;
        setBase(result);
        setAfter(result.content);
        setBaseLoading(false);
      })
      .catch((loadError: unknown) => {
        if (cancelled) return;
        setBaseError(loadError);
        setBaseLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [client, findingId, reloadKey]);

  if (baseLoading) {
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
        <p role="status">{OWN_EDITOR_LOADING}</p>
      </ModalDialog>
    );
  }

  if (baseError !== null || base === null) {
    const code = errorCode(baseError);
    const canRetry = code !== 'FIX_NO_FILE_LOCATION' && code !== 'FINDING_NOT_FOUND';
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
        <ErrorBox
          message={ownEditErrorMessage(baseError)}
          {...(canRetry
            ? { actionLabel: 'Yeniden dene', onAction: () => setReloadKey((value) => value + 1) }
            : {})}
        />
      </ModalDialog>
    );
  }

  const loadedBase = base;
  const beforeText = loadedBase.content;
  const filePath = loadedBase.file_path;
  const afterValue = after ?? beforeText;
  const lineCount = beforeText === '' ? 0 : beforeText.split('\n').length;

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
        <p className={styles.small}>{ownEditorFileMeta(loadedBase.byte_len, lineCount)}</p>
      </div>

      <div className={comp.field}>
        <label htmlFor="own-edit-before" className={comp.fieldLabel}>
          {OWN_EDITOR_BEFORE_LABEL}
        </label>
        <textarea
          id="own-edit-before"
          className={cx(comp.input, styles.codeTextarea)}
          rows={10}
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
          rows={12}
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
