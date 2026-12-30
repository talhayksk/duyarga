/**
 * #10 — E-12 evidence report screen + navigation:
 *  - shell nav "Kanıt raporu" active and the E-16 [Kanıt raporu] button opens
 *    E-12 preselected for that session;
 *  - empty state (no session yet) + [Taramayı başlat];
 *  - preview sections derived from the session (only present sections render,
 *    empty/omitted ones never do), trust note, masked secrets;
 *  - format select PDF / HTML / Markdown, PDF reported unsupported → disabled
 *    option + visible reason;
 *  - browser fallback target-path input, export loading/success/error,
 *    overwrite confirmation, mapped write/generation/format errors;
 *  - Tauri save dialog (`native.saveFile`) defaultPath/filters + cancel.
 */
import { describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, TEST_NOW_DISPLAY } from '../../test/renderApp';
import type { NativeBridge } from '../../ipc/native';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';
import {
  REPORT_EMPTY_COPY,
  REPORT_EXPORTING,
  REPORT_FORMAT_LABEL,
  REPORT_GENERATION_FAILED,
  REPORT_OVERWRITE_TITLE,
  REPORT_PDF_UNSUPPORTED_NOTE,
  REPORT_PREVIEW_LOADING,
  REPORT_SAVE_CANCELLED,
  REPORT_SCREEN_TITLE,
  REPORT_SELECT_LABEL,
  REPORT_TARGET_LABEL,
  REPORT_TARGET_REQUIRED,
  REPORT_TOC_LABEL,
  REPORT_TRUST_NOTE,
  reportSavedMessage,
} from '../../domain/report';
import { FIRST_SESSION_ID, MOCK_WORKSPACE_FILES } from '../../ipc/mock/fixtures';

const CRITICAL_ID = '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44';
const SECRET_ID = '0193b7c4-9a02-7d52-8e10-71c2a4b6d909';
const CRITICAL_FILE = 'src/Siparis.Api/Services/OrderImportService.cs';
const CRITICAL_SNIPPET = 'var obj = new BinaryFormatter().Deserialize(stream);';
const EDIT_AFTER = 'var siparis = await JsonSerializer.DeserializeAsync<Siparis>(stream);';
// `fix.prepareUserDiff` replaces the whole file: one token changed in the full text (+1 −1).
const FULL_EDIT_AFTER = MOCK_WORKSPACE_FILES[CRITICAL_FILE]!.replace(CRITICAL_SNIPPET, EDIT_AFTER);
const EXPECTED_STEM = 'duyarga-kanit-raporu-2026-12-21-1405-siparisyonetimi';
const DEFAULT_HTML_PATH = `C:\\Users\\kullanici\\Belgeler\\${EXPECTED_STEM}.html`;
const DEFAULT_PDF_PATH = `C:\\Users\\kullanici\\Belgeler\\${EXPECTED_STEM}.pdf`;
const SESSION_LABEL = `${TEST_NOW_DISPLAY} — SiparisYonetimi`;

async function seedLeaveDecision(mock: ReturnType<typeof createMock>): Promise<void> {
  const response = await mock.call({
    id: 'seed-leave',
    method: 'findings.decide',
    params: { finding_ids: [SECRET_ID], option: 'leave' },
  });
  if ('error' in response) throw new Error('seed leave failed');
}

/** Seeds a user-edited fix, applies it and lets the automatic rescan finish (verified). */
async function seedVerifiedUserFix(mock: ReturnType<typeof createMock>): Promise<void> {
  const prepared = await mock.call({
    id: 'seed-prepare-user-diff',
    method: 'fix.prepareUserDiff',
    params: { finding_id: CRITICAL_ID, files: [{ path: CRITICAL_FILE, content_after: FULL_EDIT_AFTER }] },
  });
  if ('error' in prepared) throw new Error('prepareUserDiff failed');
  const fixId = (prepared.result as { fix_id: string }).fix_id;
  const apply = await mock.call({
    id: 'seed-prepare-apply',
    method: 'fix.prepareApply',
    params: { fix_id: fixId },
  });
  if ('error' in apply) throw new Error('prepareApply failed');
  const approvalId = (apply.result as { approval_id: string }).approval_id;
  const decided = await mock.call({
    id: 'seed-approve',
    method: 'approvals.decide',
    params: { approval_id: approvalId, decision: 'approve' },
  });
  if ('error' in decided) throw new Error('approvals.decide failed');
  for (let i = 0; i < 6; i += 1) mock.advanceRescan();
}

async function openReports(mock: ReturnType<typeof createMock>, route = '/reports', native?: NativeBridge) {
  const rendered = renderApp(mock, route, native ? { native } : {});
  await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });
  return rendered;
}

describe('#10 navigation and empty state (E-12)', () => {
  it('activates "Kanıt raporu" in the shell navigation and shows the empty state with [Taramayı başlat]', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });

    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    const reportsLink = within(nav).getByRole('link', { name: 'Kanıt raporu' });
    await user.click(reportsLink);
    expect(reportsLink).toHaveAttribute('aria-current', 'page');
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });

    expect(screen.getByText(REPORT_EMPTY_COPY)).toBeInTheDocument();
    expect(screen.queryByLabelText(REPORT_SELECT_LABEL)).not.toBeInTheDocument();
    expect(screen.queryByText(REPORT_TRUST_NOTE)).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Taramayı başlat' }));
    await waitFor(() => expect(mock.getState().runningScanId).not.toBeNull());
  });

  it('the E-16 [Kanıt raporu] button opens E-12 preselected for the scan session', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/security/summary');
    await screen.findByRole('heading', { level: 1, name: 'Tarama özeti' });
    await user.click(await screen.findByRole('button', { name: 'Kanıt raporu' }));
    await screen.findByRole('heading', { level: 1, name: REPORT_SCREEN_TITLE });
    expect(await screen.findByLabelText(REPORT_SELECT_LABEL)).toHaveValue(FIRST_SESSION_ID);
    expect(await screen.findByText(REPORT_TRUST_NOTE)).toBeInTheDocument();
    expect(await screen.findByRole('heading', { level: 2, name: 'Bulgular ve kararlar' })).toBeInTheDocument();
  });
});

describe('#10 E-12 preview sections and session selector', () => {
  it('shows only the sections present in the session (empty ones hidden), TOC, masked secrets and the trust note', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = await openReports(mock);

    const select = await screen.findByLabelText(REPORT_SELECT_LABEL);
    expect(select).toHaveValue(FIRST_SESSION_ID);
    expect(within(select).getAllByRole('option').map((o) => o.textContent)).toEqual([SESSION_LABEL]);
    expect(select).toHaveAccessibleName(REPORT_SELECT_LABEL);

    // Preview: present sections only.
    await screen.findByRole('heading', { level: 2, name: 'Özet' });
    expect(screen.getByRole('heading', { level: 2, name: 'Bilgi tabanı ve kural sürümleri' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'Bulgular ve kararlar' })).toBeInTheDocument();
    expect(screen.getByText('2026.12.21')).toBeInTheDocument();
    expect(screen.getByText(/açık: 6/)).toBeInTheDocument();

    // Not present for this session (no fixes/rescans/later modules) → never rendered.
    for (const title of [
      'Onaylar ve değişiklikler',
      'Yeniden tarama doğrulamaları',
      'Paket güncellemeleri',
      'Aktif test',
      'Test sonuçları',
      'Git/CI eylemleri',
      'D olay özeti',
    ]) {
      expect(screen.queryByRole('heading', { level: 2, name: title }), title).not.toBeInTheDocument();
      expect(screen.queryByText(title), title).not.toBeInTheDocument();
    }

    // Table of contents: single-line entries with counters (#39) and nested group links (#34).
    const toc = screen.getByRole('navigation', { name: REPORT_TOC_LABEL });
    const tocButtons = within(toc).getAllByRole('button').map((b) => b.textContent);
    expect(tocButtons).toEqual(
      expect.arrayContaining([
        'Özet · 1 kayıt',
        'Bilgi tabanı ve kural sürümleri · 1 kayıt',
        'Bulgular ve kararlar · 2 tablo · 6 grup',
      ]),
    );
    expect(tocButtons.some((text) => text?.includes('XSS (CWE-79) · 1 bulgu'))).toBe(true);
    await user.click(within(toc).getByRole('button', { name: /^Bulgular ve kararlar/ }));
    expect(document.getElementById('report-section-findings_decisions')).toHaveFocus();

    // #39: table titles are visible headings above the table and name the table (no repeated caption).
    expect(screen.getByRole('heading', { level: 3, name: 'Bulgu aileleri özeti' })).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Bulgu aileleri özeti' })).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Bulgular ve kararlar' })).not.toBeInTheDocument();
    // #34: family groups with heading, count and summary line.
    expect(
      await screen.findByRole('heading', { level: 3, name: 'XSS (CWE-79) — 1 bulgu' }),
    ).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Bulgular — XSS (CWE-79)' })).toBeInTheDocument();
    const xssGroup = screen
      .getByRole('heading', { level: 3, name: 'XSS (CWE-79) — 1 bulgu' })
      .closest('section')!;
    expect(
      within(xssGroup).getByText(
        'En yüksek: Orta • Kritik 0 · Yüksek 0 · Orta 1 · Düşük 0 · Bilgi 0 · Bilinmiyor 0 • Durum: 1 açık',
      ),
    ).toBeInTheDocument();
    // A nested TOC group link focuses the group heading.
    const xssTocLink = within(toc)
      .getAllByRole('button')
      .find((button) => button.textContent?.startsWith('XSS (CWE-79)'));
    expect(xssTocLink).toBeDefined();
    await user.click(xssTocLink!);
    expect(document.getElementById('report-group-title-findings_decisions-cwe-79')).toHaveFocus();

    // Composition rule: section-level tables render before the groups.
    const section = document.getElementById('report-section-findings_decisions')!;
    const summaryTable = within(section).getByRole('table', { name: 'Bulgu aileleri özeti' });
    const xssHeading = within(section).getByRole('heading', { level: 3, name: 'XSS (CWE-79) — 1 bulgu' });
    expect(
      summaryTable.compareDocumentPosition(xssHeading) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    // Trust note + masked secret only (no raw secret value in the DOM).
    expect(screen.getByText(REPORT_TRUST_NOTE)).toBeInTheDocument();
    expect(document.body.textContent).toContain('AKIA••••••••7Q2M');
    expect(document.body.textContent).not.toContain('AKIAIOSFODNN7EXAMPLE');
  });

  it('announces the preview loading state politely while the session preview is in flight', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.hold('reports.preview');
    await openReports(mock);
    const loading = await screen.findByText(REPORT_PREVIEW_LOADING);
    expect(loading).toHaveAttribute('role', 'status');
  });

  it('renders decision, change/approval and rescan sections once the session has them', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    await seedLeaveDecision(mock);
    await seedVerifiedUserFix(mock);
    await openReports(mock);

    await screen.findByRole('heading', { level: 2, name: 'Bulgular ve kararlar' });
    const decisionsSection = screen
      .getByRole('heading', { level: 2, name: 'Bulgular ve kararlar' })
      .closest('section')!;
    expect(decisionsSection.textContent).toContain('Öyle kalsın / Dokunma');
    expect(decisionsSection.textContent).toContain('dokunulmadı (kullanıcı kararı)');
    expect(decisionsSection.textContent).toContain('yerel kullanıcı');
    expect(decisionsSection.textContent).toContain('Kendi önerimi uygula');

    const changesSection = screen
      .getByRole('heading', { level: 2, name: 'Onaylar ve değişiklikler' })
      .closest('section')!;
    expect(changesSection.textContent).toContain('Kullanıcı düzenlemesi');
    expect(changesSection.textContent).toContain('onaylandı ve uygulandı');
    expect(changesSection.textContent).toContain('OrderImportService.cs');
    expect(changesSection.textContent).toContain('−1'); // diff body: removed snippet line
    expect(changesSection.textContent).toContain('+1'); // diff body: added line

    const rescansSection = screen
      .getByRole('heading', { level: 2, name: 'Yeniden tarama doğrulamaları' })
      .closest('section')!;
    expect(rescansSection.textContent).toContain('doğrulandı');

    const toc = screen.getByRole('navigation', { name: REPORT_TOC_LABEL });
    for (const label of [
      'Özet',
      'Bilgi tabanı ve kural sürümleri',
      'Bulgular ve kararlar',
      'Onaylar ve değişiklikler',
      'Yeniden tarama doğrulamaları',
    ]) {
      expect(within(toc).getByRole('button', { name: new RegExp(`^${label}`) })).toBeInTheDocument();
    }
  });

  it('lists multiple sessions (newest completed preselected) and hides sections that the selected session lacks', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.seedCompletedScan({ workspacePath: MOCK_PATHS.cleanApi });
    const { user } = await openReports(mock);

    const select = await screen.findByLabelText(REPORT_SELECT_LABEL);
    await waitFor(() => expect(within(select).getAllByRole('option')).toHaveLength(2));
    // Latest completed scan = KutuphaneApi (0 findings) → no findings section.
    expect(within(select).getByRole('option', { name: `${TEST_NOW_DISPLAY} — KutuphaneApi` })).toBeInTheDocument();
    await screen.findByRole('heading', { level: 2, name: 'Özet' });
    expect(screen.queryByRole('heading', { level: 2, name: 'Bulgular ve kararlar' })).not.toBeInTheDocument();

    // Switching to the SiparisYonetimi session loads its findings section.
    await user.selectOptions(select, FIRST_SESSION_ID);
    expect(await screen.findByRole('heading', { level: 2, name: 'Bulgular ve kararlar' })).toBeInTheDocument();
  });

  it('maps a preview error to Turkish copy with [Yeniden dene]', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.failNext('reports.preview', { code: 'SESSION_NOT_FOUND', message: 'missing' });
    const { user } = await openReports(mock);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Tarama oturumu yüklenemedi.');
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByRole('heading', { level: 2, name: 'Özet' });
  });
});

describe('#10 E-12 export (browser/mock fallback path input)', () => {
  it('defaults to HTML (PDF disabled with reason per the core), updates the extension on format change, and exports with loading/success states', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = await openReports(mock);
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    const format = await screen.findByLabelText(REPORT_FORMAT_LABEL);
    expect(format).toHaveValue('html');
    expect(within(format).getAllByRole('option').map((o) => o.textContent)).toEqual([
      'PDF (.pdf) — desteklenmiyor',
      'HTML (.html)',
      'Markdown (.md)',
    ]);
    expect((within(format).getByRole('option', { name: /PDF/ }) as HTMLOptionElement).disabled).toBe(true);
    expect(screen.getByText(REPORT_PDF_UNSUPPORTED_NOTE)).toBeInTheDocument();

    const target = screen.getByLabelText(REPORT_TARGET_LABEL) as HTMLInputElement;
    expect(target.value).toBe(DEFAULT_HTML_PATH);
    expect(screen.getByText(`Önerilen dosya adı: ${EXPECTED_STEM}.html`)).toBeInTheDocument();

    await user.selectOptions(format, 'markdown');
    expect(target.value).toBe(`C:\\Users\\kullanici\\Belgeler\\${EXPECTED_STEM}.md`);
    expect(screen.getByText(`Önerilen dosya adı: ${EXPECTED_STEM}.md`)).toBeInTheDocument();
    await user.selectOptions(format, 'html');
    expect(target.value).toBe(DEFAULT_HTML_PATH);

    // Export with loading state → saved message with location.
    const release = mock.hold('reports.export');
    const exportButton = screen.getByRole('button', { name: 'Dışa aktar' });
    await user.click(exportButton);
    const loading = screen.getByText(REPORT_EXPORTING);
    expect(loading).toHaveAttribute('role', 'status');
    expect(screen.getByRole('button', { name: 'Dışa aktarılıyor…' })).toBeDisabled();
    await act(async () => {
      release();
    });

    const saved = await screen.findByTestId('report-saved');
    expect(saved).toHaveAttribute('role', 'status');
    expect(saved).toHaveTextContent(reportSavedMessage(DEFAULT_HTML_PATH));
    const exports = mock.getState().reportExports;
    expect(exports).toHaveLength(1);
    expect(exports[0]).toMatchObject({
      session_id: FIRST_SESSION_ID,
      format: 'html',
      target_path: DEFAULT_HTML_PATH,
      file_name: `${EXPECTED_STEM}.html`,
    });
    expect(exports[0]!.bytes).toBeGreaterThan(0);
    expect(exports[0]!.sha256).toMatch(/^[0-9a-f]{64}$/);
  });

  it('defaults to PDF when the core reports PDF as supported (future build) and exports .pdf', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.setReportFormatSupport('pdf', true);
    const { user } = await openReports(mock);
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    const format = screen.getByLabelText(REPORT_FORMAT_LABEL);
    expect(format).toHaveValue('pdf');
    expect(within(format).getAllByRole('option').map((o) => o.textContent)).toEqual([
      'PDF (.pdf)',
      'HTML (.html)',
      'Markdown (.md)',
    ]);
    expect(screen.queryByText(REPORT_PDF_UNSUPPORTED_NOTE)).not.toBeInTheDocument();
    expect((screen.getByLabelText(REPORT_TARGET_LABEL) as HTMLInputElement).value).toBe(DEFAULT_PDF_PATH);

    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    await screen.findByTestId('report-saved');
    expect(mock.getState().reportExports[0]).toMatchObject({
      format: 'pdf',
      target_path: DEFAULT_PDF_PATH,
    });
  });

  it('asks before overwriting an existing target and exports with overwrite:true when confirmed', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = await openReports(mock);
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    await screen.findByTestId('report-saved');
    expect(mock.getState().reportExports).toHaveLength(1);

    // Second export to the same location → overwrite dialog (no export yet).
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    const dialog = await screen.findByRole('dialog', { name: REPORT_OVERWRITE_TITLE });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog).getByText(new RegExp(DEFAULT_HTML_PATH.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))).toBeInTheDocument();
    expect(mock.getState().reportExports).toHaveLength(1);

    // [Vazgeç] closes and exports nothing.
    await user.click(within(dialog).getByRole('button', { name: 'Vazgeç' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mock.getState().reportExports).toHaveLength(1);

    // Export again → [Üzerine yaz] → overwrite:true export succeeds.
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    const dialog2 = await screen.findByRole('dialog', { name: REPORT_OVERWRITE_TITLE });
    await user.click(within(dialog2).getByRole('button', { name: 'Üzerine yaz' }));
    await waitFor(() => expect(mock.getState().reportExports).toHaveLength(2));
    await screen.findByTestId('report-saved');
    expect(mock.getState().reportExports[1]!.target_path).toBe(DEFAULT_HTML_PATH);
  });

  it('requires a non-empty target path and maps duplicate/label errors inline', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = await openReports(mock);
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    const target = screen.getByLabelText(REPORT_TARGET_LABEL);
    await user.clear(target);
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    const error = await screen.findByText(REPORT_TARGET_REQUIRED);
    expect(error).toHaveAttribute('role', 'alert');
    expect(target).toHaveAttribute('aria-invalid', 'true');
    expect(target.getAttribute('aria-describedby')).toContain('report-target-error');
    expect(mock.getState().reportExports).toHaveLength(0);
    expect(target).toHaveFocus();

    // Typing clears the error.
    await user.type(target, 'C:\\Raporlar\\kanit.pdf');
    await waitFor(() => expect(screen.queryByText(REPORT_TARGET_REQUIRED)).not.toBeInTheDocument());
    expect(target).not.toHaveAttribute('aria-invalid');
    expect(mock.getState().reportExports).toHaveLength(0);
  });

  it('maps write-permission, invalid-target, format and generation errors with the right actions', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = await openReports(mock);
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    // Write permission denied: message + [Farklı konum seç] + [Yeniden dene]; retry succeeds.
    mock.failNext('reports.export', {
      code: 'REPORT_WRITE_FAILED',
      message: 'permission denied',
      details: { reason: 'permission_denied' },
    });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    let alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Rapor kaydedilemedi: seçilen konuma yazma izni yok.');
    expect(within(alert).getByRole('button', { name: 'Farklı konum seç' })).toBeInTheDocument();
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByTestId('report-saved');
    expect(mock.getState().reportExports).toHaveLength(1);

    // Invalid target path (queued failure wins over the existing-file check).
    mock.failNext('reports.export', { code: 'REPORT_TARGET_INVALID', message: 'bad path' });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Rapor kaydedilemedi: kaydetme konumu geçersiz. Tam bir dosya yolu seçin.',
    );
    expect(within(alert).getByRole('button', { name: 'Farklı konum seç' })).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    // Format unsupported: graceful copy, no retry button.
    mock.failNext('reports.export', {
      code: 'REPORT_FORMAT_UNSUPPORTED',
      message: 'pdf unsupported',
      details: { format: 'pdf' },
    });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Bu biçim bu sürümde dışa aktarılamıyor. Farklı bir biçim seçip yeniden deneyin.',
    );
    expect(within(alert).queryByRole('button', { name: 'Yeniden dene' })).not.toBeInTheDocument();

    // Generation failure (unreadable data/session).
    mock.failNext('reports.export', { code: 'INTERNAL_ERROR', message: 'disk read failed' });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent(REPORT_GENERATION_FAILED),
    );
    expect(within(screen.getByRole('alert')).getByRole('button', { name: 'Yeniden dene' })).toBeInTheDocument();
    expect(mock.getState().reportExports).toHaveLength(1);
  });

  it('disables a format the core reports unsupported with a visible reason while another format stays exportable', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    mock.setReportFormatSupport('markdown', false, 'markdown_not_supported');
    const { user } = await openReports(mock);
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    const format = screen.getByLabelText(REPORT_FORMAT_LABEL);
    expect(format).toHaveValue('html');
    const mdOption = within(format).getByRole('option', { name: /Markdown \(\.md\) — desteklenmiyor/ }) as HTMLOptionElement;
    expect(mdOption.disabled).toBe(true);
    expect(
      screen.getByText('Markdown bu sürümde dışa aktarılamıyor; farklı bir biçim seçin.'),
    ).toBeInTheDocument();
    expect(format.getAttribute('aria-describedby')).toContain('report-format-reason-markdown');
    expect(format.getAttribute('aria-describedby')).toContain('report-format-reason-pdf');

    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    await screen.findByTestId('report-saved');
    expect(mock.getState().reportExports[0]!.format).toBe('html');
  });
});

describe('#10 E-12 export via Tauri save dialog', () => {
  function dialogNative(saveFile: NativeBridge['saveFile']): NativeBridge {
    return {
      available: true,
      openDirectory: vi.fn(async () => null),
      saveFile,
      closeWindow: vi.fn(async () => {}),
    };
  }

  it('opens the save dialog with the suggested name + filters, exports to the picked path and hides the path input', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const picked = 'D:\\Raporlar\\kanit-2026.pdf';
    const saveFile = vi.fn(async () => picked as string | null);
    const { user } = await openReports(mock, '/reports', dialogNative(saveFile));
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    expect(screen.queryByLabelText(REPORT_TARGET_LABEL)).not.toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText(REPORT_FORMAT_LABEL), 'markdown');
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));

    expect(saveFile).toHaveBeenCalledWith({
      defaultPath: `${EXPECTED_STEM}.md`,
      filters: [{ name: 'Markdown belgesi', extensions: ['md'] }],
    });
    const saved = await screen.findByTestId('report-saved');
    expect(saved).toHaveTextContent(reportSavedMessage(picked));
    expect(mock.getState().reportExports).toHaveLength(1);
    expect(mock.getState().reportExports[0]).toMatchObject({
      format: 'markdown',
      target_path: picked,
      file_name: 'kanit-2026.pdf',
    });
  });

  it('cancelling the save dialog exports nothing and announces it', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const saveFile = vi.fn(async () => null as string | null);
    const { user } = await openReports(mock, '/reports', dialogNative(saveFile));
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    expect(await screen.findAllByText(REPORT_SAVE_CANCELLED)).not.toHaveLength(0);
    expect(await screen.findByTestId('app-announcer')).toHaveTextContent(REPORT_SAVE_CANCELLED);
    expect(mock.getState().reportExports).toHaveLength(0);

    // The default dialog suggestion is the HTML name (default supported format).
    expect(saveFile).toHaveBeenLastCalledWith({
      defaultPath: `${EXPECTED_STEM}.html`,
      filters: [{ name: 'HTML belgesi', extensions: ['html'] }],
    });
  });

  it('retries with the same picked path and offers [Farklı konum seç] on write errors', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const picked = 'D:\\Raporlar\\kanit.pdf';
    const saveFile = vi.fn(async () => picked as string | null);
    const { user } = await openReports(mock, '/reports', dialogNative(saveFile));
    await screen.findByRole('heading', { level: 2, name: 'Özet' });

    mock.failNext('reports.export', {
      code: 'REPORT_WRITE_FAILED',
      message: 'read only',
      details: { reason: 'permission_denied' },
    });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Rapor kaydedilemedi: seçilen konuma yazma izni yok.');
    expect(saveFile).toHaveBeenCalledTimes(1);

    // [Yeniden dene] reuses the picked target without re-opening the dialog.
    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    await screen.findByTestId('report-saved');
    expect(saveFile).toHaveBeenCalledTimes(1);
    expect(mock.getState().reportExports[0]!.target_path).toBe(picked);

    // A later write error → [Farklı konum seç] re-opens the save dialog.
    mock.failNext('reports.export', {
      code: 'REPORT_WRITE_FAILED',
      message: 'read only',
      details: { reason: 'permission_denied' },
    });
    await user.click(screen.getByRole('button', { name: 'Dışa aktar' }));
    // The dialog opens again (2nd call) and returns the same path → write error.
    const alert2 = await screen.findByRole('alert');
    expect(saveFile).toHaveBeenCalledTimes(2);
    const picked2 = 'D:\\Raporlar\\kanit-yeni.pdf';
    saveFile.mockResolvedValueOnce(picked2);
    await user.click(within(alert2).getByRole('button', { name: 'Farklı konum seç' }));
    await waitFor(() => expect(saveFile).toHaveBeenCalledTimes(3));
    await waitFor(() =>
      expect(mock.getState().reportExports.at(-1)!.target_path).toBe(picked2),
    );
  });
});
