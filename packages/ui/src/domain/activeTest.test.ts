import { describe, expect, it } from 'vitest';
import {
  ACTIVE_DEFAULT_BUDGET,
  ACTIVE_DEFAULT_RATE,
  ACTIVE_SCOPE_HTTP_WARNING,
  ACTIVE_SCOPE_INVALID_ORIGIN_ERROR,
  ACTIVE_SCOPE_INVALID_PREFIX_ERROR,
  ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR,
  ACTIVE_SCOPE_OWNERSHIP_ERROR,
  activeAuthorizationSavedMessage,
  activeCheckClassLabel,
  activeRateLine,
  activeRateWithinLine,
  activeRequestsLine,
  activeRunElapsedLabel,
  activeRunStatusLabel,
  activeStoppedMessage,
  activeStopReasonLabel,
  activeTopbarLabel,
  formatActiveScopeSummary,
  formatAuthorizationLine,
  isActiveRunRunning,
  isActiveRunTerminal,
  parseBudgetInput,
  parsePathLines,
  parseRateInput,
  toActiveEvidenceView,
  validateActiveTargetDraft,
  validateProtectedPaths,
  validateReflectionProbes,
} from './activeTest';
import { ACTIVE_STATEMENT_VERSION } from '../ipc/contract';

describe('active target validation (E-22)', () => {
  it('normalises a full https URL to origin and keeps the default path prefix "/"', () => {
    const result = validateActiveTargetDraft({
      origin: '  https://Staging.Siparis.AnadoluLojistik.com.tr  ',
      path_prefix: '',
    });
    expect(result).toEqual({
      target: { origin: 'https://staging.siparis.anadolulojistik.com.tr', path_prefix: '/' },
    });
  });

  it('accepts a path prefix and an explicit port', () => {
    const result = validateActiveTargetDraft({
      origin: 'https://staging.example.com:8443',
      path_prefix: '/api',
    });
    expect(result.target).toEqual({ origin: 'https://staging.example.com:8443', path_prefix: '/api' });
  });

  it('rejects missing scheme, non-http(s), credentials, paths in the origin field and bad prefixes', () => {
    for (const origin of [
      '',
      'staging.example.com',
      'ftp://staging.example.com',
      'https://user:pass@staging.example.com',
      'https://staging.example.com/api',
      'https://staging.example.com/?x=1',
    ]) {
      const result = validateActiveTargetDraft({ origin, path_prefix: '/' });
      expect(result.target, origin).toBeUndefined();
      expect(result.originError, origin).toBe(ACTIVE_SCOPE_INVALID_ORIGIN_ERROR);
    }
    const badPrefix = validateActiveTargetDraft({
      origin: 'https://staging.example.com',
      path_prefix: 'api',
    });
    expect(badPrefix.target).toBeUndefined();
    expect(badPrefix.prefixError).toBe(ACTIVE_SCOPE_INVALID_PREFIX_ERROR);
  });

  it('uses the fixed http warning copy ("şifresiz") and empty origin error', () => {
    expect(ACTIVE_SCOPE_HTTP_WARNING).toContain('şifresiz');
    expect(ACTIVE_SCOPE_HTTP_WARNING).toContain('http://');
    expect(ACTIVE_SCOPE_EMPTY_ORIGIN_ERROR).toContain('boş olamaz');
    expect(ACTIVE_SCOPE_OWNERSHIP_ERROR).toContain('beyan');
  });

  it('formats the saved line, scope summary and authorization line', () => {
    expect(
      activeAuthorizationSavedMessage('yerel kullanıcı', '2026-12-23T09:05:00.000Z', 2),
    ).toBe('Yetki kaydedildi: yerel kullanıcı • 23.12.2026 12:05 • 2 hedef');
    expect(
      formatActiveScopeSummary([
        { origin: 'https://a.example', path_prefix: '/' },
        { origin: 'http://b.example', path_prefix: '/api' },
      ]),
    ).toBe('https://a.example (/) • http://b.example (/api)');
    expect(
      formatAuthorizationLine({
        id: 'auth-1',
        workspace_id: 'ws',
        targets: [{ origin: 'https://a.example', path_prefix: '/' }],
        scope_hash: 'f'.repeat(64),
        statement_version: ACTIVE_STATEMENT_VERSION,
        accepted_by: 'yerel kullanıcı',
        accepted_at: '2026-12-23T09:05:00.000Z',
      }),
    ).toBe('yerel kullanıcı • 23.12.2026 12:05 • 1 hedef');
  });
});

describe('active run limits and class catalog (E-23)', () => {
  it('parses integer budget 1..1000 and rate 1..20 with defaults 200 / 5', () => {
    expect(ACTIVE_DEFAULT_BUDGET).toBe(200);
    expect(ACTIVE_DEFAULT_RATE).toBe(5);
    expect(parseBudgetInput('200')).toBe(200);
    expect(parseBudgetInput('1')).toBe(1);
    expect(parseBudgetInput('1000')).toBe(1000);
    for (const bad of ['', '0', '1001', '2.5', '-1', 'abc', '1e2']) {
      expect(parseBudgetInput(bad), bad).toBeNull();
    }
    expect(parseRateInput('5')).toBe(5);
    expect(parseRateInput('20')).toBe(20);
    for (const bad of ['0', '21', '1.5', '', 'x']) {
      expect(parseRateInput(bad), bad).toBeNull();
    }
  });

  it('formats the fixed E-23/E-24 lines', () => {
    expect(activeRateLine(5)).toBe('saniyede en fazla 5 istek');
    expect(activeRateWithinLine(5)).toBe('5 istek/sn sınırı içinde');
    expect(activeRequestsLine(84, 200)).toBe('Gönderilen istek: 84 / 200');
    expect(activeTopbarLabel(84, 200)).toBe('Aktif test: 84/200 istek');
    expect(activeStoppedMessage(84)).toBe(
      'Durduruldu — 84 istek gönderildi; sonrasında yeni istek gönderilmedi.',
    );
  });

  it('validates protected paths and reflection probes', () => {
    expect(parsePathLines(' /api/siparisler \n\n /api/kullanicilar ')).toEqual([
      '/api/siparisler',
      '/api/kullanicilar',
    ]);
    expect(validateProtectedPaths([])).toContain('boş olamaz');
    expect(validateProtectedPaths(['/api/siparisler'])).toBeNull();
    expect(validateProtectedPaths(['api'])).not.toBeNull();
    expect(validateProtectedPaths(['/../etc'])).not.toBeNull();

    expect(validateReflectionProbes([])).toContain('En az bir');
    expect(validateReflectionProbes([{ path: '/arama', param: 'q' }])).toBeNull();
    expect(validateReflectionProbes([{ path: 'arama', param: 'q' }])).not.toBeNull();
    expect(validateReflectionProbes([{ path: '/arama', param: '1bad' }])).not.toBeNull();
    expect(validateReflectionProbes([{ path: '/arama', param: '' }])).not.toBeNull();
  });

  it('labels the four closed control classes and never offers destructive ones', () => {
    expect(activeCheckClassLabel('security_headers_config')).toBe(
      'Güvenlik başlıkları ve yapılandırma',
    );
    expect(activeCheckClassLabel('tls_basics')).toBe('TLS temelleri');
    expect(activeCheckClassLabel('auth_required_probe')).toBe('Giriş doğrulama (korumalı yollar)');
    expect(activeCheckClassLabel('input_reflection_probe')).toBe(
      'Girdi yansıması (GET parametresi)',
    );
    expect(activeCheckClassLabel('dos')).toBe('dos');
  });
});

describe('active run status, stop reasons and evidence view (E-24/E-25)', () => {
  it('maps stop reasons to neutral Turkish copy', () => {
    expect(activeStopReasonLabel('stopped_by_user', 'stopped')).toBe('Kullanıcı durdurdu');
    expect(activeStopReasonLabel('budget_exhausted', 'completed')).toBe('Bütçe doldu');
    expect(activeStopReasonLabel('out_of_scope_redirect', 'stopped_out_of_scope')).toBe(
      'Kapsam dışına yönlendirme — durduruldu',
    );
    expect(activeStopReasonLabel('network_error', 'failed')).toBe('Ağ hatası');
    expect(activeStopReasonLabel('interrupted', 'failed')).toBe('Kesildi (uygulama kapandı)');
    expect(activeStopReasonLabel(undefined, 'completed')).toBe('Tamamlandı');
    expect(activeStopReasonLabel(undefined, 'stopped')).toBe('Durduruldu');
    expect(activeStopReasonLabel(undefined, 'stopped_out_of_scope')).toBe(
      'Kapsam dışına yönlendirme — durduruldu',
    );
  });

  it('labels run statuses and classifies running vs terminal', () => {
    expect(activeRunStatusLabel('running')).toBe('Çalışıyor');
    expect(activeRunStatusLabel('completed')).toBe('Tamamlandı');
    expect(activeRunStatusLabel('stopped')).toBe('Durduruldu');
    expect(activeRunStatusLabel('stopped_out_of_scope')).toBe('Durduruldu (kapsam dışı)');
    expect(activeRunStatusLabel('failed')).toBe('Başarısız');
    expect(isActiveRunRunning('running')).toBe(true);
    expect(isActiveRunRunning('completed')).toBe(false);
    expect(isActiveRunTerminal('stopped')).toBe(true);
    expect(isActiveRunTerminal('running')).toBe(false);
  });

  it('computes elapsed time from the run timestamps', () => {
    const run = {
      started_at: '2026-12-23T09:00:00.000Z',
      finished_at: '2026-12-23T09:01:12.000Z',
    } as Parameters<typeof activeRunElapsedLabel>[0];
    expect(activeRunElapsedLabel(run, Date.parse('2026-12-23T09:05:00.000Z'))).toBe('1 dk 12 sn');
    const running = { started_at: '2026-12-23T09:00:00.000Z' } as Parameters<typeof activeRunElapsedLabel>[0];
    expect(activeRunElapsedLabel(running, Date.parse('2026-12-23T09:00:05.000Z'))).toBe('5 sn');
  });

  it('builds the evidence view with the class label and numbered reproduction steps', () => {
    const view = toActiveEvidenceView({
      check_class: 'security_headers_config',
      method: 'GET',
      url: 'https://staging.example.com/',
      request_summary: 'GET / HTTP/1.1',
      response_summary: '200 OK • CSP yok',
      reproduction_steps: ['1. İstek gönderin.', '2. Başlığı gözleyin.'],
    });
    expect(view.checkClassLabel).toBe('Güvenlik başlıkları ve yapılandırma');
    expect(view.reproductionSteps).toEqual(['1. İstek gönderin.', '2. Başlığı gözleyin.']);
  });
});
