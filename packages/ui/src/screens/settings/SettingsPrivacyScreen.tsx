/**
 * E-06 — Ayarlar → Gizlilik: consent record (who / when / statement version),
 * telemetry off by default (settings.get telemetry_enabled) and the E-01
 * privacy notice re-readable in full (ticket #01).
 */
import { formatDateTime } from '../../domain/format';
import { PRIVACY_HEADING } from '../../domain/privacyText';
import {
  findActivePrivacyConsent,
  formatConsentSubject,
  type ShellData,
} from '../../ipc/adapters';
import { useConsents } from '../../app/queries';
import { ErrorBox } from '../../components/Feedback';
import { PrivacyNotice } from '../../components/PrivacyNotice';
import { ScreenTitle } from '../../components/ScreenTitle';
import styles from '../screens.module.css';

export function SettingsPrivacyScreen({ shell }: { shell: ShellData }) {
  const consents = useConsents();
  const consent = consents.data ? findActivePrivacyConsent(consents.data.items) : null;

  return (
    <div className={styles.page}>
      <div className={styles.stackSm}>
        <p className={styles.eyebrow}>Ayarlar</p>
        <ScreenTitle>Gizlilik</ScreenTitle>
      </div>

      <section className={styles.card} aria-labelledby="consent-record-title">
        <h2 id="consent-record-title" className={styles.cardTitle}>
          Onay kaydı
        </h2>
        {consents.isPending ? (
          <p role="status">Yükleniyor…</p>
        ) : consents.isError ? (
          <ErrorBox
            message="Onay kaydı okunamadı."
            actionLabel="Yeniden dene"
            onAction={() => void consents.refetch()}
          />
        ) : consent ? (
          <>
            <p>
              Kabul eden: {formatConsentSubject(consent.subject_label)} •{' '}
              {formatDateTime(consent.granted_at)}
            </p>
            <p className={styles.muted}>
              Bilgilendirme metni: {consent.text_id} (sürüm {consent.text_version})
            </p>
          </>
        ) : (
          <p>Onay kaydı bulunamadı.</p>
        )}
      </section>

      <section className={styles.card} aria-labelledby="telemetry-title">
        <h2 id="telemetry-title" className={styles.cardTitle}>
          Telemetri
        </h2>
        <p>
          Kullanım verisi/telemetri:{' '}
          {shell.telemetryEnabled ? 'Açık' : 'Kapalı (varsayılan)'}
        </p>
        <p className={styles.muted}>
          Telemetri varsayılan olarak kapalıdır ve açık onayınız olmadan açılmaz.
        </p>
      </section>

      <section className={styles.card} aria-labelledby="privacy-notice-title">
        <h2 id="privacy-notice-title" className={styles.cardTitle}>
          {PRIVACY_HEADING}
        </h2>
        <PrivacyNotice blockLevel={3} />
      </section>
    </div>
  );
}
