/**
 * E-10 application update banner + approval step (ticket #32, §13.6).
 *
 * States (driven by `useUpdateStore` + `evt.appUpdate`):
 *  - available  -> role="status" banner: "Duyarga 1.1.0 hazır (kararlı kanal).
 *                  Şu anki sürüm: 1.0.0." + D note (when D is enabled) +
 *                  [İndir ve kur] / [Daha sonra].
 *  - preparing  -> [İndir ve kur] called `prepareInstall` (no download yet).
 *  - confirm    -> approval dialog (B-01 frame): version, current version, D
 *                  note, "onaylamadan önce hiçbir şey indirilmez"; [Vazgeç] /
 *                  [Onayla ve kur] -> `appUpdate.install({confirm_token})`.
 *  - downloading/installing -> role="status" progress text (cannot be cancelled).
 *  - failed     -> role="alert" error copy (APP_UPDATE_NETWORK / SIGNATURE /
 *                  NOT_AVAILABLE / FAILED) + [Yeniden denetle].
 *
 * The banner renders on the Panel. Settings → Gizlilik reuses it with
 * `alwaysShowAvailable` so a dismissed Panel banner can still be installed
 * from Settings.
 */
import { useUpdateStore, isUpdateBannerAvailable } from '../state/updateStore';
import { useUpdateActions } from '../app/useAppUpdate';
import {
  UPDATE_BANNER_EYEBROW,
  UPDATE_CONFIRM_APPROVE,
  UPDATE_CONFIRM_CANCEL,
  UPDATE_CONFIRM_EYEBROW,
  UPDATE_CONFIRM_NOTE,
  UPDATE_CONFIRM_TITLE,
  UPDATE_DOWNLOADING,
  UPDATE_DOWNLOAD_INSTALL,
  UPDATE_D_NOTE,
  UPDATE_INSTALLING,
  UPDATE_LATER,
  UPDATE_RETRY_CHECK,
  appUpdateAvailableLine,
  appUpdateChannelName,
  appUpdateErrorMessage,
} from '../domain/appUpdate';
import { Button } from './Button';
import { ModalDialog } from './ModalDialog';
import styles from './components.module.css';

export interface UpdateBannerProps {
  /** UI copy note when D monitoring is enabled (update stops D temporarily). */
  dEnabled?: boolean;
  /** Ignore the [Daha sonra] dismissal (Settings → Gizlilik). */
  alwaysShowAvailable?: boolean;
}

export function UpdateBanner({ dEnabled = false, alwaysShowAvailable = false }: UpdateBannerProps) {
  const check = useUpdateStore((s) => s.check);
  const checking = useUpdateStore((s) => s.checking);
  const preparing = useUpdateStore((s) => s.preparing);
  const confirm = useUpdateStore((s) => s.confirm);
  const state = useUpdateStore((s) => s.state);
  const installingCall = useUpdateStore((s) => s.installingCall);
  const errorCode = useUpdateStore((s) => s.errorCode);
  const dismissedVersion = useUpdateStore((s) => s.dismissedVersion);
  const dismiss = useUpdateStore((s) => s.dismiss);
  const cancelConfirm = useUpdateStore((s) => s.cancelConfirm);
  const available = useUpdateStore(isUpdateBannerAvailable);
  const { check: runCheck, startInstall, confirmInstall } = useUpdateActions();

  const currentVersion = check?.current_version ?? '';
  const latestVersion = check?.latest_version ?? '';
  const failed = state === 'failed';
  // `appUpdate.prepareInstall` marks the BE state `downloading` before any
  // download (it only issues the confirm token), so progress is shown only
  // while `appUpdate.install` is in flight or after it reported `installing`.
  const downloadingCall = installingCall && state !== 'installing';
  const inFlight = installingCall || state === 'installing';
  const progressLine = downloadingCall ? UPDATE_DOWNLOADING : UPDATE_INSTALLING;

  const showAvailable =
    available &&
    confirm === null &&
    !inFlight &&
    !failed &&
    (alwaysShowAvailable || dismissedVersion !== latestVersion);
  const errorText = errorCode ? appUpdateErrorMessage(errorCode, currentVersion) : null;

  return (
    <>
      {inFlight ? (
        <div role="status" className={styles.updateBanner} data-testid="update-progress">
          <p className={styles.updateBannerText}>
            <strong>{UPDATE_BANNER_EYEBROW}</strong> — {progressLine}
          </p>
          {dEnabled ? <p className={styles.updateBannerNote}>{UPDATE_D_NOTE}</p> : null}
        </div>
      ) : null}

      {failed ? (
        <div role="alert" className={styles.updateBanner} data-testid="update-error">
          <p className={styles.updateBannerText}>
            <strong>{UPDATE_BANNER_EYEBROW}</strong> — {errorText ?? appUpdateErrorMessage(null, currentVersion)}
          </p>
          <div className={styles.updateBannerActions}>
            <Button variant="secondary" small onClick={() => void runCheck()}>
              {UPDATE_RETRY_CHECK}
            </Button>
          </div>
        </div>
      ) : null}

      {!inFlight && !failed && showAvailable ? (
        <div role="status" className={styles.updateBanner} data-testid="update-banner">
          <div className={styles.updateBannerStack}>
            <p className={styles.updateBannerText}>
              {appUpdateAvailableLine(latestVersion, check?.channel, currentVersion)}
            </p>
            {dEnabled ? <p className={styles.updateBannerNote}>{UPDATE_D_NOTE}</p> : null}
          </div>
          <div className={styles.updateBannerActions}>
            <Button
              variant="primary"
              small
              disabled={preparing || check === null}
              onClick={() => void startInstall(latestVersion)}
            >
              {UPDATE_DOWNLOAD_INSTALL}
            </Button>
            {alwaysShowAvailable ? null : (
              <Button variant="secondary" small onClick={() => dismiss(latestVersion)}>
                {UPDATE_LATER}
              </Button>
            )}
          </div>
        </div>
      ) : null}

      {!inFlight && !failed && !showAvailable && errorText ? (
        <div role="alert" className={styles.updateBanner} data-testid="update-error">
          <p className={styles.updateBannerText}>{errorText}</p>
          <div className={styles.updateBannerActions}>
            <Button
              variant="secondary"
              small
              disabled={checking}
              onClick={() => void runCheck()}
            >
              {UPDATE_RETRY_CHECK}
            </Button>
          </div>
        </div>
      ) : null}

      {confirm ? (
        <ModalDialog
          title={UPDATE_CONFIRM_TITLE}
          eyebrow={UPDATE_CONFIRM_EYEBROW}
          onClose={() => {
            if (!preparing) cancelConfirm();
          }}
          dismissable={!preparing}
          footer={
            <>
              <Button variant="secondary" onClick={cancelConfirm} disabled={preparing}>
                {UPDATE_CONFIRM_CANCEL}
              </Button>
              <Button
                variant="primary"
                onClick={() => void confirmInstall()}
                disabled={preparing}
              >
                {UPDATE_CONFIRM_APPROVE}
              </Button>
            </>
          }
        >
          <div className={styles.updateConfirmBody}>
            <p>
              <strong>{`Duyarga ${confirm.version}`}</strong>{' '}
              {`(${appUpdateChannelName(check?.channel)}) • ${UPDATE_BANNER_EYEBROW}`}
            </p>
            <p>{appUpdateAvailableLine(confirm.version, check?.channel, currentVersion)}</p>
            {dEnabled ? <p>{UPDATE_D_NOTE}</p> : null}
            <p className={styles.updateBannerNote}>{UPDATE_CONFIRM_NOTE}</p>
          </div>
        </ModalDialog>
      ) : null}
    </>
  );
}
