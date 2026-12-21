import { describe, expect, it } from 'vitest';
import type { WorkspaceDetection } from '../ipc/contract';
import {
  NOT_A_PROJECT_ROOT_MESSAGE,
  UNSUPPORTED_PROJECT_MESSAGE,
  UNSUPPORTED_SCAN_MESSAGE,
  deriveModuleCards,
  describeLanguage,
  describeUnsupportedFiles,
  detectionWarnings,
  isNotAProjectRoot,
  isSupportedProject,
  projectTypeLabel,
} from './modules';

it('keeps the fixed E-02/E-03/scan unsupported copy', () => {
  expect(UNSUPPORTED_PROJECT_MESSAGE).toContain('A ve B kullanılamaz; C Git/CI kullanılabilir.');
  expect(UNSUPPORTED_SCAN_MESSAGE).toBe(
    'Bu projede desteklenen dil bulunamadı. Desteklenen diller: .NET/C#, Angular/TypeScript. Tarama başlatılamaz.',
  );
  expect(NOT_A_PROJECT_ROOT_MESSAGE).toBe(
    'Bu klasör bir proje kökü gibi görünmüyor (ne .csproj ne package.json bulundu).',
  );
});

const siparis: WorkspaceDetection = {
  path: 'C:/Projeler/SiparisYonetimi',
  name: 'SiparisYonetimi',
  kind: 'dotnet_angular',
  signals: ['Siparis.sln', 'src/Siparis.Api/Siparis.Api.csproj', 'src/Siparis.Web/package.json'],
  dotnet: {
    tfms: ['net10.0'],
    sdk_pin: null,
    project_count: 4,
    project_paths: ['Siparis.sln'],
    web_sdk: true,
    package_count: 14,
  },
  angular: {
    angular_version: '16.2.0',
    major: 16,
    has_angular_json: true,
    has_lockfile: true,
    package_count: 23,
  },
  counts: { total: 315, scanned: 312, dotnet: 148, angular: 87, other: 74, unsupported: 3, skipped: 3 },
  unsupported: [{ language: 'python', extensions: ['.py'], file_count: 3, label: 'desteklenmiyor' }],
  notes: [
    { code: 'UNSUPPORTED_FILES', message: 'Desteklenmeyen dosyalar (3 .py) — desteklenmiyor.' },
  ],
  skipped: [],
  is_git_repo: true,
  git_remote_url: 'https://github.com/anadolulojistik/siparis-yonetimi.git',
  git_remote_provider: 'github',
  git_default_branch: 'main',
  modules: {
    a: { status: 'ready' },
    b: { status: 'ready', detail: 'test_discovery_pending_ticket_13_15' },
    c: { status: 'not_connected', detail: 'anadolulojistik/siparis-yonetimi' },
    d: { status: 'device_level', detail: 'disabled_by_default' },
  },
  saved_workspace_id: null,
};

const pythonOnly: WorkspaceDetection = {
  ...siparis,
  path: 'C:/Projeler/PythonAraci',
  name: 'PythonAraci',
  kind: 'unsupported',
  signals: [],
  dotnet: null,
  angular: null,
  counts: { total: 13, scanned: 13, dotnet: 0, angular: 0, other: 1, unsupported: 12, skipped: 0 },
  unsupported: [{ language: 'python', extensions: ['.py'], file_count: 12, label: 'desteklenmiyor' }],
  notes: [
    { code: 'UNSUPPORTED_FILES', message: 'Desteklenmeyen dosyalar (12 .py) — desteklenmiyor.' },
    {
      code: 'NOT_A_PROJECT_ROOT',
      message:
        'Bu klasör bir .NET veya Angular proje kökü gibi görünmüyor (ne .csproj/.sln ne package.json/angular.json bulundu).',
    },
  ],
  is_git_repo: false,
  git_remote_url: null,
  git_remote_provider: null,
  git_default_branch: null,
  modules: {
    a: { status: 'unavailable', detail: 'unsupported_language' },
    b: { status: 'unavailable', detail: 'unsupported_language' },
    c: { status: 'not_connected' },
    d: { status: 'device_level', detail: 'disabled_by_default' },
  },
};

describe('E-03 module availability cards (BE ModulesAvailability)', () => {
  it('marks A/B/C/D with UX wording for a supported .NET + Angular project', () => {
    const cards = deriveModuleCards(siparis);
    expect(cards.map((c) => `${c.name}: ${c.status}`)).toEqual([
      'Güvenlik: Hazır',
      'Testler: Hazır',
      'Git/CI: GitHub bağlı değil — uzak depo: anadolulojistik/siparis-yonetimi',
      "İzleme: Ayarlar'dan etkinleştirilir; varsayılan kapalı",
    ]);
    expect(cards.map((c) => c.available)).toEqual([true, true, true, false]);
    // B notes that test discovery is not part of this build (BE detail).
    expect(cards[1]!.detail).toBe('Test keşfi bu sürümde henüz yok.');
    expect(cards[0]!.detail).toBeNull();
  });

  it('uses plain "Hazır" for B without detail, GitHub-not-connected without a slug, and ready C with a repo', () => {
    const plainB: WorkspaceDetection = {
      ...siparis,
      modules: {
        a: { status: 'ready' },
        b: { status: 'ready' },
        c: { status: 'not_connected' },
        d: { status: 'device_level', detail: 'disabled_by_default' },
      },
    };
    const cards = deriveModuleCards(plainB);
    expect(cards[1]!.status).toBe('Hazır');
    expect(cards[1]!.detail).toBeNull();
    expect(cards[2]!.status).toBe('GitHub bağlı değil — sonra bağlanabilir');
    expect(cards[2]!.available).toBe(true);

    const readyC: WorkspaceDetection = {
      ...plainB,
      modules: { ...plainB.modules, c: { status: 'ready', detail: 'acme/uygulama' } },
    };
    expect(deriveModuleCards(readyC)[2]!.status).toBe('Hazır — GitHub uzak deposu: acme/uygulama');
  });

  it('disables A and B with a reason when no supported language exists, while C stays usable', () => {
    const cards = deriveModuleCards(pythonOnly);
    expect(cards[0]!.available).toBe(false);
    expect(cards[1]!.available).toBe(false);
    expect(cards[0]!.status).toBe('Kullanılamıyor — desteklenmiyor');
    expect(cards[1]!.status).toBe('Kullanılamıyor — desteklenmiyor');
    expect(cards[0]!.reason).toBe('Bu projede desteklenen dil bulunamadı (desteklenmiyor).');
    expect(cards[2]!.available).toBe(true);
    expect(cards[2]!.status).toBe('GitHub bağlı değil — sonra bağlanabilir');
    expect(cards[3]!.status).toBe("Ayarlar'dan etkinleştirilir; varsayılan kapalı");
  });

  it('derives the detected project type, file counts and unsupported-file copy from BE detection', () => {
    expect(projectTypeLabel(siparis)).toBe('.NET/C# + Angular/TypeScript');
    expect(projectTypeLabel(pythonOnly)).toBe('desteklenmiyor');
    expect(describeLanguage(siparis, 'dotnet')).toBe('148 dosya, 4 proje');
    expect(describeLanguage(siparis, 'angular')).toBe('87 dosya, 1 proje, Angular 16');
    expect(describeLanguage(pythonOnly, 'dotnet')).toBeNull();
    expect(describeLanguage(pythonOnly, 'angular')).toBeNull();
    expect(describeUnsupportedFiles(siparis)).toEqual(['3 Python dosyası (.py) — desteklenmiyor']);
    expect(isSupportedProject(siparis)).toBe(true);
    expect(isSupportedProject(pythonOnly)).toBe(false);
  });

  it('detects the NOT_A_PROJECT_ROOT warning from BE kind + notes and filters UI-duplicated notes', () => {
    expect(isNotAProjectRoot(siparis)).toBe(false);
    expect(isNotAProjectRoot(pythonOnly)).toBe(true);

    const notProject: WorkspaceDetection = {
      ...pythonOnly,
      notes: [
        {
          code: 'NOT_A_PROJECT_ROOT',
          message: 'not a project root',
        },
      ],
    };
    expect(isNotAProjectRoot(notProject)).toBe(true);
    expect(detectionWarnings(notProject)).toEqual([]);

    const withWarnings: WorkspaceDetection = {
      ...siparis,
      notes: [
        { code: 'UNSUPPORTED_FILES', message: 'Desteklenmeyen dosyalar (3 .py) — desteklenmiyor.' },
        { code: 'DOTNET_EOL', message: '.NET 8.0 desteği 10.11.2026 tarihinde sona erdi.' },
        { code: 'PARTIAL_READ', message: 'Klasörün bir kısmı okunamadı (src/legacy); tarama bu dosyaları atlayacak.' },
      ],
    };
    expect(detectionWarnings(withWarnings)).toEqual([
      '.NET 8.0 desteği 10.11.2026 tarihinde sona erdi.',
      'Klasörün bir kısmı okunamadı (src/legacy); tarama bu dosyaları atlayacak.',
    ]);
  });
});
