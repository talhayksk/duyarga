/**
 * "Risk kabul edildi olarak işaretle" confirmation dialog (UX §8.5):
 * "Bu bulgu risk kabul edildi olarak işaretlensin mi? Dosya değişmez; bulgu
 * kapatılmış sayılmaz ve raporda risk kabul edildi olarak görünür."
 * Optional note; [Vazgeç] / [İşaretle]; focus starts on the heading.
 */
import { useState } from 'react';
import {
  RISK_ACCEPT_BODY,
  RISK_ACCEPT_NOTE_LABEL,
  RISK_ACCEPT_TITLE,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import { ModalDialog } from '../../components/ModalDialog';
import comp from '../../components/components.module.css';

export function RiskAcceptDialog({
  pending,
  onCancel,
  onConfirm,
  count = 1,
}: {
  pending: boolean;
  onCancel: () => void;
  onConfirm: (note: string) => void;
  count?: number;
}) {
  const [note, setNote] = useState('');
  return (
    <ModalDialog
      title={RISK_ACCEPT_TITLE}
      eyebrow={count > 1 ? `${count} bulgu seçildi` : 'Bulgu kararı'}
      onClose={() => {
        if (!pending) onCancel();
      }}
      dismissable={!pending}
      footer={
        <>
          <Button variant="secondary" onClick={onCancel} disabled={pending}>
            Vazgeç
          </Button>
          <Button
            variant="primary"
            onClick={() => onConfirm(note.trim())}
            disabled={pending}
          >
            {pending ? 'İşaretleniyor…' : 'İşaretle'}
          </Button>
        </>
      }
    >
      <p>{RISK_ACCEPT_BODY}</p>
      <div className={comp.field}>
        <label htmlFor="risk-accept-note" className={comp.fieldLabel}>
          {RISK_ACCEPT_NOTE_LABEL}
        </label>
        <input
          id="risk-accept-note"
          type="text"
          className={comp.input}
          value={note}
          onChange={(event) => setNote(event.target.value)}
          maxLength={500}
          autoComplete="off"
        />
      </div>
    </ModalDialog>
  );
}
