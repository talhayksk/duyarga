/**
 * E-22 — Yetkili aktif test: kapsam ve yazılı yetki (UX F4, architecture A6).
 *
 * The user lists the in-scope targets (origin + path prefix, default `/`),
 * sees the fixed "no request outside this list" note, reads the written
 * authorization statement with its version, and ticks both confirmations.
 * Saving calls `authorization.save`; success records the authorization
 * (who/when/scope) and continues to E-23. Changing the scope creates a new
 * authorization record; earlier approvals become invalid (`APPROVAL_CONTEXT_CHANGED`
 * on the stale run approval).
 */
import { useEffect, useRef, useState } from 'react';
import type { Authorization, ActiveTarget } from '../../ipc/contract';
import {
  errorCode,
  errorField,
  errorMessage,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useQueryClient } from '@tanstack/react-query';
import {
  ACTIVE_SCOPE_ADD_TARGET,
  ACTIVE_SCOPE_CANCEL,
  ACTIVE_SCOPE_CONFIRM_OWNERSHIP,
  ACTIVE_SCOPE_CONFIRM_TERMS,
  ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR,
  ACTIVE_SCOPE_EMPTY_TARGETS_ERROR,
  ACTIVE_SCOPE_ERROR_TITLE,
  ACTIVE_SCOPE_HTTP_WARNING,
  ACTIVE_SCOPE_ORIGIN_LABEL,
  ACTIVE_SCOPE_ORIGIN_PLACEHOLDER,
  ACTIVE_SCOPE_OWNERSHIP_ERROR,
  ACTIVE_SCOPE_PREFIX_LABEL,
  ACTIVE_SCOPE_PREFIX_PLACEHOLDER,
  ACTIVE_SCOPE_REMOVE_TARGET,
  ACTIVE_SCOPE_REQUIRED_NOTE,
  ACTIVE_SCOPE_SAVE,
  ACTIVE_SCOPE_SAVING,
  ACTIVE_SCOPE_STATEMENT_TEXT,
  ACTIVE_SCOPE_STATEMENT_TITLE,
  ACTIVE_SCOPE_STATEMENT_VERSION_LABEL,
  ACTIVE_SCOPE_TARGETS_NOTE,
  ACTIVE_SCOPE_TARGETS_TITLE,
  ACTIVE_SCOPE_TERMS_ERROR,
  ACTIVE_SCOPE_TITLE,
  activeAuthorizationSavedMessage,
  validateActiveTargetDraft,
  type ActiveTargetDraft,
} from '../../domain/activeTest';
import { useActiveStore } from '../../state/activeStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

interface RowErrors {
  origin?: string;
  prefix?: string;
}

export function ActiveScopeForm({
  authorization,
  statementVersion,
  workspaceId,
  onSaved,
  onCancel,
}: {
  authorization: Authorization | null;
  statementVersion: string;
  workspaceId: string;
  onSaved: (authorization: Authorization) => void;
  onCancel?: () => void;
}) {
  const { client } = useIpc();
  const queryClient = useQueryClient();
  const setAuthorizationNotice = useActiveStore((s) => s.setAuthorizationNotice);
  const [rows, setRows] = useState<ActiveTargetDraft[]>(() =>
    authorization && authorization.targets.length > 0
      ? authorization.targets.map((target) => ({ ...target }))
      : [{ origin: '', path_prefix: '/' }],
  );
  const [ownership, setOwnership] = useState(false);
  const [terms, setTerms] = useState(false);
  const [rowErrors, setRowErrors] = useState<RowErrors[]>(() => []);
  const [listError, setListError] = useState<string | null>(null);
  const [ownershipError, setOwnershipError] = useState<string | null>(null);
  const [termsError, setTermsError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [formErrorTitle, setFormErrorTitle] = useState(ACTIVE_SCOPE_ERROR_TITLE);
  const [submitting, setSubmitting] = useState(false);
  const [focusRequest, setFocusRequest] = useState<{ id: string; nonce: number } | null>(null);
  const formRef = useRef<HTMLDivElement>(null);
  const nextRowId = useRef(rows.length);
  const rowKeys = useRef<number[]>(rows.map((_, index) => index));

  // Focus after the render that shows the error element (empty lists render a new alert).
  useEffect(() => {
    if (!focusRequest) return;
    document.getElementById(focusRequest.id)?.focus();
  }, [focusRequest]);

  function updateRow(index: number, patch: Partial<ActiveTargetDraft>) {
    setRows((prev) => prev.map((row, i) => (i === index ? { ...row, ...patch } : row)));
    setListError(null);
    setFormError(null);
    if (rowErrors[index]) {
      setRowErrors((prev) =>
        prev.map((err, i) => (i === index ? { ...err, ...(patch.origin !== undefined ? { origin: undefined } : {}), ...(patch.path_prefix !== undefined ? { prefix: undefined } : {}) } : err)),
      );
    }
  }

  function addRow() {
    const key = nextRowId.current;
    nextRowId.current += 1;
    rowKeys.current = [...rowKeys.current, key];
    setRows((prev) => [...prev, { origin: '', path_prefix: '/' }]);
    setListError(null);
  }

  function removeRow(index: number) {
    rowKeys.current = rowKeys.current.filter((_, i) => i !== index);
    setRows((prev) => prev.filter((_, i) => i !== index));
    setRowErrors((prev) => prev.filter((_, i) => i !== index));
    setListError(null);
  }

  function focusById(id: string) {
    if (typeof document === 'undefined') return;
    setFocusRequest({ id, nonce: Date.now() + Math.random() });
  }

  async function handleSubmit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting) return;
    setFormError(null);
    setListError(null);
    setOwnershipError(null);
    setTermsError(null);

    const errors: RowErrors[] = rows.map(() => ({}));
    const targets: ActiveTarget[] = [];
    let firstInvalidId: string | null = null;
    let hasEmptyOrigin = false;

    rows.forEach((row, index) => {
      if (row.origin.trim() === '') {
        hasEmptyOrigin = true;
        errors[index] = { origin: ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR };
        firstInvalidId ??= `active-target-origin-${rowKeys.current[index]}`;
        return;
      }
      const result = validateActiveTargetDraft(row);
      if (result.target) {
        targets.push(result.target);
      } else {
        errors[index] = { origin: result.originError, prefix: result.prefixError };
        if (result.originError) firstInvalidId ??= `active-target-origin-${rowKeys.current[index]}`;
        else if (result.prefixError) firstInvalidId ??= `active-target-prefix-${rowKeys.current[index]}`;
      }
    });

    if (rows.length === 0 || (targets.length === 0 && hasEmptyOrigin)) {
      setRowErrors(errors);
      if (rows.length === 0 || rows.every((row) => row.origin.trim() === '')) {
        setListError(ACTIVE_SCOPE_EMPTY_TARGETS_ERROR);
      }
      setFormError(null);
      focusById('active-scope-targets-error');
      return;
    }
    if (targets.length !== rows.length) {
      setRowErrors(errors);
      if (firstInvalidId) focusById(firstInvalidId);
      return;
    }

    let valid = true;
    if (!ownership) {
      valid = false;
      setOwnershipError(ACTIVE_SCOPE_OWNERSHIP_ERROR);
      if (!firstInvalidId) firstInvalidId = 'active-confirm-ownership';
    }
    if (!terms) {
      valid = false;
      setTermsError(ACTIVE_SCOPE_TERMS_ERROR);
      if (!firstInvalidId) firstInvalidId = 'active-confirm-terms';
    }
    if (!valid) {
      if (firstInvalidId) focusById(firstInvalidId);
      return;
    }

    setSubmitting(true);
    try {
      const saved = await client.request('authorization.save', {
        targets,
        statement_version: statementVersion,
        confirm_ownership: true,
        confirm_terms: true,
      });
      setAuthorizationNotice(
        activeAuthorizationSavedMessage(saved.accepted_by, saved.accepted_at, saved.targets.length),
      );
      await queryClient.invalidateQueries({ queryKey: ['active-authorization', workspaceId] });
      onSaved(saved);
    } catch (error) {
      const code = errorCode(error);
      const field = code === 'INVALID_PARAMS' ? errorField(error) : null;
      if (field === 'confirm_ownership') {
        setOwnershipError(ACTIVE_SCOPE_OWNERSHIP_ERROR);
        focusById('active-confirm-ownership');
      } else if (field === 'confirm_terms') {
        setTermsError(ACTIVE_SCOPE_TERMS_ERROR);
        focusById('active-confirm-terms');
      } else if (field === 'targets') {
        setListError(errorMessage(error));
        focusById('active-scope-targets-error');
      } else {
        setFormErrorTitle(ACTIVE_SCOPE_ERROR_TITLE);
        setFormError(errorMessage(error));
      }
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <section className={styles.card} aria-labelledby="active-scope-title">
      <h2 id="active-scope-title" className={styles.cardTitle}>
        {ACTIVE_SCOPE_TITLE}
      </h2>
      <p className={styles.small}>{ACTIVE_SCOPE_REQUIRED_NOTE}</p>

      <form className={styles.stack} onSubmit={(event) => void handleSubmit(event)} noValidate>
        <div className={styles.stackSm}>
          <h3 className={styles.subTitle}>{ACTIVE_SCOPE_TARGETS_TITLE}</h3>
          <p className={styles.activeNote}>{ACTIVE_SCOPE_TARGETS_NOTE}</p>

          <ul className={styles.activeTargetList} aria-label={ACTIVE_SCOPE_TARGETS_TITLE}>
            {rows.map((row, index) => {
              const key = rowKeys.current[index] ?? index;
              const originId = `active-target-origin-${key}`;
              const prefixId = `active-target-prefix-${key}`;
              const err = rowErrors[index] ?? {};
              const originErrId = `${originId}-error`;
              const prefixErrId = `${prefixId}-error`;
              const httpWarning = row.origin.trim().toLowerCase().startsWith('http://');
              return (
                <li key={key} className={styles.activeTargetRow}>
                  <div className={comp.field}>
                    <label htmlFor={originId} className={comp.fieldLabel}>
                      {ACTIVE_SCOPE_ORIGIN_LABEL} {index + 1}
                    </label>
                    <input
                      id={originId}
                      type="url"
                      inputMode="url"
                      className={comp.input}
                      value={row.origin}
                      placeholder={ACTIVE_SCOPE_ORIGIN_PLACEHOLDER}
                      autoComplete="off"
                      spellCheck={false}
                      disabled={submitting}
                      aria-invalid={err.origin ? true : undefined}
                      aria-describedby={err.origin ? originErrId : httpWarning ? `${originId}-http` : undefined}
                      onChange={(event) => updateRow(index, { origin: event.target.value })}
                    />
                    {httpWarning ? (
                      <p id={`${originId}-http`} className={styles.activeWarning}>
                        {ACTIVE_SCOPE_HTTP_WARNING}
                      </p>
                    ) : null}
                    {err.origin ? (
                      <p id={originErrId} role="alert" className={styles.fieldError}>
                        {err.origin}
                      </p>
                    ) : null}
                  </div>
                  <div className={comp.field}>
                    <label htmlFor={prefixId} className={comp.fieldLabel}>
                      {ACTIVE_SCOPE_PREFIX_LABEL} {index + 1}
                    </label>
                    <input
                      id={prefixId}
                      type="text"
                      className={comp.input}
                      value={row.path_prefix}
                      placeholder={ACTIVE_SCOPE_PREFIX_PLACEHOLDER}
                      autoComplete="off"
                      spellCheck={false}
                      disabled={submitting}
                      aria-invalid={err.prefix ? true : undefined}
                      aria-describedby={err.prefix ? prefixErrId : undefined}
                      onChange={(event) => updateRow(index, { path_prefix: event.target.value })}
                    />
                    {err.prefix ? (
                      <p id={prefixErrId} role="alert" className={styles.fieldError}>
                        {err.prefix}
                      </p>
                    ) : null}
                  </div>
                  <Button
                    variant="secondary"
                    small
                    disabled={submitting}
                    aria-label={`${ACTIVE_SCOPE_REMOVE_TARGET}: hedef ${index + 1}`}
                    onClick={() => removeRow(index)}
                  >
                    {ACTIVE_SCOPE_REMOVE_TARGET}
                  </Button>
                </li>
              );
            })}
          </ul>

          <div className={styles.consentActions}>
            <Button variant="secondary" small disabled={submitting} onClick={addRow}>
              {ACTIVE_SCOPE_ADD_TARGET}
            </Button>
          </div>
          {listError ? (
            <p id="active-scope-targets-error" role="alert" className={styles.fieldError} tabIndex={-1}>
              {listError}
            </p>
          ) : null}
        </div>

        <div className={styles.activeStatement}>
          <h3 className={styles.subTitle}>{ACTIVE_SCOPE_STATEMENT_TITLE}</h3>
          <p className={styles.activeStatementText}>{ACTIVE_SCOPE_STATEMENT_TEXT}</p>
          <p className={styles.small}>
            {ACTIVE_SCOPE_STATEMENT_VERSION_LABEL}: <code className={styles.inlineCode}>{statementVersion}</code>
          </p>
        </div>

        <div className={styles.stackSm}>
          <div className={styles.selectionBox}>
            <input
              id="active-confirm-ownership"
              type="checkbox"
              className={styles.checkbox}
              checked={ownership}
              disabled={submitting}
              aria-invalid={ownershipError ? true : undefined}
              aria-describedby={ownershipError ? 'active-confirm-ownership-error' : undefined}
              onChange={(event) => {
                setOwnership(event.target.checked);
                setOwnershipError(null);
              }}
            />
            <label htmlFor="active-confirm-ownership" className={styles.activeCheckLabel}>
              {ACTIVE_SCOPE_CONFIRM_OWNERSHIP}
            </label>
          </div>
          {ownershipError ? (
            <p id="active-confirm-ownership-error" role="alert" className={styles.fieldError}>
              {ownershipError}
            </p>
          ) : null}

          <div className={styles.selectionBox}>
            <input
              id="active-confirm-terms"
              type="checkbox"
              className={styles.checkbox}
              checked={terms}
              disabled={submitting}
              aria-invalid={termsError ? true : undefined}
              aria-describedby={termsError ? 'active-confirm-terms-error' : undefined}
              onChange={(event) => {
                setTerms(event.target.checked);
                setTermsError(null);
              }}
            />
            <label htmlFor="active-confirm-terms" className={styles.activeCheckLabel}>
              {ACTIVE_SCOPE_CONFIRM_TERMS}
            </label>
          </div>
          {termsError ? (
            <p id="active-confirm-terms-error" role="alert" className={styles.fieldError}>
              {termsError}
            </p>
          ) : null}
        </div>

        {formError ? (
          <div ref={formRef}>
            <ErrorBox title={formErrorTitle} message={formError} />
          </div>
        ) : null}

        <div className={styles.consentActions}>
          <Button type="submit" variant="primary" disabled={submitting}>
            {submitting ? ACTIVE_SCOPE_SAVING : ACTIVE_SCOPE_SAVE}
          </Button>
          {onCancel ? (
            <Button variant="secondary" disabled={submitting} onClick={onCancel}>
              {ACTIVE_SCOPE_CANCEL}
            </Button>
          ) : null}
        </div>
      </form>
    </section>
  );
}
