/**
 * E-40 [Düzenle] — edit one awaiting auto-plan step (#23). Only the fields of
 * the step kind are editable (`AutoPlanStepEditParams`); saving calls
 * `autoPlan.editStep`, which keeps the step `awaiting_approval` (no approval
 * exists until the user presses [Onayla] again).
 */
import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { AutoPlanStep, AutoPlanStepEditParams } from '../../ipc/contract';
import { errorCode, errorField, gitErrorMessage } from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import {
  AUTO_PLAN_EDIT_BODY_LABEL,
  AUTO_PLAN_EDIT_BRANCH_LABEL,
  AUTO_PLAN_EDIT_EVIDENCE_LABEL,
  AUTO_PLAN_EDIT_FILES_LABEL,
  AUTO_PLAN_EDIT_FILES_REQUIRED,
  AUTO_PLAN_EDIT_MESSAGE_LABEL,
  AUTO_PLAN_EDIT_REMOTE_LABEL,
  AUTO_PLAN_EDIT_REMOTE_REQUIRED,
  AUTO_PLAN_EDIT_SAVE,
  AUTO_PLAN_EDIT_SAVING,
  AUTO_PLAN_EDIT_TITLE,
  AUTO_PLAN_EDIT_TITLE_LABEL,
  GIT_CANCEL,
  autoPlanStepKindLabel,
  validateBranchName,
  validateCommitMessage,
} from '../../domain/git';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import { cx } from '../../components/cx';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';

export interface StepEditDialogProps {
  step: AutoPlanStep;
  onClose: () => void;
  /** BE returns the updated step DTO from `autoPlan.editStep`. */
  onSaved: (step: AutoPlanStep) => void;
}

export function StepEditDialog({ step, onClose, onSaved }: StepEditDialogProps) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const [branch, setBranch] = useState(step.params.branch ?? '');
  const [message, setMessage] = useState(step.params.message ?? '');
  const [files, setFiles] = useState<string[]>(step.params.files ?? []);
  const [remote, setRemote] = useState(step.params.remote ?? 'origin');
  const [title, setTitle] = useState(step.params.title ?? '');
  const [body, setBody] = useState(step.params.body ?? '');
  const [includeEvidence, setIncludeEvidence] = useState(step.params.include_evidence !== false);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const fileOptions = step.params.files ?? [];

  function validate(): string | null {
    if (step.kind === 'branch_create') return validateBranchName(branch);
    if (step.kind === 'commit') {
      if (files.length === 0) return AUTO_PLAN_EDIT_FILES_REQUIRED;
      return validateCommitMessage(message);
    }
    if (step.kind === 'push') return remote.trim() === '' ? AUTO_PLAN_EDIT_REMOTE_REQUIRED : null;
    if (step.kind === 'pr_create') return title.trim() === '' ? 'PR başlığı boş olamaz.' : null;
    return null;
  }

  async function handleSave(): Promise<void> {
    if (saving) return;
    const invalid = validate();
    if (invalid !== null) {
      setFieldError(invalid);
      return;
    }
    setFieldError(null);
    setError(null);
    setSaving(true);
    let params: AutoPlanStepEditParams = {};
    if (step.kind === 'branch_create') params = { branch: branch.trim() };
    else if (step.kind === 'commit') params = { files, message: message.trim() };
    else if (step.kind === 'push') params = { remote: remote.trim() };
    else if (step.kind === 'pr_create') params = { title: title.trim(), body, include_evidence: includeEvidence };
    try {
      const updated = await client.request('autoPlan.editStep', { step_id: step.id, params });
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
      onSaved(updated);
    } catch (caught) {
      const code = errorCode(caught);
      if (code === 'GIT_BRANCH_INVALID' || code === 'INVALID_PARAMS') {
        const field = errorField(caught);
        if (code === 'GIT_BRANCH_INVALID' || field === 'branch' || field === 'message' || field === 'files' || field === 'title' || field === 'remote') {
          setFieldError(gitErrorMessage(caught));
        } else {
          setError(gitErrorMessage(caught));
        }
      } else {
        setError(gitErrorMessage(caught));
      }
      await queryClient.invalidateQueries({ queryKey: ['auto-plan'] });
    } finally {
      setSaving(false);
    }
  }

  function toggleFile(path: string, checked: boolean): void {
    setFiles((current) => {
      if (checked) return current.includes(path) ? current : [...current, path];
      return current.filter((item) => item !== path);
    });
    if (fieldError) setFieldError(null);
  }

  return (
    <ModalDialog
      title={AUTO_PLAN_EDIT_TITLE}
      eyebrow={`Adım ${step.ord}: ${autoPlanStepKindLabel(step.kind)}`}
      onClose={() => {
        if (!saving) onClose();
      }}
      dismissable={!saving}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={saving}>
            {GIT_CANCEL}
          </Button>
          <Button variant="primary" onClick={() => void handleSave()} disabled={saving}>
            {saving ? AUTO_PLAN_EDIT_SAVING : AUTO_PLAN_EDIT_SAVE}
          </Button>
        </>
      }
    >
      <form
        className={styles.stackSm}
        noValidate
        data-testid="auto-plan-edit-form"
        onSubmit={(event) => {
          event.preventDefault();
          void handleSave();
        }}
      >
        {step.kind === 'branch_create' ? (
          <div className={comp.field}>
            <label htmlFor="step-edit-branch" className={comp.fieldLabel}>
              {AUTO_PLAN_EDIT_BRANCH_LABEL}
            </label>
            <input
              id="step-edit-branch"
              type="text"
              className={cx(comp.input, styles.gitMonoInput)}
              value={branch}
              autoComplete="off"
              spellCheck={false}
              disabled={saving}
              aria-invalid={fieldError ? true : undefined}
              aria-describedby={fieldError ? 'step-edit-error' : undefined}
              onChange={(event) => {
                setBranch(event.target.value);
                if (fieldError) setFieldError(null);
              }}
            />
          </div>
        ) : null}

        {step.kind === 'commit' ? (
          <>
            <div className={comp.field}>
              <label htmlFor="step-edit-message" className={comp.fieldLabel}>
                {AUTO_PLAN_EDIT_MESSAGE_LABEL}
              </label>
              <textarea
                id="step-edit-message"
                rows={3}
                className={cx(styles.codeTextarea, styles.gitTextarea)}
                value={message}
                disabled={saving}
                aria-invalid={fieldError ? true : undefined}
                aria-describedby={fieldError ? 'step-edit-error' : undefined}
                onChange={(event) => {
                  setMessage(event.target.value);
                  if (fieldError) setFieldError(null);
                }}
              />
            </div>
            <fieldset className={styles.gitFieldset}>
              <legend className={comp.fieldLabel}>{AUTO_PLAN_EDIT_FILES_LABEL}</legend>
              <ul className={styles.gitFileList}>
                {fileOptions.map((path) => (
                  <li key={path} className={styles.gitFileRow}>
                    <label className={styles.gitCheckLabel}>
                      <input
                        type="checkbox"
                        className={styles.checkbox}
                        checked={files.includes(path)}
                        disabled={saving}
                        onChange={(event) => toggleFile(path, event.target.checked)}
                      />{' '}
                      <code className={styles.inlineCode}>{path}</code>
                    </label>
                  </li>
                ))}
              </ul>
            </fieldset>
          </>
        ) : null}

        {step.kind === 'push' ? (
          <div className={comp.field}>
            <label htmlFor="step-edit-remote" className={comp.fieldLabel}>
              {AUTO_PLAN_EDIT_REMOTE_LABEL}
            </label>
            <input
              id="step-edit-remote"
              type="text"
              className={comp.input}
              value={remote}
              autoComplete="off"
              disabled={saving}
              aria-invalid={fieldError ? true : undefined}
              aria-describedby={fieldError ? 'step-edit-error' : undefined}
              onChange={(event) => {
                setRemote(event.target.value);
                if (fieldError) setFieldError(null);
              }}
            />
          </div>
        ) : null}

        {step.kind === 'pr_create' ? (
          <>
            <div className={comp.field}>
              <label htmlFor="step-edit-title" className={comp.fieldLabel}>
                {AUTO_PLAN_EDIT_TITLE_LABEL}
              </label>
              <input
                id="step-edit-title"
                type="text"
                className={comp.input}
                value={title}
                disabled={saving}
                aria-invalid={fieldError ? true : undefined}
                aria-describedby={fieldError ? 'step-edit-error' : undefined}
                onChange={(event) => {
                  setTitle(event.target.value);
                  if (fieldError) setFieldError(null);
                }}
              />
            </div>
            <div className={comp.field}>
              <label htmlFor="step-edit-body" className={comp.fieldLabel}>
                {AUTO_PLAN_EDIT_BODY_LABEL}
              </label>
              <textarea
                id="step-edit-body"
                rows={4}
                className={cx(styles.codeTextarea, styles.gitTextarea)}
                value={body}
                disabled={saving}
                onChange={(event) => setBody(event.target.value)}
              />
            </div>
            <div className={styles.switchRow}>
              <input
                id="step-edit-evidence"
                type="checkbox"
                className={styles.checkbox}
                checked={includeEvidence}
                disabled={saving}
                onChange={(event) => setIncludeEvidence(event.target.checked)}
              />
              <label htmlFor="step-edit-evidence" className={comp.fieldLabel}>
                {AUTO_PLAN_EDIT_EVIDENCE_LABEL}
              </label>
            </div>
          </>
        ) : null}

        {fieldError ? (
          <p id="step-edit-error" role="alert" className={styles.fieldError}>
            {fieldError}
          </p>
        ) : null}
        {error ? <ErrorBox message={error} /> : null}
      </form>
    </ModalDialog>
  );
}
