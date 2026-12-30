/**
 * E-10 (application update banner + approval) and E-11 (uninstall data choice)
 * copy and view helpers.
 *
 * Wire shapes come from the P0 contract (`AppUpdate*.ts` in `src/generated`):
 *  - `appUpdate.check` never returns an error envelope for network/parse
 *    failures; `status` is `offline`/`error` and `error_code` carries the code.
 *  - `appUpdate.prepareInstall({version})` never downloads; it returns the
 *    single-use `confirm_token` the UI passes to `appUpdate.install` only
 *    after the user approves.
 *  - `evt.appUpdate {state, latest_version?}` invalidates the update state.
 */
import type {
  AppUpdateChannel,
  AppUpdateCheckResult,
  AppUpdateState,
} from '../ipc/contract';
import { userMessageForError } from '../ipc/errors';
import { formatDateTime } from './format';

export const UPDATE_CARD_TITLE = 'Uygulama güncellemeleri';
export const UPDATE_BANNER_EYEBROW = 'Güncelleme hazır';
export const UPDATE_BANNER_TITLE = 'Güncelleme hazır';
export const UPDATE_CHECK_BUTTON = 'Güncellemeyi denetle';
export const UPDATE_CHECKING = 'Denetleniyor…';
export const UPDATE_DOWNLOAD_INSTALL = 'İndir ve kur';
export const UPDATE_LATER = 'Daha sonra';
export const UPDATE_RETRY_CHECK = 'Yeniden denetle';
export const UPDATE_CONFIRM_EYEBROW = 'Güncelleme onayı';
export const UPDATE_CONFIRM_TITLE = 'Güncelleme kurulsun mu?';
export const UPDATE_CONFIRM_APPROVE = 'Onayla ve kur';
export const UPDATE_CONFIRM_CANCEL = 'Vazgeç';
export const UPDATE_DOWNLOADING = 'İndiriliyor…';
export const UPDATE_INSTALLING = 'Kuruluyor… Uygulama yeniden başlatılacak.';
export const UPDATE_CONFIRM_NOTE =
  'Onaylamadan önce hiçbir şey indirilmez veya kurulmaz. Kurulum başladıktan sonra iptal edilemez.';
export const UPDATE_D_NOTE =
  'D etkin - güncelleme sırasında izleme geçici olarak durur; güncelleme sonrası D yeniden etkin ve çalışır durumda olur.';
export const UPDATE_NEVER_CHECKED = 'Henüz denetlenmedi.';
export const UPDATE_NO_AUTO_INSTALL_NOTE =
  'Güncellemeler kullanıcı onayı olmadan indirilmez veya kurulmaz.';

/** 'stable' -> 'kararlı kanal', 'beta' -> 'beta kanal' (UX E-10 copy). */
export function appUpdateChannelName(channel: AppUpdateChannel | string | null | undefined): string {
  return channel === 'beta' ? 'beta kanal' : 'kararlı kanal';
}

/** "Duyarga 1.1.0 hazır (kararlı kanal). Şu anki sürüm: 1.0.0." (UX E-10). */
export function appUpdateAvailableLine(
  version: string,
  channel: AppUpdateChannel | string | null | undefined,
  currentVersion: string,
): string {
  return `Duyarga ${version} hazır (${appUpdateChannelName(channel)}). Şu anki sürüm: ${currentVersion}.`;
}

/** "Duyarga güncel (1.0.0, kararlı kanal). Son denetim: 21.12.2026 14:05." (UX G3 boş durum). */
export function appUpdateUpToDateLine(
  version: string,
  channel: AppUpdateChannel | string | null | undefined,
  checkedAt: string | null,
): string {
  const base = `Duyarga güncel (${version}, ${appUpdateChannelName(channel)}).`;
  return checkedAt ? `${base} Son denetim: ${formatDateTime(checkedAt)}.` : base;
}

/** "Güncelleme denetlenemedi: çevrimdışısınız." (UX G3 yetkisiz durum). */
export function appUpdateOfflineLine(): string {
  return 'Güncelleme denetlenemedi: çevrimdışısınız.';
}

/**
 * UX E-10/G3 failure copy for the four `APP_UPDATE_*` codes. Every failure
 * keeps the current version running; the version is written explicitly.
 */
export function appUpdateErrorMessage(
  code: string | null | undefined,
  currentVersion: string,
): string {
  const current = currentVersion || 'mevcut sürüm';
  if (code === 'APP_UPDATE_NETWORK') {
    return `Güncelleme indirilemedi (bağlantı kesildi). Mevcut sürüm (${current}) çalışmaya devam ediyor.`;
  }
  if (code === 'APP_UPDATE_SIGNATURE') {
    return `Güncelleme paketi doğrulanamadı (imza); kabul edilmedi. Mevcut sürüm (${current}) çalışmaya devam ediyor.`;
  }
  if (code === 'APP_UPDATE_NOT_AVAILABLE') {
    return `Güncelleme artık kullanılamıyor (yeni sürüm bilgisi güncel değil veya onay süresi doldu). Mevcut sürüm (${current}) çalışmaya devam ediyor.`;
  }
  if (code === 'APP_UPDATE_FAILED' || !code) {
    return `Güncelleme kurulamadı. Mevcut sürüm (${current}) çalışmaya devam ediyor.`;
  }
  return `${userMessageForError({ code })} Mevcut sürüm (${current}) çalışmaya devam ediyor.`;
}

/** Copy for the in-flight install states (`evt.appUpdate`/`appUpdate.install`). */
export function appUpdateProgressLine(state: AppUpdateState): string {
  if (state === 'downloading') return UPDATE_DOWNLOADING;
  return UPDATE_INSTALLING;
}

/**
 * One status line for Settings → Gizlilik: the state of the last check plus a
 * manual `appUpdate.check` outcome (never an invented result).
 */
export function appUpdateStatusLine(args: {
  check: AppUpdateCheckResult | null;
  checkedAt: string | null;
  checkError: string | null;
  currentVersion: string;
  channelLabel: string;
}): string {
  const { check, checkedAt, checkError, currentVersion, channelLabel } = args;
  if (checkError) return appUpdateErrorMessage(checkError, currentVersion);
  if (!check) return UPDATE_NEVER_CHECKED;
  switch (check.status) {
    case 'available':
      return appUpdateAvailableLine(
        check.latest_version ?? '',
        check.channel ?? channelLabel,
        check.current_version || currentVersion,
      );
    case 'up_to_date':
      return appUpdateUpToDateLine(
        check.latest_version ?? check.current_version ?? currentVersion,
        check.channel ?? channelLabel,
        checkedAt,
      );
    case 'offline':
      return appUpdateOfflineLine();
    case 'error':
      return appUpdateErrorMessage(check.error_code ?? 'APP_UPDATE_FAILED', currentVersion);
    default:
      return UPDATE_NEVER_CHECKED;
  }
}

/* ------------------------------------------------------------------ */
/* E-11 uninstall data choice copy                                     */
/* ------------------------------------------------------------------ */

export const UNINSTALL_HEADING = 'Kaldırma';
export const UNINSTALL_INFO =
  'Kaldırma projelerinizdeki dosyalara dokunmaz. D etkinse arka plan servisi durdurulup kaldırılır.';
export const UNINSTALL_DATA_QUESTION =
  'Yerel veriler (bulgular, raporlar, olay kayıtları) ne olsun?';
export const UNINSTALL_KEEP_LABEL = 'Sakla (varsayılan)';
export const UNINSTALL_DELETE_LABEL = 'Sil';
export const UNINSTALL_SUBMIT = 'Kaldır';
export const UNINSTALL_CANCEL = 'Vazgeç';
export const UNINSTALL_DELETE_WARNING =
  'Verileri sil seçilirse yerel bulgular, raporlar ve olay kayıtları kaldırmada kalıcı olarak silinir. Bu işlem geri alınamaz.';
export const UNINSTALL_UNINSTALLER_HINT =
  'Kaldırma işlemi işletim sisteminin kaldırıcısıyla tamamlanır (Ayarlar > Uygulamalar > Duyarga veya kurulum klasöründeki uninstall.exe).';

/** Guidance shown after [Kaldır] for the chosen data option (keep is the default). */
export function uninstallOutcomeText(choice: 'keep' | 'delete'): string {
  if (choice === 'delete') {
    return `${UNINSTALL_UNINSTALLER_HINT} Kaldırıcıda "Uygulama verilerini sil" kutusunu işaretleyin; yerel veriler (bulgular, raporlar, olay kayıtları) silinir. Arka planda çalışan ürün süreci kalmaz.`;
  }
  return `${UNINSTALL_UNINSTALLER_HINT} Kaldırıcıda "Uygulama verilerini sil" kutusunu işaretlemeyin (varsayılan işaretsizdir); yerel veriler saklanır ve yerinde kalır. Arka planda çalışan ürün süreci kalmaz.`;
}
