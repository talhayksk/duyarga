/**
 * E-11 — uninstall local-data choice (UX F10 step 4).
 *
 * The actual removal is performed by the OS uninstaller (NSIS / pkg / deb-rpm
 * scripts, P1/P2): there is no `app.uninstall` command in the v0.1.0 contract.
 * Inside the app this section captures the decision — "Sakla" (default) or
 * "Sil" — and, after [Kaldır], tells the user exactly which uninstaller option
 * applies to the chosen data option. No uninstall is faked here: nothing is
 * deleted and the running app is not closed.
 */
import { useState } from 'react';
import {
  UNINSTALL_CANCEL,
  UNINSTALL_DATA_QUESTION,
  UNINSTALL_DELETE_LABEL,
  UNINSTALL_DELETE_WARNING,
  UNINSTALL_INFO,
  UNINSTALL_KEEP_LABEL,
  UNINSTALL_SUBMIT,
  uninstallOutcomeText,
} from '../../domain/appUpdate';
import { Button } from '../../components/Button';
import { Callout } from '../../components/Feedback';
import styles from '../screens.module.css';

export function UninstallDataChoice() {
  const [choice, setChoice] = useState<'keep' | 'delete'>('keep');
  const [submitted, setSubmitted] = useState(false);

  return (
    <div className={styles.stack}>
      <p>{UNINSTALL_INFO}</p>

      {submitted ? (
        <>
          <p role="status" data-testid="uninstall-outcome">
            {uninstallOutcomeText(choice)}
          </p>
          <div className={styles.consentActions}>
            <Button
              variant="secondary"
              onClick={() => {
                setSubmitted(false);
                setChoice('keep');
              }}
            >
              {UNINSTALL_CANCEL}
            </Button>
          </div>
        </>
      ) : (
        <>
          <fieldset className={styles.choiceFieldset}>
            <legend>{UNINSTALL_DATA_QUESTION}</legend>
            <label className={styles.radioRow}>
              <input
                type="radio"
                name="uninstall-data-choice"
                value="keep"
                checked={choice === 'keep'}
                onChange={() => setChoice('keep')}
              />
              {UNINSTALL_KEEP_LABEL}
            </label>
            <label className={styles.radioRow}>
              <input
                type="radio"
                name="uninstall-data-choice"
                value="delete"
                checked={choice === 'delete'}
                onChange={() => setChoice('delete')}
              />
              {UNINSTALL_DELETE_LABEL}
            </label>
          </fieldset>

          {choice === 'delete' ? (
            <Callout tone="warning" label="Geri alınamaz">
              <p>{UNINSTALL_DELETE_WARNING}</p>
            </Callout>
          ) : null}

          <div className={styles.consentActions}>
            <Button variant="danger" onClick={() => setSubmitted(true)}>
              {UNINSTALL_SUBMIT}
            </Button>
            <Button variant="secondary" onClick={() => setChoice('keep')}>
              {UNINSTALL_CANCEL}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
