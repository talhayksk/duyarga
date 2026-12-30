import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import {
  createMock,
  renderApp,
  seedReady,
  setOffline,
  TEST_NOW_DISPLAY,
} from '../../test/renderApp';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';

const KB_SOURCE_LINE =
  'Bilgi tabanı 2026.12.21 • 21.12.2026 • Kaynak: OSV/GHSA (NuGet, npm) + FIRST EPSS - gömülü başlangıç';

describe('E-04 shell', () => {
  it('renders landmarks, navigation (all seven modules live, no "yakında"), workspace, version and status bar', async () => {
    setOffline(true);
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');

    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();

    // Landmarks
    expect(screen.getByRole('banner')).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Ana gezinme' })).toBeInTheDocument();
    expect(screen.getByRole('main')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'İçeriğe geç' })).toBeInTheDocument();

    // Navigation: all seven routes are live (Panel, Güvenlik, Testler, Git/CI,
    // İzleme, Kanıt raporu, Ayarlar) — "İzleme" is a real link since S5b.
    const nav = screen.getByRole('navigation', { name: 'Ana gezinme' });
    const panelLink = within(nav).getByRole('link', { name: 'Panel' });
    expect(panelLink).toHaveAttribute('aria-current', 'page');
    expect(within(nav).getByRole('link', { name: 'Güvenlik' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Testler' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Git/CI' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Kanıt raporu' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'Ayarlar' })).toBeInTheDocument();

    const monitoring = within(nav).getByRole('link', { name: 'İzleme' });
    expect(monitoring).toHaveAttribute('href', '#/monitoring');
    expect(within(nav).queryByText('yakında')).not.toBeInTheDocument();
    expect(nav.querySelector('[aria-disabled="true"]')).toBeNull();

    // Sidebar footer: workspace + version/channel (BE app_version + settings update_channel=stable)
    expect(screen.getByText('SiparisYonetimi')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Değiştir' })).toBeInTheDocument();
    expect(screen.getByText('0.1.0 • kararlı')).toBeInTheDocument();

    // Status bar
    expect(screen.getByText(/AI: Bağlı değil/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'AI anahtarı bağla' })).toBeInTheDocument();
    expect(screen.getByTestId('kb-status')).toHaveTextContent('Bilgi tabanı 2026.12.21');
    expect(
      screen.getByText('Çevrimdışı — tarama ve testler son kayıtlı bilgiyle çalışır'),
    ).toBeInTheDocument();

    // #07: the AI key link opens Settings → AI (E-07).
    await user.click(screen.getByRole('button', { name: 'AI anahtarı bağla' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'AI anahtarı' })).toBeInTheDocument();
  });

  it('hides the offline note when navigator reports online', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/');
    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    expect(
      screen.queryByText('Çevrimdışı — tarama ve testler son kayıtlı bilgiyle çalışır'),
    ).not.toBeInTheDocument();
  });

  it('navigates between enabled shell routes via the sidebar', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');

    await screen.findByRole('heading', { level: 1, name: 'Panel' });
    await user.click(screen.getByRole('link', { name: 'Güvenlik' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Güvenlik' })).toHaveAttribute('aria-current', 'page');

    await user.click(screen.getByRole('link', { name: 'Ayarlar' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'Gizlilik' })).toBeInTheDocument();
  });
});

describe('E-05 dashboard', () => {
  it('empty state: invites the first scan, shows "Henüz çalıştırılmadı" cards and the KB version', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/');

    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
    expect(
      screen.getByText(
        'Hoş geldiniz. İlk güvenlik taramanızı başlatın — AI anahtarı gerekmez, internet gerekmez.',
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Taramayı başlat' })).toBeInTheDocument();

    const modules = screen.getByRole('list', { name: 'Modül durumu' });
    // B (Testler) reads `tests.history`, so it settles after the empty-state paint.
    await waitFor(() =>
      expect(within(modules).getAllByText('Henüz çalıştırılmadı')).toHaveLength(3),
    );
    const items = within(modules).getAllByRole('listitem');
    expect(within(items[0]!).getByText('Güvenlik')).toBeInTheDocument();
    expect(within(items[3]!).getByText('İzleme')).toBeInTheDocument();
    expect(within(items[3]!).getByText('Kapalı')).toBeInTheDocument();
    expect(within(items[3]!).getByText("Ayarlar'dan etkinleştirilir")).toBeInTheDocument();
    expect(within(items[3]!).getByRole('link')).toHaveAttribute('href', '#/monitoring');
    expect(within(items[4]!).getByText('Bilgi tabanı')).toBeInTheDocument();
    expect(within(items[4]!).getByText('2026.12.21 • 21.12.2026')).toBeInTheDocument();
  });

  it('populated state: summarises the last completed scan and the security finding counts', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/');

    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
    expect(screen.getByText(/21\.12\.2026 14:05 • 6 bulgu • 1 dk 12 sn/)).toBeInTheDocument();

    const modules = screen.getByRole('list', { name: 'Modül durumu' });
    expect(await within(modules).findByText('6 bulgu: 6 açık')).toBeInTheDocument();
    await waitFor(() =>
      expect(within(modules).getAllByText('Henüz çalıştırılmadı')).toHaveLength(2),
    );

    await user.click(screen.getByRole('button', { name: 'İnteraktif raporu aç' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
    ).toBeInTheDocument();
  });

  it('"Taramayı başlat" from the dashboard starts the scan and opens E-15', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/');

    await user.click(await screen.findByRole('button', { name: 'Taramayı başlat' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Tarama sürüyor' }),
    ).toBeInTheDocument();
    expect(mock.getState().runningScanId).not.toBeNull();
  });
});

describe('E-06 Ayarlar → Gizlilik', () => {
  it('shows the consent record (who / when), telemetry off by default and the re-readable notice', async () => {
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/settings/privacy');

    expect(await screen.findByRole('heading', { level: 2, name: 'Gizlilik' })).toBeInTheDocument();
    expect(
      await screen.findByText(`Kabul eden: yerel kullanıcı • ${TEST_NOW_DISPLAY}`),
    ).toBeInTheDocument();
    expect(screen.getByText('Bilgilendirme metni: privacy.v1 (sürüm 1.0)')).toBeInTheDocument();
    expect(screen.getByText('Kullanım verisi/telemetri: Kapalı (varsayılan)')).toBeInTheDocument();

    // The full E-01 notice is readable again from Settings → Privacy.
    expect(
      screen.getByRole('heading', { level: 2, name: 'Verileriniz cihazınızda kalır' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        "Tarama verileri, bulgular, kararlar ve raporlar bu cihazda saklanır. Duyarga'nın size ait bir sunucusu yoktur; verilerinizi bize göndermez.",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText("Bu bilgilendirmeyi sonradan Ayarlar → Gizlilik'ten okuyabilirsiniz."),
    ).toBeInTheDocument();
  });

  it('shows "Onay kaydı okunamadı." with retry when consents.list fails (English diagnostic hidden)', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.failNext('consents.list', { code: 'DB_ERROR', message: 'database is locked' });
    const { user } = renderApp(mock, '/settings/privacy');

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Onay kaydı okunamadı.');
    expect(alert.textContent).not.toContain('database is locked');

    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(
      await screen.findByText(`Kabul eden: yerel kullanıcı • ${TEST_NOW_DISPLAY}`),
    ).toBeInTheDocument();
  });
});

describe('E-14 Güvenlik — pasif tarama sekmesi', () => {
  it('empty state: fixed copy, KB card, offline note and enabled tabs (packages tab is live)', async () => {
    setOffline(true);
    const mock = createMock();
    await seedReady(mock);
    renderApp(mock, '/security');

    expect(await screen.findByRole('heading', { level: 1, name: 'Güvenlik' })).toBeInTheDocument();

    const tabs = screen.getAllByRole('tab');
    expect(tabs.map((t) => t.textContent)).toEqual([
      'Pasif tarama',
      'Yetkili aktif test',
      'Sürüm ve paketler',
    ]);
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true');
    expect(tabs[1]).not.toHaveAttribute('aria-disabled', 'true');
    expect(tabs[2]).not.toHaveAttribute('aria-disabled', 'true');

    expect(
      await screen.findByText(
        'Bu proje için henüz tarama yapılmadı. Pasif tarama kodu inceler, hiçbir ağ isteği göndermez; AI anahtarı olmadan çalışır.',
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Taramayı başlat' })).toBeInTheDocument();

    expect(screen.getByText(KB_SOURCE_LINE)).toBeInTheDocument();
    expect(screen.getByText('Kural paketi .NET 2026.12.2, Angular 2026.12.2')).toBeInTheDocument();
    expect(
      screen.getByText('Çevrimdışı: son kayıtlı bilgi tabanı (2026.12.21) kullanılacak.'),
    ).toBeInTheDocument();
  });

  it('last-scan card with [İnteraktif raporu aç] and [Yeniden tara]', async () => {
    const mock = createMock();
    await seedReady(mock, { completedScan: true });
    const { user } = renderApp(mock, '/security');

    expect(
      await screen.findByText(/21\.12\.2026 14:05 • 6 bulgu • 1 dk 12 sn/),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Yeniden tara' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'İnteraktif raporu aç' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'İnteraktif bulgu raporu' }),
    ).toBeInTheDocument();
  });

  it('unsupported project: explains why scanning cannot start and offers another folder', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.pythonOnly });
    const { user } = renderApp(mock, '/security');

    expect(
      await screen.findByText(
        'Bu projede desteklenen dil bulunamadı. Desteklenen diller: .NET/C#, Angular/TypeScript. Tarama başlatılamaz.',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Taramayı başlat' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Başka klasör seç' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
  });
});
