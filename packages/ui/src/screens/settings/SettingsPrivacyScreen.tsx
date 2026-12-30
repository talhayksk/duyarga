/**
 * E-06 — Ayarlar → Gizlilik: consent record (who / when / statement version),
 * telemetry off by default (settings.get telemetry_enabled) and the E-01
 * privacy notice re-readable in full (ticket #01).
 *
 * P3 (ticket #32 / #29):
 *  - "Uygulama güncellemeleri": current version + channel, manual
 *    `appUpdate.check` ([Güncellemeyi denetle]), last-check status line and the
 *    shared E-10 UpdateBanner actions (install / approval / progress / errors);
 *  - "Kaldırma": E-11 uninstall local-data choice (keep is the default).
 *
 * Heading order stays h1 (Ayarlar) → tabs → screen h2 (#38 UX-15). The screen
 * makes no automatic update request, so the earlier cross-layer request
 * fixtures stay unchanged; the check runs only on the explicit button.
 */
import { formatDateTime } from '../../domain/format';
import { PRIVACY_HEADING } from '../../domain/privacyText';
import {
  UPDATE_CARD_TITLE,
  UPDATE_CHECKING,
  UPDATE_CHECK_BUTTON,
  UPDATE_NO_AUTO_INSTALL_NOTE,
  UNINSTALL_HEADING,
  appUpdateStatusLine,
} from '../../domain/appUpdate';
import {
  channelLabel,
  findActivePrivacyConsent,
  formatConsentSubject,
  type ShellData,
} from '../../ipc/adapters';
import { useConsents } from '../../app/queries';
import { useUpdateActions } from '../../app/useAppUpdate';
import { useUpdateStore } from '../../state/updateStore';
import { Button } from '../../components/Button';
import { ErrorBox } from '../../components/Feedback';
import { PrivacyNotice } from '../../components/PrivacyNotice';
import { ScreenTitle } from '../../components/ScreenTitle';
import { UpdateBanner } from '../../components/UpdateBanner';
import { UninstallDataChoice } from './UninstallDataChoice';
import styles from '../screens.module.css';

export function SettingsPrivacyScreen({ shell }: { shell: ShellData }) {
  const consents = useConsents();
  const consent = consents.data ? findActivePrivacyConsent(consents.data.items) : null;

  const check = useUpdateStore((s) => s.check);
  const checkedAt = useUpdateStore((s) => s.checkedAt);
  const checking = useUpdateStore((s) => s.checking);
  const checkError = useUpdateStore((s) => s.checkError);
  const preparing = useUpdateStore((s) => s.preparing);
  const state = useUpdateStore((s) => s.state);
  const { check: runCheck } = useUpdateActions();

  const currentVersion = check?.current_version ?? shell.app.version;
  const channelText = check
    ? channelLabel(check.channel)
    : shell.app.channelLabel;
  const statusLine = appUpdateStatusLine({
    check,
    checkedAt,
    checkError,
    currentVersion,
    channelLabel: channelLabel(check?.channel ?? shell.settings.update_channel),
  });
  const checkDisabled = checking || preparing || state === 'installing';

  return (
    <div className={styles.page}>
      <ScreenTitle level={2}>Gizlilik</ScreenTitle>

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

      <section className={styles.card} aria-labelledby="app-update-title">
        <h2 id="app-update-title" className={styles.cardTitle}>
          {UPDATE_CARD_TITLE}
        </h2>
        <p data-testid="app-update-version">
          Sürüm {currentVersion} • kanal: {channelText}
        </p>
        <p role="status" className={styles.muted} data-testid="app-update-status">
          {statusLine}
        </p>
        <div className={styles.consentActions}>
          <Button
            variant="secondary"
            onClick={() => void runCheck()}
            disabled={checkDisabled}
          >
            {checking ? UPDATE_CHECKING : UPDATE_CHECK_BUTTON}
          </Button>
        </div>
        <p className={styles.muted}>{UPDATE_NO_AUTO_INSTALL_NOTE}</p>
        {/* Manual [İndir ve kur] (available) and the approval step are shared with the Panel banner. */}
        <UpdateBanner alwaysShowAvailable dEnabled={shell.d.state === 'enabled'} />
      </section>

      <section className={styles.card} aria-labelledby="uninstall-title">
        <h2 id="uninstall-title" className={styles.cardTitle}>
          {UNINSTALL_HEADING}
        </h2>
        <UninstallDataChoice />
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
