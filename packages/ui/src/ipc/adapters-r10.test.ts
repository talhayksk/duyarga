/**
 * Round 10 adapters (#18/#19/#20): package inventory/update/update-fix views
 * over the generated BE wire shapes, plus the new Turkish error mappings.
 */
import { describe, expect, it } from 'vitest';
import {
  errorMessage,
  packageFixErrorMessage,
  readUpdateIdFromDecision,
  toApprovalDecisionView,
  toFixProposalView,
  toPackageInventoryView,
  toPackageUpdatePayloadView,
  toPackageUpdateView,
} from './adapters';
import {
  formatEpss,
  formatKev,
  formatInventoryCounts,
  packageResultCopy,
  packageResultKind,
} from '../domain/packages';

const SHA_A = 'a'.repeat(64);
const SHA_B = 'b'.repeat(64);

function inventoryWire(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    id: 'inv-1',
    session_id: 's-1',
    workspace_id: 'ws-1',
    state: 'complete',
    dotnet_tfm: [{ project: 'src/Api/Api.csproj', tfms: ['net8.0'] }],
    dotnet_sdk: {
      global_json_pin: '8.0.404',
      installed_sdks: ['8.0.404 [C:\\Program Files\\dotnet\\sdk]'],
      installed_runtimes: ['Microsoft.NETCore.App 8.0.8'],
    },
    sdk_guidance: { status: 'ok', message: 'Proje .NET 8.0 istiyor; makinede SDK 8.0.404 kurulu.' },
    angular_version: '16.2.0',
    lockfiles: ['src/Api/Api.csproj', 'package.json'],
    summary: { total_items: 2, vuln_items: 1, outdated_items: 1 },
    created_at: '2026-12-21T11:05:00.000Z',
    items: [
      {
        id: 'item-1',
        ecosystem: 'nuget',
        name: 'Newtonsoft.Json',
        installed_version: '12.0.3',
        requested_range: '12.0.3',
        is_direct: true,
        is_dev: false,
        latest_version: '13.0.3',
        latest_source: 'registry',
        proposed_version: '13.0.3',
        update_type: 'major',
        is_outdated: true,
        advisory_count: 1,
        source_file: 'src/Api/Api.csproj',
        dependency_kind: 'package_reference',
        knowledge: 'known',
        advisories: [
          {
            id: 'adv-1',
            osv_id: 'GHSA-5crp-9r3c-p9vr',
            aliases: ['CVE-2024-21907'],
            cve_ids: ['CVE-2024-21907'],
            summary: 'DoS',
            severity: 'high',
            severity_source: 'cvss',
            cvss_score: 7.5,
            cvss_vector: 'CVSS:3.1/AV:N',
            kev: false,
            epss_score: 0.004,
            fixed_versions: ['13.0.1'],
            kb_snapshot_version: '2026.12.21',
            knowledge: 'known',
          },
        ],
      },
      {
        id: 'item-2',
        ecosystem: 'npm',
        name: 'lodash',
        installed_version: '4.17.15',
        is_direct: true,
        is_dev: false,
        latest_source: 'unknown',
        proposed_version: '4.17.21',
        update_type: 'patch',
        is_outdated: true,
        advisory_count: 1,
        knowledge: 'known',
        advisories: [
          {
            id: 'adv-2',
            osv_id: 'GHSA-p6mc-m468-83gw',
            aliases: [],
            cve_ids: [],
            severity: 'high',
            kev: null,
            fixed_versions: [],
            kb_snapshot_version: '2026.12.21',
            knowledge: 'partial',
          },
        ],
      },
    ],
    ...overrides,
  };
}

describe('round 10 error mapping (#18/#19/#20)', () => {
  it('maps the new canonical codes to fixed Turkish copy', () => {
    expect(errorMessage({ code: 'INVENTORY_NOT_FOUND' })).toBe(
      'Paket envanteri bulunamadı. Envanteri yeniden çıkarın.',
    );
    expect(errorMessage({ code: 'UPDATE_NOT_FOUND' })).toBe('Güncelleme kaydı bulunamadı.');
    expect(errorMessage({ code: 'UPDATE_INVALID_STATE' })).toContain('bu adımda bu işlemi kabul etmiyor');
    expect(errorMessage({ code: 'UPDATE_REVERT_CONFLICT' })).toBe(
      'Geri alınamaz: dosya güncellemeden sonra değiştirilmiş.',
    );
    expect(errorMessage({ code: 'UPDATE_FIX_NOT_APPLICABLE' })).toContain(
      'AI düzeltmesi uygulanamaz',
    );
    expect(errorMessage({ code: 'UPDATE_FIX_BAD_RESPONSE' })).toContain(
      'uygulanabilir bir düzeltme içermiyor',
    );
    // Unknown INVENTORY_* / UPDATE_* read failures share one honest copy.
    expect(errorMessage({ code: 'INVENTORY_SOMETHING_NEW' })).toBe(
      'Paket envanteri okunamadı. Envanteri yeniden çıkarmayı deneyin.',
    );
    expect(errorMessage({ code: 'UPDATE_SOMETHING_NEW' })).toContain('Güncelleme işlemi tamamlanamadı');
  });

  it('gives context-aware copy for the post-update AI fix flow', () => {
    expect(packageFixErrorMessage({ code: 'FIX_GUARD_BLOCKED' })).toBe(
      'Bu öneri testi siliyor/atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz — öneri uygulanamaz.',
    );
    expect(packageFixErrorMessage({ code: 'FIX_BAD_RESPONSE' })).toBe(
      'AI yanıtı uygulanabilir bir düzeltme içermiyor; dosyalarda değişiklik yok. Yeniden deneyin.',
    );
    expect(packageFixErrorMessage({ code: 'AI_KEY_MISSING' })).toContain('AI anahtarı gerektirir');
    expect(packageFixErrorMessage({ code: 'UPDATE_FIX_NOT_APPLICABLE' })).toContain(
      'Bu güncelleme için AI düzeltmesi uygulanamaz',
    );
    // English diagnostic never leaks.
    expect(
      packageFixErrorMessage({ code: 'AI_AUTH_FAILED', message: 'provider said 401' }),
    ).not.toContain('provider said');
  });
});

describe('package inventory view (E-26)', () => {
  it('extracts .NET tfm, SDK guidance and item rows with advisories (KEV/EPSS honesty)', () => {
    const view = toPackageInventoryView({ inventory: inventoryWire() })!;
    expect(view.id).toBe('inv-1');
    expect(view.dotnetTfm).toBe('net8.0');
    expect(view.sdkGuidance).toEqual({
      status: 'ok',
      message: 'Proje .NET 8.0 istiyor; makinede SDK 8.0.404 kurulu.',
      guidance: null,
    });
    expect(view.dotnetSdk?.installedSdks).toHaveLength(1);
    expect(view.angularVersion).toBe('16.2.0');
    expect(view.summary).toEqual({ totalItems: 2, vulnItems: 1, outdatedItems: 1 });
    expect(view.lockfiles).toEqual(['src/Api/Api.csproj', 'package.json']);

    const newtonsoft = view.items[0]!;
    expect(newtonsoft.name).toBe('Newtonsoft.Json');
    expect(newtonsoft.selectable).toBe(true);
    expect(newtonsoft.advisoryBadge).toBe('1 açık · Yüksek');
    expect(newtonsoft.advisoryLevel).toBe('high');
    expect(newtonsoft.exploitTags).toEqual(['KEV: hayır', 'EPSS %0,4']);
    expect(newtonsoft.exploitTags).not.toContainEqual('EPSS: bilinmiyor');
    expect(newtonsoft.sourceLabel).toBe('kayıt defteri');
    expect(newtonsoft.sourceNote).toBeNull();
    expect(newtonsoft.updateTypeLabel).toBe('major');
    expect(newtonsoft.rowSummary).toContain('Newtonsoft.Json 12.0.3 → 13.0.3 (major)');
    expect(newtonsoft.advisories[0]).toMatchObject({
      osvId: 'GHSA-5crp-9r3c-p9vr',
      severityLabel: 'Yüksek',
      titleLine: 'CVE-2024-21907 · Yüksek',
      kevLabel: 'KEV: hayır',
      epssLabel: 'EPSS %0,4',
      fixedVersions: ['13.0.1'],
      knowledgeLabel: 'tam',
    });

    const lodash = view.items[1]!;
    expect(lodash.exploitTags).toEqual(['KEV: bilinmiyor', 'EPSS: bilinmiyor']);
    expect(lodash.advisoryBadge).toBe('1 açık · Yüksek');
    expect(lodash.sourceLabel).toBe('bilinmiyor');
    expect(lodash.sourceNote).toBe('öneri bilgi tabanından (çevrimdışı)');
    expect(view.items[1]!.advisories[0]!.titleLine).toBe('GHSA-p6mc-m468-83gw · Yüksek');
    expect(formatKev(null)).toBe('KEV: bilinmiyor');
    expect(formatEpss(null)).toBe('EPSS: bilinmiyor');
    expect(formatEpss(0.45)).toBe('EPSS %45,0');
  });

  it('marks items without advisories honestly by knowledge and blocks selection when no proposal exists', () => {
    const view = toPackageInventoryView(
      inventoryWire({
        items: [
          {
            id: 'a',
            ecosystem: 'nuget',
            name: 'UnknownPkg',
            installed_version: '1.0.0',
            is_direct: false,
            is_dev: false,
            latest_source: 'unknown',
            update_type: 'unknown',
            is_outdated: false,
            advisory_count: 0,
            knowledge: 'unknown',
            advisories: [],
          },
          {
            id: 'b',
            ecosystem: 'nuget',
            name: 'CurrentPkg',
            installed_version: '2.0.0',
            is_direct: true,
            is_dev: true,
            latest_version: '2.0.0',
            latest_source: 'registry',
            proposed_version: '2.0.0',
            update_type: 'none',
            is_outdated: false,
            advisory_count: 0,
            knowledge: 'known',
            advisories: [],
          },
        ],
      }),
    )!;
    const unknown = view.items[0]!;
    expect(unknown.advisoryBadge).toBe('bilinmiyor');
    expect(unknown.exploitTags).toEqual([]);
    expect(unknown.selectable).toBe(false);
    expect(unknown.sourceNote).toContain('çevrimdışı');
    const current = view.items[1]!;
    expect(current.advisoryBadge).toBe('açık yok');
    expect(current.selectable).toBe(false);
    expect(current.isDev).toBe(true);
    expect(formatInventoryCounts(view.items)).toBe('2 paket · 0 açıklı · 0 güncellenebilir');
  });

  it('returns null for the empty latest result and reads a flat inventory shape', () => {
    expect(toPackageInventoryView({ inventory: null })).toBeNull();
    expect(toPackageInventoryView(null)).toBeNull();
    const view = toPackageInventoryView(inventoryWire())!;
    expect(view.id).toBe('inv-1');
  });
});

describe('package update views (E-27/E-28)', () => {
  const updateWire = (overrides: Record<string, unknown> = {}): Record<string, unknown> => ({
    id: 'update-1',
    inventory_id: 'inv-1',
    session_id: 's-1',
    state: 'unverified',
    has_major: true,
    items: [
      {
        package: 'Newtonsoft.Json',
        ecosystem: 'nuget',
        from_version: '12.0.3',
        to_version: '13.0.3',
        update_type: 'major',
      },
    ],
    files: [
      {
        path: 'src/Api/Api.csproj',
        change_type: 'modify',
        before_sha256: SHA_A,
        after_sha256: SHA_B,
      },
    ],
    steps: [
      { step: 'snapshot', status: 'done' },
      { step: 'edit', status: 'done' },
      { step: 'restore', status: 'done' },
      { step: 'build', status: 'failed', message: 'Derleme başarısız: 2 hata' },
      { step: 'test', status: 'skipped' },
    ],
    diff:
      '--- a/src/Api/Api.csproj\n+++ b/src/Api/Api.csproj\n@@ -1,2 +1,2 @@\n-    <PackageReference Include="Newtonsoft.Json" Version="12.0.3" />\n+    <PackageReference Include="Newtonsoft.Json" Version="13.0.3" />\n--- a/packages.lock.json\n+++ b/packages.lock.json\n@@ -1 +1 @@\n-      "resolved": "12.0.3"\n+      "resolved": "13.0.3"\n',
    build_ok: false,
    test_summary: { passed: 0, failed: 0, skipped: 0, total: 0 },
    error_message: 'CS1061 hata',
    guidance: 'System.Text.Json kullanın.',
    fix_id: 'fix-1',
    created_at: '2026-12-21T11:05:00.000Z',
    started_at: '2026-12-21T11:05:01.000Z',
    finished_at: '2026-12-21T11:05:09.000Z',
    ...overrides,
  });

  it('maps BE steps (snapshot/edit/restore/build/test), files, diff sections and test summary', () => {
    const view = toPackageUpdateView(updateWire())!;
    expect(view.state).toBe('unverified');
    expect(view.hasMajor).toBe(true);
    expect(view.steps.map((step) => `${step.step}:${step.label}:${step.statusLabel}`)).toEqual([
      'snapshot:Geri dönüş noktası:tamamlandı',
      'edit:Bağımlılık dosyaları:tamamlandı',
      'restore:Geri yükleme:tamamlandı',
      'build:Derleme:başarısız',
      'test:Mevcut testler:atlandı',
    ]);
    expect(view.steps[3]!.message).toBe('Derleme başarısız: 2 hata');
    expect(view.files[0]).toMatchObject({
      path: 'src/Api/Api.csproj',
      changeLabel: 'değişiklik',
      beforeShaShort: 'aaaaaaaa',
      afterShaShort: 'bbbbbbbb',
    });
    expect(view.items[0]).toMatchObject({
      package: 'Newtonsoft.Json',
      fromVersion: '12.0.3',
      toVersion: '13.0.3',
      updateTypeLabel: 'major',
    });
    expect(view.diffFiles).toHaveLength(2);
    expect(view.diffFiles.map((file) => file.path)).toEqual([
      'src/Api/Api.csproj',
      'packages.lock.json',
    ]);
    const lines = view.diffFiles[0]!.lines;
    expect(lines.map((line) => line.kind)).toEqual(['del', 'add']);
    expect(lines[0]!.spokenKind).toBe('Çıkarıldı');
    expect(lines[1]!.spokenKind).toBe('Eklendi');
    expect(lines[1]!.text).toContain('Version="13.0.3"');
    expect(view.buildOk).toBe(false);
    expect(view.testSummary).toEqual({ passed: 0, failed: 0, skipped: 0, total: 0 });
    expect(view.errorMessage).toBe('CS1061 hata');
    expect(view.guidance).toBe('System.Text.Json kullanın.');
    expect(view.fixId).toBe('fix-1');

    const copy = packageResultCopy(view, null);
    expect(copy.kind).toBe('unverified_build');
    expect(copy.unverified).toBe(true);
    expect(copy.headline).toBe('Güncelleme doğrulanmadı');
    expect(copy.message).not.toMatch(/Doğrulandı/);
  });

  it('derives the E-28 kinds honestly (verified, build-only, tests failed, skipped, failed, reverted, fix outcomes)', () => {
    const base = {
      state: 'verified',
      buildOk: true,
      testSummary: { passed: 38, failed: 0, skipped: 0, total: 38 },
      fixId: null,
      errorMessage: null,
    };
    expect(packageResultKind(base, null)).toBe('verified');
    expect(packageResultKind({ ...base, testSummary: { passed: 0, failed: 0, skipped: 0, total: 0 } }, null)).toBe(
      'verified_build_only',
    );
    expect(packageResultKind({ ...base, testSummary: null }, null)).toBe('verified_build_only');
    expect(packageResultKind({ ...base, state: 'running' }, null)).toBe('running');
    expect(packageResultKind({ ...base, state: 'applied' }, null)).toBe('verifying');
    expect(packageResultKind({ ...base, state: 'failed' }, null)).toBe('failed');
    expect(packageResultKind({ ...base, state: 'cancelled' }, null)).toBe('cancelled');
    expect(packageResultKind({ ...base, state: 'reverted' }, null)).toBe('reverted');
    expect(
      packageResultKind({ ...base, state: 'unverified', buildOk: false, testSummary: null }, null),
    ).toBe('unverified_build');
    expect(
      packageResultKind(
        { ...base, state: 'unverified', testSummary: { passed: 36, failed: 2, skipped: 0, total: 38 } },
        null,
      ),
    ).toBe('unverified_test');
    // K4: skipped tests are never "doğrulandı".
    const skipped = packageResultKind(
      { ...base, state: 'unverified', testSummary: { passed: 38, failed: 0, skipped: 2, total: 40 } },
      null,
    );
    expect(skipped).toBe('unverified_skipped');
    const skippedCopy = packageResultCopy(
      { ...base, state: 'unverified', testSummary: { passed: 38, failed: 0, skipped: 2, total: 40 } },
      null,
    );
    expect(skippedCopy.headline).toBe('Güncelleme doğrulanmadı — atlanan testler geçti sayılmaz');
    expect(skippedCopy.skippedNote).toBe(true);
    expect(skippedCopy.unverified).toBe(true);

    const fix = (partial: Record<string, unknown>) =>
      toFixProposalView({
        fix_id: 'update-fix-1',
        origin: 'ai_update_fix',
        state: 'applied',
        update_id: 'update-1',
        ...partial,
      });
    expect(packageResultKind({ ...base, fixId: 'update-fix-1' }, fix({ rescan_outcome: 'verified' }))).toBe(
      'fix_verified',
    );
    expect(
      packageResultKind(
        { ...base, state: 'unverified', fixId: 'update-fix-1' },
        fix({ rescan_outcome: 'still_open' }),
      ),
    ).toBe('fix_still_open');
    expect(
      packageResultKind(
        { ...base, state: 'unverified', fixId: 'update-fix-1' },
        fix({ rescan_outcome: 'unverified' }),
      ),
    ).toBe('fix_unverified');
    // Reverted fix falls back to the plain unverified variant (update kept).
    expect(
      packageResultKind(
        { ...base, state: 'unverified', buildOk: false, testSummary: null, fixId: 'update-fix-1' },
        fix({ state: 'reverted', rescan_outcome: 'verified' }),
      ),
    ).toBe('unverified_build');
  });

  it('reads the E-27 payload view (items, files, major flag, steps, statements, reversibility)', () => {
    const payload = toPackageUpdatePayloadView({
      approval_id: 'approval-1',
      payload_hash: 'h',
      payload: {
        update_id: 'update-1',
        inventory_id: 'inv-1',
        items: [
          {
            inventory_item_id: 'item-1',
            package: 'Newtonsoft.Json',
            ecosystem: 'nuget',
            from_version: '12.0.3',
            to_version: '13.0.3',
            update_type: 'major',
          },
        ],
        files: [{ path: 'src/Api/Api.csproj', change_type: 'modify' }],
        has_major: true,
        steps: ['Geri dönüş noktası', 'Bağımlılık dosyaları', 'Geri yükleme', 'Derleme', 'Mevcut testler', 'Sonuç'],
        reversibility_note: 'Geri alınabilir: güncelleme öncesi geri dönüş noktası oluşturulur.',
        statements: ['Yalnız listelenen paketler değişir.'],
      },
    })!;
    expect(payload.updateId).toBe('update-1');
    expect(payload.inventoryId).toBe('inv-1');
    expect(payload.hasMajor).toBe(true);
    expect(payload.items).toEqual([
      {
        package: 'Newtonsoft.Json',
        ecosystem: 'nuget',
        fromVersion: '12.0.3',
        toVersion: '13.0.3',
        updateType: 'major',
        updateTypeLabel: 'major',
      },
    ]);
    expect(payload.files[0]).toMatchObject({
      path: 'src/Api/Api.csproj',
      changeLabel: 'değişiklik',
      beforeShaShort: null,
    });
    expect(payload.steps).toHaveLength(6);
    expect(payload.steps[0]).toBe('Geri dönüş noktası');
    expect(payload.reversibilityNote).toContain('Geri alınabilir');
    expect(payload.statements).toEqual(['Yalnız listelenen paketler değişir.']);
    expect(toPackageUpdatePayloadView({ payload: {} })).toBeNull();
  });
});

describe('update id / update fix cross-links', () => {
  it('reads update_id from approvals.decide results (top-level, approval.result, subject_id fallback)', () => {
    expect(readUpdateIdFromDecision({ update_id: 'update-1' })).toBe('update-1');
    expect(
      readUpdateIdFromDecision({
        approval: {
          approval_id: 'approval-1',
          status: 'executed',
          kind: 'package_update',
          subject_type: 'package_update',
          subject_id: 'update-subject',
          result: null,
        },
      }),
    ).toBe('update-subject');
    expect(
      readUpdateIdFromDecision({
        approval: { approval_id: 'a', kind: 'package_update', subject_id: 'x', result: { update_id: 'update-r' } },
      }),
    ).toBe('update-r');
    const decision = toApprovalDecisionView({
      approval: {
        approval_id: 'approval-1',
        status: 'executed',
        kind: 'package_update',
        subject_id: 'update-1',
        result: { update_id: 'update-1' },
      },
      update_id: 'update-1',
    })!;
    expect(decision.updateId).toBe('update-1');
    expect(readUpdateIdFromDecision(null)).toBeNull();
  });

  it('reads update_id from an ai_update_fix FixDetail', () => {
    const fix = toFixProposalView({
      fix_id: 'update-fix-1',
      origin: 'ai_update_fix',
      state: 'proposed',
      update_id: 'update-1',
      root_cause: 'kök neden',
      guard_result: 'ok',
      files: [],
    })!;
    expect(fix.updateId).toBe('update-1');
    expect(fix.origin).toBe('ai_update_fix');
    expect(fix.rootCause).toBe('kök neden');
    expect(fix.guardBlocked).toBe(false);
  });
});
