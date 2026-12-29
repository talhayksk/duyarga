import { describe, expect, it, vi } from 'vitest';
import { screen, within } from '@testing-library/react';
import {
  createMock,
  grantConsent,
  renderApp,
  seedReady,
  TEST_NOW,
} from '../../test/renderApp';
import { MOCK_PATHS } from '../../ipc/mock/fixtures';
import { PRIVACY_SUBJECT_LABEL } from '../../ipc/adapters';
import type { NativeBridge } from '../../ipc/native';
import {
  PRIVACY_TEXT_ID,
  PRIVACY_TEXT_SHA256,
  PRIVACY_TEXT_VERSION,
} from '../../domain/privacyText';

const SIPARIS_PATH = 'C:/Projeler/SiparisYonetimi';

describe('E-01 privacy consent', () => {
  it('shows the four fixed blocks and records the consent (who / when / text version) on accept', async () => {
    const mock = createMock();
    const { user } = renderApp(mock);

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Verileriniz cihazınızda kalır' }),
    ).toBeInTheDocument();

    // (a) stays on device
    expect(screen.getByRole('heading', { level: 2, name: 'Cihazınızda kalır' })).toBeInTheDocument();
    expect(
      screen.getByText(
        "Tarama verileri, bulgular, kararlar ve raporlar bu cihazda saklanır. Duyarga'nın size ait bir sunucusu yoktur; verilerinizi bize göndermez.",
      ),
    ).toBeInTheDocument();
    // (b) exceptions list
    expect(
      screen.getByRole('heading', { level: 2, name: 'Dışarı yalnız şu durumlarda veri çıkar:' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        'Herkese açık güvenlik bilgi tabanı ve kural paketi indirmeleri (tek yönlü — kodunuz veya veriniz gönderilmez).',
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        'Kendi AI API anahtarınızı bağlar ve gönderimi onaylarsanız, seçtiğiniz sağlayıcıya giden bağlam.',
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        'Yetkili aktif testte, sizin onayınızla belirlediğiniz hedeflere giden test istekleri.',
      ),
    ).toBeInTheDocument();
    // (c) no server, telemetry off by default
    expect(
      screen.getByText(
        'Kullanım verisi/telemetri varsayılan olarak kapalıdır ve açık onayınız olmadan açılmaz.',
      ),
    ).toBeInTheDocument();
    // (d) re-readable from settings
    expect(
      screen.getByText("Bu bilgilendirmeyi sonradan Ayarlar → Gizlilik'ten okuyabilirsiniz."),
    ).toBeInTheDocument();
    expect(screen.getByText('Kabul etmezseniz hiçbir veri işlenmez.')).toBeInTheDocument();

    // Nothing is recorded before the explicit accept.
    expect(mock.getState().consents).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();

    const consents = mock.getState().consents;
    expect(consents).toHaveLength(1);
    expect(consents[0]).toMatchObject({
      kind: 'privacy_onboarding',
      text_id: PRIVACY_TEXT_ID,
      text_version: PRIVACY_TEXT_VERSION,
      text_sha256: PRIVACY_TEXT_SHA256,
      subject_label: PRIVACY_SUBJECT_LABEL,
      granted: true,
      revoked_at: null,
    });
    expect(consents[0]!.granted_at).toBe(TEST_NOW.toISOString());
  });

  it('skips E-01 on relaunch when the consent record already exists', async () => {
    const mock = createMock();
    const first = renderApp(mock);
    await first.user.click(
      await screen.findByRole('button', { name: 'Kabul ediyorum ve başla' }),
    );
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
    first.unmount();

    renderApp(mock);
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('heading', { name: 'Verileriniz cihazınızda kalır' }),
    ).not.toBeInTheDocument();
  });

  it('reject in the browser preview exits without recording consent or processing any data', async () => {
    const mock = createMock();
    const { user } = renderApp(mock);
    await screen.findByRole('heading', { name: 'Verileriniz cihazınızda kalır' });

    await user.click(screen.getByRole('button', { name: 'Kabul etmiyorum, çık' }));

    expect(
      await screen.findByRole('heading', { name: "Duyarga'dan çıkıldı" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/hiçbir veri işlenmedi/)).toBeInTheDocument();
    expect(mock.getState().consents).toHaveLength(0);
    expect(mock.getState().workspaces).toHaveLength(0);
  });

  it('inside Tauri, reject closes the window through the native bridge (no consent, no exit screen)', async () => {
    const mock = createMock();
    const closeWindow = vi.fn(async () => {});
    const native: NativeBridge = {
      available: true,
      openDirectory: vi.fn(async () => null),
      closeWindow,
    };
    const { user } = renderApp(mock, '/', { native });
    await screen.findByRole('heading', { name: 'Verileriniz cihazınızda kalır' });

    await user.click(screen.getByRole('button', { name: 'Kabul etmiyorum, çık' }));

    expect(closeWindow).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('heading', { name: "Duyarga'dan çıkıldı" })).not.toBeInTheDocument();
    expect(mock.getState().consents).toHaveLength(0);
  });

  it('falls back to the local exit screen when the native window close fails', async () => {
    const mock = createMock();
    const native: NativeBridge = {
      available: true,
      openDirectory: vi.fn(async () => null),
      closeWindow: vi.fn(async () => {
        throw new Error('window close failed');
      }),
    };
    const { user } = renderApp(mock, '/', { native });
    await screen.findByRole('heading', { name: 'Verileriniz cihazınızda kalır' });

    await user.click(screen.getByRole('button', { name: 'Kabul etmiyorum, çık' }));
    expect(
      await screen.findByRole('heading', { name: "Duyarga'dan çıkıldı" }),
    ).toBeInTheDocument();
  });

  it('shows the fixed save-failure copy with retry when the consent cannot be written (DB_WRITE_FAILED)', async () => {
    const mock = createMock();
    mock.failNext('consents.grant', {
      code: 'DB_WRITE_FAILED',
      message: 'disk full',
    });
    const { user } = renderApp(mock);
    await screen.findByRole('heading', { name: 'Verileriniz cihazınızda kalır' });

    await user.click(screen.getByRole('button', { name: 'Kabul ediyorum ve başla' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Onayınız kaydedilemedi; bu yüzden devam edilemiyor. Disk alanını veya klasör izinlerini kontrol edip yeniden deneyin.',
    );
    // English diagnostic never shown
    expect(alert.textContent).not.toContain('disk full');
    expect(mock.getState().consents).toHaveLength(0);

    await user.click(within(alert).getByRole('button', { name: 'Yeniden dene' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
    expect(mock.getState().consents).toHaveLength(1);
  });
});

describe('E-02 workspace folder selection', () => {
  it('shows the empty state, the labelled path field, and inspects with a loading announcement', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const { user } = renderApp(mock);

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Çalışma klasörü seçimi' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        'Henüz çalışma klasörü seçilmedi. Üzerinde çalışacağınız .NET veya Angular projesinin klasörünü seçin.',
      ),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    const input = screen.getByLabelText('Klasör yolu');
    expect(input).toBeInTheDocument();
    expect(screen.getByText(/Örnek: C:\\Projeler\\SiparisYonetimi/)).toBeInTheDocument();

    const release = mock.hold('workspace.detect');
    await user.type(input, MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    expect(await screen.findByText('Klasör inceleniyor: SiparisYonetimi…')).toBeInTheDocument();

    release();
    expect(
      await screen.findByRole('heading', { level: 2, name: 'Seçilen klasör' }),
    ).toBeInTheDocument();
    expect(screen.getByText(SIPARIS_PATH)).toBeInTheDocument();
    expect(
      screen.getByText('Siparis.sln, src/Siparis.Api/Siparis.Api.csproj, src/Siparis.Web/package.json'),
    ).toBeInTheDocument();
    expect(screen.getByText('Algılanan proje: .NET/C# + Angular/TypeScript')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Devam et' })).toBeInTheDocument();
  });

  it('inside Tauri, [Klasör seç] opens the OS folder dialog and inspects the picked path (no manual input)', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const openDirectory = vi.fn(async () => MOCK_PATHS.siparis);
    const native: NativeBridge = {
      available: true,
      openDirectory,
      closeWindow: vi.fn(async () => {}),
    };
    const { user } = renderApp(mock, '/onboarding/workspace', { native });

    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    expect(openDirectory).toHaveBeenCalledTimes(1);
    expect(screen.queryByLabelText('Klasör yolu')).not.toBeInTheDocument();

    expect(
      await screen.findByRole('heading', { level: 2, name: 'Seçilen klasör' }),
    ).toBeInTheDocument();
    expect(screen.getByText(SIPARIS_PATH)).toBeInTheDocument();
  });

  it('inside Tauri, a cancelled folder dialog leaves the empty state untouched', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const native: NativeBridge = {
      available: true,
      openDirectory: vi.fn(async () => null),
      closeWindow: vi.fn(async () => {}),
    };
    const { user } = renderApp(mock, '/onboarding/workspace', { native });

    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    expect(
      screen.getByText(
        'Henüz çalışma klasörü seçilmedi. Üzerinde çalışacağınız .NET veya Angular projesinin klasörünü seçin.',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('Klasör yolu')).not.toBeInTheDocument();
  });

  it('shows the unreadable-folder error (WORKSPACE_UNREADABLE) and lets the user pick another folder', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const { user } = renderApp(mock);

    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    await user.type(screen.getByLabelText('Klasör yolu'), MOCK_PATHS.unreadable);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Klasör okunamadı: erişim izni yok. Başka bir klasör seçin veya bu klasör için okuma izni verin.',
    );
    expect(alert.textContent).not.toContain('Permission denied');
    expect(within(alert).queryByRole('button', { name: 'Yine de seç' })).not.toBeInTheDocument();

    await user.click(within(alert).getByRole('button', { name: 'Başka klasör seç' }));
    expect(screen.getByLabelText('Klasör yolu')).toBeInTheDocument();
  });

  it('shows "Klasör bulunamadı" for a non-existent path (WORKSPACE_UNREADABLE reason not_found)', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const { user } = renderApp(mock);

    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    await user.type(screen.getByLabelText('Klasör yolu'), 'C:\\Projeler\\OlmayanKlasor');
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Klasör bulunamadı: taşınmış veya silinmiş olabilir. Başka bir klasör seçin.',
    );
    expect(alert.textContent).not.toContain('does not exist');
  });

  it('derives the not-a-project-root warning from BE detection kind + note, with [Yine de seç] leading to the unsupported screen', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const { user } = renderApp(mock);

    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    await user.type(screen.getByLabelText('Klasör yolu'), MOCK_PATHS.notProject);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Bu klasör bir proje kökü gibi görünmüyor (ne .csproj ne package.json bulundu).',
    );
    expect(within(alert).getByRole('button', { name: 'Başka klasör seç' })).toBeInTheDocument();

    await user.click(within(alert).getByRole('button', { name: 'Yine de seç' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Proje tanıma ve modül uygunluğu' }),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(
        'Bu projede desteklenen dil bulunamadı (yalnız .NET/C# ve Angular/TypeScript desteklenir). A ve B kullanılamaz; C Git/CI kullanılabilir.',
      ),
    ).toBeInTheDocument();
  });
});

describe('E-03 project detection and module availability', () => {
  it('detects .NET/C# + Angular/TypeScript, shows file counts, unsupported files and module cards, then enters the dashboard', async () => {
    const mock = createMock();
    await grantConsent(mock);
    const { user } = renderApp(mock);

    await user.click(await screen.findByRole('button', { name: 'Klasör seç' }));
    await user.type(screen.getByLabelText('Klasör yolu'), MOCK_PATHS.siparis);
    await user.click(screen.getByRole('button', { name: 'Klasör seç' }));
    await user.click(await screen.findByRole('button', { name: 'Devam et' }));

    expect(
      await screen.findByRole('heading', {
        level: 1,
        name: 'Proje tanıma ve modül uygunluğu',
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { name: 'Algılanan proje: .NET/C# + Angular/TypeScript' }),
    ).toBeInTheDocument();
    expect(screen.getByText('148 dosya, 4 proje')).toBeInTheDocument();
    expect(screen.getByText('87 dosya, 1 proje, Angular 16')).toBeInTheDocument();
    expect(
      screen.getByText('Desteklenmeyen: 3 Python dosyası (.py) — desteklenmiyor'),
    ).toBeInTheDocument();

    const modules = screen.getByRole('list', { name: 'Modül uygunluğu' });
    const items = within(modules).getAllByRole('listitem');
    expect(items).toHaveLength(4);

    expect(within(items[0]!).getByRole('heading', { name: 'Güvenlik' })).toBeInTheDocument();
    expect(within(items[0]!).getByText('Hazır')).toBeInTheDocument();
    expect(items[0]).toHaveAttribute('data-available', 'true');

    expect(within(items[1]!).getByRole('heading', { name: 'Testler' })).toBeInTheDocument();
    expect(within(items[1]!).getByText('Hazır')).toBeInTheDocument();
    expect(within(items[1]!).getByText('Test keşfi bu sürümde henüz yok.')).toBeInTheDocument();
    expect(items[1]).toHaveAttribute('data-available', 'true');

    expect(within(items[2]!).getByRole('heading', { name: 'Git/CI' })).toBeInTheDocument();
    expect(
      within(items[2]!).getByText('GitHub bağlı değil — uzak depo: anadolulojistik/siparis-yonetimi'),
    ).toBeInTheDocument();
    expect(items[2]).toHaveAttribute('data-available', 'true');

    expect(within(items[3]!).getByRole('heading', { name: 'İzleme' })).toBeInTheDocument();
    expect(
      within(items[3]!).getByText("Ayarlar'dan etkinleştirilir; varsayılan kapalı"),
    ).toBeInTheDocument();
    expect(items[3]).toHaveAttribute('data-available', 'false');

    expect(screen.getByRole('button', { name: 'Başka klasör seç' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Panele git' }));

    expect(await screen.findByRole('heading', { level: 1, name: 'Panel' })).toBeInTheDocument();
    const state = mock.getState();
    expect(state.workspaces).toHaveLength(1);
    expect(state.workspaces[0]!.kind).toBe('dotnet_angular');
    expect(state.workspaces[0]!.path).toBe(SIPARIS_PATH);
    expect(state.activeWorkspaceId).toBe(state.workspaces[0]!.id);
  });

  it('disables A and B with a reason for an unsupported language while keeping C usable', async () => {
    const mock = createMock();
    await seedReady(mock, { workspacePath: MOCK_PATHS.pythonOnly });
    renderApp(mock, '/onboarding/detect');

    expect(
      await screen.findByRole('heading', {
        level: 1,
        name: 'Proje tanıma ve modül uygunluğu',
      }),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(
        'Bu projede desteklenen dil bulunamadı (yalnız .NET/C# ve Angular/TypeScript desteklenir). A ve B kullanılamaz; C Git/CI kullanılabilir.',
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { name: 'Algılanan proje: desteklenmiyor' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Desteklenmeyen: 12 Python dosyası (.py) — desteklenmiyor'),
    ).toBeInTheDocument();

    const modules = screen.getByRole('list', { name: 'Modül uygunluğu' });
    const items = within(modules).getAllByRole('listitem');

    expect(items[0]).toHaveAttribute('data-available', 'false');
    expect(within(items[0]!).getByText('Kullanılamıyor — desteklenmiyor')).toBeInTheDocument();
    expect(items[1]).toHaveAttribute('data-available', 'false');
    expect(within(items[1]!).getByText('Kullanılamıyor — desteklenmiyor')).toBeInTheDocument();
    expect(items[2]).toHaveAttribute('data-available', 'true');
    expect(within(items[2]!).getByText('GitHub bağlı değil — sonra bağlanabilir')).toBeInTheDocument();

    expect(screen.getByRole('button', { name: 'Panele git' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Başka klasör seç' })).toBeInTheDocument();
  });

  it('shows a single honest loading line ("Proje türü belirleniyor…") while re-detecting an active workspace', async () => {
    const mock = createMock();
    await seedReady(mock);
    const release = mock.hold('workspace.detect');
    renderApp(mock, '/onboarding/detect');

    expect(await screen.findByText('Proje türü belirleniyor…')).toBeInTheDocument();
    expect(screen.getByText('Proje türü belirleniyor…')).toHaveAttribute('role', 'status');
    // The old static three-item LOADING_STEPS list is gone (UX-26).
    expect(screen.queryByText('Dosyalar sayılıyor')).not.toBeInTheDocument();
    expect(screen.queryByText('.NET/Angular bileşenleri aranıyor')).not.toBeInTheDocument();
    expect(screen.queryByText('Git uzak deposu okunuyor')).not.toBeInTheDocument();

    release();
    expect(
      await screen.findByRole('heading', { name: 'Algılanan proje: .NET/C# + Angular/TypeScript' }),
    ).toBeInTheDocument();
  });
});
