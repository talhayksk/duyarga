import { describe, expect, it, vi } from 'vitest';
import type {
  AppBootstrap,
  Consent,
  FindingDetail,
  FindingListItem,
  FindingsCounts,
  FindingsListParams,
  FindingsListResult,
  KbStatus,
  ScanListResult,
  ScanSummary,
  SettingsGetResult,
  Workspace,
  WorkspaceDetection,
} from './contract';
import {
  CONSENT_SAVE_FAILED_MESSAGE,
  PRIVACY_SUBJECT_LABEL,
  buildShellData,
  channelLabel,
  consentSaveErrorMessage,
  countOf,
  errorCode,
  errorMessage,
  fetchAllFindings,
  findActivePrivacyConsent,
  findLastCompletedScan,
  formatClassCounts,
  formatConsentSubject,
  formatLastScanLine,
  formatScanHeadline,
  formatScopeLine,
  formatSecurityCounts,
  formatSeverityBreakdown,
  formatZeroFindings,
  isActivePrivacyConsent,
  kbCardLine,
  rulePackLine,
  rulePackViews,
  toDetectionView,
  toScanSummaryView,
} from './adapters';
import { IpcClientError } from './client';
import { MOCK_PATHS, detectionFromSpec, folderSpecFor, kbStatus } from './mock/fixtures';

const NOW = '2026-12-21T11:05:00.000Z';

function detection(path: string = MOCK_PATHS.siparis): WorkspaceDetection {
  return detectionFromSpec(path, folderSpecFor(path)!);
}

function workspace(overrides: Partial<Workspace> = {}): Workspace {
  return {
    id: 'ws-1',
    name: 'SiparisYonetimi',
    path: 'C:/Projeler/SiparisYonetimi',
    kind: 'dotnet_angular',
    dotnet_tfm: 'net10.0',
    dotnet_sdk_pin: null,
    angular_version: '16.2.0',
    is_git_repo: true,
    git_remote_url: 'https://github.com/anadolulojistik/siparis-yonetimi.git',
    git_remote_provider: 'github',
    git_default_branch: 'main',
    last_opened_at: NOW,
    created_at: NOW,
    updated_at: NOW,
    ...overrides,
  };
}

function scanSummary(overrides: Partial<ScanSummary> = {}): ScanSummary {
  return {
    scan_id: 'scan-1',
    session_id: 'session-1',
    workspace_id: 'ws-1',
    kind: 'passive',
    trigger: 'user',
    status: 'completed',
    started_at: NOW,
    finished_at: '2026-12-21T11:06:12.000Z',
    duration_ms: 72_000,
    files_total: 315,
    files_scanned: 312,
    files_skipped: [{ path: 'src/vendor.min.js', reason: 'minified', bytes: 1000 }],
    kb_snapshot_version: '2026.12.21',
    rule_pack_versions: { dotnet_csharp: '2026.12.1', angular_ts: '2026.12.1' },
    findings_total: 6,
    by_class: { code: 3, secret: 1, dependency: 2 },
    by_severity: { critical: 1, high: 2, medium: 2, low: 1, info: 0, unknown: 0 },
    unsupported_files: 3,
    skipped_rules: [],
    secret_scan_skipped_files: 0,
    error_code: null,
    error_message: null,
    ...overrides,
  };
}

function bootstrap(overrides: Partial<AppBootstrap> = {}): AppBootstrap {
  return {
    app: { app_version: '0.1.0', contract_version: 1, db_schema: 1, platform: 'windows' },
    consent_required: false,
    privacy_consent: null,
    active_workspace: workspace(),
    kb: kbStatus(),
    ai: { connected: false, provider: null },
    d: { state: 'disabled', available: false, reason_code: 'device_level_disabled_by_default' },
    privacy_text_id: 'privacy.v1',
    privacy_text_version: '1.0',
    ...overrides,
  };
}

function consent(overrides: Partial<Consent> = {}): Consent {
  return {
    id: 'c-1',
    kind: 'privacy_onboarding',
    text_id: 'privacy.v1',
    text_version: '1.0',
    text_sha256: 'a'.repeat(64),
    subject_label: PRIVACY_SUBJECT_LABEL,
    granted: true,
    granted_at: NOW,
    revoked_at: null,
    ...overrides,
  };
}

function listItem(overrides: Partial<FindingListItem> = {}): FindingListItem {
  return {
    finding_id: 'f-1',
    origin: 'code',
    title: 'Bulgu',
    description: 'Açıklama',
    cwe_id: null,
    cwe_title: null,
    severity: 'high',
    severity_source: 'rule',
    confidence: 'high',
    location: { file: 'src/a.cs', start_line: 1, end_line: 1 },
    snippet_masked: null,
    status: 'open',
    status_note: null,
    rule_id: null,
    rule_pack_version: null,
    category: null,
    fix_guidance: null,
    dependency: null,
    decision_history: [],
    ...overrides,
  };
}

describe('shell data adapter (bootstrap + settings + scan.list)', () => {
  it('maps app version/channel, privacy text identity, telemetry and last completed scan', () => {
    const scans: ScanListResult = {
      items: [
        scanSummary({ scan_id: 'running', status: 'running' }),
        scanSummary({ scan_id: 'cancelled', status: 'cancelled' }),
        scanSummary({ scan_id: 'done-newest', status: 'completed' }),
        scanSummary({ scan_id: 'done-older', status: 'completed', started_at: '2026-12-20T10:00:00.000Z' }),
      ],
      next_cursor: null,
    };
    const settings: SettingsGetResult = {
      values: { update_channel: 'stable', telemetry_enabled: false },
    };
    const data = buildShellData(bootstrap(), settings, scans);
    expect(data.app).toEqual({
      version: '0.1.0',
      channelLabel: 'kararlı',
      contractVersion: 1,
      dbSchema: 1,
      platform: 'windows',
    });
    expect(data.privacyText).toEqual({ textId: 'privacy.v1', textVersion: '1.0' });
    expect(data.lastScan?.scan_id).toBe('done-newest');
    expect(data.scans).toHaveLength(4);
    expect(data.telemetryEnabled).toBe(false);
    expect(data.consentRequired).toBe(false);
    expect(data.activeWorkspace?.kind).toBe('dotnet_angular');
  });

  it('handles consent-required bootstrap (no scan list), telemetry on, and beta channel', () => {
    const data = buildShellData(
      bootstrap({ consent_required: true, active_workspace: null, privacy_text_id: '', privacy_text_version: '' }),
      { values: { update_channel: 'beta', telemetry_enabled: true } },
      null,
    );
    expect(data.consentRequired).toBe(true);
    expect(data.activeWorkspace).toBeNull();
    expect(data.lastScan).toBeNull();
    expect(data.scans).toEqual([]);
    expect(data.telemetryEnabled).toBe(true);
    expect(data.app.channelLabel).toBe('beta');
    expect(data.privacyText).toEqual({ textId: 'privacy.v1', textVersion: '1.0' });
    expect(channelLabel('stable')).toBe('kararlı');
    expect(channelLabel(undefined)).toBe('kararlı');
    expect(channelLabel('nightly')).toBe('nightly');
  });

  it('findLastCompletedScan returns null when no completed scan exists', () => {
    expect(findLastCompletedScan([])).toBeNull();
    expect(findLastCompletedScan([scanSummary({ status: 'cancelled' }), scanSummary({ status: 'failed' })])).toBeNull();
    expect(findLastCompletedScan([scanSummary({ scan_id: 'c' })])?.scan_id).toBe('c');
  });
});

describe('consent adapters', () => {
  it('picks the latest granted non-revoked privacy onboarding consent', () => {
    expect(isActivePrivacyConsent(null)).toBe(false);
    expect(isActivePrivacyConsent(consent({ granted: false }))).toBe(false);
    expect(isActivePrivacyConsent(consent({ revoked_at: NOW }))).toBe(false);
    expect(isActivePrivacyConsent(consent({ kind: 'd_activation' }))).toBe(false);
    expect(isActivePrivacyConsent(consent())).toBe(true);

    const latest = findActivePrivacyConsent([
      consent({ id: 'old', granted_at: '2026-12-20T10:00:00.000Z' }),
      consent({ id: 'revoked', granted_at: '2026-12-21T12:00:00.000Z', revoked_at: NOW }),
      consent({ id: 'new', granted_at: '2026-12-21T11:00:00.000Z' }),
    ]);
    expect(latest?.id).toBe('new');
    expect(findActivePrivacyConsent([])).toBeNull();
  });

  it('formats the subject label without duplicating "(yerel kullanıcı)"', () => {
    expect(PRIVACY_SUBJECT_LABEL).toBe('yerel kullanıcı');
    expect(formatConsentSubject('yerel kullanıcı')).toBe('yerel kullanıcı');
    expect(formatConsentSubject('elif.kaya')).toBe('elif.kaya (yerel kullanıcı)');
    expect(formatConsentSubject('')).toBe('yerel kullanıcı');
  });

  it('maps consent save failures to the fixed E-01 copy and passes other codes through the dictionary', () => {
    expect(CONSENT_SAVE_FAILED_MESSAGE).toBe(
      'Onayınız kaydedilemedi; bu yüzden devam edilemiyor. Disk alanını veya klasör izinlerini kontrol edip yeniden deneyin.',
    );
    expect(consentSaveErrorMessage({ code: 'DB_WRITE_FAILED', message: 'disk full' })).toBe(
      CONSENT_SAVE_FAILED_MESSAGE,
    );
    expect(
      consentSaveErrorMessage(new IpcClientError({ code: 'CONSENT_REQUIRED', message: 'x' })),
    ).toBe('Gizlilik onayı kaydı bulunamadı. Devam etmek için gizlilik bilgilendirmesini kabul edin.');
    expect(consentSaveErrorMessage('boom')).toBe('Beklenmeyen bir hata oluştu. Yeniden deneyin.');
  });

  it('maps thrown errors: IpcClientError details preserved, plain payloads accepted, others INTERNAL_ERROR', () => {
    const err = new IpcClientError({
      code: 'WORKSPACE_UNREADABLE',
      message: 'Permission denied',
      details: { reason: 'not_found' },
    });
    expect(errorCode(err)).toBe('WORKSPACE_UNREADABLE');
    expect(errorMessage(err)).toBe(
      'Klasör bulunamadı: taşınmış veya silinmiş olabilir. Başka bir klasör seçin.',
    );
    expect(errorMessage({ code: 'SCAN_NOT_FOUND', message: 'No scan' })).toBe('Tarama kaydı bulunamadı.');
    expect(errorMessage(new Error('boom'))).toBe('Beklenmeyen bir hata oluştu. Yeniden deneyin.');
    expect(errorCode(new Error('boom'))).toBe('INTERNAL_ERROR');
  });
});

describe('KB adapters', () => {
  it('derives rule pack views, rule pack line and KB card line from BE KbStatus', () => {
    const kb: KbStatus = kbStatus();
    const views = rulePackViews(kb);
    expect(views).toEqual([
      { packId: 'dotnet_csharp', label: '.NET', version: '2026.12.1' },
      { packId: 'angular_ts', label: 'Angular', version: '2026.12.1' },
    ]);
    expect(rulePackLine(views)).toBe('Kural paketi .NET 2026.12.1, Angular 2026.12.1');
    expect(rulePackLine([])).toBe('Kural paketi yok');
    expect(kbCardLine(kb)).toBe(
      'Bilgi tabanı 2026.12.21 • 21.12.2026 • Kaynak: OSV/GHSA (NuGet, npm) + FIRST EPSS - gömülü başlangıç',
    );
  });
});

describe('detection view adapter', () => {
  it('maps a supported BE detection into the E-02/E-03 view model', () => {
    const view = toDetectionView(detection());
    expect(view.supported).toBe(true);
    expect(view.notAProjectRoot).toBe(false);
    expect(view.projectTypeLabel).toBe('.NET/C# + Angular/TypeScript');
    expect(view.path).toBe('C:/Projeler/SiparisYonetimi');
    expect(view.languageLines).toEqual([
      { language: 'dotnet', label: '.NET/C#', text: '148 dosya, 4 proje' },
      { language: 'angular', label: 'Angular/TypeScript', text: '87 dosya, 1 proje, Angular 16' },
    ]);
    expect(view.unsupportedLines).toEqual(['3 Python dosyası (.py) — desteklenmiyor']);
    expect(view.signals).toEqual(['Siparis.sln', 'src/Siparis.Api/Siparis.Api.csproj', 'src/Siparis.Web/package.json']);
    expect(view.warnings).toEqual([]);
    expect(view.modules.map((m) => m.status)).toEqual([
      'Hazır',
      'Hazır',
      'GitHub bağlı değil — uzak depo: anadolulojistik/siparis-yonetimi',
      "Ayarlar'dan etkinleştirilir; varsayılan kapalı",
    ]);
  });

  it('marks NOT_A_PROJECT_ROOT folders and filters duplicated notes from warnings', () => {
    const notProject = toDetectionView(detection(MOCK_PATHS.notProject));
    expect(notProject.supported).toBe(false);
    expect(notProject.notAProjectRoot).toBe(true);
    expect(notProject.projectTypeLabel).toBe('desteklenmiyor');
    expect(notProject.warnings).toEqual([]);
    expect(notProject.modules.map((m) => m.available)).toEqual([false, false, true, false]);

    const python = toDetectionView(detection(MOCK_PATHS.pythonOnly));
    expect(python.notAProjectRoot).toBe(true);
    expect(python.unsupportedLines).toEqual(['12 Python dosyası (.py) — desteklenmiyor']);
  });
});

describe('scan summary view adapter + copy', () => {
  it('maps BE ScanSummary with kb/workspace context into the E-16 view model', () => {
    const view = toScanSummaryView(scanSummary(), {
      kb: kbStatus(),
      workspace: workspace(),
    });
    expect(view.scanId).toBe('scan-1');
    expect(view.filesScanned).toBe(312);
    expect(view.filesTotal).toBe(315);
    expect(view.unsupportedFiles).toBe(3);
    expect(view.filesSkipped).toEqual([
      { path: 'src/vendor.min.js', reason: 'minified', reasonLabel: 'atlandı' },
    ]);
    expect(view.kbVersion).toBe('2026.12.21');
    expect(view.kbBuiltAt).toBe('2026-12-21T15:00:00.000Z');
    expect(view.kbSourceLabel).toContain('gömülü başlangıç');
    expect(view.rulePacks.map((p) => `${p.label} ${p.version}`)).toEqual([
      '.NET 2026.12.1',
      'Angular 2026.12.1',
    ]);
    expect(view.languages).toEqual(['dotnet', 'angular']);
    expect(view.byClass).toEqual({ code: 3, secret: 1, dependency: 2, active: 0 });
    expect(view.bySeverity).toEqual({ critical: 1, high: 2, medium: 2, low: 1, info: 0, unknown: 0 });

    expect(formatScanHeadline(view)).toBe(
      'Tarama tamamlandı • 312 dosya • 1 dk 12 sn • Bulgu 6 (Kritik 1, Yüksek 2, Orta 2, Düşük 1)',
    );
    expect(formatClassCounts(view.byClass)).toEqual([
      'Kod zafiyeti 3',
      'Gömülü sır 1',
      'Zafiyetli bağımlılık 2',
    ]);
    expect(formatScopeLine(view)).toBe(
      'Kapsam: .NET/C# ✓, Angular/TypeScript ✓, desteklenmeyen 3 dosya',
    );
    expect(formatSeverityBreakdown(view.bySeverity)).toBe('Kritik 1, Yüksek 2, Orta 2, Düşük 1');
    expect(formatLastScanLine(scanSummary())).toBe('21.12.2026 14:05 • 6 bulgu • 1 dk 12 sn');
  });

  it('fills missing map keys with zeros, derives languages from workspace kind and hides mismatched KB metadata', () => {
    const view = toScanSummaryView(
      scanSummary({
        by_class: {},
        by_severity: {},
        rule_pack_versions: { dotnet_csharp: '2026.12.1' },
        kb_snapshot_version: '2026.11.30',
        files_scanned: null,
        files_total: null,
        findings_total: 0,
        unsupported_files: 3,
      }),
      { kb: kbStatus(), workspace: workspace({ kind: 'dotnet' }) },
    );
    expect(view.byClass).toEqual({ code: 0, secret: 0, dependency: 0, active: 0 });
    expect(view.bySeverity).toEqual({ critical: 0, high: 0, medium: 0, low: 0, info: 0, unknown: 0 });
    expect(view.languages).toEqual(['dotnet']);
    expect(view.kbBuiltAt).toBeNull();
    expect(view.kbSourceLabel).toBeNull();
    expect(view.filesScanned).toBe(0);
    expect(formatZeroFindings(view)).toBe(
      'Bulgu bulunamadı — 0 dosya tarandı. Desteklenmeyen 3 dosya taranmadı.',
    );
    expect(formatZeroFindings({ filesScanned: 312, unsupportedFiles: 3 })).toBe(
      'Bulgu bulunamadı — 312 dosya tarandı. Desteklenmeyen 3 dosya taranmadı.',
    );
    expect(formatZeroFindings({ filesScanned: 312, unsupportedFiles: 0 })).toBe(
      'Bulgu bulunamadı — 312 dosya tarandı.',
    );
  });

  it('maps skip reasons and summarises finding counts', () => {
    const skipped = toScanSummaryView(
      scanSummary({
        files_skipped: [
          { path: 'a.py', reason: 'unsupported' },
          { path: 'b.bin', reason: 'binary' },
          { path: 'c', reason: 'permission_denied' },
        ],
      }),
    ).filesSkipped;
    expect(skipped.map((s) => s.reasonLabel)).toEqual(['desteklenmiyor', 'atlandı', 'okunamadı']);

    const openOnly: FindingsCounts = {
      total: 6,
      by_status: { open: 6, untouched_user_decision: 0, risk_accepted: 0, fixed_unverified: 0, verified: 0 },
      by_severity: {},
      by_origin: {},
    };
    expect(formatSecurityCounts(openOnly)).toBe('6 bulgu: 6 açık');
    const mixed: FindingsCounts = {
      total: 6,
      by_status: { open: 1, untouched_user_decision: 2, risk_accepted: 1, fixed_unverified: 0, verified: 2 },
      by_severity: {},
      by_origin: {},
    };
    expect(formatSecurityCounts(mixed)).toBe(
      '6 bulgu: 1 açık, 2 dokunulmadı (kullanıcı kararı), 1 risk kabul edildi, 2 doğrulandı',
    );
    expect(formatSecurityCounts({ total: 0, by_status: {}, by_severity: {}, by_origin: {} })).toBe(
      'Bulgu bulunamadı',
    );
    expect(countOf(undefined, 'open')).toBe(0);
    expect(countOf({ open: 3 }, 'open')).toBe(3);
  });
});

describe('fetchAllFindings pagination (BE findings.list cursor)', () => {
  it('follows next_cursor with the only supported server sort and no client-only params', async () => {
    const calls: FindingsListParams[] = [];
    const pages: FindingsListResult[] = [
      { items: [listItem({ finding_id: 'a' }), listItem({ finding_id: 'b' })], next_cursor: 'cursor-2', total: 3 },
      { items: [listItem({ finding_id: 'c' })], next_cursor: null, total: 3 },
    ];
    const request = vi.fn(async (params: FindingsListParams) => {
      calls.push(params);
      return pages[calls.length - 1]!;
    });
    const result = await fetchAllFindings(request, 'session-1');
    expect(result.items.map((f) => f.finding_id)).toEqual(['a', 'b', 'c']);
    expect(result.total).toBe(3);
    expect(calls).toEqual([
      { session_id: 'session-1', sort: 'severity_rank:desc', limit: 200 },
      { session_id: 'session-1', sort: 'severity_rank:desc', limit: 200, cursor: 'cursor-2' },
    ]);
    // Client-only concerns never go to the server.
    for (const call of calls) {
      expect(call).not.toHaveProperty('filter');
      expect(call.sort).toBe('severity_rank:desc');
    }
  });

  it('returns an empty list for an empty session', async () => {
    const request = vi.fn(async (): Promise<FindingsListResult> => ({ items: [], next_cursor: null, total: 0 }));
    expect(await fetchAllFindings(request, 's')).toEqual({ items: [], total: 0 });
    expect(request).toHaveBeenCalledTimes(1);
  });
});

describe('finding detail fixture helper typing sanity', () => {
  it('FindingDetail is a superset of FindingListItem', () => {
    const detail = {
      ...listItem(),
      why: null,
      fingerprint: 'fp',
      first_seen_at: NOW,
      last_seen_at: NOW,
      verified_at: null,
      fixed_at: null,
      first_scan_id: null,
      last_scan_id: null,
      created_at: NOW,
      updated_at: NOW,
    } satisfies FindingDetail;
    expect(detail.finding_id).toBe('f-1');
  });
});
