/**
 * E-13 — AI context approval dialog (#07/#08 + #33 connection kinds).
 *
 * Shows the provider/destination, the exact "Gönderilecek" items (label +
 * size + optional preview toggle) and the "Gönderilmeyecek" list, states that
 * the approval is valid for this call only and offers [Vazgeç] / [Onayla ve
 * gönder]. There is deliberately no "remember" option (UX K2). After approval
 * the dialog shows "Yanıt bekleniyor…" with [İptal] (records a denial/cancel;
 * nothing else is sent). Esc = Vazgeç / İptal; focus starts on the heading.
 *
 * #33: the destination line comes from the connection kind + provider label
 * (BYOK unchanged; CLI "CLI: opencode (kendi oturumu — opencode'un
 * yapılandırdığı sağlayıcı)" + its note; local "Yerel model — Ollama (veri
 * cihazdan çıkmaz)"). The CLI note is linked to the dialog via
 * aria-describedby.
 */
import { useState } from 'react';
import type { ContextPhase } from '../../state/fixFlowStore';
import type { AiCallView } from '../../ipc/adapters';
import {
  CONTEXT_APPROVE,
  CONTEXT_CANCEL,
  CONTEXT_DENY,
  CONTEXT_DIALOG_TITLE,
  CONTEXT_NOT_SENT_HEADING,
  CONTEXT_PREVIEW_HIDE,
  CONTEXT_PREVIEW_SHOW,
  CONTEXT_SENT_HEADING,
  CONTEXT_WAITING,
  cliAgentFromLabel,
  cliContextNote,
  contextBody,
  contextDestinationLabel,
} from '../../domain/decisions';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { ModalDialog } from '../../components/ModalDialog';
import styles from '../screens.module.css';

export interface AiContextDialogProps {
  call: AiCallView;
  phase: ContextPhase;
  busy: boolean;
  error: string | null;
  onApprove: () => void;
  onDeny: () => void;
  onCloseError: () => void;
  /** Optional waiting copy override (e.g. "Testler üretiliyor…" for #14). */
  waitingLabel?: string;
}

export function AiContextDialog({
  call,
  phase,
  busy,
  error,
  onApprove,
  onDeny,
  onCloseError,
  waitingLabel = CONTEXT_WAITING,
}: AiContextDialogProps) {
  const [expanded, setExpanded] = useState<Set<number>>(() => new Set());

  const destination = contextDestinationLabel(call.connectionKind, call.providerLabel);
  const body = contextBody(call.connectionKind, destination);
  const cliAgent = call.connectionKind === 'cli' ? cliAgentFromLabel(call.providerLabel) : null;
  const cliNote = cliAgent !== null ? cliContextNote(cliAgent) : null;

  function togglePreview(index: number) {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  }

  if (phase === 'error') {
    return (
      <ModalDialog
        title={CONTEXT_DIALOG_TITLE}
        eyebrow={call.providerLabel}
        onClose={onCloseError}
        footer={
          <Button variant="secondary" onClick={onCloseError}>
            Kapat
          </Button>
        }
      >
        <ErrorBox message={error ?? 'AI sağlayıcısına ulaşılamadı (çevrimdışı). Bağlam gönderilmedi.'} />
      </ModalDialog>
    );
  }

  if (phase === 'waiting') {
    return (
      <ModalDialog
        title={CONTEXT_DIALOG_TITLE}
        eyebrow={call.providerLabel}
        onClose={onDeny}
        footer={
          <Button variant="secondary" onClick={onDeny}>
            {CONTEXT_CANCEL}
          </Button>
        }
      >
        <p role="status" className={styles.guidanceTitle}>
          {waitingLabel}
        </p>
        <p id="context-destination">{body}</p>
        {cliNote ? (
          <p id="context-cli-note" className={styles.noticeStatus}>
            {cliNote}
          </p>
        ) : null}
      </ModalDialog>
    );
  }

  return (
    <ModalDialog
      title={CONTEXT_DIALOG_TITLE}
      eyebrow={call.providerLabel}
      describedBy={cliNote ? 'context-destination context-cli-note' : 'context-destination'}
      onClose={() => {
        if (!busy) onDeny();
      }}
      dismissable={!busy}
      footer={
        <>
          <Button variant="secondary" onClick={onDeny} disabled={busy}>
            {CONTEXT_DENY}
          </Button>
          <Button variant="primary" onClick={onApprove} disabled={busy}>
            {busy ? 'Gönderiliyor…' : CONTEXT_APPROVE}
          </Button>
        </>
      }
    >
      <p id="context-destination">{body}</p>
      {cliNote ? (
        <p id="context-cli-note" className={styles.noticeStatus}>
          {cliNote}
        </p>
      ) : null}

      <section className={styles.detailSection} aria-labelledby="context-sent-heading">
        <h3 id="context-sent-heading" className={styles.detailHeading}>
          {CONTEXT_SENT_HEADING}
        </h3>
        <div className={styles.contextLists}>
          <ul className={styles.contextList} aria-label={CONTEXT_SENT_HEADING}>
            {call.items.map((item, index) => {
              const open = expanded.has(index);
              const previewId = `context-preview-${index}`;
              return (
                <li key={`${item.label}-${index}`}>
                  <span>{item.label}</span>{' '}
                  <span className={styles.sizeTag}>{item.sizeLabel}</span>
                  {item.preview ? (
                    <>
                      {' '}
                      <Button
                        variant="link"
                        small
                        aria-expanded={open}
                        aria-controls={previewId}
                        onClick={() => togglePreview(index)}
                      >
                        {open ? CONTEXT_PREVIEW_HIDE : CONTEXT_PREVIEW_SHOW}
                      </Button>
                      {open ? (
                        <pre
                          id={previewId}
                          className={`${styles.codeBlock} ${styles.previewBlock}`}
                          aria-label={`${item.label} önizlemesi`}
                        >
                          <code>{item.preview}</code>
                        </pre>
                      ) : null}
                    </>
                  ) : null}
                </li>
              );
            })}
          </ul>
        </div>
      </section>

      <section className={styles.detailSection} aria-labelledby="context-not-sent-heading">
        <h3 id="context-not-sent-heading" className={styles.detailHeading}>
          {CONTEXT_NOT_SENT_HEADING}
        </h3>
        <ul className={styles.contextList} aria-label={CONTEXT_NOT_SENT_HEADING}>
          {call.notSent.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
      </section>
    </ModalDialog>
  );
}
