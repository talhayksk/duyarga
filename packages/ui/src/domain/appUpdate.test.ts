import { describe, expect, it } from 'vitest';
import {
  UNINSTALL_INFO,
  UPDATE_D_NOTE,
  appUpdateAvailableLine,
  appUpdateChannelName,
  appUpdateErrorMessage,
  appUpdateOfflineLine,
  appUpdateStatusLine,
  appUpdateUpToDateLine,
  uninstallOutcomeText,
} from './appUpdate';
import type { AppUpdateCheckResult } from '../ipc/contract';

describe('E-10 application update copy', () => {
  it('names the channel and writes the available / up-to-date / offline lines from UX E-10', () => {
    expect(appUpdateChannelName('stable')).toBe('kararlı kanal');
    expect(appUpdateChannelName('beta')).toBe('beta kanal');
    expect(appUpdateAvailableLine('1.1.0', 'stable', '1.0.0')).toBe(
      'Duyarga 1.1.0 hazır (kararlı kanal). Şu anki sürüm: 1.0.0.',
    );
    expect(appUpdateUpToDateLine('0.1.0', 'stable', null)).toBe(
      'Duyarga güncel (0.1.0, kararlı kanal).',
    );
    expect(appUpdateUpToDateLine('0.1.0', 'stable', '2026-12-21T09:00:00.000Z')).toBe(
      'Duyarga güncel (0.1.0, kararlı kanal). Son denetim: 21.12.2026 12:00.',
    );
    expect(appUpdateOfflineLine()).toBe('Güncelleme denetlenemedi: çevrimdışısınız.');
    expect(UPDATE_D_NOTE).toContain('D etkin');
    expect(UPDATE_D_NOTE).toContain('D yeniden etkin ve çalışır durumda olur');
  });

  it('maps the four APP_UPDATE_* codes to UX G3 failure copy with the current version', () => {
    expect(appUpdateErrorMessage('APP_UPDATE_NETWORK', '1.0.0')).toBe(
      'Güncelleme indirilemedi (bağlantı kesildi). Mevcut sürüm (1.0.0) çalışmaya devam ediyor.',
    );
    expect(appUpdateErrorMessage('APP_UPDATE_SIGNATURE', '1.0.0')).toBe(
      'Güncelleme paketi doğrulanamadı (imza); kabul edilmedi. Mevcut sürüm (1.0.0) çalışmaya devam ediyor.',
    );
    expect(appUpdateErrorMessage('APP_UPDATE_NOT_AVAILABLE', '1.0.0')).toBe(
      'Güncelleme artık kullanılamıyor (yeni sürüm bilgisi güncel değil veya onay süresi doldu). Mevcut sürüm (1.0.0) çalışmaya devam ediyor.',
    );
    expect(appUpdateErrorMessage('APP_UPDATE_FAILED', '1.0.0')).toBe(
      'Güncelleme kurulamadı. Mevcut sürüm (1.0.0) çalışmaya devam ediyor.',
    );
    expect(appUpdateErrorMessage(null, '1.0.0')).toBe(
      'Güncelleme kurulamadı. Mevcut sürüm (1.0.0) çalışmaya devam ediyor.',
    );
    // Unknown codes fall back to the shared dictionary and still state the current version.
    expect(appUpdateErrorMessage('DB_ERROR', '1.0.0')).toContain('çalışmaya devam ediyor');
  });

  it('composes the Settings status line from the last check result', () => {
    const base = {
      checkedAt: '2026-12-21T09:00:00.000Z',
      checkError: null,
      currentVersion: '0.1.0',
      channelLabel: 'kararlı kanal',
    };
    expect(appUpdateStatusLine({ ...base, check: null })).toBe('Henüz denetlenmedi.');

    const available: AppUpdateCheckResult = {
      current_version: '0.1.0',
      channel: 'stable',
      latest_version: '0.1.1',
      status: 'available',
    };
    expect(appUpdateStatusLine({ ...base, check: available })).toBe(
      'Duyarga 0.1.1 hazır (kararlı kanal). Şu anki sürüm: 0.1.0.',
    );

    const upToDate: AppUpdateCheckResult = {
      current_version: '0.1.0',
      channel: 'stable',
      latest_version: '0.1.0',
      status: 'up_to_date',
    };
    expect(appUpdateStatusLine({ ...base, check: upToDate })).toBe(
      'Duyarga güncel (0.1.0, kararlı kanal). Son denetim: 21.12.2026 12:00.',
    );

    const offline: AppUpdateCheckResult = {
      current_version: '0.1.0',
      channel: 'stable',
      status: 'offline',
      error_code: 'APP_UPDATE_NETWORK',
    };
    expect(appUpdateStatusLine({ ...base, check: offline })).toBe(
      'Güncelleme denetlenemedi: çevrimdışısınız.',
    );

    const errored: AppUpdateCheckResult = {
      current_version: '0.1.0',
      channel: 'stable',
      status: 'error',
      error_code: 'APP_UPDATE_FAILED',
    };
    expect(appUpdateStatusLine({ ...base, check: errored })).toBe(
      'Güncelleme kurulamadı. Mevcut sürüm (0.1.0) çalışmaya devam ediyor.',
    );

    expect(appUpdateStatusLine({ ...base, check: null, checkError: 'DB_ERROR' })).toContain(
      'Mevcut sürüm (0.1.0) çalışmaya devam ediyor.',
    );
  });
});

describe('E-11 uninstall data choice copy', () => {
  it('keeps "Sakla" as the default guidance and maps the delete option to the uninstaller checkbox', () => {
    expect(UNINSTALL_INFO).toBe(
      'Kaldırma projelerinizdeki dosyalara dokunmaz. D etkinse arka plan servisi durdurulup kaldırılır.',
    );
    const keep = uninstallOutcomeText('keep');
    expect(keep).toContain('işaretlemeyin (varsayılan işaretsizdir)');
    expect(keep).toContain('Arka planda çalışan ürün süreci kalmaz');
    const remove = uninstallOutcomeText('delete');
    expect(remove).toContain('işaretleyin');
    expect(remove).toContain('yerel veriler (bulgular, raporlar, olay kayıtları) silinir');
    expect(remove).not.toBe(keep);
  });
});
