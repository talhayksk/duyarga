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
  KB_OFFLINE_UPDATE_MESSAGE,
  KB_UPDATING_MESSAGE,
  PRIVACY_SUBJECT_LABEL,
  buildKbCardModel,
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
  kbBundledSeedMessage,
  kbCardLine,
  kbErrorHeadline,
  kbEventPhase,
  kbLastGoodLine,
  kbLastSuccessLine,
  kbOfflineNote,
  kbRulePackList,
  kbRulePackListLine,
  kbRunVersionLabel,
  kbUpdateRunKindLabel,
  kbUpdateRunStatusLabel,
  rulePackLine,
  rulePackViews,
  toDetectionView,
  toKbCheckOutcome,
  toKbHistoryView,
  toKbUpdateOutcome,
  toKbUpdateRunView,
  toKbUpdatedEvent,
  toScanSummaryView,
  aiKeySetErrorMessage,
  aiProviderLabel,
  fixationOutcomeLabel,
  formatBytes,
  mergeApprovalIntoFix,
  toAiCallView,
  toAiKeyStatusView,
  toAiProvidersView,
  toAiUpdatedEvent,
  toApprovalDecisionView,
  toApprovalView,
  toDecisionHistoryView,
  toFixProposalView,
  toFixUpdatedEvent,
} from './adapters';
import { IpcClientError } from './client';
import {
  MOCK_PATHS,
  detectionFromSpec,
  folderSpecFor,
  kbStatus,
  updatedKbStatus,
} from './mock/fixtures';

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
      { packId: 'dotnet_csharp', label: '.NET', version: '2026.12.2' },
      { packId: 'angular_ts', label: 'Angular', version: '2026.12.2' },
    ]);
    expect(rulePackLine(views)).toBe('Kural paketi .NET 2026.12.2, Angular 2026.12.2');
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

/* ------------------------------------------------------------------ */
/* KB update adapters (#05)                                            */
/* ------------------------------------------------------------------ */

describe('KB status card model (B-31)', () => {
  const runtimeIdle = { phase: 'idle' as const, errorCode: null };

  it('bundled seed only: bundled headline, version line, rule packs with counts', () => {
    const model = buildKbCardModel(kbStatus(), runtimeIdle, false);
    expect(model.state).toBe('bundled_seed');
    expect(model.headline).toBe(kbBundledSeedMessage('2026.12.21'));
    expect(model.headline).toBe(
      "Yalnızca gömülü başlangıç sürümü kullanılıyor (2026.12.21). Güncellemek için 'Şimdi güncelle'ye basın.",
    );
    expect(model.versionLine).toBe(kbCardLine(kbStatus()));
    expect(model.rulePackLine).toBe('Kural paketi .NET 2026.12.2, Angular 2026.12.2');
    expect(model.rulePackList).toEqual([
      { packId: 'dotnet_csharp', label: '.NET', version: '2026.12.2', ruleCount: 14 },
      { packId: 'angular_ts', label: 'Angular', version: '2026.12.2', ruleCount: 5 },
    ]);
    expect(model.rulePackList.map(kbRulePackListLine)).toEqual([
      '.NET 2026.12.2 (14 kural)',
      'Angular 2026.12.2 (5 kural)',
    ]);
    expect(model.bundledSeed).toBe(true);
    expect(model.errorCode).toBeNull();
    expect(model.errorMessage).toBeNull();
  });

  it('downloaded snapshot: up-to-date ("Güncel")', () => {
    const model = buildKbCardModel(updatedKbStatus('2026-12-22T06:00:00.000Z'), runtimeIdle, false);
    expect(model.state).toBe('ok');
    expect(model.headline).toBe('Güncel');
    expect(model.bundledSeed).toBe(false);
    expect(model.versionLine).toBe(
      'Bilgi tabanı 2026.12.22 • 22.12.2026 • Kaynak: OSV/GHSA (NuGet, npm) + FIRST EPSS - indirilen anlık görüntü',
    );
    expect(model.rulePackList.map(kbRulePackListLine)).toEqual([
      '.NET 2026.12.3 (15 kural)',
      'Angular 2026.12.3 (6 kural)',
    ]);
  });

  it('applies state priority updating > error > offline > bundled seed > ok', () => {
    const kb = kbStatus();
    expect(buildKbCardModel(kb, { phase: 'updating', errorCode: null }, true).state).toBe('updating');
    expect(buildKbCardModel(kb, { phase: 'updating', errorCode: 'KB_NETWORK' }, false).headline).toBe(
      KB_UPDATING_MESSAGE,
    );
    expect(buildKbCardModel(kb, { phase: 'updating', errorCode: null }, false).state).toBe('updating');

    const errored = buildKbCardModel(kb, { phase: 'failed', errorCode: 'KB_NETWORK' }, true);
    expect(errored.state).toBe('error');
    expect(errored.headline).toBe(kbErrorHeadline('2026.12.21'));
    expect(errored.headline).toBe('Bilgi tabanı güncellenemedi — son sürüm 2026.12.21 kullanılıyor');
    expect(errored.errorCode).toBe('KB_NETWORK');
    expect(errored.errorMessage).toBe(
      'Bilgi tabanı güncellenemedi (kaynak sunucuya ulaşılamadı). Son başarılı sürüm kullanılmaya devam ediyor.',
    );

    const offlineNavigator = buildKbCardModel(kb, runtimeIdle, true);
    expect(offlineNavigator.state).toBe('offline');
    expect(offlineNavigator.headline).toBe(kbOfflineNote('2026.12.21'));
    expect(offlineNavigator.headline).toBe(
      'Çevrimdışı: son kayıtlı bilgi tabanı (2026.12.21) kullanılacak.',
    );

    const offlineRuntime = buildKbCardModel(kb, { phase: 'offline', errorCode: 'OFFLINE' }, false);
    expect(offlineRuntime.state).toBe('offline');
    // OFFLINE is not an update-failure detail; the offline note carries the state.
    expect(offlineRuntime.errorMessage).toBeNull();

    const signatureError = buildKbCardModel(
      kb,
      { phase: 'failed', errorCode: 'RULE_PACK_BAD_SIGNATURE' },
      false,
    );
    expect(signatureError.errorMessage).toBe(
      'Kural paketi doğrulanamadı (imza uyuşmuyor); reddedildi. Son başarılı sürüm korunuyor.',
    );
  });
});

describe('KB update wire adapters (#05)', () => {
  it('toKbUpdateOutcome reads the BE KbUpdateResult (updated + nested KbStatus)', () => {
    const status = updatedKbStatus('2026-12-22T06:00:00.000Z');
    expect(
      toKbUpdateOutcome(
        {
          updated: true,
          kb_updated: true,
          rules_updated: ['dotnet_csharp', 'angular_ts'],
          previous_version: '2026.12.21',
          status,
        },
        null,
      ),
    ).toEqual({
      status: 'succeeded',
      activeVersion: '2026.12.22',
      previousVersion: '2026.12.21',
      errorCode: null,
    });

    expect(
      toKbUpdateOutcome(
        { updated: false, kb_updated: false, rules_updated: [], previous_version: '2026.12.22', status },
        null,
      ),
    ).toEqual({
      status: 'no_update',
      activeVersion: '2026.12.22',
      previousVersion: '2026.12.22',
      errorCode: null,
    });

    // A nested error/offline status is still interpreted as a failed attempt.
    expect(
      toKbUpdateOutcome(
        {
          updated: false,
          previous_version: '2026.12.21',
          status: { ...kbStatus(), state: 'error', last_error_code: 'KB_NETWORK' },
        },
        null,
      ),
    ).toMatchObject({ status: 'failed', errorCode: 'KB_NETWORK', activeVersion: '2026.12.21' });
    expect(
      toKbUpdateOutcome(
        {
          updated: false,
          previous_version: '2026.12.21',
          status: { ...kbStatus(), state: 'offline', last_error_code: 'OFFLINE' },
        },
        null,
      ).status,
    ).toBe('offline');
  });

  it('toKbUpdateOutcome still accepts flat terminal status shapes leniently', () => {
    expect(
      toKbUpdateOutcome(
        { status: 'succeeded', active_version: '2026.12.22', previous_version: '2026.12.21', error_code: null },
        null,
      ),
    ).toEqual({ status: 'succeeded', activeVersion: '2026.12.22', previousVersion: '2026.12.21', errorCode: null });

    expect(toKbUpdateOutcome({ status: 'no_update', active_version: '2026.12.22' }, '2026.12.22')).toEqual({
      status: 'no_update',
      activeVersion: '2026.12.22',
      previousVersion: '2026.12.22',
      errorCode: null,
    });

    expect(toKbUpdateOutcome({ status: 'failed', error_code: 'KB_NETWORK' }, '2026.12.21')).toEqual({
      status: 'failed',
      activeVersion: '2026.12.21',
      previousVersion: '2026.12.21',
      errorCode: 'KB_NETWORK',
    });

    // Error code only (no status) -> failed; OFFLINE -> offline; to_version alias for active.
    expect(toKbUpdateOutcome({ error_code: 'RULE_PACK_BAD_SIGNATURE' }, null).status).toBe('failed');
    expect(toKbUpdateOutcome({ status: 'failed', error_code: 'OFFLINE' }, '2026.12.21').status).toBe('offline');
    expect(toKbUpdateOutcome({ to_version: '2026.12.22', from_version: '2026.12.21' }, null)).toMatchObject({
      status: 'succeeded',
      activeVersion: '2026.12.22',
      previousVersion: '2026.12.21',
    });
    expect(toKbUpdateOutcome(null, '2026.12.21')).toEqual({
      status: 'succeeded',
      activeVersion: '2026.12.21',
      previousVersion: '2026.12.21',
      errorCode: null,
    });
  });

  it('toKbCheckOutcome reads the BE KbCheckResult (kb_update_available / rules_update_available)', () => {
    expect(
      toKbCheckOutcome(
        {
          checked_at: '2026-12-21T11:05:00.000Z',
          active_version: '2026.12.21',
          available_version: '2026.12.22',
          kb_update_available: true,
          rules_update_available: true,
          newer_rule_packs: ['angular_ts', 'dotnet_csharp'],
        },
        '2026.12.21',
      ),
    ).toEqual({
      updateAvailable: true,
      kbUpdateAvailable: true,
      rulesUpdateAvailable: true,
      latestVersion: '2026.12.22',
      activeVersion: '2026.12.21',
      errorCode: null,
    });

    // Up to date: no candidate snapshot and no newer rule packs.
    expect(
      toKbCheckOutcome(
        {
          checked_at: '2026-12-21T11:05:00.000Z',
          active_version: '2026.12.22',
          available_version: null,
          kb_update_available: false,
          rules_update_available: false,
          newer_rule_packs: [],
        },
        '2026.12.22',
      ),
    ).toEqual({
      updateAvailable: false,
      kbUpdateAvailable: false,
      rulesUpdateAvailable: false,
      latestVersion: null,
      activeVersion: '2026.12.22',
      errorCode: null,
    });

    // Rules-only update: available flag is true but there is no snapshot version.
    expect(
      toKbCheckOutcome(
        {
          active_version: '2026.12.22',
          available_version: null,
          kb_update_available: false,
          rules_update_available: true,
          newer_rule_packs: ['dotnet_csharp'],
        },
        '2026.12.22',
      ),
    ).toMatchObject({ updateAvailable: true, latestVersion: null, rulesUpdateAvailable: true });

    // Lenient aliases + inferred availability when the flag is absent.
    expect(toKbCheckOutcome({ latest_version: '2026.12.22' }, '2026.12.21').updateAvailable).toBe(true);
    expect(toKbCheckOutcome({ latest_version: '2026.12.21' }, '2026.12.21').updateAvailable).toBe(false);
    expect(toKbCheckOutcome({ update_available: false }, '2026.12.21')).toEqual({
      updateAvailable: false,
      kbUpdateAvailable: false,
      rulesUpdateAvailable: false,
      latestVersion: null,
      activeVersion: '2026.12.21',
      errorCode: null,
    });
    expect(toKbCheckOutcome({ update_available: true, error_code: 'OFFLINE' }, '2026.12.21')).toMatchObject({
      updateAvailable: false,
      errorCode: 'OFFLINE',
    });
  });

  it('toKbHistoryView / toKbUpdateRunView map update_runs rows (wrapper object or bare array)', () => {
    const raw = {
      id: 'kb-run-1',
      kind: 'kb',
      trigger: 'manual',
      started_at: '2026-12-21T11:05:00.000Z',
      finished_at: '2026-12-21T11:06:00.000Z',
      status: 'succeeded',
      from_version: '2026.12.21',
      to_version: '2026.12.22',
      source: 'osv+kev+epss',
      bytes_in: 482304,
      error_code: null,
      error_message: null,
    };
    const view = toKbUpdateRunView(raw);
    expect(view).toEqual({
      id: 'kb-run-1',
      kind: 'kb',
      trigger: 'manual',
      startedAt: '2026-12-21T11:05:00.000Z',
      finishedAt: '2026-12-21T11:06:00.000Z',
      status: 'succeeded',
      fromVersion: '2026.12.21',
      toVersion: '2026.12.22',
      source: 'osv+kev+epss',
      bytesIn: 482304,
      errorCode: null,
    });
    expect(toKbHistoryView({ items: [raw] })).toEqual([view]);
    expect(toKbHistoryView([raw])).toEqual([view]);
    expect(toKbHistoryView(null)).toEqual([]);
    // Garbage rows are skipped; sparse rows get defaults (id falls back to the index).
    expect(toKbHistoryView({ items: [null, 5, { status: 'failed', error_code: 'KB_NETWORK' }] })).toEqual([
      {
        id: 'kb-run-2',
        kind: 'kb',
        trigger: 'manual',
        startedAt: '',
        finishedAt: null,
        status: 'failed',
        fromVersion: null,
        toVersion: null,
        source: null,
        bytesIn: 0,
        errorCode: 'KB_NETWORK',
      },
    ]);
    expect(toKbUpdateRunView('nope')).toBeNull();
  });

  it('labels KB update run statuses and kinds with fixed Turkish copy', () => {
    expect(kbUpdateRunStatusLabel('succeeded')).toBe('başarılı');
    expect(kbUpdateRunStatusLabel('failed')).toBe('başarısız');
    expect(kbUpdateRunStatusLabel('no_update')).toBe('güncelleme yok');
    expect(kbUpdateRunStatusLabel('offline')).toBe('çevrimdışı');
    expect(kbUpdateRunStatusLabel('running')).toBe('sürüyor');
    expect(kbUpdateRunStatusLabel('something_else')).toBe('something_else');

    expect(kbUpdateRunKindLabel('kb')).toBe('Bilgi tabanı');
    expect(kbUpdateRunKindLabel('rule_pack')).toBe('Kural paketi');
    expect(kbUpdateRunKindLabel('version_metadata')).toBe('Denetim');
    expect(kbUpdateRunKindLabel('app')).toBe('Uygulama');
    expect(kbUpdateRunKindLabel('other')).toBe('other');
  });

  it('formats rule_pack version labels for history rows in the fixed pack order', () => {
    expect(kbRunVersionLabel('kb', '2026.12.21')).toBe('2026.12.21');
    expect(kbRunVersionLabel('kb', null)).toBe('—');
    expect(kbRunVersionLabel('rule_pack', 'angular_ts=2026.12.2,dotnet_csharp=2026.12.2')).toBe(
      '.NET 2026.12.2, Angular 2026.12.2',
    );
    expect(kbRunVersionLabel('rule_pack', null)).toBe('—');
  });

  it('maps evt.kb.updated payloads and states', () => {
    expect(toKbUpdatedEvent({ state: 'error', active_version: '2026.12.21', error_code: 'KB_NETWORK' })).toEqual({
      state: 'error',
      activeVersion: '2026.12.21',
      errorCode: 'KB_NETWORK',
    });
    expect(toKbUpdatedEvent({ state: 'updating', active_version: '2026.12.21' })).toEqual({
      state: 'updating',
      activeVersion: '2026.12.21',
      errorCode: null,
    });
    expect(toKbUpdatedEvent({ state: 'up_to_date', active_version: '2026.12.22' })).toEqual({
      state: 'up_to_date',
      activeVersion: '2026.12.22',
      errorCode: null,
    });
    expect(toKbUpdatedEvent({ active_version: '2026.12.21' })).toBeNull();
    expect(toKbUpdatedEvent(null)).toBeNull();
    expect(toKbUpdatedEvent('text')).toBeNull();

    expect(kbEventPhase('updating')).toBe('updating');
    expect(kbEventPhase('running')).toBe('updating');
    expect(kbEventPhase('downloading')).toBe('updating');
    expect(kbEventPhase('error')).toBe('failed');
    expect(kbEventPhase('failed')).toBe('failed');
    expect(kbEventPhase('offline')).toBe('offline');
    expect(kbEventPhase('up_to_date')).toBe('ok');
    expect(kbEventPhase('update_available')).toBe('ok');
    expect(kbEventPhase('succeeded')).toBe('ok');
    expect(kbEventPhase('no_update')).toBe('ok');
    expect(kbEventPhase('idle')).toBe('ok');
  });

  it('derives the "Son başarılı güncelleme" line from KbStatus last_success_at', () => {
    const kb = kbStatus();
    expect(kbLastSuccessLine(kb)).toEqual({
      time: '21.12.2026 18:00',
      origin: 'bundled',
      text: 'Son başarılı güncelleme: 21.12.2026 18:00 (gömülü başlangıç)',
    });

    const downloaded = kbLastSuccessLine(updatedKbStatus('2026-12-22T07:02:00.000Z'));
    expect(downloaded).toEqual({
      time: '22.12.2026 10:02',
      origin: 'downloaded',
      text: 'Son başarılı güncelleme: 22.12.2026 10:02 (indirilen anlık görüntü)',
    });

    // A missing runtime timestamp (e.g. simulated offline/failed attempt) falls back to built_at.
    expect(kbLastSuccessLine({ ...updatedKbStatus('2026-12-22T06:00:00.000Z'), last_success_at: null })).toEqual({
      time: '22.12.2026 09:00',
      origin: 'downloaded',
      text: 'Son başarılı güncelleme: 22.12.2026 09:00 (indirilen anlık görüntü)',
    });
  });

  it('keeps the fixed E-08/offline copy', () => {
    expect(KB_UPDATING_MESSAGE).toBe('Güncelleniyor… paketler indiriliyor ve doğrulanıyor');
    expect(KB_OFFLINE_UPDATE_MESSAGE).toBe('Çevrimdışısınız; güncelleme denenmedi.');
    expect(kbLastGoodLine('2026.12.21')).toBe(
      'Son başarılı sürüm kullanılmaya devam ediyor: 2026.12.21. Tarama ve envanter çalışmaya devam eder.',
    );
    expect(kbRulePackList(kbStatus())).toHaveLength(2);
  });
});

describe('round 3 adapters (#06 decisions, #07 AI key/context, #08 fix/diff)', () => {
  it('maps AI provider ids to fixed labels and reads provider lists leniently', () => {
    expect(aiProviderLabel('openai')).toBe('OpenAI');
    expect(aiProviderLabel('anthropic')).toBe('Anthropic');
    expect(aiProviderLabel('google')).toBe('Google Gemini');
    expect(aiProviderLabel('azure_openai')).toBe('Azure OpenAI');
    expect(aiProviderLabel('openai_compatible')).toBe('OpenAI uyumlu');
    expect(aiProviderLabel('custom')).toBe('custom');
    expect(aiProviderLabel(null)).toBe('sağlayıcı');

    expect(toAiProvidersView(['openai', 'azure_openai']).map((p) => p.label)).toEqual([
      'OpenAI',
      'Azure OpenAI',
    ]);
    expect(toAiProvidersView({ providers: [{ id: 'anthropic', default_model: 'm1' }] })[0]).toMatchObject({
      id: 'anthropic',
      label: 'Anthropic',
      requiresBaseUrl: false,
      defaultModel: 'm1',
    });
    expect(
      toAiProvidersView({ providers: [{ provider: 'google', name: 'Gemini', base_url_required: true }] })[0],
    ).toMatchObject({ id: 'google', label: 'Gemini', requiresBaseUrl: true });
    expect(toAiProvidersView(null)).toEqual([]);
  });

  it('builds the masked AI key status line and never carries a raw key', () => {
    const view = toAiKeyStatusView({
      connected: true,
      provider: 'openai',
      masked_key: '••••••••7kQ2',
      model: 'gpt-4.1-mini',
      last_used_at: null,
      api_key: 'sk-raw-should-not-leak',
    });
    expect(view.line).toBe('Bağlı: OpenAI • Anahtar: ••••••••7kQ2 • Son kullanım: —');
    expect(view.providerLabel).toBe('OpenAI');
    expect(JSON.stringify(view)).not.toContain('sk-raw-should-not-leak');

    const used = toAiKeyStatusView({
      connected: true,
      provider: 'anthropic',
      masked_key: '••••••••abcd',
      last_used_at: NOW,
    });
    expect(used.line).toBe('Bağlı: Anthropic • Anahtar: ••••••••abcd • Son kullanım: 21.12.2026 14:05');

    const empty = toAiKeyStatusView({ connected: false });
    expect(empty.connected).toBe(false);
    expect(empty.line).toBe('');
    expect(toAiKeyStatusView({ provider: 'google', masked_key: '••••••••wxyz' }).connected).toBe(true);
  });

  it('maps E-07 connect errors (401 / offline / timeout) to fixed copy', () => {
    expect(aiKeySetErrorMessage({ code: 'AI_AUTH_FAILED' })).toBe(
      'Anahtar doğrulanamadı: sağlayıcı anahtarı reddetti (401). Anahtarı kontrol edip yeniden deneyin.',
    );
    expect(aiKeySetErrorMessage({ code: 'AI_OFFLINE' })).toBe(
      'Sağlayıcıya ulaşılamadı: internet bağlantınızı kontrol edin.',
    );
    expect(aiKeySetErrorMessage({ code: 'OFFLINE' })).toBe(
      'Sağlayıcıya ulaşılamadı: internet bağlantınızı kontrol edin.',
    );
    expect(aiKeySetErrorMessage({ code: 'AI_TIMEOUT' })).toBe(
      'Sağlayıcı yanıt vermedi (zaman aşımı).',
    );
    expect(aiKeySetErrorMessage({ code: 'DB_WRITE_FAILED' })).toContain('Kayıt yazılamadı');
  });

  it('formats byte sizes and parses AI call context manifests (flat or nested)', () => {
    expect(formatBytes(412)).toBe('412 B');
    expect(formatBytes(1229)).toBe('1,2 KB');
    expect(formatBytes(-1)).toBe('—');

    const flat = toAiCallView({
      ai_call_id: 'ai-1',
      provider: 'openai',
      status: 'awaiting_approval',
      context_manifest: {
        items: [
          { label: 'Bulgu bilgisi', kind: 'finding', bytes: 412, preview: 'Başlık: X' },
          { label: 'Dosya bölümü', bytes: 1229 },
        ],
        not_sent: ['Projenin geri kalanı'],
        total_bytes: 1641,
      },
    });
    expect(flat).not.toBeNull();
    expect(flat!.providerLabel).toBe('OpenAI');
    expect(flat!.items.map((i) => i.sizeLabel)).toEqual(['412 B', '1,2 KB']);
    expect(flat!.notSent).toEqual(['Projenin geri kalanı']);
    expect(flat!.preview).toContain('Başlık: X');
    expect(flat!.totalBytes).toBe(1641);

    const nested = toAiCallView({
      ai_call: {
        id: 'ai-2',
        provider: 'google',
        manifest: { items: [{ name: 'Akış', bytes: 10 }], not_sent: [] },
      },
    });
    expect(nested!.aiCallId).toBe('ai-2');
    expect(nested!.items[0]!.label).toBe('Akış');
    // Default "not sent" list when the core omits it.
    expect(nested!.notSent).toEqual(['Projenin geri kalanı', 'Diğer dosyalar', 'Diğer bulgular']);
    expect(toAiCallView({})).toBeNull();
    expect(toAiCallView(null)).toBeNull();
  });

  it('normalizes diff lines with spoken kinds and parses structured + unified diff shapes', () => {
    const structured = toFixProposalView({
      fix_id: 'fix-1',
      finding_id: 'f-1',
      state: 'proposed',
      guard_result: 'ok',
      files: [
        {
          path: 'src/A.cs',
          change_type: 'modify',
          diff: [
            { kind: 'context', old_line: 10, new_line: 10, text: 'ctx' },
            { kind: 'del', old_line: 11, new_line: null, text: 'old' },
            { kind: 'add', old_line: null, new_line: 11, text: 'new' },
          ],
        },
      ],
    })!;
    expect(structured.fixId).toBe('fix-1');
    expect(structured.added).toBe(1);
    expect(structured.removed).toBe(1);
    expect(structured.filesSummary).toBe('src/A.cs (+1 −1)');
    expect(structured.files[0]!.lines).toEqual([
      { kind: 'context', marker: ' ', spokenKind: 'Bağlam', oldLine: 10, newLine: 10, text: 'ctx' },
      { kind: 'del', marker: '−', spokenKind: 'Çıkarıldı', oldLine: 11, newLine: null, text: 'old' },
      { kind: 'add', marker: '+', spokenKind: 'Eklendi', oldLine: null, newLine: 11, text: 'new' },
    ]);

    const unified = toFixProposalView({
      fix_id: 'fix-2',
      state: 'weird-state',
      files: [{ path: 'b.ts', diff: '@@ -1 +1 @@\n-old\n+new\n keep' }],
    })!;
    expect(unified.state).toBe('proposed');
    expect(unified.files[0]!.lines.map((l) => l.kind)).toEqual(['del', 'add', 'context']);
    expect(unified.files[0]!.lines[2]!.text).toBe('keep');
    expect(unified.files[0]!.added).toBe(1);
    expect(unified.files[0]!.removed).toBe(1);

    const stringDiff = toFixProposalView({
      fix_id: 'fix-3',
      path: 'only.txt',
      diff: '-a\n+b',
    })!;
    expect(stringDiff.files[0]!.path).toBe('only.txt');
    expect(stringDiff.files[0]!.lines).toHaveLength(2);

    const guarded = toFixProposalView({
      fix_id: 'fix-4',
      guard_result: 'expectation_requires_confirm',
    })!;
    expect(guarded.testExpectationChange).toBe(true);
    expect(toFixProposalView(null)).toBeNull();
  });

  it('merges the approval payload into the fix view, preferring the approved payload files', () => {
    const fix = toFixProposalView({
      fix_id: 'fix-1',
      files: [{ path: 'old.cs', diff: [{ kind: 'add', text: 'old' }] }],
    })!;
    const approval = toApprovalView({
      approval_id: 'approval-1',
      status: 'pending',
      payload: {
        fix_id: 'fix-1',
        summary: '1 dosya değişecek: new.cs (+2 −1)',
        files: [
          {
            path: 'new.cs',
            added: 2,
            removed: 1,
            diff: [
              { kind: 'del', text: 'a' },
              { kind: 'add', text: 'b' },
              { kind: 'add', text: 'c' },
            ],
          },
        ],
        risks: ['test_expectation_change'],
        test_expectation_change: true,
      },
      risks: ['test_expectation_change'],
    })!;
    expect(approval.approvalId).toBe('approval-1');
    expect(approval.risks).toEqual(['test_expectation_change']);
    const merged = mergeApprovalIntoFix(fix, approval.payload);
    expect(merged.files[0]!.path).toBe('new.cs');
    expect(merged.added).toBe(2);
    expect(merged.removed).toBe(1);
    expect(merged.testExpectationChange).toBe(true);
    expect(merged.filesSummary).toBe('new.cs (+2 −1)');
    expect(mergeApprovalIntoFix(fix, null)).toBe(fix);
    expect(toApprovalView({})).toBeNull();
    expect(fixationOutcomeLabel('still_open')).toBe('hâlâ açık');
    expect(fixationOutcomeLabel(null)).toBe('—');
  });

  it('maps evt.ai.updated and evt.fix.updated payloads leniently', () => {
    expect(
      toAiUpdatedEvent({ ai_call_id: 'ai-1', status: 'succeeded', fix_id: 'fix-1' }),
    ).toEqual({ aiCallId: 'ai-1', status: 'succeeded', fixId: 'fix-1', generatedTestId: null });
    // Connection-level events carry no ai_call_id.
    expect(toAiUpdatedEvent({ status: 'disconnected' })).toEqual({
      aiCallId: null,
      status: 'disconnected',
      fixId: null,
      generatedTestId: null,
    });
    expect(toAiUpdatedEvent({ ai_call_id: 'ai-1' })).toBeNull();
    expect(toAiUpdatedEvent(null)).toBeNull();

    expect(toFixUpdatedEvent({ fix_id: 'fix-1', state: 'applied', rescan_outcome: 'verified' })).toEqual({
      fixId: 'fix-1',
      state: 'applied',
      rescanOutcome: 'verified',
    });
    expect(toFixUpdatedEvent({ fix_id: 'fix-1', state: 'reverted' })).toEqual({
      fixId: 'fix-1',
      state: 'reverted',
      rescanOutcome: null,
    });
    expect(toFixUpdatedEvent({ fix_id: 'fix-1', state: 'applied', rescan_outcome: 'bogus' })).toEqual({
      fixId: 'fix-1',
      state: 'applied',
      rescanOutcome: null,
    });
    expect(toFixUpdatedEvent({ state: 'applied' })).toBeNull();
  });

  it('formats decision history rows (who / when / option / note / approval-ret)', () => {
    const leave = toDecisionHistoryView({
      id: 'd1',
      option: 'leave',
      status_before: 'open',
      status_after: 'untouched_user_decision',
      user_note: null,
      decided_by: 'yerel kullanıcı',
      decided_at: NOW,
    })!;
    expect(leave.line).toBe('21.12.2026 14:05 • yerel kullanıcı • Öyle kalsın / Dokunma');
    expect(leave.statusAfterLabel).toBe('dokunulmadı (kullanıcı kararı)');
    expect(leave.outcome).toBeNull();

    const risk = toDecisionHistoryView({
      option: 'accept_risk',
      status_before: 'open',
      status_after: 'risk_accepted',
      user_note: 'Q1 planinda kabul',
      decided_by: 'yerel kullanıcı',
      decided_at: NOW,
    })!;
    expect(risk.line).toContain('Risk kabul edildi olarak işaretle');
    expect(risk.line).toContain('Not: Q1 planinda kabul');

    const denied = toDecisionHistoryView({
      option: 'ai_denied',
      decided_by: 'yerel kullanıcı',
      decided_at: NOW,
    })!;
    expect(denied.optionLabel).toContain('reddedildi');
    expect(denied.outcome).toBe('ret');
    const approvedExplicit = toDecisionHistoryView({
      option: 'solve',
      approval_status: 'approved',
      decided_at: NOW,
    })!;
    expect(approvedExplicit.outcome).toBe('onay');
    expect(toDecisionHistoryView({ option: '' })).toBeNull();
    expect(toDecisionHistoryView(null)).toBeNull();
  });

  it('parses the real BE FixDetail / fix_apply payload / approvals.decide result shapes', () => {
    const beFix = toFixProposalView({
      fix_id: 'fix-1',
      session_id: 'session-1',
      finding_id: 'finding-1',
      ai_call_id: 'ai-1',
      approval_id: null,
      origin: 'ai_solve',
      state: 'proposed',
      summary: 'Özet',
      files: [
        {
          path: 'src/A.cs',
          change_type: 'modify',
          added: 2,
          removed: 1,
          is_test_file: false,
          diff: ' ctx\n-old\n+new1\n+new2',
        },
      ],
      summary_added: 2,
      summary_removed: 1,
      guard_result: 'ok',
      touches_tests: false,
      test_expectation_changed: false,
      base_manifest: [{ path: 'src/A.cs', sha256: 'd'.repeat(64) }],
      snapshot_id: null,
      rescan_scan_id: null,
      rescan_outcome: null,
      created_at: NOW,
      applied_at: null,
      reverted_at: null,
      invalidated_reason: null,
    })!;
    expect(beFix.fixId).toBe('fix-1');
    expect(beFix.added).toBe(2);
    expect(beFix.removed).toBe(1);
    expect(beFix.files[0]!.path).toBe('src/A.cs');
    expect(beFix.files[0]!.lines.map((l) => l.kind)).toEqual(['context', 'del', 'add', 'add']);
    expect(beFix.files[0]!.lines[1]!.spokenKind).toBe('Çıkarıldı');
    expect(beFix.files[0]!.lines[2]!.marker).toBe('+');
    expect(beFix.filesSummary).toBe('src/A.cs (+2 −1)');

    const approval = toApprovalView({
      approval_id: 'approval-1',
      fix_id: 'fix-1',
      payload_hash: 'hash',
      payload: {
        kind: 'fix_apply',
        fix_id: 'fix-1',
        summary: 'Özet',
        files: [
          {
            path: 'src/A.cs',
            change_type: 'modify',
            added: 2,
            removed: 1,
            is_test_file: true,
            diff: '-old\n+new1\n+new2',
          },
        ],
        summary_added: 2,
        summary_removed: 1,
        guard_result: 'expectation_requires_confirm',
        touches_tests: true,
        requires_confirmations: ['test_expectation_change'],
        base_manifest: [],
        reversibility: 'Geri alınabilir',
      },
      requires_confirmations: ['test_expectation_change'],
    })!;
    expect(approval.approvalId).toBe('approval-1');
    expect(approval.risks).toEqual(['test_expectation_change']);
    expect(approval.payload?.testExpectationChange).toBe(true);
    expect(approval.payload?.files[0]!.isTestFile).toBe(true);

    const decision = toApprovalDecisionView({
      approval: {
        approval_id: 'approval-1',
        status: 'executed',
        subject_id: 'fix-1',
        result: {
          fix_id: 'fix-1',
          snapshot_id: 'snap-1',
          rescan_scan_id: 'scan-9',
          rescan_outcome: 'verified',
          finding_status: 'verified',
        },
      },
    })!;
    expect(decision).toEqual({
      approvalId: 'approval-1',
      status: 'executed',
      fixId: 'fix-1',
      snapshotId: 'snap-1',
      rescanScanId: 'scan-9',
      rescanOutcome: 'verified',
      findingStatus: 'verified',
      generatedTestId: null,
      testRunId: null,
      updateId: null,
    });
    expect(
      toApprovalDecisionView({
        approval: { approval_id: 'approval-2', status: 'rejected', subject_id: 'fix-2', result: null },
      }),
    ).toMatchObject({ approvalId: 'approval-2', status: 'rejected', snapshotId: null, rescanOutcome: null });
    expect(toApprovalDecisionView({})).toBeNull();
    expect(toApprovalDecisionView(null)).toBeNull();
  });
});
