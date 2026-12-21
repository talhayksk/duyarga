import { describe, expect, it } from 'vitest';
import { createHash } from 'node:crypto';
import {
  PRIVACY_BLOCKS,
  PRIVACY_HEADING,
  PRIVACY_TEXT_ID,
  PRIVACY_TEXT_SHA256,
  PRIVACY_TEXT_VERSION,
  privacyCanonicalText,
} from './privacyText';

describe('E-01 privacy notice copy (UX §8.5)', () => {
  it('keeps the four blocks and the fixed heading', () => {
    expect(PRIVACY_HEADING).toBe('Verileriniz cihazınızda kalır');
    expect(PRIVACY_BLOCKS).toHaveLength(4);
    expect(PRIVACY_BLOCKS.map((b) => b.title)).toEqual([
      'Cihazınızda kalır',
      'Dışarı yalnız şu durumlarda veri çıkar:',
      'Kullanım verisi/telemetri',
      'Sonradan okuyabilirsiniz',
    ]);
    const text = privacyCanonicalText();
    expect(text).toContain("Duyarga'nın size ait bir sunucusu yoktur");
    expect(text).toContain('(tek yönlü — kodunuz veya veriniz gönderilmez)');
    expect(text).toContain('varsayılan olarak kapalıdır ve açık onayınız olmadan açılmaz');
    expect(text).toContain("Ayarlar → Gizlilik'ten okuyabilirsiniz");
  });

  it('records the sha256 of the exact canonical text', () => {
    const digest = createHash('sha256').update(privacyCanonicalText(), 'utf8').digest('hex');
    expect(PRIVACY_TEXT_SHA256).toBe(digest);
    expect(PRIVACY_TEXT_ID).toBe('privacy.v1');
    expect(PRIVACY_TEXT_VERSION).toBeTruthy();
  });
});
