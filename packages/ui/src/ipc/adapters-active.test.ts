import { describe, expect, it } from 'vitest';
import type { ActiveRunDetail, Authorization } from './contract';
import {
  activePrepareErrorMessage,
  errorField,
  readActiveRunId,
  toActiveRunRecordView,
  toActiveRunSummaryView,
  toFindingActiveEvidenceView,
} from './adapters';
import {
  ACTIVE_PREPARE_CONTEXT_CHANGED as CONTEXT_COPY,
  ACTIVE_PREPARE_OFFLINE as OFFLINE_COPY,
} from '../domain/activeTest';
import { userMessageForError } from './errors';

const authorization: Authorization = {
  id: 'auth-1',
  workspace_id: 'ws-1',
  targets: [
    { origin: 'https://staging.example.com', path_prefix: '/' },
    { origin: 'http://plain.example.com', path_prefix: '/api' },
  ],
  scope_hash: 'a'.repeat(64),
  statement_version: 'duyarga-active-terms-v1',
  accepted_by: 'yerel kullanıcı',
  accepted_at: '2026-12-23T09:05:00.000Z',
};

const detail: ActiveRunDetail = {
  run: {
    id: 'active-run-1',
    session_id: 'session-1',
    workspace_id: 'ws-1',
    authorization_id: 'auth-1',
    scope_hash: 'a'.repeat(64),
    check_classes: ['security_headers_config', 'tls_basics'],
    budget_requests: 200,
    rate_limit_per_sec: 5,
    requests_sent: 84,
    findings_count: 2,
    status: 'stopped',
    stop_reason: 'stopped_by_user',
    started_at: '2026-12-23T09:00:00.000Z',
    finished_at: '2026-12-23T09:01:12.000Z',
  },
  authorization,
  findings: [],
};

describe('active-test adapters (#11/#12)', () => {
  it('maps E-23 errors to fixed copy (offline, network, context changed, dictionary)', () => {
    expect(activePrepareErrorMessage({ code: 'OFFLINE' })).toBe(OFFLINE_COPY);
    expect(activePrepareErrorMessage({ code: 'ACTIVE_NETWORK' })).toBe(OFFLINE_COPY);
    expect(OFFLINE_COPY).toContain('İnternet bağlantısı yok; aktif test başlatılamadı.');
    expect(activePrepareErrorMessage({ code: 'APPROVAL_CONTEXT_CHANGED' })).toBe(CONTEXT_COPY);
    expect(CONTEXT_COPY).toBe('Yetki/kapsam değişti; onay ekranı yenilenmeli.');
    expect(activePrepareErrorMessage({ code: 'AUTHORIZATION_SCOPE_MISMATCH' })).toContain(
      'Kapsam değişti; yazılı yetki onayı yenilenmeli.',
    );
    expect(activePrepareErrorMessage({ code: 'AUTHORIZATION_REQUIRED' })).toContain(
      'Yazılı yetki onayı yok veya geçersiz.',
    );
    expect(activePrepareErrorMessage({ code: 'ACTIVE_OUT_OF_SCOPE' })).toContain('Kapsam dışına');
    expect(activePrepareErrorMessage({ code: 'ACTIVE_BUDGET_EXHAUSTED' })).toContain('bütçesi doldu');
    expect(activePrepareErrorMessage({ code: 'ACTIVE_STOPPED' })).toContain('durduruldu');
    expect(activePrepareErrorMessage({ code: 'ACTIVE_RUN_NOT_FOUND' })).toBe(
      'Aktif test çalıştırması bulunamadı.',
    );
  });

  it('new error codes are in the shared dictionary and never expose the English diagnostic', () => {
    const codes = [
      'AUTHORIZATION_REQUIRED',
      'AUTHORIZATION_SCOPE_MISMATCH',
      'ACTIVE_RUN_NOT_FOUND',
      'ACTIVE_OUT_OF_SCOPE',
      'ACTIVE_BUDGET_EXHAUSTED',
      'ACTIVE_STOPPED',
      'ACTIVE_NETWORK',
    ];
    for (const code of codes) {
      const message = userMessageForError({ code, message: 'raw english diagnostic' });
      expect(message, code).not.toContain('raw english diagnostic');
      expect(message, code).not.toBe('Beklenmeyen bir hata oluştu. Yeniden deneyin.');
    }
  });

  it('reads INVALID_PARAMS details.field defensively', () => {
    expect(errorField({ code: 'INVALID_PARAMS', details: { field: 'budget_requests' } })).toBe(
      'budget_requests',
    );
    expect(errorField({ code: 'INVALID_PARAMS', details: {} })).toBeNull();
    expect(errorField({ code: 'DB_ERROR' })).toBeNull();
  });

  it('reads active_run_id from the decide result and from the embedded approval', () => {
    expect(readActiveRunId({ approval: {}, active_run_id: 'run-1' })).toBe('run-1');
    expect(
      readActiveRunId({
        approval: { subject_type: 'active_run', subject_id: 'run-2', result: null },
      }),
    ).toBe('run-2');
    expect(
      readActiveRunId({
        approval: { subject_type: 'active_run', subject_id: 'subj', result: { active_run_id: 'run-3' } },
      }),
    ).toBe('run-3');
    expect(readActiveRunId({ approval: { subject_type: 'fix', subject_id: 'fix-1' } })).toBeNull();
    expect(readActiveRunId(null)).toBeNull();
  });

  it('builds the E-25 record and run summary views', () => {
    const record = toActiveRunRecordView(detail);
    expect(record.authorizationLine).toBe('yerel kullanıcı • 23.12.2026 12:05 • 2 hedef');
    expect(record.scopeTargets).toEqual([
      'https://staging.example.com (/)',
      'http://plain.example.com (/api)',
    ]);
    expect(record.budgetUsage).toBe('84/200');
    expect(record.stopStateLabel).toBe('Kullanıcı durdurdu');
    expect(record.durationLabel).toBe('1 dk 12 sn');
    expect(record.classLabels).toEqual(['Güvenlik başlıkları ve yapılandırma', 'TLS temelleri']);

    const summary = toActiveRunSummaryView(detail.run);
    expect(summary).toMatchObject({
      runId: 'active-run-1',
      statusLabel: 'Kullanıcı durdurdu',
      budgetUsage: '84/200',
      findingsCount: 2,
      stopLabel: 'stopped_by_user',
    });
    expect(summary.title).toContain('Aktif test • 23.12.2026 12:00');
  });

  it('maps active evidence to the view model and tolerates absence', () => {
    expect(toFindingActiveEvidenceView(undefined)).toBeNull();
    expect(toFindingActiveEvidenceView(null)).toBeNull();
    const view = toFindingActiveEvidenceView({
      check_class: 'input_reflection_probe',
      method: 'GET',
      url: 'https://staging.example.com/arama?q=marker',
      request_summary: 'GET /arama?q=marker',
      response_summary: '200 OK • yansıtıldı',
      reproduction_steps: ['1. İstek gönderin.', '2. Yanıtı inceleyin.'],
    });
    expect(view).toMatchObject({
      checkClassLabel: 'Girdi yansıması (GET parametresi)',
      method: 'GET',
      requestSummary: 'GET /arama?q=marker',
      responseSummary: '200 OK • yansıtıldı',
    });
    expect(view?.reproductionSteps).toHaveLength(2);
  });
});
