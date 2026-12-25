/**
 * E-31 — Angular e2e test generation form (#17, UX F6b): the app base URL
 * (required, absolute http/https) and the list of user flows to cover
 * ("Akış ekle" rows: flow name + free-text steps; remove). Inline validation
 * uses role=alert + aria-invalid + aria-describedby; the dialog follows the
 * shared approval pattern (focus on heading, Esc = Vazgeç).
 */
import { useState } from 'react';
import type { TestGenerateSelection } from '../../ipc/contract';
import {
  TEST_GEN_CANCEL,
  TEST_GEN_E2E_ADD_FLOW,
  TEST_GEN_E2E_FLOW_DESC_LABEL,
  TEST_GEN_E2E_FLOW_DESC_PLACEHOLDER,
  TEST_GEN_E2E_FLOW_NAME_LABEL,
  TEST_GEN_E2E_FLOW_NAME_PLACEHOLDER,
  TEST_GEN_E2E_FLOWS_HEADING,
  TEST_GEN_E2E_FLOWS_HINT,
  TEST_GEN_E2E_INTRO,
  TEST_GEN_E2E_NAME_MAX,
  TEST_GEN_E2E_REMOVE_FLOW,
  TEST_GEN_E2E_TITLE,
  TEST_GEN_E2E_URL_HEADING,
  TEST_GEN_E2E_URL_LABEL,
  TEST_GEN_E2E_URL_NOTE,
  TEST_GEN_E2E_URL_PLACEHOLDER,
  TEST_GEN_EYEBROW,
  TEST_GEN_SUBMIT,
  TEST_GEN_SUBMITTING,
  emptyTestGenE2eForm,
  validateTestGenE2eForm,
  type TestGenE2eFormErrors,
  type TestGenE2eFormInput,
} from '../../domain/testAi';
import { Button } from '../../components/Button';
import { ModalDialog } from '../../components/ModalDialog';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';

export interface AngularE2eGenDialogProps {
  busy: boolean;
  onCancel: () => void;
  onSubmit: (selection: TestGenerateSelection) => void;
}

export function AngularE2eGenDialog({ busy, onCancel, onSubmit }: AngularE2eGenDialogProps) {
  const [form, setForm] = useState<TestGenE2eFormInput>(() => emptyTestGenE2eForm());
  const [errors, setErrors] = useState<TestGenE2eFormErrors>({});

  function updateFlow(index: number, patch: Partial<TestGenE2eFormInput['flows'][number]>) {
    setForm((prev) => ({
      ...prev,
      flows: prev.flows.map((row, i) => (i === index ? { ...row, ...patch } : row)),
    }));
    setErrors((prev) => {
      if (!prev.flows?.[index]) return prev;
      const nextFlows = { ...prev.flows };
      delete nextFlows[index];
      return { ...prev, flows: Object.keys(nextFlows).length > 0 ? nextFlows : undefined };
    });
  }

  function addFlow() {
    setForm((prev) => ({ ...prev, flows: [...prev.flows, { name: '', description: '' }] }));
  }

  function removeFlow(index: number) {
    setForm((prev) => ({ ...prev, flows: prev.flows.filter((_, i) => i !== index) }));
    setErrors({});
  }

  function handleSubmit() {
    if (busy) return;
    const result = validateTestGenE2eForm(form);
    setErrors(result.errors);
    if (result.selection) onSubmit(result.selection);
  }

  const hasErrors =
    errors.baseUrl !== undefined || errors.flows !== undefined || errors.selection !== undefined;

  return (
    <ModalDialog
      title={TEST_GEN_E2E_TITLE}
      eyebrow={TEST_GEN_EYEBROW}
      onClose={() => {
        if (!busy) onCancel();
      }}
      dismissable={!busy}
      footer={
        <>
          <Button variant="secondary" onClick={onCancel} disabled={busy}>
            {TEST_GEN_CANCEL}
          </Button>
          <Button variant="primary" onClick={handleSubmit} disabled={busy}>
            {busy ? TEST_GEN_SUBMITTING : TEST_GEN_SUBMIT}
          </Button>
        </>
      }
    >
      <p>{TEST_GEN_E2E_INTRO}</p>

      {hasErrors ? (
        <div role="alert" className={styles.riskBlock} data-testid="test-gen-e2e-form-errors">
          <p className={styles.riskBlockTitle}>Form eksik veya geçersiz</p>
          {errors.selection ? <p>{errors.selection}</p> : null}
          {errors.baseUrl ? <p>Başlangıç adresi eksik veya geçersiz.</p> : null}
          {errors.flows
            ? Object.entries(errors.flows).map(([index, row]) => (
                <p key={`flow-error-${index}`}>
                  Akış {Number(index) + 1}: {row.name ?? row.description}
                </p>
              ))
            : null}
        </div>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="test-gen-e2e-url-heading">
        <h3 id="test-gen-e2e-url-heading" className={styles.subTitle}>
          {TEST_GEN_E2E_URL_HEADING}
        </h3>
        <label htmlFor="test-gen-e2e-base-url" className={comp.fieldLabel}>
          {TEST_GEN_E2E_URL_LABEL}
        </label>
        <input
          id="test-gen-e2e-base-url"
          type="text"
          inputMode="url"
          className={comp.input}
          value={form.baseUrl}
          placeholder={TEST_GEN_E2E_URL_PLACEHOLDER}
          onChange={(event) => {
            setForm((prev) => ({ ...prev, baseUrl: event.target.value }));
            setErrors((prev) => ({ ...prev, baseUrl: undefined }));
          }}
          aria-invalid={errors.baseUrl ? true : undefined}
          aria-describedby={
            errors.baseUrl ? 'test-gen-e2e-url-note test-gen-e2e-url-error' : 'test-gen-e2e-url-note'
          }
          disabled={busy}
        />
        <p id="test-gen-e2e-url-note" className={styles.small}>
          {TEST_GEN_E2E_URL_NOTE}
        </p>
        {errors.baseUrl ? (
          <p id="test-gen-e2e-url-error" role="alert" className={styles.fieldError}>
            {errors.baseUrl}
          </p>
        ) : null}
      </section>

      <section className={styles.testGenSection} aria-labelledby="test-gen-e2e-flows-heading">
        <h3 id="test-gen-e2e-flows-heading" className={styles.subTitle}>
          {TEST_GEN_E2E_FLOWS_HEADING}
        </h3>
        <p className={styles.small}>{TEST_GEN_E2E_FLOWS_HINT}</p>
        {form.flows.length === 0 ? (
          <p className={styles.small}>Henüz kullanıcı akışı eklenmedi.</p>
        ) : (
          <ul className={styles.testGenRows}>
            {form.flows.map((row, index) => {
              const rowErrors = errors.flows?.[index];
              const nameErrorId = `test-gen-e2e-flow-${index}-name-error`;
              const descErrorId = `test-gen-e2e-flow-${index}-desc-error`;
              return (
                <li key={`flow-${index}`} className={styles.testGenRow}>
                  <div className={styles.testGenRowFields}>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_E2E_FLOW_NAME_LABEL} {index + 1}
                      </span>
                      <input
                        type="text"
                        className={comp.input}
                        value={row.name}
                        placeholder={TEST_GEN_E2E_FLOW_NAME_PLACEHOLDER}
                        maxLength={TEST_GEN_E2E_NAME_MAX}
                        onChange={(event) => updateFlow(index, { name: event.target.value })}
                        aria-invalid={rowErrors?.name ? true : undefined}
                        aria-describedby={rowErrors?.name ? nameErrorId : undefined}
                        disabled={busy}
                      />
                    </label>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_E2E_FLOW_DESC_LABEL} {index + 1}
                      </span>
                      <textarea
                        className={`${comp.input} ${styles.testGenTextarea}`}
                        value={row.description}
                        placeholder={TEST_GEN_E2E_FLOW_DESC_PLACEHOLDER}
                        rows={3}
                        onChange={(event) =>
                          updateFlow(index, { description: event.target.value })
                        }
                        aria-invalid={rowErrors?.description ? true : undefined}
                        aria-describedby={rowErrors?.description ? descErrorId : undefined}
                        disabled={busy}
                      />
                    </label>
                  </div>
                  {rowErrors?.name ? (
                    <p id={nameErrorId} role="alert" className={styles.fieldError}>
                      {rowErrors.name}
                    </p>
                  ) : null}
                  {rowErrors?.description ? (
                    <p id={descErrorId} role="alert" className={styles.fieldError}>
                      {rowErrors.description}
                    </p>
                  ) : null}
                  <div>
                    <Button
                      variant="link"
                      small
                      onClick={() => removeFlow(index)}
                      disabled={busy}
                      aria-label={`${TEST_GEN_E2E_REMOVE_FLOW} ${index + 1}`}
                    >
                      {TEST_GEN_E2E_REMOVE_FLOW}
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        <div>
          <Button variant="secondary" small onClick={addFlow} disabled={busy}>
            {TEST_GEN_E2E_ADD_FLOW}
          </Button>
        </div>
      </section>
    </ModalDialog>
  );
}
