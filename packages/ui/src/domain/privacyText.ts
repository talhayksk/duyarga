/**
 * E-01 privacy notice — fixed copy from UX §8.5 ("İlk açılış — gizlilik onayı").
 * The text hash is recorded with the consent (architecture §4.2 consents table).
 * Draft legal text (Q12): final wording is replaced by legal review before release;
 * text_version / text_sha256 change with it, the flow and record shape do not.
 */

export const PRIVACY_TEXT_ID = 'privacy.v1';
/** Matches `PRIVACY_TEXT_VERSION` in crates/contract/src/lib.rs. */
export const PRIVACY_TEXT_VERSION = '1.0';

export const PRIVACY_HEADING = 'Verileriniz cihazınızda kalır';

export const PRIVACY_BLOCKS = [
  {
    id: 'stays-on-device',
    title: 'Cihazınızda kalır',
    paragraphs: [
      "Tarama verileri, bulgular, kararlar ve raporlar bu cihazda saklanır. Duyarga'nın size ait bir sunucusu yoktur; verilerinizi bize göndermez.",
    ],
  },
  {
    id: 'leaves-device',
    title: 'Dışarı yalnız şu durumlarda veri çıkar:',
    items: [
      'Herkese açık güvenlik bilgi tabanı ve kural paketi indirmeleri (tek yönlü — kodunuz veya veriniz gönderilmez).',
      'Kendi AI API anahtarınızı bağlar ve gönderimi onaylarsanız, seçtiğiniz sağlayıcıya giden bağlam.',
      'Yetkili aktif testte, sizin onayınızla belirlediğiniz hedeflere giden test istekleri.',
    ],
  },
  {
    id: 'telemetry',
    title: 'Kullanım verisi/telemetri',
    paragraphs: [
      'Kullanım verisi/telemetri varsayılan olarak kapalıdır ve açık onayınız olmadan açılmaz.',
    ],
  },
  {
    id: 're-read',
    title: 'Sonradan okuyabilirsiniz',
    paragraphs: ["Bu bilgilendirmeyi sonradan Ayarlar → Gizlilik'ten okuyabilirsiniz."],
  },
] as const;

export const PRIVACY_FOOTNOTE = 'Kabul etmezseniz hiçbir veri işlenmez.';

/** Canonical plain text hashed into consent.text_sha256. */
export function privacyCanonicalText(): string {
  const lines: string[] = [PRIVACY_HEADING];
  for (const block of PRIVACY_BLOCKS) {
    lines.push(block.title);
    if ('paragraphs' in block) lines.push(...block.paragraphs);
    if ('items' in block) lines.push(...block.items);
  }
  return lines.join('\n');
}

export const PRIVACY_TEXT_SHA256 = '293905886006d747d9e23a067f4010ebb57bddcea368c5bea5074e97d74c0ee3';
