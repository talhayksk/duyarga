/**
 * E-01 — İlk açılış: gizlilik ve veri akışı onayı.
 * Accept records a persistent consent through `consents.grant` with the text
 * identity from `app.bootstrap` (privacy_text_id / privacy_text_version) and
 * advances to E-02; reject closes the window inside Tauri (no consent record,
 * no data processing, no network request) or shows the local exit screen in
 * the browser preview.
 */
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  PRIVACY_FOOTNOTE,
  PRIVACY_HEADING,
  PRIVACY_TEXT_SHA256,
} from '../../domain/privacyText';
import {
  PRIVACY_SUBJECT_LABEL,
  consentSaveErrorMessage,
  type ShellData,
} from '../../ipc/adapters';
import { useIpc } from '../../app/ipcContext';
import { useGrantPrivacyConsent } from '../../app/queries';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { PrivacyNotice } from '../../components/PrivacyNotice';
import { ScreenTitle } from '../../components/ScreenTitle';
import { OnboardingLayout } from './OnboardingLayout';
import styles from '../screens.module.css';

export function PrivacyConsentScreen({ shell }: { shell: ShellData }) {
  const navigate = useNavigate();
  const { native } = useIpc();
  const grant = useGrantPrivacyConsent();
  const [exited, setExited] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  async function handleAccept() {
    setSaveError(null);
    try {
      await grant.mutateAsync({
        text_id: shell.privacyText.textId,
        text_version: shell.privacyText.textVersion,
        text_sha256: PRIVACY_TEXT_SHA256,
        subject_label: PRIVACY_SUBJECT_LABEL,
      });
      navigate('/onboarding/workspace');
    } catch (error) {
      setSaveError(consentSaveErrorMessage(error));
    }
  }

  async function handleReject() {
    if (native.available) {
      try {
        await native.closeWindow();
        return;
      } catch {
        // Window close failed (e.g. shell not reachable): fall through to the local exit screen.
      }
    }
    setExited(true);
  }

  if (exited) {
    return (
      <OnboardingLayout step={1}>
        <ScreenTitle>Duyarga'dan çıkıldı</ScreenTitle>
        <p className={styles.lead}>
          Kabul etmediğiniz için hiçbir veri işlenmedi. Duyarga'yı kapatabilirsiniz.
        </p>
      </OnboardingLayout>
    );
  }

  return (
    <OnboardingLayout step={1}>
      <ScreenTitle>{PRIVACY_HEADING}</ScreenTitle>
      <PrivacyNotice blockLevel={2} />
      {saveError ? (
        <ErrorBox message={saveError} actionLabel="Yeniden dene" onAction={handleAccept} />
      ) : null}
      <div className={styles.consentActions}>
        <Button variant="primary" onClick={handleAccept} disabled={grant.isPending}>
          {grant.isPending ? 'Kabul ediliyor…' : 'Kabul ediyorum ve başla'}
        </Button>
        <Button
          variant="secondary"
          onClick={() => void handleReject()}
          disabled={grant.isPending}
        >
          Kabul etmiyorum, çık
        </Button>
      </div>
      <p className={styles.consentFootnote}>{PRIVACY_FOOTNOTE}</p>
    </OnboardingLayout>
  );
}
