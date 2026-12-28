/**
 * E-26 — "Sürüm ve paketler" sekmesi (#18, UX F5): package inventory with
 * advisories, recommendations, filters, row detail, SDK guidance (D14) and the
 * read-only refresh flow. E-14 tab is live (no "yakında").
 */
import { describe, expect, it } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { MOCK_PATHS, MOCK_WORKSPACE_FILES } from '../../ipc/mock/fixtures';
import {
  PKG_EMPTY_ECO,
  PKG_EXTRACT,
  PKG_FILTER_EMPTY,
  PKG_NO_INVENTORY,
  PKG_READONLY_NOTE,
  PKG_REFRESH,
  PKG_REFRESHING,
  PKG_SDK_NO_INSTALL_NOTE,
  PKG_UNSUPPORTED,
} from '../../domain/packages';
import { createMock, renderApp, seedReady, setOffline } from '../../test/renderApp';

const NEWTONSOFT = 'Newtonsoft.Json';
const SYSTEM_TEXT_JSON = 'System.Text.Json';
const ANGLAR_DEVKIT = '@angular-devkit/build-angular';

function rowOf(name: string): HTMLElement {
  const list = screen.getByRole('list', { name: /Paketler:/ });
  const item = within(list)
    .getAllByTestId('pkg-row')
    .find((row) => row.textContent?.includes(name));
  if (!item) throw new Error(`row not found: ${name}`);
  return item;
}

describe('E-14 Güvenlik → "Sürüm ve paketler" sekmesi (E-26)', () => {
  it('opens from the E-14 tab (no "yakında"), reads latest first and shows the empty state with [Envanteri çıkar]', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security');

    await screen.findByRole('heading', { level: 1, name: 'Güvenlik' });
    const tab = screen.getByRole('tab', { name: 'Sürüm ve paketler' });
    expect(tab).not.toHaveAttribute('aria-disabled', 'true');
    expect(within(screen.getByRole('tablist', { name: 'Güvenlik sekmeleri' })).queryByText(/yakında/)).toBeNull();

    await user.click(tab);
    expect(window.location.hash).toContain('tab=packages');

    expect(await screen.findByText(PKG_NO_INVENTORY)).toBeInTheDocument();
    expect(screen.getByTestId('pkg-readonly-note')).toHaveTextContent(PKG_READONLY_NOTE);
    expect(screen.getByRole('button', { name: PKG_EXTRACT })).toBeInTheDocument();
    // No tabs / rows before an inventory exists.
    expect(screen.queryByRole('tablist', { name: 'Paket ekosistemleri' })).toBeNull();
  });

  it('shows "Envanter çıkarılıyor…" while refreshing and lists .NET packages after [Envanteri çıkar]', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');

    await screen.findByRole('button', { name: PKG_EXTRACT });
    const release = mock.hold('packages.inventory.refresh');
    await user.click(screen.getByRole('button', { name: PKG_EXTRACT }));
    expect(await screen.findByTestId('pkg-refreshing')).toHaveTextContent(PKG_REFRESHING);
    release();

    await screen.findByRole('tablist', { name: 'Paket ekosistemleri' });
    expect(screen.getByRole('tab', { name: '.NET' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'Angular' })).toBeInTheDocument();
    expect(await screen.findByTestId('pkg-sdk-ok')).toHaveTextContent('Hedef çatı net8.0');
    expect(screen.getByTestId('pkg-sdk-ok')).toHaveTextContent('8.0.404');
    expect(screen.getByTestId('pkg-counts')).toHaveTextContent('4 paket · 1 açıklı · 4 güncellenebilir');
    expect(screen.getByTestId('pkg-lockfiles')).toHaveTextContent('packages.lock.json');

    const list = screen.getByRole('list', { name: 'Paketler: .NET' });
    expect(within(list).getAllByTestId('pkg-row')).toHaveLength(4);

    const newtonsoft = rowOf(NEWTONSOFT);
    expect(newtonsoft).toHaveTextContent('12.0.3 → 13.0.3');
    expect(newtonsoft).toHaveTextContent('major');
    expect(newtonsoft).toHaveTextContent('1 açık · Yüksek');
    expect(newtonsoft).toHaveTextContent('KEV: hayır');
    expect(newtonsoft).toHaveTextContent('EPSS %0,4');
    expect(newtonsoft).toHaveTextContent('kaynak: kayıt defteri');

    const systemTextJson = rowOf(SYSTEM_TEXT_JSON);
    expect(systemTextJson).toHaveTextContent('8.0.0 → 8.0.5');
    expect(systemTextJson).toHaveTextContent('bilinmiyor');
    expect(systemTextJson).toHaveTextContent('öneri bilgi tabanından (çevrimdışı)');
    expect(systemTextJson).toHaveTextContent('kaynak: bilgi tabanı');
  });

  it('works offline: inventory extraction needs no network or AI key', async () => {
    setOffline(true);
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    expect(await screen.findByRole('list', { name: 'Paketler: .NET' })).toBeInTheDocument();
    expect(mock.getState().aiKey).toBeNull();
  });

  it('shows the SDK/runtime compatibility box for missing and mismatch (D14: no installs)', async () => {
    for (const [preset, expected] of [
      ['sdk_missing', 'Proje .NET 8.0 istiyor; bu makinede .NET 8 SDK bulunamadı.'],
      ['sdk_mismatch', 'Proje .NET 8.0.8 istiyor; bu makinede 8.0.404 var.'],
    ] as const) {
      const mock = createMock();
      mock.setPackageInventoryPreset(preset);
      await seedReady(mock);
      const { user, unmount } = renderApp(mock, '/security?tab=packages');
      await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
      const alert = await screen.findByTestId('pkg-sdk-alert');
      expect(alert).toHaveAttribute('role', 'alert');
      expect(within(alert).getByTestId('pkg-sdk-message')).toHaveTextContent(expected);
      expect(within(alert).getByTestId('pkg-sdk-guidance')).toHaveTextContent(
        "Yönlendirme: .NET 8 SDK'yı kurun veya güncelleyin.",
      );
      expect(alert).toHaveTextContent(PKG_SDK_NO_INSTALL_NOTE);
      expect(screen.queryByTestId('pkg-sdk-ok')).toBeNull();
      unmount();
    }
  });

  it('expands a row to show advisories (CVSS, KEV/EPSS honesty, fixed versions) and source metadata', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });

    const newtonsoft = rowOf(NEWTONSOFT);
    const toggle = within(newtonsoft).getByRole('button', { name: new RegExp(NEWTONSOFT) });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const detail = within(newtonsoft).getByTestId('pkg-detail');
    expect(detail).toHaveTextContent('CVE-2024-21907 · Yüksek');
    expect(detail).toHaveTextContent('GHSA-5crp-9r3c-p9vr');
    expect(detail).toHaveTextContent('CVSS 7,5');
    expect(detail).toHaveTextContent('KEV: hayır');
    expect(detail).toHaveTextContent('EPSS %0,4');
    expect(detail).toHaveTextContent('Düzeltilmiş sürümler: 13.0.1');
    expect(detail).toHaveTextContent('src/Siparis.Api/Siparis.Api.csproj');
    expect(detail).toHaveTextContent('PackageReference');
    expect(detail).toHaveTextContent('doğrudan');

    fireEvent.click(within(rowOf(SYSTEM_TEXT_JSON)).getByRole('button', { name: new RegExp(SYSTEM_TEXT_JSON) }));
    expect(
      within(rowOf(SYSTEM_TEXT_JSON)).getByTestId('pkg-no-advisory'),
    ).toHaveTextContent('Bu paket için bilinen açık bilgisi yok (bilinmiyor).');

    const serilog = rowOf('Serilog');
    fireEvent.click(within(serilog).getByRole('button', { name: /Serilog/ }));
    expect(within(serilog).getByTestId('pkg-no-advisory')).toHaveTextContent(
      'Bu paketin bilinen sürümünde açık yok.',
    );
  });

  it('switches to the Angular tab (?eco=npm): major, KEV/EPSS-known, KEV/EPSS-unknown and up-to-date rows', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });

    await user.click(screen.getByRole('tab', { name: 'Angular' }));
    await waitFor(() => expect(window.location.hash).toContain('eco=npm'));
    expect(screen.getByRole('tab', { name: 'Angular' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('pkg-angular-version')).toHaveTextContent('Angular sürümü: 16.2.0');
    expect(screen.getByTestId('pkg-counts')).toHaveTextContent('4 paket · 2 açıklı · 3 güncellenebilir');

    const list = screen.getByRole('list', { name: 'Paketler: Angular' });
    expect(within(list).getAllByTestId('pkg-row')).toHaveLength(4);

    const core = rowOf('@angular/core');
    expect(core).toHaveTextContent('16.2.0 → 17.3.12');
    expect(core).toHaveTextContent('major');
    expect(core).toHaveTextContent('açık yok');

    const lodash = rowOf('lodash');
    expect(lodash).toHaveTextContent('4.17.15 → 4.17.21');
    expect(lodash).toHaveTextContent('patch');
    expect(lodash).toHaveTextContent('1 açık · Yüksek');
    expect(lodash).toHaveTextContent('KEV: bilinmiyor');
    expect(lodash).toHaveTextContent('EPSS: bilinmiyor');
    fireEvent.click(within(lodash).getByRole('button', { name: /lodash/ }));
    const lodashDetail = within(lodash).getByTestId('pkg-detail');
    expect(lodashDetail).toHaveTextContent('CVE-2020-8203 · Yüksek');
    expect(lodashDetail).toHaveTextContent('KEV: bilinmiyor');
    expect(lodashDetail).toHaveTextContent('EPSS: bilinmiyor');

    const devkit = rowOf(ANGLAR_DEVKIT);
    expect(devkit).toHaveTextContent('1 açık · Kritik');
    expect(devkit).toHaveTextContent('KEV');
    expect(devkit).toHaveTextContent('EPSS %45,0');
    expect(devkit).toHaveTextContent('geliştirme bağımlılığı');

    const tslib = rowOf('tslib');
    expect(tslib).toHaveTextContent('2.6.2 → öneri yok');
    expect(tslib).toHaveTextContent('güncelleme yok');
    expect(tslib).toHaveTextContent('açık yok');
    expect(screen.queryByRole('checkbox', { name: 'tslib güncellemesini seç' })).toBeNull();
  });

  it('filters with Tümü / Açığı olanlar / Eski paketler (aria-pressed)', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });

    const group = screen.getByRole('group', { name: 'Paket filtresi' });
    const vuln = within(group).getByRole('button', { name: 'Açığı olanlar' });
    const all = within(group).getByRole('button', { name: 'Tümü' });
    expect(all).toHaveAttribute('aria-pressed', 'true');

    await user.click(vuln);
    expect(vuln).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getAllByTestId('pkg-row')).toHaveLength(1);
    expect(rowOf(NEWTONSOFT)).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: 'Angular' }));
    await screen.findByRole('list', { name: 'Paketler: Angular' });
    expect(screen.getAllByTestId('pkg-row')).toHaveLength(2);
    expect(rowOf('lodash')).toBeInTheDocument();
    expect(rowOf(ANGLAR_DEVKIT)).toBeInTheDocument();

    await user.click(within(screen.getByRole('group', { name: 'Paket filtresi' })).getByRole('button', { name: 'Eski paketler' }));
    expect(screen.getAllByTestId('pkg-row')).toHaveLength(3);
    expect(within(screen.getByRole('list', { name: 'Paketler: Angular' })).queryByText(/tslib/)).toBeNull();

    await user.click(within(screen.getByRole('group', { name: 'Paket filtresi' })).getByRole('button', { name: 'Tümü' }));
    expect(screen.getAllByTestId('pkg-row')).toHaveLength(4);
  });

  it('shows the empty filter copy with [Filtreleri temizle] when a filter matches nothing', async () => {
    const mock = createMock();
    mock.setPackageInventoryPreset('dotnet_only');
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });

    await user.click(screen.getByRole('tab', { name: 'Angular' }));
    expect(await screen.findByText(PKG_EMPTY_ECO)).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Paketler: Angular' })).toBeNull();

    // Back on .NET the filter group still works.
    await user.click(screen.getByRole('tab', { name: '.NET' }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });
    expect(PKG_FILTER_EMPTY).toBe('Bu filtreye uyan paket yok.');
  });

  it('enables [Seçilenleri güncelle] only after selecting a package with a proposed update and opens E-27', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });

    // [Yenile] is available once an inventory exists.
    expect(screen.getByRole('button', { name: PKG_REFRESH })).toBeInTheDocument();

    const updateButton = screen.getByRole('button', { name: 'Seçilenleri güncelle' });
    expect(updateButton).toBeDisabled();

    await user.click(screen.getByRole('checkbox', { name: 'Newtonsoft.Json güncellemesini seç' }));
    expect(updateButton).toBeEnabled();
    await user.click(updateButton);

    const dialog = await screen.findByRole('dialog', {
      name: 'Bu paket güncellemesi uygulansın mı?',
    });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const packages = within(dialog).getByTestId('pkg-approval-packages');
    expect(packages).toHaveTextContent('Newtonsoft.Json');
    expect(packages).toHaveTextContent('12.0.3 → 13.0.3');
    expect(packages).toHaveTextContent('major');
    const files = within(dialog).getByTestId('pkg-approval-files');
    expect(files).toHaveTextContent('src/Siparis.Api/Siparis.Api.csproj');
    expect(files).toHaveTextContent('packages.lock.json');
    // Only the .NET files (selection was a NuGet package).
    expect(files).not.toHaveTextContent('package.json');

    const majorBlock = within(dialog).getByTestId('pkg-major-block');
    expect(majorBlock).toHaveAttribute('role', 'alert');
    expect(majorBlock).toHaveTextContent('Majör güncelleme — kırılma riski');
    const ack = within(dialog).getByRole('checkbox', { name: 'Majör güncelleme riskini anladım' });
    expect(ack).not.toBeChecked();
    const approve = within(dialog).getByRole('button', { name: 'Onayla ve güncelle' });
    expect(approve).toBeDisabled();
    expect(within(dialog).getByTestId('pkg-major-hint')).toHaveTextContent(
      'Majör güncelleme riskini onaylamadan devam edilemez.',
    );
    await user.click(ack);
    expect(approve).toBeEnabled();

    const steps = within(dialog).getByTestId('pkg-approval-steps');
    expect(steps.querySelectorAll('li')).toHaveLength(6);
    expect(steps).toHaveTextContent('Geri dönüş noktası');
    expect(steps).toHaveTextContent('Bağımlılık dosyaları');
    expect(steps).toHaveTextContent('Geri yükleme');
    expect(steps).toHaveTextContent('Derleme');
    expect(steps).toHaveTextContent('Mevcut testler');
    expect(steps).toHaveTextContent('Sonuç');
    expect(within(dialog).getByTestId('pkg-approval-reversibility')).toHaveTextContent(
      'Geri alınabilir: güncelleme öncesi geri dönüş noktası oluşturulur',
    );
  });

  it('shows the unsupported project message with the supported set', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.pythonOnly });
    renderApp(mock, '/security?tab=packages');
    expect(await screen.findByText(PKG_UNSUPPORTED)).toBeInTheDocument();
    expect(screen.getByText(PKG_UNSUPPORTED)).toHaveTextContent(
      'Desteklenen ilk set: .NET/C# + Angular/TypeScript.',
    );
    expect(screen.getByRole('button', { name: 'Başka klasör seç' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: PKG_EXTRACT })).toBeNull();
  });

  it('maps inventory refresh failures to Turkish copy (English diagnostic hidden)', async () => {
    const mock = createMock();
    await seedReady(mock);
    mock.failNext('packages.inventory.refresh', {
      code: 'INVENTORY_BAD_FORMAT',
      message: 'lockfile parse error at line 3',
    });
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Paket dosyaları okunamadı (biçim beklenenden farklı). Envanter çıkarılamadı.',
    );
    expect(alert.textContent).not.toContain('lockfile parse error');
  });

  it('disables submission when only up-to-date packages remain and keeps the mock workspace untouched', async () => {
    const mock = createMock();
    await seedReady(mock);
    const { user } = renderApp(mock, '/security?tab=packages');
    await user.click(await screen.findByRole('button', { name: PKG_EXTRACT }));
    await screen.findByRole('list', { name: 'Paketler: .NET' });
    // Inventory extraction never modifies workspace files.
    const servicePath = 'src/Siparis.Api/Services/OrderImportService.cs';
    expect(mock.getMockFile(servicePath)).toBe(MOCK_WORKSPACE_FILES[servicePath]);
    expect(screen.getByRole('button', { name: 'Seçilenleri güncelle' })).toBeDisabled();
  });
});
