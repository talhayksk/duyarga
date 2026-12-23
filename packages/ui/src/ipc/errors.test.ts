import { describe, expect, it } from 'vitest';
import { userMessageForError } from './errors';

const CANONICAL_CODES = [
  'INVALID_REQUEST',
  'INVALID_PARAMS',
  'UNKNOWN_METHOD',
  'INTERNAL_ERROR',
  'DB_ERROR',
  'DB_WRITE_FAILED',
  'SCHEMA_MIGRATION_FAILED',
  'SCHEMA_TOO_NEW',
  'CONSENT_REQUIRED',
  'WORKSPACE_UNREADABLE',
  'WORKSPACE_NOT_FOUND',
  'NO_ACTIVE_WORKSPACE',
  'SCAN_NOT_FOUND',
  'SCAN_ALREADY_RUNNING',
  'SESSION_NOT_FOUND',
  'FINDING_NOT_FOUND',
  'CONSENT_NOT_FOUND',
  'NOT_FOUND',
  'SETTING_UNKNOWN',
  'KB_UNAVAILABLE',
  'RULE_PACK_BAD_FORMAT',
  'OFFLINE',
  'UNSUPPORTED',
] as const;

const FALLBACK = 'Beklenmeyen bir hata oluştu. Yeniden deneyin.';

describe('error code -> Turkish user message mapping (architecture §5.1, UX §8.5)', () => {
  it('covers every canonical crates/contract ErrorCode with dedicated Turkish copy', () => {
    const intentionallyGeneric = new Set(['UNKNOWN_METHOD', 'INTERNAL_ERROR']);
    for (const code of CANONICAL_CODES) {
      const message = userMessageForError({ code, message: 'english diagnostic' });
      if (!intentionallyGeneric.has(code)) {
        expect(message, code).not.toBe(FALLBACK);
      }
      expect(message, code).toMatch(/[çğıİöşüÇĞÖŞÜa-zA-Z]/);
      expect(message, code).not.toContain('english diagnostic');
      expect(message.length, code).toBeGreaterThan(10);
    }
  });

  it('maps the fixed copy for key canonical codes', () => {
    expect(userMessageForError({ code: 'SESSION_NOT_FOUND', message: 'No session with id x' })).toBe(
      'Tarama oturumu yüklenemedi.',
    );
    expect(userMessageForError({ code: 'CONSENT_REQUIRED', message: 'not granted' })).toBe(
      'Gizlilik onayı kaydı bulunamadı. Devam etmek için gizlilik bilgilendirmesini kabul edin.',
    );
    expect(userMessageForError({ code: 'OFFLINE', message: 'offline' })).toBe(
      'Çevrimdışısınız. Tarama, mevcut testleri çalıştırma ve rapor son kayıtlı bilgiyle çalışır; AI, aktif test, git/CI ve eklenti internet gerektirir.',
    );
    expect(userMessageForError({ code: 'DB_WRITE_FAILED', message: 'disk full' })).toBe(
      'Kayıt yazılamadı (disk dolu veya klasör izni yok). Diskte yer açıp yeniden deneyin.',
    );
    expect(userMessageForError({ code: 'NO_ACTIVE_WORKSPACE', message: 'none' })).toBe(
      'Henüz bir çalışma klasörü seçilmedi. Önce çalışma klasörünü seçin.',
    );
    expect(userMessageForError({ code: 'KB_UNAVAILABLE', message: 'kb.db missing' })).toBe(
      'Bilgi tabanı açılamadı. Gömülü başlangıç sürümü kullanılamıyor.',
    );
    expect(userMessageForError({ code: 'UNSUPPORTED', message: 'not in this build' })).toBe(
      'Bu işlem bu sürümde desteklenmiyor.',
    );
  });

  it('selects the workspace copy from WORKSPACE_UNREADABLE details.reason', () => {
    expect(
      userMessageForError({
        code: 'WORKSPACE_UNREADABLE',
        message: 'Permission denied',
        details: { reason: 'permission_denied' },
      }),
    ).toBe('Klasör okunamadı: erişim izni yok. Başka bir klasör seçin veya bu klasör için okuma izni verin.');
    expect(
      userMessageForError({
        code: 'WORKSPACE_UNREADABLE',
        message: 'does not exist',
        details: { reason: 'not_found' },
      }),
    ).toBe('Klasör bulunamadı: taşınmış veya silinmiş olabilir. Başka bir klasör seçin.');
    expect(userMessageForError({ code: 'WORKSPACE_UNREADABLE', message: 'io error' })).toBe(
      'Klasör okunamadı: erişim izni yok. Başka bir klasör seçin veya bu klasör için okuma izni verin.',
    );
  });

  it('never leaks the English diagnostic `message`', () => {
    const english = 'Approval payload hash no longer matches.';
    const message = userMessageForError({
      code: 'INVALID_PARAMS',
      message: english,
      details: { field: 'sort' },
    });
    expect(message).not.toContain(english);
    expect(message).not.toContain('Approval');
    expect(message).toBe('İstek geçersiz. Alanları kontrol edip yeniden deneyin.');
  });

  it('handles KB_HTTP_<n> by prefix and falls back for unknown / retired UI-only codes', () => {
    expect(userMessageForError({ code: 'KB_HTTP_503', message: 'Service Unavailable' })).toBe(
      'Bilgi tabanı güncellenemedi (kaynak sunucu yanıt vermedi: HTTP 503). Son başarılı sürüm kullanılmaya devam ediyor.',
    );
    expect(userMessageForError({ code: 'SOMETHING_NEW', message: 'Internal english text' })).toBe(FALLBACK);
    // Codes that only existed in the round-1 hand-written UI contract are gone.
    for (const retired of [
      'CONSENT_SAVE_FAILED',
      'WORKSPACE_NOT_PROJECT_ROOT',
      'SCAN_FAILED',
      'FINDINGS_SESSION_NOT_FOUND',
      'FINDINGS_LOAD_FAILED',
      'INTERNAL',
    ]) {
      expect(userMessageForError({ code: retired, message: 'x' }), retired).toBe(FALLBACK);
    }
  });

  it('keeps "temiz" and "güvenli" out of every dictionary entry', () => {
    const codes = [...CANONICAL_CODES, 'KB_NETWORK', 'RULE_PACK_BAD_SIGNATURE', 'AI_AUTH_FAILED', 'AI_OFFLINE', 'APPROVAL_CONTEXT_CHANGED'];
    for (const code of codes) {
      const msg = userMessageForError({ code, message: 'diagnostic' }).toLocaleLowerCase('tr-TR');
      expect(msg, code).not.toMatch(/\btemiz\b/);
      expect(msg, code).not.toMatch(/güvenli/);
    }
  });

  it('maps the round-3 canonical codes to Turkish copy (never the English diagnostic)', () => {
    expect(userMessageForError({ code: 'AI_CALL_ALREADY_DECIDED', message: 'x' })).toBe(
      'Bu AI çağrısı zaten sonuçlandırıldı.',
    );
    expect(userMessageForError({ code: 'AI_CALL_NOT_FOUND', message: 'x' })).toBe(
      'AI çağrısı bulunamadı.',
    );
    expect(userMessageForError({ code: 'AI_KEY_STORE_FAILED', message: 'x' })).toContain(
      'güvenli kasaya kaydedilemedi',
    );
    expect(userMessageForError({ code: 'FINDING_NOT_DECIDABLE', message: 'x' })).toContain(
      'Durum değişmedi.',
    );
    expect(userMessageForError({ code: 'FIX_NOT_APPLICABLE', message: 'x' })).toContain(
      'AI düzeltmesi uygulanamaz',
    );
    expect(userMessageForError({ code: 'FIX_INVALID_STATE', message: 'x' })).toContain(
      'Yeni bir öneri isteyin.',
    );
    expect(userMessageForError({ code: 'APPROVAL_NOT_FOUND', message: 'x' })).toBe(
      'Onay kaydı bulunamadı.',
    );
    for (const code of [
      'AI_CALL_ALREADY_DECIDED',
      'AI_CALL_NOT_FOUND',
      'AI_KEY_STORE_FAILED',
      'APPROVAL_NOT_FOUND',
      'FIX_BAD_RESPONSE',
      'FIX_GUARD_BLOCKED',
      'FIX_INVALID_STATE',
      'FIX_NOT_FOUND',
      'FIX_APPLY_FAILED',
      'FIX_REVERT_CONFLICT',
      'FIX_NOT_APPLICABLE',
      'FINDING_NOT_DECIDABLE',
    ]) {
      expect(userMessageForError({ code, message: 'diagnostic' }), code).not.toBe('diagnostic');
    }
  });

  it('maps the round-4 report codes and the #09 guard variants to fixed Turkish copy', () => {
    // #10 reports (crates/contract ErrorCode: REPORT_*).
    expect(userMessageForError({ code: 'REPORT_FORMAT_UNSUPPORTED', message: 'x' })).toBe(
      'Bu biçim bu sürümde dışa aktarılamıyor. Farklı bir biçim seçip yeniden deneyin.',
    );
    expect(userMessageForError({ code: 'REPORT_TARGET_INVALID', message: 'x' })).toBe(
      'Rapor kaydedilemedi: kaydetme konumu geçersiz. Tam bir dosya yolu seçin.',
    );
    expect(userMessageForError({ code: 'REPORT_TARGET_EXISTS', message: 'x' })).toBe(
      'Bu konumda aynı adlı bir dosya zaten var.',
    );
    expect(
      userMessageForError({
        code: 'REPORT_WRITE_FAILED',
        message: 'x',
        details: { reason: 'permission_denied' },
      }),
    ).toBe('Rapor kaydedilemedi: seçilen konuma yazma izni yok.');
    expect(
      userMessageForError({
        code: 'REPORT_WRITE_FAILED',
        message: 'x',
        details: { reason: 'not_found' },
      }),
    ).toBe('Rapor kaydedilemedi: seçilen klasör bulunamadı.');
    expect(
      userMessageForError({
        code: 'REPORT_WRITE_FAILED',
        message: 'x',
        details: { reason: 'disk_full' },
      }),
    ).toBe('Rapor kaydedilemedi: disk dolu. Yer açıp yeniden deneyin.');
    expect(userMessageForError({ code: 'REPORT_WRITE_FAILED', message: 'x' })).toBe(
      'Rapor kaydedilemedi. Farklı bir konum seçip yeniden deneyin.',
    );

    // #09 guard causes.
    expect(userMessageForError({ code: 'FIX_GUARD_BLOCKED', message: 'x' })).toContain(
      'Bu öneri testi siliyor veya atlıyor.',
    );
    expect(
      userMessageForError({
        code: 'FIX_GUARD_BLOCKED',
        message: 'x',
        details: { reason: 'blocked_only_directive' },
      }),
    ).toContain('.only');
    expect(
      userMessageForError({
        code: 'FIX_GUARD_BLOCKED',
        message: 'x',
        details: { guard_result: 'blocked_binary' },
      }),
    ).toBe('Bu dosya ikili (binary) olduğu için metin olarak düzenlenemez.');
  });

  it('maps the round-4 editor-base codes (QA-R4-01) to fixed Turkish copy', () => {
    expect(userMessageForError({ code: 'FIX_NO_FILE_LOCATION', message: 'x' })).toBe(
      'Bu bulgu bir dosya konumuna bağlı değil; düzenlenecek dosya yok.',
    );
    expect(
      userMessageForError({
        code: 'FIX_FILE_UNREADABLE',
        message: 'x',
        details: { reason: 'not_found' },
      }),
    ).toBe('Dosya çalışma alanında bulunamadı.');
    expect(
      userMessageForError({
        code: 'FIX_FILE_UNREADABLE',
        message: 'x',
        details: { reason: 'not_a_file' },
      }),
    ).toBe('Dosya çalışma alanında bulunamadı.');
    expect(
      userMessageForError({
        code: 'FIX_FILE_UNREADABLE',
        message: 'x',
        details: { reason: 'invalid_path' },
      }),
    ).toBe('Dosya yolu geçersiz veya çalışma alanının dışında.');
    expect(
      userMessageForError({
        code: 'FIX_FILE_UNREADABLE',
        message: 'x',
        details: { reason: 'outside_workspace' },
      }),
    ).toBe('Dosya yolu geçersiz veya çalışma alanının dışında.');
    expect(
      userMessageForError({
        code: 'FIX_FILE_UNREADABLE',
        message: 'x',
        details: { reason: 'workspace_missing' },
      }),
    ).toBe('Çalışma klasörü bulunamadı.');
    expect(
      userMessageForError({ code: 'FIX_FILE_UNREADABLE', message: 'x', details: { reason: 'unreadable' } }),
    ).toBe('Dosya okunamadı; erişim iznini veya dosyanın durumunu kontrol edip yeniden deneyin.');
    expect(userMessageForError({ code: 'FIX_UNSUPPORTED_FILE', message: 'x' })).toBe(
      'Bu dosya ikili (binary) veya geçersiz kodlamada olduğu için metin olarak düzenlenemez.',
    );
    expect(userMessageForError({ code: 'FIX_FILE_TOO_LARGE', message: 'x' })).toBe(
      'Dosya çok büyük; bu düzenleyicide en fazla 256 KB dosya düzenlenebilir.',
    );
  });

  it('maps the round-5 local AI codes (#33) to their fixed Turkish copy', () => {
    expect(userMessageForError({ code: 'AI_CLI_NOT_FOUND', message: 'x' })).toBe(
      'Seçilen CLI ajanı bulunamadı. Kurulu olduğundan emin olup yeniden tarayın.',
    );
    expect(userMessageForError({ code: 'AI_CLI_FAILED', message: 'x' })).toBe(
      'CLI ajanı isteği tamamlayamadı. Oturumunuzun açık olduğunu kontrol edip yeniden deneyin.',
    );
    expect(userMessageForError({ code: 'AI_LOCAL_UNAVAILABLE', message: 'x' })).toBe(
      'Yerel model sunucusuna ulaşılamadı. Sunucunun çalıştığını kontrol edin.',
    );
    expect(userMessageForError({ code: 'AI_MODEL_NOT_FOUND', message: 'x' })).toBe(
      'Seçilen model yerel sunucuda bulunamadı.',
    );
  });
});
