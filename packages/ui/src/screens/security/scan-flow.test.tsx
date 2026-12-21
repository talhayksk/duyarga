import { describe, expect, it } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { createMock, renderApp, seedReady, setOffline } from '../../test/renderApp';
import { FIRST_SCAN_ID, FIRST_SESSION_ID, MOCK_PATHS } from '../../ipc/mock/fixtures';
import type { MockTransport } from '../../ipc/mock/MockTransport';

async function advance(mock: MockTransport, times: number) {
  for (let i = 0; i < times; i += 1) {
    await act(async () => {
      mock.advance();
    });
  }
}

/** Clicks [Taramayı başlat] on E-14 and waits for the BE-style running state (step 1/6 emitted at start). */
async function startScanFromSecurity(user: ReturnType<typeof renderApp>['user']) {
  await user.click(await screen.findByRole('button', { name: 'Taramayı başlat' }));
  await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' });
  const bar = screen.getByRole('progressbar', { name: 'Tarama ilerlemesi' });
  await waitFor(() => expect(bar).toHaveAttribute('aria-valuenow', '17'));
  return bar;
}

describe('E-15 passive scan running', () => {
  it('shows the six-step stepper, percent progress and top-bar Durdur; step changes are announced', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');

    const bar = await startScanFromSecurity(user);

    // Stepper: ordered list with six fixed steps and text statuses.
    const stepList = screen.getByRole('list', { name: 'Tarama adımları' });
    const steps = within(stepList).getAllByRole('listitem');
    expect(steps).toHaveLength(6);
    expect(
      steps.map(
        (s) =>
          within(s).getByText(
            /Proje tanınıyor|\.NET\/C# kod kuralları|Angular\/TypeScript kod kuralları|Gömülü sırlar|Bağımlılıklar \(NuGet, npm\)|Rapor hazırlanıyor/,
          ).textContent,
      ),
    ).toEqual([
      'Proje tanınıyor',
      '.NET/C# kod kuralları',
      'Angular/TypeScript kod kuralları',
      'Gömülü sırlar',
      'Bağımlılıklar (NuGet, npm)',
      'Rapor hazırlanıyor',
    ]);
    expect(steps[0]).toHaveAttribute('aria-current', 'step');
    expect(within(steps[0]!).getByText('sürüyor')).toBeInTheDocument();
    expect(within(steps[1]!).getByText('bekliyor')).toBeInTheDocument();
    expect(steps[1]).not.toHaveAttribute('aria-current');

    // BE emits progress frames step 1..6 of 6; the first frame arrives at scan start.
    expect(bar).toHaveAttribute('aria-valuenow', '17');
    expect(bar).toHaveAttribute('aria-valuetext', '%17 — 1/6');
    const announcement = screen.getByTestId('scan-step-announcement');
    expect(announcement).toHaveAttribute('role', 'status');
    expect(announcement).toHaveTextContent('Adım 1/6: Proje tanınıyor — sürüyor');

    // Top status bar: running indicator + single-action Durdur.
    const running = screen.getByTestId('running-indicator');
    expect(within(running).getByText('Tarama sürüyor')).toHaveAttribute('role', 'status');
    expect(running.textContent).toContain('%17');
    expect(within(running).getByRole('button', { name: 'Durdur' })).toBeInTheDocument();

    // Next frame enters step 2: percent, step statuses and the polite announcement update.
    await advance(mock, 1);
    expect(bar).toHaveAttribute('aria-valuenow', '33');
    expect(bar).toHaveAttribute('aria-valuetext', '%33 — 2/6');
    expect(screen.getByText('%33 • 2/6')).toBeInTheDocument();
    expect(running.textContent).toContain('%33');
    expect(announcement).toHaveTextContent('Adım 2/6: .NET/C# kod kuralları — sürüyor');
    expect(within(steps[0]!).getByText('tamamlandı')).toBeInTheDocument();
    expect(within(steps[1]!).getByText('sürüyor')).toBeInTheDocument();
    expect(steps[1]).toHaveAttribute('aria-current', 'step');
    expect(steps[0]).not.toHaveAttribute('aria-current');
    expect(within(steps[2]!).getByText('bekliyor')).toBeInTheDocument();
    expect(mock.getState().runningScanId).toBe(FIRST_SCAN_ID);

    // Final frame (6/6) is reached before the scan is marked completed.
    await advance(mock, 4);
    expect(bar).toHaveAttribute('aria-valuenow', '100');
    expect(bar).toHaveAttribute('aria-valuetext', '%100 — 6/6');
    expect(announcement).toHaveTextContent('Adım 6/6: Rapor hazırlanıyor — sürüyor');
    expect(within(steps[5]!).getByText('sürüyor')).toBeInTheDocument();
    expect(within(steps[4]!).getByText('tamamlandı')).toBeInTheDocument();
    expect(mock.getState().runningScanId).toBe(FIRST_SCAN_ID);
  });

  it('keeps the offline and KB version notes visible while scanning', async () => {
    setOffline(true);
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await startScanFromSecurity(user);

    expect(
      screen.getByText('Bilgi tabanı 2026.12.21 • Kural paketi .NET 2026.12.1, Angular 2026.12.1'),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Çevrimdışı: son kayıtlı bilgi tabanı (2026.12.21) kullanılıyor'),
    ).toBeInTheDocument();
  });

  it('completes into E-16 summary with counts, scope, skipped files and versions', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await startScanFromSecurity(user);
    expect(mock.getState().runningScanId).toBe(FIRST_SCAN_ID);

    await advance(mock, 6);

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Tarama özeti' }),
    ).toBeInTheDocument();

    expect(screen.getByText(/Tarama tamamlandı/)).toHaveTextContent(
      'Tarama tamamlandı • 312 dosya • 1 dk 12 sn • Bulgu 6 (Kritik 1, Yüksek 2, Orta 2, Düşük 1)',
    );

    const classes = screen.getByRole('list', { name: 'Sınıf bazında bulgular' });
    expect(within(classes).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      'Kod zafiyeti 3',
      'Gömülü sır 1',
      'Zafiyetli bağımlılık 2',
    ]);

    const severities = screen.getByRole('list', { name: 'Önem dağılımı' });
    expect(within(severities).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      'Kritik 1',
      'Yüksek 2',
      'Orta 2',
      'Düşük 1',
    ]);

    expect(
      screen.getByText('Kapsam: .NET/C# ✓, Angular/TypeScript ✓, desteklenmeyen 3 dosya'),
    ).toBeInTheDocument();
    const skipped = screen.getByRole('list', { name: 'Taranmayan dosyalar' });
    expect(within(skipped).getAllByRole('listitem')).toHaveLength(3);
    expect(skipped).toHaveTextContent('src/Siparis.Web/src/vendor.min.js — atlandı');
    expect(skipped).toHaveTextContent('src/Siparis.Web/src/assets/logo.png — atlandı');

    const versionsSection = screen
      .getByRole('heading', { level: 2, name: 'Sürümler' })
      .closest('section')!;
    expect(
      within(versionsSection).getByText(
        'Bilgi tabanı 2026.12.21 (21.12.2026) • Kural paketi .NET 2026.12.1, Angular 2026.12.1',
      ),
    ).toBeInTheDocument();
    expect(
      within(versionsSection).getByText(
        'Kaynak: OSV/GHSA (NuGet, npm) + FIRST EPSS - gömülü başlangıç',
      ),
    ).toBeInTheDocument();

    // Actions: interactive report + rescan enabled, evidence report disabled with visible reason.
    expect(screen.getByRole('button', { name: 'İnteraktif raporu aç' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Yeniden tara' })).toBeEnabled();
    const evidence = screen.getByRole('button', { name: 'Kanıt raporu' });
    expect(evidence).toBeDisabled();
    expect(evidence).toHaveAttribute('aria-describedby', 'evidence-report-reason');
    expect(
      screen.getByText('Kanıt raporu bu sürümde henüz hazır değil (yakında).'),
    ).toBeInTheDocument();

    // Not running any more; scan + session persisted BE-style.
    expect(screen.queryByTestId('running-indicator')).not.toBeInTheDocument();
    const state = mock.getState();
    expect(state.runningScanId).toBeNull();
    expect(state.scans).toHaveLength(1);
    expect(state.scans[0]!.status).toBe('completed');
    expect(state.scans[0]!.files_scanned).toBe(312);
    expect(state.scans[0]!.unsupported_files).toBe(3);
    expect(state.scans[0]!.kb_snapshot_version).toBe('2026.12.21');
    expect(state.scans[0]!.rule_pack_versions).toEqual({
      angular_ts: '2026.12.1',
      dotnet_csharp: '2026.12.1',
    });
    expect(state.sessionIds).toEqual([FIRST_SESSION_ID]);
    expect(state.findingsCounts[FIRST_SESSION_ID]).toBe(6);

    // [Yeniden tara] starts a new passive scan and returns to E-15.
    await user.click(screen.getByRole('button', { name: 'Yeniden tara' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' }),
    ).toBeInTheDocument();
    await waitFor(() => expect(mock.getState().runningScanId).not.toBeNull());
  });

  it('[İptal et] cancels the scan, saves no partial result and shows the fixed notice on E-14', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await startScanFromSecurity(user);
    await advance(mock, 1);

    await user.click(screen.getByRole('button', { name: 'İptal et' }));

    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();
    const notice = screen.getByText('Tarama iptal edildi. Kısmi sonuç kaydedilmedi.');
    expect(notice).toHaveAttribute('role', 'status');
    expect(screen.queryByTestId('running-indicator')).not.toBeInTheDocument();
    const state = mock.getState();
    expect(state.runningScanId).toBeNull();
    // BE persists the cancelled scan row (no summary, no findings) so it is not a "last completed scan".
    expect(state.scans).toHaveLength(1);
    expect(state.scans[0]!.status).toBe('cancelled');
    expect(state.scans[0]!.findings_total).toBe(0);
    expect(state.findingsCounts[FIRST_SESSION_ID] ?? 0).toBe(0);
    expect(
      screen.getByText(
        'Bu proje için henüz tarama yapılmadı. Pasif tarama kodu inceler, hiçbir ağ isteği göndermez; AI anahtarı olmadan çalışır.',
      ),
    ).toBeInTheDocument();
  });

  it('top-bar [Durdur] stops the running scan in one action via runtime.stopAll', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await startScanFromSecurity(user);
    await advance(mock, 1);

    await user.click(
      within(screen.getByTestId('running-indicator')).getByRole('button', { name: 'Durdur' }),
    );

    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();
    expect(screen.getByText('Tarama iptal edildi. Kısmi sonuç kaydedilmedi.')).toBeInTheDocument();
    const state = mock.getState();
    expect(state.runningScanId).toBeNull();
    expect(state.scans[0]!.status).toBe('cancelled');
    expect(state.findingsCounts[FIRST_SESSION_ID] ?? 0).toBe(0);
  });

  it('Ctrl+Shift+X stops the running scan without confirmation', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');
    await startScanFromSecurity(user);

    await user.keyboard('{Control>}{Shift>}x{/Shift}{/Control}');

    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();
    expect(screen.getByText('Tarama iptal edildi. Kısmi sonuç kaydedilmedi.')).toBeInTheDocument();
    expect(mock.getState().runningScanId).toBeNull();
    expect(mock.getState().scans[0]!.status).toBe('cancelled');
  });

  it('shows the failed state with mapped copy and [Yeniden tara] when scan.start rejects', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.failNext('scan.start', {
      code: 'UNSUPPORTED',
      message: 'Active workspace is not a supported project.',
    });
    const { user } = renderApp(mock, '/security');

    await user.click(await screen.findByRole('button', { name: 'Taramayı başlat' }));

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Tarama tamamlanamadı' }),
    ).toBeInTheDocument();
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent(
      'Bu işlem bu sürümde desteklenmiyor. Kısmi sonuç raporlanmadı.',
    );
    expect(alert.textContent).not.toContain('Active workspace is not a supported project.');

    await user.click(within(alert).getByRole('button', { name: 'Yeniden tara' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' }),
    ).toBeInTheDocument();
    const bar = screen.getByRole('progressbar', { name: 'Tarama ilerlemesi' });
    await waitFor(() => expect(bar).toHaveAttribute('aria-valuenow', '17'));
    expect(mock.getState().runningScanId).toBe(FIRST_SCAN_ID);
  });

  it('persists the completed scan so a relaunch shows the last scan card and report', async () => {
    const mock = createMock();
    await seedReady(mock);
    const first = renderApp(mock, '/security');
    await startScanFromSecurity(first.user);
    await advance(mock, 6);
    await screen.findByRole('heading', { level: 1, name: 'Tarama özeti' });
    first.unmount();

    const second = renderApp(mock, '/security');
    expect(
      await second.findByRole('heading', { level: 1, name: 'Güvenlik' }),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(/21\.12\.2026 14:05 • 6 bulgu • 1 dk 12 sn/),
    ).toBeInTheDocument();
    expect(screen.getByTestId('kb-status')).toHaveTextContent('Bilgi tabanı 2026.12.21');

    await second.user.click(screen.getByRole('button', { name: 'İnteraktif raporu aç' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole('button', {
        name: 'Güvenli olmayan deserialization (BinaryFormatter)',
      }),
    ).toBeInTheDocument();
  });
});

describe('zero-finding scan (K8: "Bulgu bulunamadı", never "temiz/güvenli")', () => {
  it('shows the zero summary and the empty report with scanned/skipped counts', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.cleanApi, completedScan: true });
    const { user } = renderApp(mock, '/security/summary');

    const headline = await screen.findByText(
      'Bulgu bulunamadı — 312 dosya tarandı. Desteklenmeyen 3 dosya taranmadı.',
    );
    expect(headline.textContent).not.toMatch(/temiz|güvenli/i);
    expect(screen.queryByText(/Kritik/)).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'İnteraktif raporu aç' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(
        'Bulgu bulunamadı — 312 dosya tarandı. Desteklenmeyen 3 dosya taranmadı.',
      ),
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(document.body.textContent ?? '').not.toMatch(/\btemiz\b/i);
    });
  });
});
