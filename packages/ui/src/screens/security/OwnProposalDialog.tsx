/**
 * E-19 — "Kendi önerimi uygula" instruction dialog (#09, UX F2 / G6 / §8.5).
 *
 * The user types a free-text solution instruction (max 4000 chars, required).
 *  - AI connected: [Diff'e çevir] → `fix.prepareAi({mode:'own_proposal',
 *    instruction})` → E-13 context approval (manifest includes the instruction)
 *    → E-20 → E-21.
 *  - No AI key: [Düzeltmeyi kendim düzenleyeceğim] → B-03 diff editor
 *    (`fix.prepareUserDiff` → E-20 → E-21).
 * Validation errors are inline and linked with aria-describedby/aria-invalid.
 */
import { useState } from 'react';
import { useFindingDetail } from '../../app/queries';
import {
  OWN_PROPOSAL_COUNTER_LABEL,
  OWN_PROPOSAL_EMPTY_ERROR,
  OWN_PROPOSAL_EYEBROW,
  OWN_PROPOSAL_HINT,
  OWN_PROPOSAL_LABEL,
  OWN_PROPOSAL_MAX,
  OWN_PROPOSAL_NO_AI_NOTE,
  OWN_PROPOSAL_PLACEHOLDER,
  OWN_PROPOSAL_SUBMIT_AI,
  OWN_PROPOSAL_SUBMIT_EDIT,
  OWN_PROPOSAL_TITLE,
  OWN_PROPOSAL_TOO_LONG_ERROR,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';
import comp from '../../components/components.module.css';

export interface OwnProposalDialogProps {
  findingId: string;
  aiConnected: boolean;
  onCancel: () => void;
  /** AI path: [Diff'e çevir]. */
  onSubmitAi: (instruction: string) => void;
  /** No-AI path: [Düzeltmeyi kendim düzenleyeceğim]. */
  onOpenEditor: (instruction: string) => void;
}

export function OwnProposalDialog({
  findingId,
  aiConnected,
  onCancel,
  onSubmitAi,
  onOpenEditor,
}: OwnProposalDialogProps) {
  const detail = useFindingDetail(findingId);
  const [instruction, setInstruction] = useState('');
  const [error, setError] = useState<string | null>(null);

  const hintId = 'own-proposal-hint';
  const counterId = 'own-proposal-counter';
  const errorId = 'own-proposal-error';

  function validate(value: string): string | null {
    if (value.trim().length === 0) return OWN_PROPOSAL_EMPTY_ERROR;
    if (value.length > OWN_PROPOSAL_MAX) return OWN_PROPOSAL_TOO_LONG_ERROR;
    return null;
  }

  function handleChange(value: string) {
    setInstruction(value);
    if (error) setError(validate(value));
  }

  function handleSubmit() {
    const nextError = validate(instruction);
    if (nextError) {
      setError(nextError);
      return;
    }
    setError(null);
    const trimmed = instruction.trim();
    if (aiConnected) onSubmitAi(trimmed);
    else onOpenEditor(trimmed);
  }

  const describedBy = [hintId, counterId, error ? errorId : null].filter(Boolean).join(' ');

  return (
    <ModalDialog
      title={OWN_PROPOSAL_TITLE}
      eyebrow={OWN_PROPOSAL_EYEBROW}
      onClose={onCancel}
      footer={
        <>
          <Button variant="secondary" onClick={onCancel}>
            Vazgeç
          </Button>
          <Button variant="primary" onClick={handleSubmit}>
            {aiConnected ? OWN_PROPOSAL_SUBMIT_AI : OWN_PROPOSAL_SUBMIT_EDIT}
          </Button>
        </>
      }
    >
      {detail.data ? (
        <p className={styles.small}>
          Bulgu: <strong>{detail.data.title}</strong>
          {detail.data.cwe_id ? (
            <>
              {' '}
              • <code className={styles.inlineCode}>{detail.data.cwe_id}</code>
            </>
          ) : null}
        </p>
      ) : null}

      <div className={comp.field}>
        <label htmlFor="own-proposal-instruction" className={comp.fieldLabel}>
          {OWN_PROPOSAL_LABEL}
        </label>
        <textarea
          id="own-proposal-instruction"
          className={comp.input}
          rows={5}
          value={instruction}
          placeholder={OWN_PROPOSAL_PLACEHOLDER}
          onChange={(event) => handleChange(event.target.value)}
          aria-describedby={describedBy}
          aria-invalid={error ? true : undefined}
          aria-errormessage={error ? errorId : undefined}
          autoComplete="off"
        />
        <p id={hintId} className={styles.small}>
          {OWN_PROPOSAL_HINT}
        </p>
        <p id={counterId} className={styles.small}>
          {OWN_PROPOSAL_COUNTER_LABEL(instruction.length)}
        </p>
        {error ? (
          <p id={errorId} role="alert" className={comp.fieldHint}>
            {error}
          </p>
        ) : null}
      </div>

      {!aiConnected ? <p className={styles.small}>{OWN_PROPOSAL_NO_AI_NOTE}</p> : null}
    </ModalDialog>
  );
}
