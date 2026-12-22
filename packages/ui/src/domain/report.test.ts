/**
 * Pure helpers of the evidence report (#10, domain/report.ts) and the round-4
 * adapter mappings (#09/#10).
 */
import { describe, expect, it } from 'vitest';
import {
  REPORT_FORMATS,
  REPORT_PDF_UNSUPPORTED_NOTE,
  buildReportFileStem,
  buildReportSessionOptions,
  defaultReportTargetPath,
  fileNameFromPath,
  pickReportSession,
  reportFileTimestamp,
  reportFormatFilter,
  reportFormatExtension,
  reportFormatLabel,
  replaceReportExtension,
  slugifyProjectName,
  suggestedReportFileName,
} from './report';
import {
  ownEditErrorMessage,
  reportExportErrorMessage,
  toDecisionHistoryView,
  toFixProposalView,
  toReportExportView,
  toReportPreviewView,
} from '../ipc/adapters';
import type { ScanSummary, Workspace } from '../ipc/contract';

const SCAN = (overrides: Partial<ScanSummary>): ScanSummary => ({
  scan_id: 'scan-1',
  session_id: 'session-1',
  workspace_id: 'ws-1',
  kind: 'passive',
  trigger: 'user',
  status: 'completed',
  started_at: '2026-12-21T11:05:00.000Z',
  finished_at: '2026-12-21T11:06:12.000Z',
  duration_ms: 72_000,
  files_total: 315,
  files_scanned: 312,
  files_skipped: [],
  kb_snapshot_version: '2026.12.21',
  rule_pack_versions: { dotnet_csharp: '2026.12.2', angular_ts: '2026.12.2' },
  findings_total: 6,
  by_class: {},
  by_severity: {},
  unsupported_files: 3,
  skipped_rules: [],
  secret_scan_skipped_files: 0,
  error_code: null,
  error_message: null,
  ...overrides,
});

const WORKSPACE: Workspace = {
  id: 'ws-1',
  name: 'SiparisYonetimi',
  path: 'C:/Projeler/SiparisYonetimi',
  kind: 'dotnet_angular',
  dotnet_tfm: 'net10.0',
  dotnet_sdk_pin: null,
  angular_version: '16.2.0',
  is_git_repo: true,
  git_remote_url: null,
  git_remote_provider: null,
  git_default_branch: 'main',
  last_opened_at: '2026-12-21T11:05:00.000Z',
  created_at: '2026-12-21T11:05:00.000Z',
  updated_at: '2026-12-21T11:05:00.000Z',
};

describe('evidence report helpers (#10)', () => {
  it('builds the suggested file stem duyarga-kanit-raporu-YYYY-MM-DD-HHMM-<proje>', () => {
    // 2026-12-21T11:05Z = 14:05 in Europe/Istanbul (UTC+3).
    expect(reportFileTimestamp(new Date('2026-12-21T11:05:00.000Z'))).toBe('2026-12-21-1405');
    expect(reportFileTimestamp(new Date('2026-12-31T22:30:00.000Z'))).toBe('2027-01-01-0130');
    expect(buildReportFileStem(new Date('2026-12-21T11:05:00.000Z'), 'SiparisYonetimi')).toBe(
      'duyarga-kanit-raporu-2026-12-21-1405-siparisyonetimi',
    );
    expect(slugifyProjectName('Ödeme Şifreleme Çözümü İçin')).toBe('odemesifrelemecozumuicin');
    expect(buildReportFileStem(new Date('2026-12-21T11:05:00.000Z'), '___')).toBe(
      'duyarga-kanit-raporu-2026-12-21-1405-proje',
    );
  });

  it('maps formats to extensions, labels, filters and suggested file names', () => {
    expect(REPORT_FORMATS.map((f) => f.id)).toEqual(['pdf', 'html', 'markdown']);
    expect(reportFormatLabel('markdown')).toBe('Markdown');
    expect(reportFormatExtension('pdf')).toBe('pdf');
    expect(reportFormatExtension('html')).toBe('html');
    expect(reportFormatExtension('markdown')).toBe('md');
    expect(reportFormatFilter('pdf')).toEqual({ name: 'PDF belgesi', extensions: ['pdf'] });
    expect(reportFormatFilter('markdown')).toEqual({ name: 'Markdown belgesi', extensions: ['md'] });
    expect(suggestedReportFileName('duyarga-kanit-raporu-2026-12-21-1405-x', 'markdown')).toBe(
      'duyarga-kanit-raporu-2026-12-21-1405-x.md',
    );
    expect(defaultReportTargetPath('rapor.pdf')).toBe('C:\\Users\\kullanici\\Belgeler\\rapor.pdf');
    expect(REPORT_PDF_UNSUPPORTED_NOTE).toContain('PDF bu sürümde dışa aktarılamıyor');
  });

  it('switches the trailing report extension when the format changes and extracts file names', () => {
    const base = 'C:\\Users\\kullanici\\Belgeler\\duyarga-kanit-raporu-2026-12-21-1405-x';
    expect(replaceReportExtension(`${base}.pdf`, 'markdown')).toBe(`${base}.md`);
    expect(replaceReportExtension(`${base}.md`, 'html')).toBe(`${base}.html`);
    expect(replaceReportExtension(base, 'pdf')).toBe(`${base}.pdf`);
    expect(replaceReportExtension('   ', 'pdf')).toBe('');
    expect(fileNameFromPath('C:\\Users\\kullanici\\Belgeler\\rapor.pdf')).toBe('rapor.pdf');
    expect(fileNameFromPath('/home/user/rapor.md')).toBe('rapor.md');
    expect(fileNameFromPath('rapor.html')).toBe('rapor.html');
  });

  it('derives the session selector options from scans (one per session, newest first, workspace label)', () => {
    const scans = [
      SCAN({ scan_id: 's3', session_id: 'session-2', workspace_id: 'ws-2', started_at: '2026-12-22T08:00:00.000Z' }),
      SCAN({
        scan_id: 's2',
        session_id: 'session-1',
        status: 'cancelled',
        started_at: '2026-12-21T12:00:00.000Z',
      }),
      SCAN({ scan_id: 's1', session_id: 'session-1', started_at: '2026-12-21T11:05:00.000Z' }),
    ];
    const options = buildReportSessionOptions(scans, WORKSPACE);
    expect(options.map((o) => o.sessionId)).toEqual(['session-2', 'session-1']);
    expect(options[0]).toMatchObject({ label: '22.12.2026 11:00 — Çalışma alanı', hasCompleted: true });
    expect(options[1]).toMatchObject({ label: '21.12.2026 14:05 — SiparisYonetimi', hasCompleted: true });

    // Preselection: navigation request wins, else latest completed, else newest.
    expect(pickReportSession('session-1', scans, options)).toBe('session-1');
    expect(pickReportSession('missing', scans, options)).toBe('session-2');
    expect(pickReportSession(null, scans, options)).toBe('session-2');
    expect(
      pickReportSession(
        null,
        [SCAN({ session_id: 'session-2', status: 'cancelled' }), SCAN({ session_id: 'session-1' })],
        [
          { sessionId: 'session-2', label: 'b', hasCompleted: false, latestStartedAt: '2' },
          { sessionId: 'session-1', label: 'a', hasCompleted: true, latestStartedAt: '1' },
        ],
      ),
    ).toBe('session-1');
    expect(pickReportSession(null, [], [])).toBeNull();
  });
});

describe('round 4 adapter mappings (#09/#10)', () => {
  it('reads own proposal fields from FixDetail and decision history', () => {
    const fix = toFixProposalView({
      fix_id: 'fix-1',
      session_id: 'session-1',
      finding_id: 'finding-1',
      origin: 'ai_own_proposal',
      own_proposal_text: 'System.Text.Json kullan',
      state: 'proposed',
      summary: 'Kendi öneriniz',
      files: [{ path: 'a.cs', diff: '-var a;\n+var b;', added: 1, removed: 1 }],
      summary_added: 1,
      summary_removed: 1,
      guard_result: 'ok',
      touches_tests: false,
      test_expectation_changed: false,
      base_manifest: [],
      created_at: '2026-12-21T11:05:00.000Z',
    });
    expect(fix?.origin).toBe('ai_own_proposal');
    expect(fix?.ownProposalText).toBe('System.Text.Json kullan');
    expect(fix?.files[0]?.lines.map((l) => `${l.marker}${l.text}`)).toEqual(['−var a;', '+var b;']);

    const history = toDecisionHistoryView({
      id: 'd1',
      option: 'apply_own',
      status_before: 'open',
      status_after: 'verified',
      own_proposal_text: 'System.Text.Json kullan',
      outcome: 'verified',
      is_bulk: false,
      decided_by: 'yerel kullanıcı',
      decided_at: '2026-12-21T11:05:00.000Z',
    });
    expect(history?.optionLabel).toBe('Kendi önerimi uygula');
    expect(history?.instruction).toBe('System.Text.Json kullan');
    expect(history?.line).toContain('21.12.2026 14:05');
    expect(history?.line).toContain('yerel kullanıcı');
    expect(history?.line).toContain('Kendi önerimi uygula');
    expect(history?.line).toContain('Talimat: System.Text.Json kullan');
  });

  it('maps reports.preview into sections, hides absent/empty sections and keeps format support', () => {
    const view = toReportPreviewView({
      formats: [
        { format: 'pdf', supported: false, reason_code: 'pdf_platform_print_unavailable' },
        { format: 'html', supported: true },
        { format: 'markdown', supported: true },
      ],
      content: {
        session_id: 'session-1',
        session_title: 'SiparisYonetimi — 21.12.2026 14:05',
        workspace_name: 'SiparisYonetimi',
        generated_at: '2026-12-21T11:05:00.000Z',
        suggested_file_name: 'duyarga-kanit-raporu-2026-12-21-1405-siparisyonetimi',
        sections: [
          {
            key: 'summary',
            title: 'Özet',
            items: [{ title: 'Oturum özeti', fields: [{ label: 'Bulgu sayısı', value: '6' }] }],
            tables: [],
          },
          { key: 'kb_versions', title: 'Bilgi tabanı', items: [], tables: [] },
          { key: 'git_ci', title: 'Git/CI', hidden: true, items: [{ title: 'x', fields: [] }], tables: [] },
          {
            key: 'approvals_changes',
            title: 'Onaylar ve değişiklikler',
            present: false,
            items: [{ title: 'y', fields: [] }],
            tables: [],
          },
          {
            key: 'rescans',
            title: 'Yeniden tarama',
            items: [],
            tables: [{ columns: ['A', 'B'], rows: [['1', '2']] }],
          },
        ],
        summary: {
          findings_total: 6,
          findings_by_status: { open: 5, untouched_user_decision: 1 },
          decisions_total: 1,
          applied_changes: 0,
          rescans_verified: 0,
          rescans_still_open: 0,
          rescans_unverified: 0,
          included_sections: ['summary', 'kb_versions', 'approvals_changes', 'rescans'],
          omitted_sections: ['git_ci'],
        },
      },
    });
    expect(view).not.toBeNull();
    expect(view?.sessionTitle).toBe('SiparisYonetimi — 21.12.2026 14:05');
    expect(view?.suggestedFileName).toBe('duyarga-kanit-raporu-2026-12-21-1405-siparisyonetimi');
    expect(view?.sections.map((s) => s.key)).toEqual(['summary', 'rescans']);
    expect(view?.sections[0]?.items[0]?.fields[0]).toEqual({ label: 'Bulgu sayısı', value: '6' });
    expect(view?.sections[1]?.tables[0]).toEqual({ columns: ['A', 'B'], rows: [['1', '2']] });
    expect(view?.summary.findingsByStatus.open).toBe(5);
    expect(view?.formats).toEqual([
      { format: 'pdf', label: 'PDF', extension: 'pdf', supported: false, reasonCode: 'pdf_platform_print_unavailable' },
      { format: 'html', label: 'HTML', extension: 'html', supported: true, reasonCode: null },
      { format: 'markdown', label: 'Markdown', extension: 'md', supported: true, reasonCode: null },
    ]);
    // Missing formats list → all three supported by default.
    const permissive = toReportPreviewView({
      content: { session_id: 's', session_title: 't', workspace_name: 'w', generated_at: 'x', suggested_file_name: 'f', sections: [], summary: {} },
    });
    expect(permissive?.formats.every((f) => f.supported)).toBe(true);
    expect(permissive?.sections).toEqual([]);
    expect(toReportPreviewView(null)).toBeNull();
  });

  it('maps reports.export and report/own-edit errors to Turkish copy', () => {
    const result = toReportExportView({
      report_id: 'report-1',
      session_id: 'session-1',
      format: 'markdown',
      file_name: 'rapor.md',
      target_path: 'C:\\Raporlar\\rapor.md',
      bytes: 2048,
      sha256: 'a'.repeat(64),
      created_at: '2026-12-21T11:05:00.000Z',
    });
    expect(result).toMatchObject({
      reportId: 'report-1',
      format: 'markdown',
      fileName: 'rapor.md',
      targetPath: 'C:\\Raporlar\\rapor.md',
      bytes: 2048,
    });
    expect(toReportExportView({ report_id: 'x' })).toBeNull();

    expect(reportExportErrorMessage({ code: 'INTERNAL_ERROR' })).toBe(
      'Rapor oluşturulamadı (veri dosyası okunamadı).',
    );
    expect(reportExportErrorMessage({ code: 'DB_ERROR' })).toBe(
      'Rapor oluşturulamadı (veri dosyası okunamadı).',
    );
    expect(reportExportErrorMessage({ code: 'REPORT_WRITE_FAILED', details: { reason: 'permission_denied' } })).toBe(
      'Rapor kaydedilemedi: seçilen konuma yazma izni yok.',
    );
    expect(reportExportErrorMessage({ code: 'REPORT_FORMAT_UNSUPPORTED' })).toBe(
      'Bu biçim bu sürümde dışa aktarılamıyor. Farklı bir biçim seçip yeniden deneyin.',
    );

    expect(
      ownEditErrorMessage({ code: 'INVALID_PARAMS', details: { field: 'files', reason: 'path_not_allowed' } }),
    ).toBe('Dosya yolu veya içerik geçersiz. Yalnız çalışma alanındaki dosyanın tam metni düzenlenebilir.');
    expect(ownEditErrorMessage({ code: 'FIX_GUARD_BLOCKED', details: { reason: 'blocked_only_directive' } })).toContain('.only');
    expect(ownEditErrorMessage({ code: 'FIX_GUARD_BLOCKED' })).toContain('Bu öneri testi siliyor veya atlıyor.');
    expect(ownEditErrorMessage({ code: 'FIX_NOT_APPLICABLE' })).toContain('AI düzeltmesi uygulanamaz');
  });
});
