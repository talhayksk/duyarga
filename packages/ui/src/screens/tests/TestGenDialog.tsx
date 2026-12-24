/**
 * E-31 — .NET test generation form (#14, UX F6c): API endpoint rows (method +
 * path + optional description) and/or module rows (name + optional
 * description) plus the test environment URL (required when endpoints are
 * present; "Belirtilmeden ve onaylanmadan dış adrese istek gönderilmez.").
 * Inline validation uses role=alert + aria-invalid + aria-describedby; the
 * dialog follows the shared approval pattern (focus on heading, Esc = Vazgeç).
 */
import { useState } from 'react';
import type { TestGenerateSelection } from '../../ipc/contract';
import {
  TEST_GEN_ADD_ENDPOINT,
  TEST_GEN_ADD_MODULE,
  TEST_GEN_CANCEL,
  TEST_GEN_DESC_LABEL,
  TEST_GEN_ENDPOINTS_HEADING,
  TEST_GEN_ENDPOINTS_HINT,
  TEST_GEN_ENV_HEADING,
  TEST_GEN_ENV_URL_LABEL,
  TEST_GEN_ENV_URL_NOTE,
  TEST_GEN_ENV_URL_PLACEHOLDER,
  TEST_GEN_EYEBROW,
  TEST_GEN_INTRO,
  TEST_GEN_METHODS,
  TEST_GEN_METHOD_LABEL,
  TEST_GEN_MODULES_HEADING,
  TEST_GEN_MODULES_HINT,
  TEST_GEN_MODULE_NAME_LABEL,
  TEST_GEN_MODULE_PLACEHOLDER,
  TEST_GEN_PATH_LABEL,
  TEST_GEN_PATH_PLACEHOLDER,
  TEST_GEN_REMOVE_ENDPOINT,
  TEST_GEN_REMOVE_MODULE,
  TEST_GEN_SUBMIT,
  TEST_GEN_SUBMITTING,
  TEST_GEN_TITLE,
  emptyTestGenForm,
  validateTestGenForm,
  type TestGenFormErrors,
  type TestGenFormInput,
} from '../../domain/testAi';
import { Button } from '../../components/Button';
import { ModalDialog } from '../../components/ModalDialog';
import comp from '../../components/components.module.css';
import styles from '../screens.module.css';

export interface TestGenDialogProps {
  busy: boolean;
  onCancel: () => void;
  onSubmit: (selection: TestGenerateSelection) => void;
}

export function TestGenDialog({ busy, onCancel, onSubmit }: TestGenDialogProps) {
  const [form, setForm] = useState<TestGenFormInput>(() => emptyTestGenForm());
  const [errors, setErrors] = useState<TestGenFormErrors>({});

  function updateEndpoint(index: number, patch: Partial<TestGenFormInput['endpoints'][number]>) {
    setForm((prev) => ({
      ...prev,
      endpoints: prev.endpoints.map((row, i) => (i === index ? { ...row, ...patch } : row)),
    }));
    setErrors((prev) => {
      if (!prev.endpoints?.[index]) return prev;
      const nextEndpoints = { ...prev.endpoints };
      delete nextEndpoints[index];
      return { ...prev, endpoints: Object.keys(nextEndpoints).length > 0 ? nextEndpoints : undefined };
    });
  }

  function updateModule(index: number, patch: Partial<TestGenFormInput['modules'][number]>) {
    setForm((prev) => ({
      ...prev,
      modules: prev.modules.map((row, i) => (i === index ? { ...row, ...patch } : row)),
    }));
    setErrors((prev) => {
      if (!prev.modules?.[index]) return prev;
      const nextModules = { ...prev.modules };
      delete nextModules[index];
      return { ...prev, modules: Object.keys(nextModules).length > 0 ? nextModules : undefined };
    });
  }

  function addEndpoint() {
    setForm((prev) => ({
      ...prev,
      endpoints: [...prev.endpoints, { method: 'GET', path: '', description: '' }],
    }));
  }

  function removeEndpoint(index: number) {
    setForm((prev) => ({ ...prev, endpoints: prev.endpoints.filter((_, i) => i !== index) }));
    setErrors({});
  }

  function addModule() {
    setForm((prev) => ({ ...prev, modules: [...prev.modules, { name: '', description: '' }] }));
  }

  function removeModule(index: number) {
    setForm((prev) => ({ ...prev, modules: prev.modules.filter((_, i) => i !== index) }));
    setErrors({});
  }

  function handleSubmit() {
    if (busy) return;
    const result = validateTestGenForm(form);
    setErrors(result.errors);
    if (result.selection) onSubmit(result.selection);
  }

  const hasErrors =
    errors.selection !== undefined ||
    errors.testEnvUrl !== undefined ||
    errors.endpoints !== undefined ||
    errors.modules !== undefined;

  return (
    <ModalDialog
      title={TEST_GEN_TITLE}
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
      <p>{TEST_GEN_INTRO}</p>

      {hasErrors ? (
        <div role="alert" className={styles.riskBlock} data-testid="test-gen-form-errors">
          <p className={styles.riskBlockTitle}>Form eksik veya geçersiz</p>
          {errors.selection ? <p>{errors.selection}</p> : null}
          {errors.testEnvUrl ? <p>Test ortamı adresi eksik veya geçersiz.</p> : null}
          {errors.endpoints
            ? Object.entries(errors.endpoints).map(([index, row]) => (
                <p key={`endpoint-error-${index}`}>
                  Uç nokta {Number(index) + 1}: {row.method ?? row.path}
                </p>
              ))
            : null}
          {errors.modules
            ? Object.entries(errors.modules).map(([index, row]) => (
                <p key={`module-error-${index}`}>
                  Modül {Number(index) + 1}: {row.name}
                </p>
              ))
            : null}
        </div>
      ) : null}

      <section className={styles.testGenSection} aria-labelledby="test-gen-endpoints-heading">
        <h3 id="test-gen-endpoints-heading" className={styles.subTitle}>
          {TEST_GEN_ENDPOINTS_HEADING}
        </h3>
        <p className={styles.small}>{TEST_GEN_ENDPOINTS_HINT}</p>
        {form.endpoints.length === 0 ? (
          <p className={styles.small}>Henüz uç nokta eklenmedi.</p>
        ) : (
          <ul className={styles.testGenRows}>
            {form.endpoints.map((row, index) => {
              const rowErrors = errors.endpoints?.[index];
              const pathErrorId = `test-gen-endpoint-${index}-path-error`;
              const methodErrorId = `test-gen-endpoint-${index}-method-error`;
              return (
                <li key={`endpoint-${index}`} className={styles.testGenRow}>
                  <div className={styles.testGenRowFields}>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_METHOD_LABEL} {index + 1}
                      </span>
                      <select
                        className={comp.select}
                        value={row.method}
                        onChange={(event) => updateEndpoint(index, { method: event.target.value })}
                        aria-invalid={rowErrors?.method ? true : undefined}
                        aria-describedby={rowErrors?.method ? methodErrorId : undefined}
                        disabled={busy}
                      >
                        {TEST_GEN_METHODS.map((method) => (
                          <option key={method} value={method}>
                            {method}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_PATH_LABEL} {index + 1}
                      </span>
                      <input
                        type="text"
                        className={comp.input}
                        value={row.path}
                        placeholder={TEST_GEN_PATH_PLACEHOLDER}
                        onChange={(event) => updateEndpoint(index, { path: event.target.value })}
                        aria-invalid={rowErrors?.path ? true : undefined}
                        aria-describedby={rowErrors?.path ? pathErrorId : undefined}
                        disabled={busy}
                      />
                    </label>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_DESC_LABEL} {index + 1}
                      </span>
                      <input
                        type="text"
                        className={comp.input}
                        value={row.description}
                        onChange={(event) =>
                          updateEndpoint(index, { description: event.target.value })
                        }
                        disabled={busy}
                      />
                    </label>
                  </div>
                  {rowErrors?.method ? (
                    <p id={methodErrorId} role="alert" className={styles.fieldError}>
                      {rowErrors.method}
                    </p>
                  ) : null}
                  {rowErrors?.path ? (
                    <p id={pathErrorId} role="alert" className={styles.fieldError}>
                      {rowErrors.path}
                    </p>
                  ) : null}
                  <div>
                    <Button
                      variant="link"
                      small
                      onClick={() => removeEndpoint(index)}
                      disabled={busy}
                      aria-label={`${TEST_GEN_REMOVE_ENDPOINT} ${index + 1}`}
                    >
                      {TEST_GEN_REMOVE_ENDPOINT}
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        <div>
          <Button variant="secondary" small onClick={addEndpoint} disabled={busy}>
            {TEST_GEN_ADD_ENDPOINT}
          </Button>
        </div>
      </section>

      <section className={styles.testGenSection} aria-labelledby="test-gen-modules-heading">
        <h3 id="test-gen-modules-heading" className={styles.subTitle}>
          {TEST_GEN_MODULES_HEADING}
        </h3>
        <p className={styles.small}>{TEST_GEN_MODULES_HINT}</p>
        {form.modules.length === 0 ? (
          <p className={styles.small}>Henüz modül eklenmedi.</p>
        ) : (
          <ul className={styles.testGenRows}>
            {form.modules.map((row, index) => {
              const rowErrors = errors.modules?.[index];
              const nameErrorId = `test-gen-module-${index}-name-error`;
              return (
                <li key={`module-${index}`} className={styles.testGenRow}>
                  <div className={styles.testGenRowFields}>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_MODULE_NAME_LABEL} {index + 1}
                      </span>
                      <input
                        type="text"
                        className={comp.input}
                        value={row.name}
                        placeholder={TEST_GEN_MODULE_PLACEHOLDER}
                        onChange={(event) => updateModule(index, { name: event.target.value })}
                        aria-invalid={rowErrors?.name ? true : undefined}
                        aria-describedby={rowErrors?.name ? nameErrorId : undefined}
                        disabled={busy}
                      />
                    </label>
                    <label className={comp.field}>
                      <span className={comp.fieldLabel}>
                        {TEST_GEN_DESC_LABEL} {index + 1}
                      </span>
                      <input
                        type="text"
                        className={comp.input}
                        value={row.description}
                        onChange={(event) =>
                          updateModule(index, { description: event.target.value })
                        }
                        disabled={busy}
                      />
                    </label>
                  </div>
                  {rowErrors?.name ? (
                    <p id={nameErrorId} role="alert" className={styles.fieldError}>
                      {rowErrors.name}
                    </p>
                  ) : null}
                  <div>
                    <Button
                      variant="link"
                      small
                      onClick={() => removeModule(index)}
                      disabled={busy}
                      aria-label={`${TEST_GEN_REMOVE_MODULE} ${index + 1}`}
                    >
                      {TEST_GEN_REMOVE_MODULE}
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        <div>
          <Button variant="secondary" small onClick={addModule} disabled={busy}>
            {TEST_GEN_ADD_MODULE}
          </Button>
        </div>
      </section>

      <section className={styles.testGenSection} aria-labelledby="test-gen-env-heading">
        <h3 id="test-gen-env-heading" className={styles.subTitle}>
          {TEST_GEN_ENV_HEADING}
        </h3>
        <label htmlFor="test-gen-env-url" className={comp.fieldLabel}>
          {TEST_GEN_ENV_URL_LABEL}
        </label>
        <input
          id="test-gen-env-url"
          type="text"
          inputMode="url"
          className={comp.input}
          value={form.testEnvUrl}
          placeholder={TEST_GEN_ENV_URL_PLACEHOLDER}
          onChange={(event) => {
            setForm((prev) => ({ ...prev, testEnvUrl: event.target.value }));
            setErrors((prev) => ({ ...prev, testEnvUrl: undefined }));
          }}
          aria-invalid={errors.testEnvUrl ? true : undefined}
          aria-describedby={
            errors.testEnvUrl ? 'test-gen-env-note test-gen-env-error' : 'test-gen-env-note'
          }
          disabled={busy}
        />
        <p id="test-gen-env-note" className={styles.small}>
          {TEST_GEN_ENV_URL_NOTE}
        </p>
        {errors.testEnvUrl ? (
          <p id="test-gen-env-error" role="alert" className={styles.fieldError}>
            {errors.testEnvUrl}
          </p>
        ) : null}
      </section>
    </ModalDialog>
  );
}
