/**
 * E-03 project detection copy and module availability cards, derived from the
 * BE `WorkspaceDetection` (crates/contract commands.rs, ts-rs generated).
 * Status wording is derived here so the "Tek sözlük" rule (UX §1 İ9) holds.
 */
import type { WorkspaceDetection } from '../ipc/contract';
import { MODULE_NAMES, type ModuleCard } from './labels';

export const UNSUPPORTED_PROJECT_MESSAGE =
  'Bu projede desteklenen dil bulunamadı (yalnız .NET/C# ve Angular/TypeScript desteklenir). A ve B kullanılamaz; C Git/CI kullanılabilir.';

export const UNSUPPORTED_SCAN_MESSAGE =
  'Bu projede desteklenen dil bulunamadı. Desteklenen diller: .NET/C#, Angular/TypeScript. Tarama başlatılamaz.';

export const SUPPORTED_LANGUAGES_SHORT = '.NET/C#, Angular/TypeScript';

/** E-02 warning when BE detection reports an unsupported folder with the NOT_A_PROJECT_ROOT note. */
export const NOT_A_PROJECT_ROOT_MESSAGE =
  'Bu klasör bir proje kökü gibi görünmüyor (ne .csproj ne package.json bulundu).';

/** BE detection note codes consumed directly by the UI copy / flow. */
export const NOTE_NOT_A_PROJECT_ROOT = 'NOT_A_PROJECT_ROOT';
export const NOTE_UNSUPPORTED_FILES = 'UNSUPPORTED_FILES';

export const PROJECT_TYPE_LABELS = {
  dotnet: '.NET/C#',
  angular: 'Angular/TypeScript',
  dotnet_angular: '.NET/C# + Angular/TypeScript',
  unsupported: 'desteklenmiyor',
} as const;

export function isSupportedProject(detection: WorkspaceDetection): boolean {
  return detection.kind !== 'unsupported';
}

/** True when the folder is not a .NET/Angular project root (BE: kind unsupported + NOT_A_PROJECT_ROOT note). */
export function isNotAProjectRoot(detection: WorkspaceDetection): boolean {
  return (
    detection.kind === 'unsupported' &&
    detection.notes.some((note) => note.code === NOTE_NOT_A_PROJECT_ROOT)
  );
}

/** "Algılanan proje: .NET/C# + Angular/TypeScript" value. */
export function projectTypeLabel(detection: WorkspaceDetection): string {
  return PROJECT_TYPE_LABELS[detection.kind] ?? PROJECT_TYPE_LABELS.unsupported;
}

function capitalizedLanguage(language: string): string {
  if (!language) return language;
  return language.charAt(0).toLocaleUpperCase('tr-TR') + language.slice(1);
}

/** "3 Python dosyası (.py) — desteklenmiyor" per BE UnsupportedGroup. */
export function describeUnsupportedFiles(detection: WorkspaceDetection): string[] {
  return detection.unsupported.map(
    (group) =>
      `${group.file_count} ${capitalizedLanguage(group.language)} dosyası (${group.extensions.join('/')}) — ${group.label}`,
  );
}

/**
 * "148 dosya, 4 proje" (.NET) or "87 dosya, 1 proje, Angular 16" (Angular)
 * from BE FileCounts + DotnetDetection/AngularDetection.
 */
export function describeLanguage(
  detection: WorkspaceDetection,
  language: 'dotnet' | 'angular',
): string | null {
  if (language === 'dotnet') {
    if (!detection.dotnet) return null;
    return `${detection.counts.dotnet} dosya, ${detection.dotnet.project_count} proje`;
  }
  if (!detection.angular) return null;
  const parts = [`${detection.counts.angular} dosya`, '1 proje'];
  if (detection.angular.major !== null) parts.push(`Angular ${detection.angular.major}`);
  else if (detection.angular.angular_version) parts.push(`Angular ${detection.angular.angular_version}`);
  return parts.join(', ');
}

/** Non-fatal detection notes shown on E-03 (NOT_A_PROJECT_ROOT and the unsupported summary are shown separately). */
export function detectionWarnings(detection: WorkspaceDetection): string[] {
  return detection.notes
    .filter((note) => note.code !== NOTE_NOT_A_PROJECT_ROOT && note.code !== NOTE_UNSUPPORTED_FILES)
    .map((note) => note.message);
}

const UNAVAILABLE = 'Kullanılamıyor — desteklenmiyor';
const UNSUPPORTED_REASON = 'Bu projede desteklenen dil bulunamadı (desteklenmiyor).';
const TEST_DISCOVERY_PENDING = 'Test keşfi bu sürümde henüz yok.';

/**
 * Module cards from BE `ModulesAvailability`:
 *  - A ready -> "Hazır"; unavailable -> disabled with reason.
 *  - B ready -> "Hazır" (+ "Test keşfi bu sürümde henüz yok." while BE reports
 *    `test_discovery_pending_ticket_13_15`); unavailable -> disabled with reason.
 *  - C ready -> "Hazır — GitHub uzak deposu: <slug>"; not_connected -> "GitHub
 *    bağlı değil — uzak depo: <slug>" or "GitHub bağlı değil — sonra bağlanabilir";
 *    C stays usable while not connected (#01: "sonra bağlanabilir").
 *  - D device_level -> "Ayarlar'dan etkinleştirilir; varsayılan kapalı" (not enabled here).
 */
export function deriveModuleCards(detection: WorkspaceDetection): ModuleCard[] {
  const { a, b, c } = detection.modules;

  const aCard: ModuleCard =
    a.status === 'ready'
      ? { id: 'A', name: MODULE_NAMES.A, status: 'Hazır', detail: null, reason: null, available: true }
      : {
          id: 'A',
          name: MODULE_NAMES.A,
          status: UNAVAILABLE,
          detail: null,
          reason: UNSUPPORTED_REASON,
          available: false,
        };

  let bCard: ModuleCard;
  if (b.status === 'ready') {
    const pendingTests = b.detail === 'test_discovery_pending_ticket_13_15';
    bCard = {
      id: 'B',
      name: MODULE_NAMES.B,
      status: 'Hazır',
      detail: pendingTests ? TEST_DISCOVERY_PENDING : null,
      reason: null,
      available: true,
    };
  } else {
    bCard = {
      id: 'B',
      name: MODULE_NAMES.B,
      status: UNAVAILABLE,
      detail: null,
      reason: UNSUPPORTED_REASON,
      available: false,
    };
  }

  let cCard: ModuleCard;
  if (c.status === 'ready') {
    cCard = {
      id: 'C',
      name: MODULE_NAMES.C,
      status: c.detail ? `Hazır — GitHub uzak deposu: ${c.detail}` : 'Hazır',
      detail: null,
      reason: null,
      available: true,
    };
  } else if (c.status === 'unavailable') {
    cCard = {
      id: 'C',
      name: MODULE_NAMES.C,
      status: UNAVAILABLE,
      detail: null,
      reason: UNSUPPORTED_REASON,
      available: false,
    };
  } else {
    cCard = {
      id: 'C',
      name: MODULE_NAMES.C,
      status: c.detail
        ? `GitHub bağlı değil — uzak depo: ${c.detail}`
        : 'GitHub bağlı değil — sonra bağlanabilir',
      detail: null,
      reason: null,
      available: true,
    };
  }

  const dCard: ModuleCard = {
    id: 'D',
    name: MODULE_NAMES.D,
    status: "Ayarlar'dan etkinleştirilir; varsayılan kapalı",
    detail: null,
    reason: null,
    available: false,
  };

  return [aCard, bCard, cCard, dCard];
}
