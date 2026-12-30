/**
 * BE-shaped sample data for MockTransport (browser preview + tests).
 * Shapes mirror crates/contract (ts-rs output in src/generated) exactly so the
 * mock and the Tauri transport return identical wire payloads.
 *
 * Sample project: "SiparisYonetimi" (Anadolu Lojistik A.Ş.) — .NET/C# API +
 * Angular web app; six findings matching the UX worked example. KB version,
 * source label and rule packs mirror the BE embedded seed.
 */
import type {
  AiContextItem,
  AiProviderInfo,
  AngularDetection,
  AppInfo,
  CliAgentInfo,
  DExtensionMatch,
  DExtensionStatus,
  DEventItem,
  DStatus,
  DetectionNote,
  DotnetDetection,
  FileCounts,
  FindingDetail,
  FixDetail,
  GitChange,
  GitDiffSummary,
  GitRemote,
  KbStatus,
  LocalEndpointInfo,
  ModulesAvailability,
  RulePackStatus,
  GeneratedTestFile,
  PackageInventory,
  PackageInventoryItem,
  PackageUpdateApprovalPayload,
  PackageUpdatePlanFile,
  PackageUpdatePlanItem,
  SkippedFile,
  TestFlowSelection,
  TestGenerateSelection,
  UnsupportedGroup,
  Workspace,
  WorkspaceDetection,
  WorkspaceKind,
} from '../contract';
import { countFindingsByOrigin, countFindingsBySeverity } from '../../domain/findings';

export const APP_VERSION = '0.1.0';
export const FIRST_SCAN_ID = '0193b7c4-7c11-7a10-9f0e-3d2c1b0a9988';
export const FIRST_SESSION_ID = '0193b7c4-8f2a-7c31-9a11-5e0d7b6c4a21';
export const KB_SNAPSHOT_VERSION = '2026.12.21';
export const KB_BUILT_AT = '2026-12-21T15:00:00.000Z';
export const KB_SOURCE_LABEL = 'OSV/GHSA (NuGet, npm) + FIRST EPSS - gömülü başlangıç';
export const SCAN_DURATION_MS = 72_000; // 1 dk 12 sn

/* Values of the embedded seed rule packs (mirrors kb/seed/rules after #03/#04). */
export const SEED_DOTNET_PACK_VERSION = '2026.12.2';
export const SEED_ANGULAR_PACK_VERSION = '2026.12.2';
export const SEED_DOTNET_RULE_COUNT = 14;
export const SEED_ANGULAR_RULE_COUNT = 5;

/* Downloaded snapshot that a successful `kb.updateNow` switches to (preview/tests). */
export const KB_UPDATED_VERSION = '2026.12.22';
export const KB_UPDATED_BUILT_AT = '2026-12-22T06:00:00.000Z';
export const KB_UPDATED_SOURCE_LABEL = 'OSV/GHSA (NuGet, npm) + FIRST EPSS - indirilen anlık görüntü';
export const UPDATED_RULE_PACK_VERSION = '2026.12.3';
export const UPDATED_DOTNET_RULE_COUNT = 15;
export const UPDATED_ANGULAR_RULE_COUNT = 6;
/** Trusted rule-pack key id embedded in the core (signing.rs DEFAULT_RULE_KEY_ID). */
export const DEFAULT_RULE_KEY_ID = 'duyarga-rules-dev-2026';
/** Round 6 (#11/#12): written authorization accepted_by label recorded by the mock core. */
export const ACTIVE_ACCEPTED_BY = 'yerel kullanıcı';

/* ------------------------------------------------------------------ */
/* Round 7 (#13/#15): existing .NET + Angular test plans (mock)        */
/* ------------------------------------------------------------------ */

/** One planned test result of the deterministic mock runner. */
export interface MockTestPlanItem {
  test_key: string;
  name: string;
  outcome: 'passed' | 'failed' | 'skipped';
  duration_ms: number;
  failure_message?: string;
  location_file?: string;
  location_line?: number;
  stack_trace?: string;
  remaining_steps?: string[];
  screenshot_path?: string;
  output_excerpt?: string;
}

/**
 * .NET sample plan (xUnit, `Siparis.Api.Tests`): 3 passed, 1 failed, 1 skipped.
 * Skipped tests are never counted as passed (K4 / #13).
 */
export const DOTNET_TEST_PLAN: readonly MockTestPlanItem[] = [
  {
    test_key: 'Siparis.Api.Tests.SiparisServiceTests.Musteri_VergiNo_Bos_Ise_Hata_Dondurur',
    name: 'Musteri_VergiNo_Bos_Ise_Hata_Dondurur',
    outcome: 'passed',
    duration_ms: 42,
  },
  {
    test_key: 'Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir',
    name: 'Import_Json_Dosyasi_Siparis_Uretir',
    outcome: 'failed',
    duration_ms: 128,
    failure_message: 'Assert.Equal() Failure: Values differ\nExpected: 201\nActual:   500',
    location_file: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
    location_line: 48,
    stack_trace:
      '   at Siparis.Api.Tests.OrderImportServiceTests.Import_Json_Dosyasi_Siparis_Uretir() in tests/Siparis.Api.Tests/OrderImportServiceTests.cs:line 48\n' +
      '   at System.RuntimeMethodHandle.InvokeMethod(Object target, Void[]& arguments, Signature sig, Boolean isConstructor)\n' +
      '   at System.Reflection.MethodBaseInvoker.InvokeWithNoArgs(Object obj, BindingFlags invokeAttr)',
  },
  {
    test_key: 'Siparis.Api.Tests.SiparisServiceTests.Siparis_Olusturulunca_Stok_Azilir',
    name: 'Siparis_Olusturulunca_Stok_Azilir',
    outcome: 'passed',
    duration_ms: 15,
  },
  {
    test_key: 'Siparis.Api.Tests.OrderImportServiceTests.Import_Gecersiz_Dosya_Hata_Dondurur',
    name: 'Import_Gecersiz_Dosya_Hata_Dondurur',
    outcome: 'passed',
    duration_ms: 9,
  },
  {
    test_key: 'Siparis.Api.Tests.WindowsSelfTest',
    name: 'WindowsSelfTest',
    outcome: 'skipped',
    duration_ms: 0,
  },
];

/**
 * Angular sample plan (Vitest, `Siparis.Web`): 2 passed, 1 failed, 1 skipped.
 * The failed test carries remaining steps, a screenshot path and an output
 * excerpt (E-33 Angular detail).
 */
export const ANGULAR_TEST_PLAN: readonly MockTestPlanItem[] = [
  {
    test_key: 'src/app/siparis/siparis-list.component.spec.ts > SiparisListComponent > siparişleri yükler ve listeler',
    name: 'siparişleri yükler ve listeler',
    outcome: 'passed',
    duration_ms: 310,
  },
  {
    test_key:
      'src/app/siparis/siparis-list.component.spec.ts > SiparisListComponent > liste yüklenirken yükleme göstergesi görünür',
    name: 'liste yüklenirken yükleme göstergesi görünür',
    outcome: 'failed',
    duration_ms: 1240,
    failure_message: "expected 'Yükleniyor…' to be visible",
    location_file: 'src/Siparis.Web/src/app/siparis/siparis-list.component.spec.ts',
    location_line: 63,
    stack_trace:
      "AssertionError: expected 'Yükleniyor…' to be visible\n" +
      '    at SiparisListComponent.fixture (src/Siparis.Web/src/app/siparis/siparis-list.component.spec.ts:63:22)\n' +
      '    at UserContext.<anonymous> (src/Siparis.Web/src/app/siparis/siparis-list.component.spec.ts:58:5)',
    remaining_steps: [
      'Adım 4/7 kaldı: Sipariş listesi yüklenir',
      'Adım 5/7: Satırlar görünür',
      'Adım 6/7: Toplam tutar biçimlenir',
      'Adım 7/7: Boş durum mesajı görünmez',
    ],
    screenshot_path: 'runs/test-run/shots/siparis-listesi.png',
    output_excerpt:
      "Yükleniyor… öğesi bulunamadı.\nSayfa: /siparisler\nDOM: <app-siparis-list><p class=\"empty\">Kayıt yok</p></app-siparis-list>",
  },
  {
    test_key: 'src/app/siparis/siparis-list.component.spec.ts > SiparisListComponent > boş listede mesaj gösterilir',
    name: 'boş listede mesaj gösterilir',
    outcome: 'passed',
    duration_ms: 85,
  },
  {
    test_key: 'src/app/siparis/siparis-form.component.spec.ts > SiparisFormComponent > sipariş formu doğrular',
    name: 'sipariş formu doğrular',
    outcome: 'skipped',
    duration_ms: 0,
  },
];

/* ------------------------------------------------------------------ */
/* Round 9 (#17): Angular e2e plan, generated tests and screenshot     */
/* ------------------------------------------------------------------ */

/** Playwright config the Angular e2e generation writes when the project has none. */
export const E2E_CONFIG_FILE = 'playwright.config.ts';

/**
 * 1×1 transparent PNG served by the mock `tests.screenshot` as a data URL
 * (70 decoded bytes) — a valid image so E-33 can render it in tests/preview.
 */
export const MOCK_SCREENSHOT_DATA_URL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
export const MOCK_SCREENSHOT_MIME = 'image/png';
export const MOCK_SCREENSHOT_BYTES = 70;

/**
 * Angular e2e sample plan (Playwright, `Siparis.Web`): 2 passed, 1 failed,
 * 1 skipped. The failed test carries remaining steps, a screenshot path and
 * an output excerpt (E-33 e2e detail, #17).
 */
export const E2E_TEST_PLAN: readonly MockTestPlanItem[] = [
  {
    test_key: 'e2e/siparis-listesi.spec.ts > Giriş yapıp sipariş listesini açar',
    name: 'Giriş yapıp sipariş listesini açar',
    outcome: 'failed',
    duration_ms: 1520,
    failure_message:
      "expect(locator).toBeVisible() failed\nLocator: getByRole('heading', { name: 'Sipariş listesi' })\nExpected: visible\nReceived: <element(s) not found>\nTimeout: 15000ms",
    location_file: 'e2e/siparis-listesi.spec.ts',
    location_line: 14,
    stack_trace:
      "Error: expect(locator).toBeVisible() failed\n" +
      '    at e2e/siparis-listesi.spec.ts:14:22\n' +
      '    at Test.step (node_modules/@playwright/test/lib/test.js:12:9)',
    remaining_steps: [
      'Adım 2/4 kaldı: Siparişler menüsüne gider',
      'Adım 3/4: Liste yüklenir',
      'Adım 4/4: Satırlar görünür',
    ],
    screenshot_path: 'runs/test-run/shots/e2e-siparis-listesi.png',
    output_excerpt:
      'Sayfa: http://localhost:4200/siparisler\nDOM: <app-siparis-list><p class="empty">Kayıt yok</p></app-siparis-list>',
  },
  {
    test_key: 'e2e/siparis-formu.spec.ts > Sipariş formu doğrulama hatasını gösterir',
    name: 'Sipariş formu doğrulama hatasını gösterir',
    outcome: 'passed',
    duration_ms: 860,
  },
  {
    test_key: 'e2e/yetkisiz-erisim.spec.ts > Yetkisiz kullanıcı girişe yönlendirilir',
    name: 'Yetkisiz kullanıcı girişe yönlendirilir',
    outcome: 'passed',
    duration_ms: 640,
  },
  {
    test_key: 'e2e/rapor-indirme.spec.ts > Rapor indirme akışı',
    name: 'Rapor indirme akışı',
    outcome: 'skipped',
    duration_ms: 0,
  },
];

/** ASCII, URL-safe file slug for an e2e spec (`e2e/<slug>.spec.ts`). */
export function e2eFlowSlug(name: string): string {
  const map: Record<string, string> = {
    ç: 'c', Ç: 'c', ğ: 'g', Ğ: 'g', ı: 'i', İ: 'i', ö: 'o', Ö: 'o',
    ş: 's', Ş: 's', ü: 'u', Ü: 'u',
  };
  const ascii = name
    .split('')
    .map((char) => map[char] ?? char)
    .join('')
    .toLowerCase();
  const slug = ascii
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
    .replace(/-+$/g, '');
  return slug === '' ? 'akis' : slug;
}

/** Splits a free-text flow description into step phrases (comma/semicolon/newline). */
export function splitFlowSteps(description: string): string[] {
  const steps = description
    .split(/[,;\n]|->|→/)
    .map((part) => part.trim())
    .filter((part) => part !== '');
  return steps.length > 0 ? steps : [description.trim()];
}

function tsString(value: string): string {
  return `'${value.replace(/\\/g, '\\\\').replace(/'/g, "\\'")}'`;
}

/**
 * Deterministic generated Angular e2e files (#17): one new
 * `e2e/<slug>.spec.ts` per selected flow (Playwright `test.step` calls from
 * the free-text steps) plus a new `playwright.config.ts` with the user's base
 * URL, JSON reporter, `trace: 'retain-on-failure'` and a Chromium project.
 */
export function buildGeneratedE2eTestFiles(selection: TestGenerateSelection): GeneratedTestFile[] {
  const flows: TestFlowSelection[] = selection.flows ?? [];
  const baseUrl = selection.base_url ?? 'http://localhost:4200';
  const files: GeneratedTestFile[] = [];
  const usedSlugs = new Set<string>();
  for (const flow of flows) {
    let slug = e2eFlowSlug(flow.name);
    let suffix = 2;
    while (usedSlugs.has(slug)) {
      slug = `${e2eFlowSlug(flow.name)}-${suffix}`;
      suffix += 1;
    }
    usedSlugs.add(slug);
    const steps = splitFlowSteps(flow.description);
    const lines: string[] = [
      "import { test, expect } from '@playwright/test';",
      '',
      `test.describe(${tsString(flow.name)}, () => {`,
      `  test(${tsString(flow.name)}, async ({ page }) => {`,
      "    await test.step('Başlangıç adresi açılır', async () => {",
      "      await page.goto('/');",
      `      await expect(page).toHaveTitle(/${flow.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/i);`,
      '    });',
    ];
    steps.forEach((step, index) => {
      lines.push(
        `    await test.step(${tsString(step)}, async () => {`,
        `      // Adım ${index + 1}/${steps.length}: ${step}`,
        '      await page.waitForLoadState(\'networkidle\');',
        '    });',
      );
    });
    lines.push('  });', '});', '');
    files.push(newGeneratedFile(`e2e/${slug}.spec.ts`, lines));
  }
  const configLines = [
    "import { defineConfig, devices } from '@playwright/test';",
    '',
    'export default defineConfig({',
    "  testDir: './e2e',",
    '  fullyParallel: false,',
    "  reporter: [['json', { outputFile: 'runs/e2e-report.json' }]],",
    '  use: {',
    `    baseURL: ${tsString(baseUrl)},`,
    "    trace: 'retain-on-failure',",
    "    screenshot: 'only-on-failure',",
    '  },',
    '  projects: [{ name: \'chromium\', use: { ...devices[\'Desktop Chrome\'] } }],',
    '});',
  ];
  files.push(newGeneratedFile(E2E_CONFIG_FILE, configLines));
  return files;
}

/**
 * Deterministic generated e2e run plan: one test per selected flow; every
 * flow passes except the last one, which fails mid-flow with the remaining
 * steps, a failure-moment screenshot path and an output excerpt (so E-33
 * shows the full e2e failure detail after a generated run).
 */
export function buildGeneratedE2eRunPlan(
  selection: TestGenerateSelection,
  runId: string,
): MockTestPlanItem[] {
  const flows: TestFlowSelection[] = selection.flows ?? [];
  const baseUrl = selection.base_url ?? 'http://localhost:4200';
  const plan: MockTestPlanItem[] = [];
  const usedSlugs = new Set<string>();
  flows.forEach((flow, index) => {
    let slug = e2eFlowSlug(flow.name);
    let suffix = 2;
    while (usedSlugs.has(slug)) {
      slug = `${e2eFlowSlug(flow.name)}-${suffix}`;
      suffix += 1;
    }
    usedSlugs.add(slug);
    const testKey = `e2e/${slug}.spec.ts > ${flow.name}`;
    const isLast = index === flows.length - 1;
    if (!isLast) {
      plan.push({
        test_key: testKey,
        name: flow.name,
        outcome: 'passed',
        duration_ms: 820 + index * 60,
      });
      return;
    }
    const steps = splitFlowSteps(flow.description);
    const failedIndex = steps.length > 1 ? 1 : 0;
    const failedStep = steps[failedIndex] ?? flow.description;
    const remaining = steps.slice(failedIndex).map((step, offset) => {
      const number = failedIndex + offset + 1;
      return offset === 0
        ? `Adım ${number}/${steps.length} kaldı: ${step}`
        : `Adım ${number}/${steps.length}: ${step}`;
    });
    const line = 8 + failedIndex * 4;
    plan.push({
      test_key: testKey,
      name: flow.name,
      outcome: 'failed',
      duration_ms: 1320,
      failure_message:
        `expect(locator).toBeVisible() failed\nAdım: ${failedStep}\nExpected: visible\nTimeout: 15000ms`,
      location_file: `e2e/${slug}.spec.ts`,
      location_line: line,
      stack_trace:
        `Error: expect(locator).toBeVisible() failed\n` +
        `    at e2e/${slug}.spec.ts:${line}:22\n` +
        '    at Test.step (node_modules/@playwright/test/lib/test.js:12:9)',
      remaining_steps: remaining,
      screenshot_path: `runs/${runId}/shots/${slug}.png`,
      output_excerpt:
        `Sayfa: ${baseUrl}/\nAkış: ${flow.name}\nAdım: ${failedStep}\nDOM: <app-root><p class="empty">Kayıt yok</p></app-root>`,
    });
  });
  return plan;
}

/** Discovered test projects per mock workspace name. */
export const MOCK_TEST_PROJECTS: Record<
  string,
  { dotnet: { name: string; path: string } | null; angular: { name: string; path: string } | null }
> = {
  SiparisYonetimi: {
    dotnet: { name: 'Siparis.Api.Tests', path: 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj' },
    angular: { name: 'Siparis.Web', path: 'src/Siparis.Web/angular.json' },
  },
  KutuphaneApi: {
    dotnet: { name: 'Kutuphane.Api.Tests', path: 'tests/Kutuphane.Api.Tests/Kutuphane.Api.Tests.csproj' },
    angular: null,
  },
};

/** Defaults mirror crates/core/src/settings.rs. */
export const DEFAULT_SETTINGS: Record<string, unknown> = {
  auto_update_kb: true,
  auto_update_rules: true,
  system_notifications_enabled: false,
  telemetry_enabled: false,
  active_test_default_budget: 200,
  active_test_default_rate: 5,
  active_test_max_budget: 1000,
  active_test_max_rate: 20,
  d_retention_days: 30,
  d_retention_max_events: 1_000_000,
  update_channel: 'stable',
  auto_select_enabled: false,
};

export function appInfo(): AppInfo {
  return {
    app_version: APP_VERSION,
    contract_version: 1,
    db_schema: 1,
    platform: 'windows',
  };
}

export function kbStatus(): KbStatus {
  const installedAt = KB_BUILT_AT;
  const rulePacks: RulePackStatus[] = [
    {
      pack_id: 'angular_ts',
      version: SEED_ANGULAR_PACK_VERSION,
      language: 'typescript',
      rule_count: SEED_ANGULAR_RULE_COUNT,
      sha256: '2'.repeat(64),
      signature_status: 'bundled_seed',
      signer_key_id: null,
      state: 'active',
      installed_at: installedAt,
      activated_at: installedAt,
    },
    {
      pack_id: 'dotnet_csharp',
      version: SEED_DOTNET_PACK_VERSION,
      language: 'csharp',
      rule_count: SEED_DOTNET_RULE_COUNT,
      sha256: '1'.repeat(64),
      signature_status: 'bundled_seed',
      signer_key_id: null,
      state: 'active',
      installed_at: installedAt,
      activated_at: installedAt,
    },
  ];
  return {
    active_version: KB_SNAPSHOT_VERSION,
    built_at: KB_BUILT_AT,
    origin: 'bundled_seed',
    signature_status: 'bundled_seed',
    source_label: KB_SOURCE_LABEL,
    ecosystems: ['NuGet', 'npm'],
    counts: { advisories: 2, kev: 0, epss: 1 },
    rule_packs: rulePacks,
    state: 'up_to_date',
    update_available: false,
    last_checked_at: null,
    last_success_at: KB_BUILT_AT,
    last_error_code: null,
  };
}

/** KbStatus after a successful download + verification (origin downloaded, new KB + rule packs). */
export function updatedKbStatus(activatedAt: string): KbStatus {
  const rulePacks: RulePackStatus[] = [
    {
      pack_id: 'angular_ts',
      version: UPDATED_RULE_PACK_VERSION,
      language: 'typescript',
      rule_count: UPDATED_ANGULAR_RULE_COUNT,
      sha256: '6'.repeat(64),
      signature_status: 'verified',
      signer_key_id: DEFAULT_RULE_KEY_ID,
      state: 'active',
      installed_at: activatedAt,
      activated_at: activatedAt,
    },
    {
      pack_id: 'dotnet_csharp',
      version: UPDATED_RULE_PACK_VERSION,
      language: 'csharp',
      rule_count: UPDATED_DOTNET_RULE_COUNT,
      sha256: '5'.repeat(64),
      signature_status: 'verified',
      signer_key_id: DEFAULT_RULE_KEY_ID,
      state: 'active',
      installed_at: activatedAt,
      activated_at: activatedAt,
    },
  ];
  return {
    active_version: KB_UPDATED_VERSION,
    built_at: KB_UPDATED_BUILT_AT,
    origin: 'downloaded',
    signature_status: 'unsigned_https',
    source_label: KB_UPDATED_SOURCE_LABEL,
    ecosystems: ['NuGet', 'npm'],
    counts: { advisories: 4, kev: 1, epss: 4 },
    rule_packs: rulePacks,
    state: 'up_to_date',
    update_available: false,
    last_checked_at: activatedAt,
    last_success_at: activatedAt,
    last_error_code: null,
  };
}

/**
 * BE `pack_versions_label`: pack ids sorted, `id=version` joined with ','.
 * Used for `update_runs.from_version` / `to_version` of `rule_pack` rows.
 */
export function packVersionsLabel(packs: readonly RulePackStatus[]): string {
  return [...packs]
    .sort((a, b) => (a.pack_id < b.pack_id ? -1 : a.pack_id > b.pack_id ? 1 : 0))
    .map((pack) => `${pack.pack_id}=${pack.version}`)
    .join(',');
}

export const RULE_PACK_SIGNATURE_STATUS = 'bundled_seed';

/** Rule pack versions map of the bundled seed as used by ScanSummary.rule_pack_versions. */
export function rulePackVersions(): Record<string, string> {
  return { angular_ts: SEED_ANGULAR_PACK_VERSION, dotnet_csharp: SEED_DOTNET_PACK_VERSION };
}

/** Scan snapshot identity of a KB state (scan summaries keep the KB + rule pack versions they ran with). */
export function kbSnapshotOf(kb: KbStatus): {
  version: string;
  rulePackVersions: Record<string, string>;
} {
  const versions: Record<string, string> = {};
  for (const pack of kb.rule_packs) versions[pack.pack_id] = pack.version;
  return { version: kb.active_version, rulePackVersions: versions };
}

/* ------------------------------------------------------------------ */
/* Mock folders (E-02 / E-03)                                          */
/* ------------------------------------------------------------------ */

export const MOCK_PATHS = {
  siparis: 'C:\\Projeler\\SiparisYonetimi',
  unreadable: 'C:\\Projeler\\SaltOkunur',
  notProject: 'C:\\Projeler\\Belgeler',
  pythonOnly: 'C:\\Projeler\\PythonAraci',
  cleanApi: 'C:\\Projeler\\KutuphaneApi',
} as const;

export interface FolderSpec {
  name: string;
  kind: WorkspaceKind;
  signals: string[];
  dotnet: DotnetDetection | null;
  angular: AngularDetection | null;
  counts: FileCounts;
  unsupported: UnsupportedGroup[];
  notes: DetectionNote[];
  skipped: SkippedFile[];
  is_git_repo: boolean;
  git_remote_url: string | null;
  git_remote_provider: string | null;
  git_default_branch: string | null;
  modules: ModulesAvailability;
  /** 'default' = the six sample findings; 'none' = zero findings. */
  /**
   * `default`: the six mixed findings; `none`: clean project; `many`: the six
   * findings plus 10 more XSS findings of the same family (grouped E-12 / E-17
   * sample: 16 findings, 6 families, one family with 11 findings).
   */
  findingSet: 'default' | 'none' | 'many';
}

const MODULES_SUPPORTED: ModulesAvailability = {
  a: { status: 'ready' },
  b: { status: 'ready', detail: 'test_discovery_pending_ticket_13_15' },
  c: { status: 'not_connected' },
  d: { status: 'device_level', detail: 'disabled_by_default' },
};

const MODULES_UNSUPPORTED: ModulesAvailability = {
  a: { status: 'unavailable', detail: 'unsupported_language' },
  b: { status: 'unavailable', detail: 'unsupported_language' },
  c: { status: 'not_connected' },
  d: { status: 'device_level', detail: 'disabled_by_default' },
};

const UNSUPPORTED_PYTHON = (count: number): UnsupportedGroup => ({
  language: 'python',
  extensions: ['.py'],
  file_count: count,
  label: 'desteklenmiyor',
});

const NOT_A_PROJECT_ROOT_NOTE: DetectionNote = {
  code: 'NOT_A_PROJECT_ROOT',
  message:
    'Bu klasör bir .NET veya Angular proje kökü gibi görünmüyor (ne .csproj/.sln ne package.json/angular.json bulundu).',
};

const SIPARIS_SKIPPED: SkippedFile[] = [
  { path: 'src/Siparis.Web/src/assets/logo.png', reason: 'binary', bytes: 18_432 },
  { path: 'src/Siparis.Web/src/main.js.map', reason: 'source_map', bytes: 1_204_224 },
  { path: 'src/Siparis.Web/src/vendor.min.js', reason: 'minified', bytes: 91_552 },
];

const SIPARIS_SPEC: FolderSpec = {
  name: 'SiparisYonetimi',
  kind: 'dotnet_angular',
  signals: ['Siparis.sln', 'src/Siparis.Api/Siparis.Api.csproj', 'src/Siparis.Web/package.json'],
  dotnet: {
    tfms: ['net10.0'],
    sdk_pin: null,
    project_count: 4,
    project_paths: [
      'Siparis.sln',
      'src/Siparis.Api/Siparis.Api.csproj',
      'src/Siparis.Web/Siparis.Web.csproj',
      'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj',
    ],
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
  unsupported: [UNSUPPORTED_PYTHON(3)],
  notes: [
    {
      code: 'UNSUPPORTED_FILES',
      message: 'Desteklenmeyen dosyalar (3 .py) — desteklenmiyor.',
    },
  ],
  skipped: SIPARIS_SKIPPED,
  is_git_repo: true,
  git_remote_url: 'https://github.com/anadolulojistik/siparis-yonetimi.git',
  git_remote_provider: 'github',
  git_default_branch: 'main',
  modules: {
    ...MODULES_SUPPORTED,
    c: { status: 'not_connected', detail: 'anadolulojistik/siparis-yonetimi' },
  },
  findingSet: 'default',
};

const KUTUPHANE_SPEC: FolderSpec = {
  name: 'KutuphaneApi',
  kind: 'dotnet',
  signals: ['KutuphaneApi.sln', 'src/Kutuphane.Api/Kutuphane.Api.csproj'],
  dotnet: {
    tfms: ['net10.0'],
    sdk_pin: null,
    project_count: 1,
    project_paths: ['src/Kutuphane.Api/Kutuphane.Api.csproj'],
    web_sdk: true,
    package_count: 5,
  },
  angular: null,
  counts: { total: 315, scanned: 312, dotnet: 309, angular: 0, other: 0, unsupported: 3, skipped: 3 },
  unsupported: [UNSUPPORTED_PYTHON(3)],
  notes: [
    {
      code: 'UNSUPPORTED_FILES',
      message: 'Desteklenmeyen dosyalar (3 .py) — desteklenmiyor.',
    },
  ],
  skipped: [
    { path: 'tools/export.py.map', reason: 'source_map', bytes: 2_048 },
    { path: 'assets/sample.bin', reason: 'binary', bytes: 8_192 },
    { path: 'vendor/lib.min.js', reason: 'minified', bytes: 40_960 },
  ],
  is_git_repo: false,
  git_remote_url: null,
  git_remote_provider: null,
  git_default_branch: null,
  modules: MODULES_SUPPORTED,
  findingSet: 'none',
};

const PYTHON_ONLY_SPEC: FolderSpec = {
  name: 'PythonAraci',
  kind: 'unsupported',
  signals: [],
  dotnet: null,
  angular: null,
  counts: { total: 13, scanned: 13, dotnet: 0, angular: 0, other: 1, unsupported: 12, skipped: 0 },
  unsupported: [UNSUPPORTED_PYTHON(12)],
  notes: [
    {
      code: 'UNSUPPORTED_FILES',
      message: 'Desteklenmeyen dosyalar (12 .py) — desteklenmiyor.',
    },
    NOT_A_PROJECT_ROOT_NOTE,
  ],
  skipped: [],
  is_git_repo: false,
  git_remote_url: null,
  git_remote_provider: null,
  git_default_branch: null,
  modules: MODULES_UNSUPPORTED,
  findingSet: 'none',
};

/** Folder that is not a .NET/Angular project root (BE: kind unsupported + NOT_A_PROJECT_ROOT note). */
export const NOT_PROJECT_SPEC: FolderSpec = {
  name: 'Belgeler',
  kind: 'unsupported',
  signals: [],
  dotnet: null,
  angular: null,
  counts: { total: 0, scanned: 0, dotnet: 0, angular: 0, other: 0, unsupported: 0, skipped: 0 },
  unsupported: [],
  notes: [NOT_A_PROJECT_ROOT_NOTE],
  skipped: [],
  is_git_repo: false,
  git_remote_url: null,
  git_remote_provider: null,
  git_default_branch: null,
  modules: MODULES_UNSUPPORTED,
  findingSet: 'none',
};

/** Keyed by normalized path (forward slashes, lower-case). */
export const FOLDERS: Record<string, FolderSpec> = {
  [normalizeMockPath(MOCK_PATHS.siparis)]: SIPARIS_SPEC,
  [normalizeMockPath(MOCK_PATHS.cleanApi)]: KUTUPHANE_SPEC,
  [normalizeMockPath(MOCK_PATHS.pythonOnly)]: PYTHON_ONLY_SPEC,
  [normalizeMockPath(MOCK_PATHS.notProject)]: NOT_PROJECT_SPEC,
};

export function normalizeMockPath(path: string): string {
  return path.trim().replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
}

/** BE `WorkspaceDetection.path` uses forward slashes (crates/scan detect). */
export function toWirePath(path: string): string {
  return path.trim().replace(/\\/g, '/').replace(/\/+$/, '');
}

export function pathBasename(path: string): string {
  const normalized = toWirePath(path);
  const idx = normalized.lastIndexOf('/');
  return idx >= 0 ? normalized.slice(idx + 1) : normalized;
}

export function folderSpecFor(path: string): FolderSpec | null {
  return FOLDERS[normalizeMockPath(path)] ?? null;
}

export function detectionFromSpec(path: string, spec: FolderSpec): WorkspaceDetection {
  return {
    path: toWirePath(path),
    name: spec.name,
    kind: spec.kind,
    signals: [...spec.signals],
    dotnet: spec.dotnet ? { ...spec.dotnet } : null,
    angular: spec.angular ? { ...spec.angular } : null,
    counts: { ...spec.counts },
    unsupported: spec.unsupported.map((group) => ({ ...group, extensions: [...group.extensions] })),
    notes: spec.notes.map((note) => ({ ...note })),
    skipped: spec.skipped.map((file) => ({ ...file })),
    is_git_repo: spec.is_git_repo,
    git_remote_url: spec.git_remote_url,
    git_remote_provider: spec.git_remote_provider,
    git_default_branch: spec.git_default_branch,
    modules: {
      a: { ...spec.modules.a },
      b: { ...spec.modules.b },
      c: { ...spec.modules.c },
      d: { ...spec.modules.d },
    },
    saved_workspace_id: null,
  };
}

export function workspaceFromDetection(
  id: string,
  detection: WorkspaceDetection,
  timestamp: string,
): Workspace {
  const tfms = detection.dotnet?.tfms ?? [];
  return {
    id,
    name: detection.name,
    path: detection.path,
    kind: detection.kind,
    dotnet_tfm: tfms.length > 0 ? tfms.join(';') : null,
    dotnet_sdk_pin: detection.dotnet?.sdk_pin ?? null,
    angular_version: detection.angular?.angular_version ?? null,
    is_git_repo: detection.is_git_repo,
    git_remote_url: detection.git_remote_url,
    git_remote_provider: detection.git_remote_provider,
    git_default_branch: detection.git_default_branch,
    last_opened_at: timestamp,
    created_at: timestamp,
    updated_at: timestamp,
  };
}

/* ------------------------------------------------------------------ */
/* Findings (#02 sample session)                                       */
/* ------------------------------------------------------------------ */

const FIRST_TS = '2026-12-21T11:05:00.000Z';

/** Six findings in BE server order (severity_rank DESC, kev DESC, epss DESC, fingerprint ASC). */
export const SAMPLE_FINDING_DETAILS: FindingDetail[] = [
  {
    finding_id: '0193b7c4-9a01-7d52-b7c3-2f1e0a9d8c44',
    origin: 'code',
    title: 'Güvenli olmayan deserialization (BinaryFormatter)',
    description:
      'Kullanıcıdan gelen dosya akışı BinaryFormatter ile deserialize ediliyor; saldırgan akış içeriğiyle tür oluşturabilir.',
    why: "BinaryFormatter (CWE-502: Güvenilmeyen verinin deserialization'ı) tür bilgisini verinin kendisinden okur. Saldırgan, akışa zararlı bir tür yerleştirerek kod çalıştırabilir.",
    cwe_id: 'CWE-502',
    cwe_title: "Güvenilmeyen verinin deserialization'ı",
    severity: 'critical',
    severity_source: 'rule',
    confidence: 'high',
    location: {
      file: 'src/Siparis.Api/Services/OrderImportService.cs',
      start_line: 48,
      end_line: 48,
    },
    snippet_masked: 'var obj = new BinaryFormatter().Deserialize(stream);',
    status: 'open',
    status_note: null,
    rule_id: 'DUY-NET-001',
    rule_pack_version: SEED_DOTNET_PACK_VERSION,
    category: 'unsafe_deserialization',
    fix_guidance: {
      summary: 'BinaryFormatter yerine tür listesiyle sınırlı bir serileştirici kullanın.',
      steps: [
        'BinaryFormatter kullanımını kaldırın.',
        'System.Text.Json + içe aktarılan tür listesi kullanın.',
      ],
      safe_example:
        'var options = new JsonSerializerOptions { TypeInfoResolver = new DefaultJsonTypeInfoResolver() };\nvar siparis = await JsonSerializer.DeserializeAsync<Siparis>(stream, options);',
    },
    dependency: null,
    decision_history: [],
    fingerprint: 'fp-code-deser-502',
    first_seen_at: FIRST_TS,
    last_seen_at: FIRST_TS,
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: FIRST_TS,
    updated_at: FIRST_TS,
  },
  {
    finding_id: '0193b7c4-9a03-7d52-8e10-71c2a4b6d910',
    origin: 'dependency',
    title: 'Zafiyetli bağımlılık: Newtonsoft.Json 12.0.3',
    description:
      'Newtonsoft.Json 12.0.3 bilinen yüksek önemli bir açık içeriyor; önerilen sürüm 13.0.3 (major).',
    why: 'CVE-2024-21907: Newtonsoft.Json 13.0.1 öncesi sürümlerde kötü biçimlendirilmiş girdi StackOverflowException ile hizmet dışı bırakmaya yol açabilir.',
    cwe_id: null,
    cwe_title: null,
    severity: 'high',
    severity_source: 'ghsa_label',
    confidence: 'high',
    location: { package: 'Newtonsoft.Json', ecosystem: 'NuGet', version: '12.0.3' },
    snippet_masked: null,
    status: 'open',
    status_note: null,
    rule_id: 'OSV-NuGet-GHSA-5crp-9r3v-q9x3',
    rule_pack_version: null,
    category: 'dependency',
    fix_guidance: {
      summary: 'Newtonsoft.Json paketini en az 13.0.3 sürümüne güncelleyin.',
      steps: [
        'Siparis.Api.csproj içindeki Newtonsoft.Json sürümünü 13.0.3 yapın.',
        'Paketleri geri yükleyip derleyin ve mevcut testleri çalıştırın.',
      ],
      safe_example: '<PackageReference Include="Newtonsoft.Json" Version="13.0.3" />',
    },
    dependency: {
      ecosystem: 'NuGet',
      name: 'Newtonsoft.Json',
      installed_version: '12.0.3',
      osv_id: 'GHSA-5crp-9r3v-q9x3',
      aliases: ['GHSA-5crp-9r3v-q9x3'],
      cve_ids: ['CVE-2024-21907'],
      kev: false,
      kev_due_date: null,
      epss: 0.0043,
      epss_percentile: 0.62,
      fixed_versions: ['13.0.3'],
      recommended_version: '13.0.3',
      summary: 'Kötü biçimlendirilmiş girdi yığın taşmasına ve hizmet kesintisine yol açabilir.',
      cvss_score: 7.5,
      cvss_vector: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H',
    },
    decision_history: [],
    fingerprint: 'fp-dep-newtonsoft',
    first_seen_at: FIRST_TS,
    last_seen_at: FIRST_TS,
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: FIRST_TS,
    updated_at: FIRST_TS,
  },
  {
    finding_id: '0193b7c4-9a02-7d52-8e10-71c2a4b6d909',
    origin: 'secret',
    title: 'Gömülü sır: AWS erişim anahtarı',
    description: 'appsettings.json içinde AWS erişim anahtarı düz metin olarak duruyor.',
    why: 'CWE-798: Kaynak kodda bırakılan kimlik bilgileri sürüm kontrolü ve dosya paylaşımıyla sızabilir. Anahtar bulunduğu anda sızmış sayılmalıdır.',
    cwe_id: 'CWE-798',
    cwe_title: 'Kodda sabit kodlanmış kimlik bilgileri',
    severity: 'high',
    severity_source: 'rule',
    confidence: 'high',
    location: { file: 'src/Siparis.Api/appsettings.json', start_line: 17, end_line: 17 },
    snippet_masked: '"AccessKey": "AKIA••••••••7Q2M"',
    status: 'open',
    status_note: null,
    rule_id: 'DUY-SEC-AWSKEY',
    rule_pack_version: SEED_DOTNET_PACK_VERSION,
    category: 'secret',
    fix_guidance: {
      summary:
        'Anahtarı koddan çıkarın, ortam değişkeni/secret store kullanın ve anahtarı döndürün (rotate).',
      steps: [
        'AWS hesabında anahtarı iptal edip yenisini oluşturun.',
        'appsettings.json yerine ortam değişkeni kullanın.',
      ],
      safe_example: '"AccessKey": "${AWS_ACCESS_KEY_ID}"',
    },
    dependency: null,
    decision_history: [],
    fingerprint: 'fp-secret-awskey',
    first_seen_at: FIRST_TS,
    last_seen_at: FIRST_TS,
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: FIRST_TS,
    updated_at: FIRST_TS,
  },
  {
    finding_id: '0193b7c4-9a04-7d52-8e10-71c2a4b6d911',
    origin: 'code',
    title: 'DOM XSS (bypassSecurityTrustHtml)',
    description:
      'Sipariş açıklaması Angular güvenlik denetimini atlatarak doğrudan DOM’a yazılıyor.',
    why: 'CWE-79: Kullanıcı girdisi güvenilir HTML olarak işaretlenince tarayıcı içindeki betik çalışır; saldırgan oturum bilgilerini çalabilir.',
    cwe_id: 'CWE-79',
    cwe_title: 'Web sayfasına yerleştirilen girdilerde yetersiz etkisizleştirme (XSS)',
    severity: 'medium',
    severity_source: 'rule',
    confidence: 'high',
    location: {
      file: 'src/Siparis.Web/src/app/siparis/siparis-list.component.ts',
      start_line: 63,
      end_line: 63,
    },
    snippet_masked: 'this.sanitizer.bypassSecurityTrustHtml(row.aciklama);',
    status: 'open',
    status_note: null,
    rule_id: 'DUY-NG-004',
    rule_pack_version: SEED_DOTNET_PACK_VERSION,
    category: 'xss',
    fix_guidance: {
      summary: 'Kullanıcı girdisini HTML olarak işaretlemeyin; normal metin bağlaması kullanın.',
      steps: [
        'bypassSecurityTrustHtml çağrısını kaldırın.',
        'Şablonda metin ara değer bağlaması ({{ }}) kullanın.',
      ],
      safe_example: '<p>{{ siparis.aciklama }}</p>',
    },
    dependency: null,
    decision_history: [],
    fingerprint: 'fp-code-dom-xss',
    first_seen_at: FIRST_TS,
    last_seen_at: FIRST_TS,
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: FIRST_TS,
    updated_at: FIRST_TS,
  },
  {
    finding_id: '0193b7c4-9a05-7d52-8e10-71c2a4b6d912',
    origin: 'code',
    title: 'Aşırı veri bağlama (overposting): [Bind] tüm alanlar',
    description:
      'Güncelleme uç noktası istek gövdesindeki tüm alanları doğrudan Siparis modeline bağlıyor.',
    why: 'CWE-915: İstemcinin göndermediği gereken alanlar (ör. ToplamTutar, Durum) da güncellenebilir; yetki yükseltme ve veri bozulması doğurur.',
    cwe_id: 'CWE-915',
    cwe_title: 'İstenmeden erişilebilen veya değiştirilebilen veri öznitelikleri',
    severity: 'medium',
    severity_source: 'rule',
    confidence: 'high',
    location: {
      file: 'src/Siparis.Api/Controllers/SiparislerController.cs',
      start_line: 31,
      end_line: 31,
    },
    snippet_masked: 'public IActionResult Guncelle([Bind] Siparis siparis)',
    status: 'open',
    status_note: null,
    rule_id: 'DUY-NET-007',
    rule_pack_version: SEED_DOTNET_PACK_VERSION,
    category: 'overposting',
    fix_guidance: {
      summary: 'Yalnız güncellenebilir alanları taşıyan bir istek modeli (DTO) kullanın.',
      steps: ['[Bind] özniteliğini kaldırın.', 'SiparisGuncellemeIstegi adlı bir DTO tanımlayıp eşleyin.'],
      safe_example: 'public IActionResult Guncelle(SiparisGuncellemeIstegi istek)',
    },
    dependency: null,
    decision_history: [],
    fingerprint: 'fp-code-overpost',
    first_seen_at: FIRST_TS,
    last_seen_at: FIRST_TS,
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: FIRST_TS,
    updated_at: FIRST_TS,
  },
  {
    finding_id: '0193b7c4-9a06-7d52-8e10-71c2a4b6d913',
    origin: 'dependency',
    title: 'Zafiyetli bağımlılık: lodash 4.17.20',
    description: 'lodash 4.17.20 düşük önemli bilinen bir açık içeriyor; önerilen sürüm 4.17.21.',
    why: 'GHSA-35jh-r3h4-6jhm: lodash komut enjeksiyonuna yol açabilen bir zafiyet içerir.',
    cwe_id: null,
    cwe_title: null,
    severity: 'low',
    severity_source: 'ghsa_label',
    confidence: 'high',
    location: { package: 'lodash', ecosystem: 'npm', version: '4.17.20' },
    snippet_masked: null,
    status: 'open',
    status_note: null,
    rule_id: 'OSV-npm-GHSA-35jh-r3h4-6jhm',
    rule_pack_version: null,
    category: 'dependency',
    fix_guidance: {
      summary: 'lodash paketini 4.17.21 sürümüne güncelleyin.',
      steps: ['package.json içindeki lodash sürümünü 4.17.21 yapın.', 'npm install çalıştırın.'],
      safe_example: '"lodash": "4.17.21"',
    },
    dependency: {
      ecosystem: 'npm',
      name: 'lodash',
      installed_version: '4.17.20',
      osv_id: 'GHSA-35jh-r3h4-6jhm',
      aliases: ['GHSA-35jh-r3h4-6jhm'],
      cve_ids: [],
      kev: null,
      kev_due_date: null,
      epss: null,
      epss_percentile: null,
      fixed_versions: ['4.17.21'],
      recommended_version: '4.17.21',
      summary: 'Komut enjeksiyonuna yol açabilen bir zafiyet içerir.',
      cvss_score: 5.3,
      cvss_vector: null,
    },
    decision_history: [],
    fingerprint: 'fp-dep-lodash',
    first_seen_at: FIRST_TS,
    last_seen_at: FIRST_TS,
    verified_at: null,
    fixed_at: null,
    first_scan_id: null,
    last_scan_id: null,
    created_at: FIRST_TS,
    updated_at: FIRST_TS,
  },
];

/**
 * Complete, realistic mock workspace file texts for the no-AI editor (#09,
 * QA-R4-01): `fix.getUserEditBase` returns these full files (never the masked
 * snippet), and `fix.prepareUserDiff` diffs against them. Each file embeds the
 * finding's vulnerable line at the finding's `start_line`.
 */
/** #16 mock test-fix target file (exists in the mock workspace so apply/revert are byte-identical). */
export const TEST_FIX_SERVICE_PATH = 'src/Siparis.Api/Services/OrderImportStatusMapper.cs';
export const TEST_FIX_SERVICE_BEFORE = [
  'public async Task<IActionResult> Import(ImportRequest request)',
  '{',
  '    var order = _mapper.Map<Siparis>(request);',
  '    await _repository.AddAsync(order);',
  '    return StatusCode(500);',
  '}',
].join('\n');

export const MOCK_WORKSPACE_FILES: Record<string, string> = {
  [TEST_FIX_SERVICE_PATH]: TEST_FIX_SERVICE_BEFORE,
  'src/Siparis.Api/Services/OrderImportService.cs': [
    'using System;',
    'using System.Collections.Generic;',
    'using System.IO;',
    'using System.Linq;',
    'using System.Runtime.Serialization.Formatters.Binary;',
    'using System.Text;',
    'using System.Threading;',
    'using System.Threading.Tasks;',
    'using Microsoft.Extensions.Logging;',
    '',
    'namespace Siparis.Api.Services;',
    '',
    '/// <summary>',
    '/// Sipariş içe aktarma servisi. Yüklenen dosyalar kullanıcı tarafından',
    '/// sağlanır ve güvenilmeyen girdi olarak ele alınmalıdır.',
    '/// </summary>',
    'public class OrderImportService',
    '{',
    '    private readonly ILogger<OrderImportService> _logger;',
    '    private readonly SiparisContext _context;',
    '',
    '    public OrderImportService(ILogger<OrderImportService> logger, SiparisContext context)',
    '    {',
    '        _logger = logger;',
    '        _context = context;',
    '    }',
    '',
    '    /// <summary>',
    '    /// Dosyadaki siparişleri içe aktarır ve veritabanına yazar.',
    '    /// </summary>',
    '    public async Task<int> ImportAsync(Stream stream, CancellationToken cancellationToken)',
    '    {',
    '        if (stream is null)',
    '        {',
    '            throw new ArgumentNullException(nameof(stream));',
    '        }',
    '',
    '        if (!stream.CanRead)',
    '        {',
    '            throw new ArgumentException("Akış okunamıyor.", nameof(stream));',
    '        }',
    '',
    '        _logger.LogInformation("Sipariş dosyası içe aktarılıyor.");',
    '',
    '        // Akıştan gelen tür bilgisi doğrulanmadan kullanılıyor (DUY-NET-001).',
    '        using (stream)',
    '        {',
    '            var obj = new BinaryFormatter().Deserialize(stream);',
    '            var siparisler = (IEnumerable<Siparis>)obj;',
    '            await _context.Siparisler.AddRangeAsync(siparisler, cancellationToken);',
    '            await _context.SaveChangesAsync(cancellationToken);',
    '            return siparisler.Count();',
    '        }',
    '    }',
    '}',
  ].join('\n'),
  'src/Siparis.Api/appsettings.json': [
    '{',
    '  "Logging": {',
    '    "LogLevel": {',
    '      "Default": "Information",',
    '      "Microsoft.AspNetCore": "Warning"',
    '    }',
    '  },',
    '  "AllowedHosts": "*",',
    '  "ConnectionStrings": {',
    '    "SiparisDb": "Server=localhost;Database=Siparis;Trusted_Connection=True;"',
    '  },',
    '  "Storage": {',
    '    "Provider": "S3",',
    '    "Bucket": "siparis-faturalari",',
    '    "Region": "eu-central-1",',
    '    "Credentials": {',
    '      "AccessKey": "AKIAZ7Q2M4X9T8K3L5P6",',
    '      "SecretKey": "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPL3KEY"',
    '    }',
    '  }',
    '}',
  ].join('\n'),
  'src/Siparis.Web/src/app/siparis/siparis-list.component.ts': [
    "import { Component, OnInit } from '@angular/core';",
    "import { CommonModule } from '@angular/common';",
    "import { FormsModule } from '@angular/forms';",
    "import { DomSanitizer, SafeHtml } from '@angular/platform-browser';",
    "import { SiparisService } from './siparis.service';",
    "import { Siparis } from './siparis.model';",
    '',
    '/**',
    ' * Sipariş listesi ekranı: kayıtları tabloda gösterir ve açıklamaları',
    ' * satır içinde işler.',
    ' */',
    '@Component({',
    "  selector: 'app-siparis-list',",
    '  standalone: true,',
    '  imports: [CommonModule, FormsModule],',
    "  templateUrl: './siparis-list.component.html',",
    "  styleUrls: ['./siparis-list.component.scss'],",
    '})',
    'export class SiparisListComponent implements OnInit {',
    '  siparisler: Siparis[] = [];',
    '  filtered: Siparis[] = [];',
    "  searchTerm = '';",
    '  loading = false;',
    '  errorMessage: string | null = null;',
    '  selected: Siparis | null = null;',
    '',
    '  constructor(',
    '    private readonly siparisService: SiparisService,',
    '    private readonly sanitizer: DomSanitizer,',
    '  ) {}',
    '',
    '  ngOnInit(): void {',
    '    this.load();',
    '  }',
    '',
    '  load(): void {',
    '    this.loading = true;',
    '    this.errorMessage = null;',
    '    this.siparisService.list().subscribe({',
    '      next: (items) => {',
    '        this.siparisler = items;',
    '        this.filtered = items;',
    '        this.loading = false;',
    '      },',
    '      error: () => {',
    "        this.errorMessage = 'Siparişler yüklenemedi.';",
    '        this.loading = false;',
    '      },',
    '    });',
    '  }',
    '',
    '  applyFilter(): void {',
    "    const term = this.searchTerm.trim().toLocaleLowerCase('tr-TR');",
    '    this.filtered = term',
    "      ? this.siparisler.filter((s) => s.musteriAdi.toLocaleLowerCase('tr-TR').includes(term))",
    '      : this.siparisler;',
    '  }',
    '',
    '  aciklamaHtml(row: Siparis): SafeHtml {',
    '    // Sipariş açıklaması kullanıcı girdisidir; güvenilir HTML olarak',
    '    // işaretlenmeden önce temizlenmesi gerekir (DUY-NG-004).',
    '    // eslint-disable-next-line @angular-eslint/no-unsafe-call',
    '    this.sanitizer.bypassSecurityTrustHtml(row.aciklama);',
    '    return this.sanitizer.bypassSecurityTrustHtml(row.aciklama);',
    '  }',
    '',
    '  select(row: Siparis): void {',
    '    this.selected = row;',
    '  }',
    '}',
  ].join('\n'),
  'src/Siparis.Api/Controllers/SiparislerController.cs': [
    'using System;',
    'using System.Collections.Generic;',
    'using System.Linq;',
    'using System.Threading.Tasks;',
    'using Microsoft.AspNetCore.Mvc;',
    'using Siparis.Api.Models;',
    'using Siparis.Api.Services;',
    '',
    'namespace Siparis.Api.Controllers;',
    '',
    '/// <summary>',
    '/// Sipariş kayıtları için CRUD uç noktaları.',
    '/// </summary>',
    '[ApiController]',
    '[Route("api/[controller]")]',
    'public class SiparislerController : ControllerBase',
    '{',
    '    private readonly ISiparisService _service;',
    '    public SiparislerController(ISiparisService service)',
    '    {',
    '        _service = service;',
    '    }',
    '',
    '    [HttpGet]',
    '    public async Task<IActionResult> Listele()',
    '    {',
    '        var siparisler = await _service.ListeleAsync();',
    '        return Ok(siparisler);',
    '    }',
    '',
    '    public IActionResult Guncelle([Bind] Siparis siparis)',
    '    {',
    '        if (!ModelState.IsValid) return BadRequest(ModelState);',
    '        _service.Guncelle(siparis);',
    '        return Ok(siparis);',
    '    }',
    '}',
  ].join('\n'),
};

/** BE `FindingListItem` view of a detail row (detail-only fields are not sent by findings.list). */
export function toFindingListItem(detail: FindingDetail) {
  const {
    why: _why,
    fingerprint: _fingerprint,
    first_seen_at: _firstSeen,
    last_seen_at: _lastSeen,
    verified_at: _verified,
    fixed_at: _fixed,
    first_scan_id: _firstScan,
    last_scan_id: _lastScan,
    created_at: _created,
    updated_at: _updated,
    ...item
  } = detail;
  return item;
}

/* ------------------------------------------------------------------ */
/* Scan summary builder (BE ScanSummary shape)                         */
/* ------------------------------------------------------------------ */

export function buildScanSummary(args: {
  scan_id: string;
  session_id: string;
  workspace_id: string;
  kind: 'passive' | 'rescan';
  status: 'completed' | 'cancelled' | 'failed';
  started_at: string;
  finished_at: string | null;
  duration_ms: number | null;
  spec: FolderSpec | null;
  findings: FindingDetail[];
  error_code?: string | null;
  error_message?: string | null;
  /** KB snapshot the scan ran with; defaults to the current seed values. */
  kbSnapshot?: { version: string; rulePackVersions: Record<string, string> };
}): import('../contract').ScanSummary {
  const { spec, findings } = args;
  const cancelled = args.status === 'cancelled';
  const failed = args.status === 'failed';
  const snapshot = args.kbSnapshot ?? {
    version: KB_SNAPSHOT_VERSION,
    rulePackVersions: rulePackVersions(),
  };
  return {
    scan_id: args.scan_id,
    session_id: args.session_id,
    workspace_id: args.workspace_id,
    kind: args.kind,
    trigger: 'user',
    status: args.status,
    started_at: args.started_at,
    finished_at: args.finished_at,
    duration_ms: args.duration_ms,
    files_total: cancelled ? null : (spec?.counts.total ?? null),
    files_scanned: cancelled ? null : (spec?.counts.scanned ?? null),
    files_skipped: cancelled || failed ? [] : (spec?.skipped ?? []),
    kb_snapshot_version: snapshot.version,
    rule_pack_versions: snapshot.rulePackVersions,
    findings_total: cancelled || failed ? 0 : findings.length,
    by_class: cancelled || failed ? {} : countFindingsByOrigin(findings),
    by_severity: cancelled || failed ? {} : countFindingsBySeverity(findings),
    unsupported_files: cancelled || failed ? 0 : (spec?.counts.unsupported ?? 0),
    skipped_rules: [],
    secret_scan_skipped_files: 0,
    error_code: args.error_code ?? null,
    error_message: args.error_message ?? null,
  };
}

/* ------------------------------------------------------------------ */
/* Round 3 (#06 / #07 / #08) fixtures                                  */
/* ------------------------------------------------------------------ */

/** Provider catalogue mirroring the BE `ai.providers.list` catalog (crates/ai + contract vocab). */
export const AI_PROVIDERS: AiProviderInfo[] = [
  {
    id: 'openai',
    display_name: 'OpenAI',
    needs_model: true,
    needs_base_url: false,
    default_model: 'gpt-4o-mini',
  },
  {
    id: 'anthropic',
    display_name: 'Anthropic',
    needs_model: true,
    needs_base_url: false,
    default_model: 'claude-3-5-sonnet-latest',
  },
  {
    id: 'gemini',
    display_name: 'Google Gemini',
    needs_model: true,
    needs_base_url: false,
    default_model: 'gemini-2.0-flash',
  },
  {
    id: 'azure_openai',
    display_name: 'Azure OpenAI',
    needs_model: true,
    needs_base_url: true,
    default_model: null,
  },
  {
    id: 'openai_compatible',
    display_name: 'OpenAI uyumlu',
    needs_model: true,
    needs_base_url: true,
    default_model: null,
  },
];

export const AI_PROVIDER_MASK = '••••••••';

/** Mirrors BE `mask_key`: 8 bullets + last 4 chars (raw key never returned). */
export function maskApiKey(apiKey: string): string {
  return `${AI_PROVIDER_MASK}${apiKey.slice(-4)}`;
}

export function providerById(id: string): AiProviderInfo | null {
  return AI_PROVIDERS.find((provider) => provider.id === id) ?? null;
}

export function providerDisplayName(id: string): string {
  return providerById(id)?.display_name ?? id;
}

/* ------------------------------------------------------------------ */
/* Round 5 (#33) fixtures: local AI discovery (UX Ek-10)               */
/* ------------------------------------------------------------------ */

/** Fixed CLI allowlist order (BE `CliAgentId`: opencode, claude, codex, gemini). */
export const CLI_AGENT_ORDER: ReadonlyArray<CliAgentInfo['id']> = [
  'opencode',
  'claude',
  'codex',
  'gemini',
];

/** `ai.discover` sample `cli_agents`: opencode + claude installed; codex/gemini not found. */
export const MOCK_CLI_AGENTS: CliAgentInfo[] = [
  {
    id: 'opencode',
    display_name: 'opencode',
    found: true,
    binary_path: 'C:\\Users\\kullanici\\.bun\\bin\\opencode.exe',
  },
  {
    id: 'claude',
    display_name: 'claude',
    found: true,
    binary_path: 'C:\\Users\\kullanici\\AppData\\Roaming\\npm\\claude.cmd',
  },
  { id: 'codex', display_name: 'codex', found: false },
  { id: 'gemini', display_name: 'gemini', found: false },
];

/** Default reachable local endpoint: Ollama with three models (UX Ek-10). */
export const MOCK_LOCAL_OLLAMA: LocalEndpointInfo = {
  id: 'ollama',
  display_name: 'Ollama',
  base_url: 'http://127.0.0.1:11434/v1',
  models: ['llama3.2', 'qwen2.5-coder:7b', 'deepseek-r1:8b'],
};

/** Second endpoint for multi-row layout tests (injectable; not reachable by default). */
export const MOCK_LOCAL_LMSTUDIO: LocalEndpointInfo = {
  id: 'lmstudio',
  display_name: 'LM Studio',
  base_url: 'http://127.0.0.1:1234/v1',
  models: ['local-model'],
};

/** Fixed loopback candidates `connectLocal` accepts (BE `validate_local_base_url`). */
export const MOCK_LOCAL_CANDIDATES: ReadonlyArray<{
  id: string;
  display_name: string;
  base_url: string;
}> = [
  { id: 'ollama', display_name: 'Ollama', base_url: 'http://127.0.0.1:11434/v1' },
  { id: 'lmstudio', display_name: 'LM Studio', base_url: 'http://127.0.0.1:1234/v1' },
  { id: 'llamacpp', display_name: 'llama.cpp', base_url: 'http://127.0.0.1:8080/v1' },
  { id: 'vllm', display_name: 'vLLM', base_url: 'http://127.0.0.1:8000/v1' },
];

/** Connection labels for `ai.keyStatus` / `ai.keyStatus`-backed views. */
export function cliConnectionLabel(agent: string): string {
  return `CLI: ${agent} (kendi oturumu)`;
}

export function localConnectionLabel(displayName: string): string {
  return `Yerel model — ${displayName}`;
}

/** Last label segment of a file path (`OrderImportService.cs`). */
function fileNameOf(path: string): string {
  const idx = path.lastIndexOf('/');
  return idx >= 0 ? path.slice(idx + 1) : path;
}

/**
 * Deterministic E-13 context manifest (BE `FixPrepareAiResult.items` /
 * `not_sent`): only the finding summary + the matching file section (±20
 * lines, max 120), masked values only, and the explicit "not sent" list.
 */
export function buildAiContextManifest(finding: FindingDetail): {
  items: AiContextItem[];
  not_sent: string[];
} {
  const items: AiContextItem[] = [];
  const location = finding.location;
  const locationText =
    'file' in location
      ? `${location.file}:${location.start_line}`
      : 'url' in location
        ? location.url
        : `${location.package} ${location.version} (${location.ecosystem})`;
  items.push({
    key: 'finding',
    label: `Bulgu bilgisi: ${finding.cwe_id ?? finding.rule_id ?? 'bulgu'}, başlık, dosya yolu, satır`,
    kind: 'finding',
    bytes: 412,
    sha256: 'a'.repeat(64),
    preview: [
      `Başlık: ${finding.title}`,
      finding.cwe_id ? `CWE: ${finding.cwe_id}` : null,
      `Konum: ${locationText}`,
      finding.snippet_masked ? `Kesit (maskeli): ${finding.snippet_masked}` : null,
    ]
      .filter(Boolean)
      .join('\n'),
    truncated: false,
  });

  if ('file' in location) {
    const editedStart = Math.max(1, location.start_line - 20);
    const editedEnd = Math.min(editedStart + 40, location.end_line + 20);
    const lineCount = editedEnd - editedStart + 1;
    const previewLines: string[] = [
      `// ${fileNameOf(location.file)} (satır ${editedStart}–${editedEnd})`,
    ];
    if (editedStart < location.start_line) previewLines.push('// ...');
    previewLines.push(finding.snippet_masked ?? '// (kesit yok)');
    if (location.end_line < editedEnd) previewLines.push('// ...');
    items.push({
      key: 'file_section',
      label: `Dosya bölümü: ${fileNameOf(location.file)} satır ${editedStart}–${editedEnd} (${lineCount} satır)`,
      kind: 'file_section',
      bytes: 1229,
      sha256: 'b'.repeat(64),
      preview: previewLines.join('\n'),
      truncated: lineCount > 40,
    });
  } else if (finding.dependency) {
    items.push({
      key: 'dependency',
      label: `Bağımlılık bilgisi: ${locationText}`,
      kind: 'dependency',
      bytes: 256,
      sha256: 'c'.repeat(64),
      preview: `${finding.dependency.ecosystem}:${finding.dependency.name}@${finding.dependency.installed_version}`,
      truncated: false,
    });
  }

  return {
    items,
    not_sent: ['Projenin geri kalanı', 'Diğer dosyalar', 'Diğer bulgular'],
  };
}

/** Dependency findings map to their manifest file for the canned proposal. */
function proposalPath(finding: FindingDetail): string {
  if ('file' in finding.location) return finding.location.file;
  const eco = finding.dependency?.ecosystem?.toLowerCase() ?? '';
  if (eco === 'npm') return 'src/Siparis.Web/package.json';
  return 'src/Siparis.Api/Siparis.Api.csproj';
}

function findingCodeLines(finding: FindingDetail): { before: string[]; after: string[] } {
  if (finding.finding_id.startsWith('0193b7c4-9a01')) {
    // BinaryFormatter (CWE-502) — the UX worked example.
    return {
      before: [
        'using System.Runtime.Serialization.Formatters.Binary;',
        'var formatter = new BinaryFormatter();',
        'var obj = formatter.Deserialize(stream);',
        'return (Siparis)obj;',
      ],
      after: [
        'using System.Text.Json;',
        'var options = new JsonSerializerOptions',
        '{',
        '    TypeInfoResolver = new DefaultJsonTypeInfoResolver(),',
        '};',
        'var siparis = await JsonSerializer.DeserializeAsync<Siparis>(stream, options);',
        'return siparis;',
      ],
    };
  }
  if (finding.dependency) {
    const dep = finding.dependency;
    const current = dep.installed_version;
    const target = dep.recommended_version ?? dep.fixed_versions[0] ?? current;
    if (dep.ecosystem.toLowerCase() === 'npm') {
      return {
        before: [`"${dep.name}": "${current}"`],
        after: [`"${dep.name}": "${target}"`],
      };
    }
    return {
      before: [`<PackageReference Include="${dep.name}" Version="${current}" />`],
      after: [`<PackageReference Include="${dep.name}" Version="${target}" />`],
    };
  }
  const snippet = finding.snippet_masked ?? `// ${finding.title}`;
  const steps = finding.fix_guidance?.steps ?? [];
  const example = finding.fix_guidance?.safe_example;
  return {
    before: [snippet],
    after: example ? example.split('\n') : steps.length > 0 ? steps : ['// Düzeltme uygulandı'],
  };
}

/** Unified-diff text of the canned proposal (BE `FixFileItem.diff` is a string). */
function buildUnifiedDiff(before: string[], after: string[]): { diff: string; added: number; removed: number } {
  const lines = [
    ' // önceki bağlam',
    ...before.map((line) => `-${line}`),
    ...after.map((line) => `+${line}`),
    ' // sonraki bağlam',
  ];
  return { diff: lines.join('\n'), added: after.length, removed: before.length };
}

/**
 * Deterministic E-20 canned proposal for a finding, BE-shaped (`FixDetail`
 * from crates/contract): one file, `files[].diff` as unified diff text,
 * `summary_added` / `summary_removed`, guard result, base manifest.
 */
export function buildFixProposal(
  finding: FindingDetail,
  args: {
    fixId: string;
    sessionId: string;
    aiCallId: string;
    createdAt: string;
    testExpectationChange?: boolean;
    /** `ai_solve` (Çöz) | `ai_own_proposal` (Kendi önerimi uygula + AI), #09. */
    origin?: 'ai_solve' | 'ai_own_proposal';
    ownProposalText?: string | null;
    /** Overrides the canned summary (own-proposal fixes carry the user's instruction). */
    summary?: string;
  },
): FixDetail {
  const path = proposalPath(finding);
  const { before, after } = findingCodeLines(finding);
  const { diff, added, removed } = buildUnifiedDiff(before, after);
  const testChange = args.testExpectationChange === true;
  return {
    fix_id: args.fixId,
    session_id: args.sessionId,
    finding_id: finding.finding_id,
    ai_call_id: args.aiCallId,
    approval_id: null,
    origin: args.origin ?? 'ai_solve',
    state: 'proposed',
    summary: args.summary ?? finding.fix_guidance?.summary ?? 'Önerilen düzeltme',
    own_proposal_text: args.ownProposalText ?? null,
    files: [
      {
        path,
        change_type: 'modify',
        added,
        removed,
        is_test_file: testChange,
        diff,
      },
    ],
    summary_added: added,
    summary_removed: removed,
    guard_result: testChange ? 'expectation_requires_confirm' : 'ok',
    touches_tests: testChange,
    test_expectation_changed: testChange,
    base_manifest: [{ path, sha256: 'd'.repeat(64) }],
    snapshot_id: null,
    rescan_scan_id: null,
    rescan_outcome: null,
    created_at: args.createdAt,
    applied_at: null,
    reverted_at: null,
    invalidated_reason: null,
    root_cause: null,
    test_result_id: null,
    rerun_run_id: null,
    rerun_outcome: null,
    rerun_note: null,
  };
}

/** `approvals.payload_json` for `kind='fix_apply'` (mirrors core `cmd_fix_prepare_apply`). */
export function buildApprovalPayload(
  fix: FixDetail,
  finding: FindingDetail | null,
  requiresConfirmations: string[],
): Record<string, unknown> {
  return {
    kind: 'fix_apply',
    fix_id: fix.fix_id,
    session_id: fix.session_id,
    finding: finding
      ? {
          finding_id: finding.finding_id,
          rule_id: finding.rule_id,
          title: finding.title,
          severity: finding.severity,
          location: finding.location,
        }
      : null,
    summary: fix.summary,
    files: fix.files,
    summary_added: fix.summary_added,
    summary_removed: fix.summary_removed,
    guard_result: fix.guard_result,
    touches_tests: fix.touches_tests,
    requires_confirmations: requiresConfirmations,
    base_manifest: fix.base_manifest,
    ...(fix.own_proposal_text ? { own_proposal_text: fix.own_proposal_text } : {}),
    reversibility:
      'Geri alınabilir: uygulamadan önce geri dönüş noktası oluşturulur; tek işlemle geri alabilirsiniz.',
  };
}

/* ------------------------------------------------------------------ */
/* Round 8 (#14/#16): AI generated test files + failed-test fix (mock) */
/* ------------------------------------------------------------------ */

/** Deterministic 64-hex stand-in hash (mock only; same shape as MockTransport.mockSha256). */
export function fixtureSha(text: string): string {
  let hash = 0x811c9dc5;
  let out = '';
  for (let round = 0; round < 4; round += 1) {
    for (let i = 0; i < text.length + round; i += 1) {
      const code = text.charCodeAt(i % Math.max(text.length, 1)) + round + i;
      hash ^= code & 0xff;
      hash = Math.imul(hash, 0x01000193) >>> 0;
    }
    out += hash.toString(16).padStart(8, '0');
  }
  return out.repeat(2).slice(0, 64);
}

function ident(value: string): string {
  const cleaned = value.replace(/[^A-Za-z0-9]+/g, '_').replace(/^_+|_+$/g, '');
  return cleaned === '' ? 'Kok' : cleaned;
}

function capitalize(value: string): string {
  return value === '' ? value : value.charAt(0).toUpperCase() + value.slice(1).toLowerCase();
}

function moduleTypeName(moduleName: string): string {
  const segment = moduleName.includes('/') ? moduleName.slice(moduleName.lastIndexOf('/') + 1) : moduleName;
  const cleaned = segment.replace(/[^A-Za-z0-9_]/g, '');
  return cleaned === '' ? 'Module' : cleaned;
}

function newGeneratedFile(path: string, lines: string[]): GeneratedTestFile {
  const content = lines.join('\n');
  return {
    path,
    change_type: 'add',
    is_new: true,
    content_sha256: fixtureSha(content),
    content,
    diff: lines.map((line) => `+${line}`).join('\n'),
    expectation_changed: false,
  };
}

const GENERATED_CSPROJ = 'tests/Siparis.Api.Tests/Siparis.Api.Tests.csproj';
const GENERATED_ENDPOINT_FILE = 'tests/Siparis.Api.Tests/Generated/ApiEndpointTests.cs';
const GENERATED_MODULE_FILE = 'tests/Siparis.Api.Tests/Generated/ModuleTests.cs';

/**
 * Deterministic generated test files for a selection: one new API test file
 * (when endpoints are selected), one new module test file (when modules are
 * selected) and a modified test `.csproj` that compiles them. New files carry
 * their full content; the modified project file carries a unified diff.
 */
export function buildGeneratedTestFiles(selection: TestGenerateSelection): GeneratedTestFile[] {
  const endpoints = selection.endpoints ?? [];
  const modules = selection.modules ?? [];
  const envUrl = selection.test_env_url ?? 'http://localhost:5000';
  const files: GeneratedTestFile[] = [];
  const compileLines: string[] = [];

  if (endpoints.length > 0) {
    const lines: string[] = [
      'using System.Net.Http;',
      'using Xunit;',
      '',
      'namespace Siparis.Api.Tests.Generated;',
      '',
      'public class ApiEndpointTests',
      '{',
      `    private static readonly HttpClient Client = new() { BaseAddress = new Uri("${envUrl}") };`,
    ];
    for (const endpoint of endpoints) {
      const method = endpoint.method.toUpperCase();
      const testName = `${capitalize(method)}_${ident(endpoint.path)}_Donus_Doner`;
      lines.push(
        '',
        '    [Fact]',
        `    public async Task ${testName}()`,
        '    {',
        `        using var request = new HttpRequestMessage(new HttpMethod("${method}"), "${endpoint.path}");`,
        '        var response = await Client.SendAsync(request);',
        '        response.EnsureSuccessStatusCode();',
        '    }',
      );
    }
    lines.push('}');
    files.push(newGeneratedFile(GENERATED_ENDPOINT_FILE, lines));
    compileLines.push('<Compile Include="Generated\\ApiEndpointTests.cs" />');
  }

  if (modules.length > 0) {
    const lines: string[] = [
      'using Xunit;',
      '',
      'namespace Siparis.Api.Tests.Generated;',
      '',
      'public class ModuleTests',
      '{',
    ];
    for (const module of modules) {
      const typeName = moduleTypeName(module.name);
      lines.push(
        '',
        '    [Fact]',
        `    public void ${ident(typeName)}_Tur_Doner()`,
        '    {',
        `        var type = typeof(${typeName});`,
        '        Assert.NotNull(type);',
        '    }',
      );
    }
    lines.push('}');
    files.push(newGeneratedFile(GENERATED_MODULE_FILE, lines));
    compileLines.push('<Compile Include="Generated\\ModuleTests.cs" />');
  }

  const beforeLines = [
    '<Project Sdk="Microsoft.NET.Sdk">',
    '  <PropertyGroup>',
    '    <TargetFramework>net10.0</TargetFramework>',
    '    <IsTestProject>true</IsTestProject>',
    '  </PropertyGroup>',
    '  <ItemGroup>',
    '    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.12.0" />',
    '    <PackageReference Include="xunit" Version="2.9.2" />',
    '  </ItemGroup>',
    '</Project>',
  ];
  const addedLines = [
    '  <ItemGroup>',
    ...compileLines.map((line) => `    ${line}`),
    '  </ItemGroup>',
  ];
  const afterLines = [...beforeLines.slice(0, -1), ...addedLines, '</Project>'];
  const csprojAfter = afterLines.join('\n');
  const csprojDiff = [
    ...beforeLines.slice(-2, -1).map((line) => ` ${line}`),
    ...addedLines.map((line) => `+${line}`),
    ' </Project>',
  ].join('\n');
  files.push({
    path: GENERATED_CSPROJ,
    change_type: 'modify',
    is_new: false,
    content_sha256: fixtureSha(csprojAfter),
    content: csprojAfter,
    diff: csprojDiff,
    expectation_changed: false,
  });
  return files;
}

/** Deterministic generated-test run plan: one passing generated test per selected item. */
export function buildGeneratedRunPlan(selection: TestGenerateSelection): MockTestPlanItem[] {
  const plan: MockTestPlanItem[] = [];
  for (const endpoint of selection.endpoints ?? []) {
    const method = endpoint.method.toUpperCase();
    const testName = `${capitalize(method)}_${ident(endpoint.path)}_Donus_Doner`;
    plan.push({
      test_key: `Siparis.Api.Tests.Generated.ApiEndpointTests.${testName}`,
      name: `${method} ${endpoint.path} döner`,
      outcome: 'passed',
      duration_ms: 18,
    });
  }
  for (const module of selection.modules ?? []) {
    const typeName = moduleTypeName(module.name);
    plan.push({
      test_key: `Siparis.Api.Tests.Generated.ModuleTests.${ident(typeName)}_Tur_Doner`,
      name: `${typeName} türü yüklenir`,
      outcome: 'passed',
      duration_ms: 9,
    });
  }
  return plan;
}

export type MockTestFixGuard = 'ok' | 'expectation' | 'blocked';

export interface MockTestFixPayload {
  detail: FixDetail;
  filePath: string;
  fileBefore: string;
  fileAfter: string;
}

const TEST_FIX_FILE = 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs';
const TEST_FIX_SERVICE_FILE = TEST_FIX_SERVICE_PATH;

const TEST_FIX_TEST_BEFORE = [
  'public class OrderImportServiceTests',
  '{',
  '    [Fact]',
  '    public async Task Import_Json_Dosyasi_Siparis_Uretir()',
  '    {',
  '        var response = await _client.PostAsync("/api/siparisler/ice-aktar", content);',
  '        Assert.Equal(201, response.StatusCode);',
  '    }',
  '}',
].join('\n');

/**
 * Deterministic failed-test fix proposal for a test result:
 *  - `ok`: fixes the production service status code (201) — guard `ok`;
 *  - `expectation`: changes the test's expected status 201 → 400 — guard
 *    `expectation_requires_confirm` (separate checkbox + report item);
 *  - `blocked`: skips/renames the test — guard `blocked_test_removal_or_skip`
 *    (not applicable; only [Vazgeç]).
 */
export function buildTestFixProposal(args: {
  fixId: string;
  sessionId: string;
  aiCallId: string;
  testResultId: string;
  testName: string;
  guard: MockTestFixGuard;
  createdAt: string;
}): MockTestFixPayload {
  if (args.guard === 'expectation') {
    const after = TEST_FIX_TEST_BEFORE.replace('Assert.Equal(201,', 'Assert.Equal(400,');
    const diff = [
      '     public async Task Import_Json_Dosyasi_Siparis_Uretir()',
      '     {',
      '         var response = await _client.PostAsync("/api/siparisler/ice-aktar", content);',
      '-        Assert.Equal(201, response.StatusCode);',
      '+        Assert.Equal(400, response.StatusCode);',
      '     }',
    ].join('\n');
    return {
      detail: {
        fix_id: args.fixId,
        session_id: args.sessionId,
        finding_id: null,
        ai_call_id: args.aiCallId,
        approval_id: null,
        origin: 'ai_test_fix',
        state: 'proposed',
        summary: `${args.testName}: beklenen değer 201 → 400`,
        files: [
          {
            path: TEST_FIX_FILE,
            change_type: 'modify',
            added: 1,
            removed: 1,
            is_test_file: true,
            diff,
          },
        ],
        summary_added: 1,
        summary_removed: 1,
        guard_result: 'expectation_requires_confirm',
        touches_tests: true,
        test_expectation_changed: true,
        base_manifest: [{ path: TEST_FIX_FILE, sha256: fixtureSha(TEST_FIX_TEST_BEFORE) }],
        snapshot_id: null,
        rescan_scan_id: null,
        rescan_outcome: null,
        created_at: args.createdAt,
        applied_at: null,
        reverted_at: null,
        invalidated_reason: null,
        own_proposal_text: null,
        root_cause: `${args.testName} başarısız: Test gövdesi 201 bekliyor; servis hatalı girdi için 400 döndürüyor. Öneri testin beklenen değerini 201 → 400 olarak değiştiriyor.`,
        test_result_id: args.testResultId,
        rerun_run_id: null,
        rerun_outcome: null,
        rerun_note: null,
      },
      filePath: TEST_FIX_FILE,
      fileBefore: TEST_FIX_TEST_BEFORE,
      fileAfter: after,
    };
  }

  if (args.guard === 'blocked') {
    const after = TEST_FIX_TEST_BEFORE.replace(
      '    [Fact]\n    public async Task Import_Json_Dosyasi_Siparis_Uretir()',
      '    [Fact(Skip = "geçici olarak atlandı")]\n    public async Task Import_Json_Dosyasi_Siparis_Uretir_Atlandi()',
    );
    const diff = [
      ' public class OrderImportServiceTests',
      ' {',
      '-    [Fact]',
      '-    public async Task Import_Json_Dosyasi_Siparis_Uretir()',
      '+    [Fact(Skip = "geçici olarak atlandı")]',
      '+    public async Task Import_Json_Dosyasi_Siparis_Uretir_Atlandi()',
      '     {',
      '         var response = await _client.PostAsync("/api/siparisler/ice-aktar", content);',
      '         Assert.Equal(201, response.StatusCode);',
    ].join('\n');
    return {
      detail: {
        fix_id: args.fixId,
        session_id: args.sessionId,
        finding_id: null,
        ai_call_id: args.aiCallId,
        approval_id: null,
        origin: 'ai_test_fix',
        state: 'proposed',
        summary: `${args.testName}: öneri testi atlıyor`,
        files: [
          {
            path: TEST_FIX_FILE,
            change_type: 'modify',
            added: 2,
            removed: 2,
            is_test_file: true,
            diff,
          },
        ],
        summary_added: 2,
        summary_removed: 2,
        guard_result: 'blocked_test_removal_or_skip',
        touches_tests: true,
        test_expectation_changed: false,
        base_manifest: [{ path: TEST_FIX_FILE, sha256: fixtureSha(TEST_FIX_TEST_BEFORE) }],
        snapshot_id: null,
        rescan_scan_id: null,
        rescan_outcome: null,
        created_at: args.createdAt,
        applied_at: null,
        reverted_at: null,
        invalidated_reason: null,
        own_proposal_text: null,
        root_cause: `${args.testName} başarısız: Öneri testi atlıyor; Duyarga testleri onayınız olmadan silemez veya atlayamaz.`,
        test_result_id: args.testResultId,
        rerun_run_id: null,
        rerun_outcome: null,
        rerun_note: null,
      },
      filePath: TEST_FIX_FILE,
      fileBefore: TEST_FIX_TEST_BEFORE,
      fileAfter: after,
    };
  }

  const after = TEST_FIX_SERVICE_BEFORE.replace('StatusCode(500)', 'StatusCode(201)');
  const diff = [
    ' public async Task<IActionResult> Import(ImportRequest request)',
    ' {',
    '     var order = _mapper.Map<Siparis>(request);',
    '     await _repository.AddAsync(order);',
    '-    return StatusCode(500);',
    '+    return StatusCode(201);',
    ' }',
  ].join('\n');
  return {
    detail: {
      fix_id: args.fixId,
      session_id: args.sessionId,
      finding_id: null,
      ai_call_id: args.aiCallId,
      approval_id: null,
      origin: 'ai_test_fix',
      state: 'proposed',
      summary: `${args.testName}: hatalı 500 durum kodu 201 olarak düzeltiliyor`,
      files: [
        {
          path: TEST_FIX_SERVICE_FILE,
          change_type: 'modify',
          added: 1,
          removed: 1,
          is_test_file: false,
          diff,
        },
      ],
      summary_added: 1,
      summary_removed: 1,
      guard_result: 'ok',
      touches_tests: false,
      test_expectation_changed: false,
      base_manifest: [{ path: TEST_FIX_SERVICE_FILE, sha256: fixtureSha(TEST_FIX_SERVICE_BEFORE) }],
      snapshot_id: null,
      rescan_scan_id: null,
      rescan_outcome: null,
      created_at: args.createdAt,
      applied_at: null,
      reverted_at: null,
      invalidated_reason: null,
      own_proposal_text: null,
      root_cause: `${args.testName} başarısız: Sipariş içe aktarma servisi başarılı kayıtta 500 döndürüyor; beklenen 201. Hatalı durum kodu 201 olarak düzeltiliyor.`,
      test_result_id: args.testResultId,
      rerun_run_id: null,
      rerun_outcome: null,
      rerun_note: null,
    },
    filePath: TEST_FIX_SERVICE_FILE,
    fileBefore: TEST_FIX_SERVICE_BEFORE,
    fileAfter: after,
  };
}

/* ------------------------------------------------------------------ */
/* Round 10 (#18/#19/#20): package inventory, update, update fix mock   */
/* ------------------------------------------------------------------ */

export type MockPackageInventoryPreset =
  | 'dotnet_angular'
  | 'sdk_missing'
  | 'sdk_mismatch'
  | 'empty'
  | 'dotnet_only'
  | 'npm_only';

/** Round 10: deterministic package-update outcomes for E-28 tests / preview. */
export type MockPackageUpdateOutcome =
  | 'verified'
  | 'verified_no_tests'
  | 'unverified_build'
  | 'unverified_test'
  | 'unverified_skipped'
  | 'failed'
  | 'cancelled';

/** Round 10: deterministic post-update AI fix proposal variants (E-29). */
export type MockPackageFixGuard = 'ok' | 'expectation' | 'blocked';

const SIPAIRS_CSPROJ = 'src/Siparis.Api/Siparis.Api.csproj';
const SIPAIRS_SERVICE_FILE = 'src/Siparis.Api/Services/OrderJsonMapper.cs';
const SIPAIRS_SERVICE_UPDATE_BEFORE = [
  'public sealed class OrderImportService',
  '{',
  '    public ImportResult Import(string json)',
  '    {',
  '        var payload = JObject.Parse(json);',
  '        var order = payload.ToObject<OrderDto>();',
  '        return ImportResult.Ok(order);',
  '    }',
  '}',
].join('\n');
const SIPAIRS_SERVICE_UPDATE_AFTER = [
  'public sealed class OrderImportService',
  '{',
  '    private static readonly JsonSerializerOptions JsonOptions = new(JsonSerializerDefaults.Web);',
  '',
  '    public ImportResult Import(string json)',
  '    {',
  '        var payload = JsonSerializer.Deserialize<OrderDto>(json, JsonOptions);',
  '        return ImportResult.Ok(payload);',
  '    }',
  '}',
].join('\n');

function packageAdvisory(args: {
  osvId: string;
  cveIds: string[];
  summary: string;
  severity: PackageInventoryItem['advisories'][number]['severity'];
  cvssScore: number | null;
  cvssVector?: string | null;
  kev: boolean | null;
  epssScore: number | null;
  fixedVersions: string[];
}): PackageInventoryItem['advisories'][number] {
  return {
    id: `adv-${args.osvId}`,
    osv_id: args.osvId,
    aliases: [...args.cveIds],
    cve_ids: [...args.cveIds],
    summary: args.summary,
    severity: args.severity,
    severity_source: args.cvssScore !== null ? 'cvss' : 'unknown',
    ...(args.cvssScore !== null ? { cvss_score: args.cvssScore } : {}),
    ...(args.cvssVector ? { cvss_vector: args.cvssVector } : {}),
    kev: args.kev,
    ...(args.epssScore !== null ? { epss_score: args.epssScore } : {}),
    fixed_versions: [...args.fixedVersions],
    kb_snapshot_version: KB_SNAPSHOT_VERSION,
    knowledge: 'known',
  };
}

function dotnetPackageItems(): PackageInventoryItem[] {
  const newtonsoftAdvisory = packageAdvisory({
    osvId: 'GHSA-5crp-9r3c-p9vr',
    cveIds: ['CVE-2024-21907'],
    summary: "Newtonsoft.Json 13.0.1 öncesi yüksek bellek tüketimine yol açan derin iç içe JSON (DoS).",
    severity: 'high',
    cvssScore: 7.5,
    cvssVector: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H',
    kev: false,
    epssScore: 0.004,
    fixedVersions: ['13.0.1'],
  });
  return [
    {
      id: 'inv-item-dotnet-newtonsoft',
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
      source_file: SIPAIRS_CSPROJ,
      dependency_kind: 'PackageReference',
      knowledge: 'known',
      advisories: [newtonsoftAdvisory],
    },
    {
      id: 'inv-item-dotnet-sqlclient',
      ecosystem: 'nuget',
      name: 'Microsoft.Data.SqlClient',
      installed_version: '5.1.1',
      requested_range: '5.1.1',
      is_direct: true,
      is_dev: false,
      latest_version: '5.1.6',
      latest_source: 'registry',
      proposed_version: '5.1.6',
      update_type: 'patch',
      is_outdated: true,
      advisory_count: 0,
      source_file: SIPAIRS_CSPROJ,
      dependency_kind: 'PackageReference',
      knowledge: 'known',
      advisories: [],
    },
    {
      id: 'inv-item-dotnet-system-text-json',
      ecosystem: 'nuget',
      name: 'System.Text.Json',
      installed_version: '8.0.0',
      requested_range: '8.0.0',
      is_direct: true,
      is_dev: false,
      latest_version: '8.0.5',
      latest_source: 'kb',
      proposed_version: '8.0.5',
      update_type: 'patch',
      is_outdated: true,
      advisory_count: 0,
      source_file: SIPAIRS_CSPROJ,
      dependency_kind: 'PackageReference',
      knowledge: 'unknown',
      advisories: [],
    },
    {
      id: 'inv-item-dotnet-serilog',
      ecosystem: 'nuget',
      name: 'Serilog',
      installed_version: '3.1.1',
      requested_range: '3.1.1',
      is_direct: true,
      is_dev: false,
      latest_version: '4.0.0',
      latest_source: 'registry',
      proposed_version: '3.1.2',
      update_type: 'patch',
      is_outdated: true,
      advisory_count: 0,
      source_file: SIPAIRS_CSPROJ,
      dependency_kind: 'PackageReference',
      knowledge: 'known',
      advisories: [],
    },
  ];
}

function npmPackageItems(): PackageInventoryItem[] {
  const lodashAdvisory = packageAdvisory({
    osvId: 'GHSA-p6mc-m468-83gw',
    cveIds: ['CVE-2020-8203'],
    summary: 'lodash zipObjectDeep prototip kirliliğine (prototype pollution) yol açıyor.',
    severity: 'high',
    cvssScore: 7.4,
    cvssVector: 'CVSS:3.1/AV:N/AC:H/PR:N/UI:N/S:U/C:N/I:H/A:N',
    kev: null,
    epssScore: null,
    fixedVersions: ['4.17.19'],
  });
  const devkitAdvisory = packageAdvisory({
    osvId: 'GHSA-7h2x-4v3q-9c2m',
    cveIds: ['CVE-2024-12345'],
    summary: '@angular-devkit/build-angular geliştirme sunucusunda uzaktan kod çalıştırma.',
    severity: 'critical',
    cvssScore: 9.8,
    cvssVector: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H',
    kev: true,
    epssScore: 0.45,
    fixedVersions: ['16.2.14'],
  });
  return [
    {
      id: 'inv-item-npm-angular-core',
      ecosystem: 'npm',
      name: '@angular/core',
      installed_version: '16.2.0',
      requested_range: '^16.2.0',
      is_direct: true,
      is_dev: false,
      latest_version: '17.3.12',
      latest_source: 'registry',
      proposed_version: '17.3.12',
      update_type: 'major',
      is_outdated: true,
      advisory_count: 0,
      source_file: 'package.json',
      dependency_kind: 'dependencies',
      knowledge: 'known',
      advisories: [],
    },
    {
      id: 'inv-item-npm-lodash',
      ecosystem: 'npm',
      name: 'lodash',
      installed_version: '4.17.15',
      requested_range: '4.17.15',
      is_direct: true,
      is_dev: false,
      latest_version: '4.17.21',
      latest_source: 'registry',
      proposed_version: '4.17.21',
      update_type: 'patch',
      is_outdated: true,
      advisory_count: 1,
      source_file: 'package.json',
      dependency_kind: 'dependencies',
      knowledge: 'known',
      advisories: [lodashAdvisory],
    },
    {
      id: 'inv-item-npm-devkit',
      ecosystem: 'npm',
      name: '@angular-devkit/build-angular',
      installed_version: '16.2.0',
      requested_range: '^16.2.0',
      is_direct: true,
      is_dev: true,
      latest_version: '16.2.14',
      latest_source: 'registry',
      proposed_version: '16.2.14',
      update_type: 'patch',
      is_outdated: true,
      advisory_count: 1,
      source_file: 'package.json',
      dependency_kind: 'devDependencies',
      knowledge: 'known',
      advisories: [devkitAdvisory],
    },
    {
      id: 'inv-item-npm-tslib',
      ecosystem: 'npm',
      name: 'tslib',
      installed_version: '2.6.2',
      requested_range: '^2.6.2',
      is_direct: true,
      is_dev: false,
      latest_version: '2.6.2',
      latest_source: 'registry',
      update_type: 'none',
      is_outdated: false,
      advisory_count: 0,
      source_file: 'package.json',
      dependency_kind: 'dependencies',
      knowledge: 'known',
      advisories: [],
    },
  ];
}

/**
 * Deterministic package inventory for the sample workspace (.NET 8 + Angular 16):
 *  - .NET: Newtonsoft.Json (major + CVE/KEV: hayır/EPSS %0,4), Microsoft.Data.SqlClient
 *    (patch, out of date), System.Text.Json (patch via KB, knowledge unknown),
 *    Serilog (patch).
 *  - Angular: @angular/core (major), lodash (patch + CVE with KEV/EPSS unknown),
 *    @angular-devkit/build-angular (patch + critical CVE with KEV + EPSS %45,0),
 *    tslib (up to date).
 * SDK guidance: ok / missing / mismatch presets are selected by the caller.
 */
export function buildPackageInventory(args: {
  inventoryId: string;
  sessionId: string;
  workspaceId: string;
  createdAt: string;
  preset?: MockPackageInventoryPreset;
}): PackageInventory {
  const preset = args.preset ?? 'dotnet_angular';
  const dotnetItems =
    preset === 'empty' || preset === 'npm_only' ? [] : dotnetPackageItems();
  const npmItems = preset === 'empty' || preset === 'dotnet_only' ? [] : npmPackageItems();
  const items = [...dotnetItems, ...npmItems];
  const hasDotnet = preset !== 'empty' && preset !== 'npm_only';
  const hasAngular = preset !== 'empty' && preset !== 'dotnet_only';
  let sdkGuidance: PackageInventory['sdk_guidance'] = {
    status: 'ok',
    message: 'Proje .NET 8.0 istiyor; makinede SDK 8.0.404 kurulu.',
  };
  let dotnetSdk: PackageInventory['dotnet_sdk'] = { installed_sdks: [], installed_runtimes: [] };
  if (hasDotnet) {
    if (preset === 'sdk_missing') {
      dotnetSdk = {
        global_json_pin: '8.0.404',
        installed_sdks: ['9.0.100 [C:\\Program Files\\dotnet\\sdk]'],
        installed_runtimes: ['Microsoft.NETCore.App 9.0.0 [C:\\Program Files\\dotnet]'],
      };
      sdkGuidance = {
        status: 'missing',
        message: 'Proje .NET 8.0 istiyor; bu makinede .NET 8 SDK bulunamadı.',
        guidance: ".NET 8 SDK'yı kurun veya güncelleyin.",
      };
    } else if (preset === 'sdk_mismatch') {
      dotnetSdk = {
        global_json_pin: '8.0.404',
        installed_sdks: ['8.0.404 [C:\\Program Files\\dotnet\\sdk]'],
        installed_runtimes: ['Microsoft.NETCore.App 8.0.4 [C:\\Program Files\\dotnet]'],
      };
      sdkGuidance = {
        status: 'mismatch',
        message: 'Proje .NET 8.0.8 istiyor; bu makinede 8.0.404 var.',
        guidance: ".NET 8 SDK'yı kurun veya güncelleyin.",
      };
    } else {
      dotnetSdk = {
        global_json_pin: '8.0.404',
        installed_sdks: ['8.0.404 [C:\\Program Files\\dotnet\\sdk]', '9.0.100 [C:\\Program Files\\dotnet\\sdk]'],
        installed_runtimes: [
          'Microsoft.NETCore.App 8.0.8 [C:\\Program Files\\dotnet]',
          'Microsoft.AspNetCore.App 8.0.8 [C:\\Program Files\\dotnet]',
        ],
      };
      sdkGuidance = {
        status: 'ok',
        message: 'Proje .NET 8.0 istiyor; makinede SDK 8.0.404 kurulu.',
      };
    }
  }
  return {
    id: args.inventoryId,
    session_id: args.sessionId,
    workspace_id: args.workspaceId,
    state: 'complete',
    dotnet_tfm: hasDotnet ? [{ project: SIPAIRS_CSPROJ, tfms: ['net8.0'] }] : [],
    dotnet_sdk: dotnetSdk,
    sdk_guidance: sdkGuidance,
    ...(hasAngular ? { angular_version: '16.2.0' } : {}),
    lockfiles: [
      ...(hasDotnet ? [SIPAIRS_CSPROJ, 'packages.lock.json'] : []),
      ...(hasAngular ? ['package.json', 'package-lock.json'] : []),
    ],
    summary: {
      total_items: items.length,
      vuln_items: items.filter((item) => item.advisory_count > 0).length,
      outdated_items: items.filter(
        (item) =>
          item.proposed_version !== undefined &&
          item.proposed_version !== item.installed_version &&
          item.update_type !== 'none',
      ).length,
    },
    created_at: args.createdAt,
    items,
  };
}

/** Deterministic plan steps shown in E-27 (labels come from the payload). */
export const PACKAGE_APPROVAL_STEPS: readonly string[] = [
  'Geri dönüş noktası',
  'Bağımlılık dosyaları',
  'Geri yükleme',
  'Derleme',
  'Mevcut testler',
  'Sonuç',
];

/** Files edited for a package update: csproj (+lock) for NuGet, package.json (+lock) for npm. */
export function packageUpdateFiles(
  items: readonly Pick<PackageUpdatePlanItem, 'ecosystem'>[],
): PackageUpdatePlanFile[] {
  const files: PackageUpdatePlanFile[] = [];
  const hasNuget = items.some((item) => item.ecosystem === 'nuget');
  const hasNpm = items.some((item) => item.ecosystem === 'npm');
  if (hasNuget) {
    files.push({ path: SIPAIRS_CSPROJ, change_type: 'modify' });
    files.push({ path: 'packages.lock.json', change_type: 'modify' });
  }
  if (hasNpm) {
    files.push({ path: 'package.json', change_type: 'modify' });
    files.push({ path: 'package-lock.json', change_type: 'modify' });
  }
  return files;
}

/**
 * Deterministic unified diff for a package update (one section per changed
 * dependency file) — used by E-28's B-02 diff viewer and the report.
 */
export function buildPackageUpdateDiff(items: readonly PackageUpdatePlanItem[]): string {
  const sections: string[] = [];
  const nuget = items.filter((item) => item.ecosystem === 'nuget');
  const npm = items.filter((item) => item.ecosystem === 'npm');
  if (nuget.length > 0) {
    const removedLines = nuget.map(
      (item) =>
        `    <PackageReference Include="${item.package}" Version="${item.from_version ?? '0.0.0'}" />`,
    );
    const addedLines = nuget.map(
      (item) =>
        `    <PackageReference Include="${item.package}" Version="${item.to_version}" />`,
    );
    const body = (sign: string, lines: string[]): string[] => lines.map((line) => `${sign}${line}`);
    sections.push(
      [
        `--- a/${SIPAIRS_CSPROJ}`,
        `+++ b/${SIPAIRS_CSPROJ}`,
        `@@ -1,${removedLines.length + 2} +1,${addedLines.length + 2} @@`,
        ' <Project Sdk="Microsoft.NET.Sdk.Web">',
        '   <ItemGroup>',
        ...body('-', removedLines),
        ...body('+', addedLines),
        '   </ItemGroup>',
        '</Project>',
      ].join('\n'),
    );
    sections.push(
      [
        '--- a/packages.lock.json',
        '+++ b/packages.lock.json',
        '@@ -1,4 +1,4 @@',
        '-      "resolved": "' + (nuget[0]?.from_version ?? '0.0.0') + '"',
        '+      "resolved": "' + (nuget[0]?.to_version ?? '0.0.0') + '"',
        '     }',
      ].join('\n'),
    );
  }
  if (npm.length > 0) {
    const removedJson = npm.map(
      (item) => `    "${item.package}": "${item.from_version ?? '0.0.0'}",`,
    );
    const addedJson = npm.map((item) => `    "${item.package}": "${item.to_version}",`);
    sections.push(
      [
        '--- a/package.json',
        '+++ b/package.json',
        '@@ -1,4 +1,4 @@',
        '   "dependencies": {',
        ...removedJson.map((line) => `-${line}`),
        ...addedJson.map((line) => `+${line}`),
        '   }',
      ].join('\n'),
    );
    sections.push(
      [
        '--- a/package-lock.json',
        '+++ b/package-lock.json',
        '@@ -1,4 +1,4 @@',
        '-    "version": "' + (npm[0]?.from_version ?? '0.0.0') + '"',
        '+    "version": "' + (npm[0]?.to_version ?? '0.0.0') + '"',
      ].join('\n'),
    );
  }
  return sections.join('\n');
}

export function buildPackageApprovalPayload(args: {
  updateId: string;
  inventoryId: string;
  items: PackageUpdatePlanItem[];
  files: PackageUpdatePlanFile[];
  hasMajor: boolean;
}): PackageUpdateApprovalPayload {
  return {
    update_id: args.updateId,
    inventory_id: args.inventoryId,
    items: args.items,
    files: args.files,
    has_major: args.hasMajor,
    steps: [...PACKAGE_APPROVAL_STEPS],
    reversibility_note:
      'Geri alınabilir: güncelleme öncesi geri dönüş noktası oluşturulur; tek işlemle geri dönebilirsiniz.',
    statements: [
      'Yalnız listelenen paketler ve bağımlılık dosyaları değişir; başka dosyaya dokunulmaz.',
      'Güncelleme öncesi geri dönüş noktası oluşturulur; tek işlemle geri dönebilirsiniz.',
    ],
  };
}

export const PACKAGE_FIX_SERVICE_FILE = SIPAIRS_SERVICE_FILE;
export const PACKAGE_FIX_SERVICE_BEFORE = SIPAIRS_SERVICE_UPDATE_BEFORE;
export const PACKAGE_FIX_SERVICE_AFTER = SIPAIRS_SERVICE_UPDATE_AFTER;

/**
 * Deterministic post-update AI fix proposal (`origin = ai_update_fix`):
 *  - ok: OrderImportService switched to System.Text.Json (1 file);
 *  - expectation: also edits a test expectation (requires a confirmation);
 *  - blocked: tries to remove a test (guard blocks; never applicable).
 */
export function buildPackageFixProposal(args: {
  fixId: string;
  sessionId: string;
  aiCallId: string;
  updateId: string;
  createdAt: string;
  guard: MockPackageFixGuard;
}): {
  detail: FixDetail;
  filePath: string;
  fileBefore: string;
  fileAfter: string;
} {
  const { diff, added, removed } = buildUnifiedDiff(
    SIPAIRS_SERVICE_UPDATE_BEFORE.split('\n'),
    SIPAIRS_SERVICE_UPDATE_AFTER.split('\n'),
  );
  const guardResult =
    args.guard === 'blocked'
      ? 'blocked_test_removal_or_skip'
      : args.guard === 'expectation'
        ? 'expectation_requires_confirm'
        : 'ok';
  const files: FixDetail['files'] =
    args.guard === 'blocked'
      ? [
          {
            path: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
            change_type: 'modify',
            added: 0,
            removed: 14,
            is_test_file: true,
            diff: [
              '--- a/tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
              '+++ b/tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
              '@@ -1,14 +1,0 @@',
              '-    [Fact]',
              '-    public async Task Import_Json_Dosyasi_Siparis_Uretir()',
              '-    {',
              '-        var response = await _client.PostAsync("/api/siparisler/ice-aktar", content);',
              '-        Assert.Equal(201, response.StatusCode);',
              '-    }',
            ].join('\n'),
          },
        ]
      : args.guard === 'expectation'
        ? [
            {
              path: SIPAIRS_SERVICE_FILE,
              change_type: 'modify',
              added,
              removed,
              is_test_file: false,
              diff,
            },
            {
              path: 'tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
              change_type: 'modify',
              added: 1,
              removed: 1,
              is_test_file: true,
              diff: [
                '--- a/tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
                '+++ b/tests/Siparis.Api.Tests/OrderImportServiceTests.cs',
                '@@ -45,3 +45,3 @@',
                '-        Assert.Equal(201, response.StatusCode);',
                '+        Assert.Equal(200, response.StatusCode);',
                '     }',
              ].join('\n'),
            },
          ]
        : [
            {
              path: SIPAIRS_SERVICE_FILE,
              change_type: 'modify',
              added,
              removed,
              is_test_file: false,
              diff,
            },
          ];
  const detail: FixDetail = {
    fix_id: args.fixId,
    session_id: args.sessionId,
    finding_id: null,
    ai_call_id: args.aiCallId,
    approval_id: null,
    origin: 'ai_update_fix',
    state: 'proposed',
    summary: 'Newtonsoft.Json 13.x sonrası JObject.ToObject yerine System.Text.Json kullanılıyor',
    files,
    summary_added: files.reduce((sum, f) => sum + f.added, 0),
    summary_removed: files.reduce((sum, f) => sum + f.removed, 0),
    guard_result: guardResult,
    touches_tests: args.guard !== 'ok',
    test_expectation_changed: args.guard === 'expectation',
    base_manifest: files.map((f) => ({
      path: f.path,
      sha256: fixtureSha(
        f.path === SIPAIRS_SERVICE_FILE ? SIPAIRS_SERVICE_UPDATE_BEFORE : 'test-source',
      ),
    })),
    snapshot_id: null,
    rescan_scan_id: null,
    rescan_outcome: null,
    created_at: args.createdAt,
    applied_at: null,
    reverted_at: null,
    invalidated_reason: null,
    own_proposal_text: null,
    root_cause:
      'Newtonsoft.Json 13.x, JObject.ToObject<T>() uzantı metodunu kaldırdı. OrderImportService içindeki JSON ayrıştırma System.Text.Json ile değiştirildiğinde derleme hatası ortadan kalkar.',
    test_result_id: null,
    rerun_run_id: null,
    rerun_outcome: null,
    rerun_note: null,
    update_id: args.updateId,
  };
  return {
    detail,
    filePath: SIPAIRS_SERVICE_FILE,
    fileBefore: SIPAIRS_SERVICE_UPDATE_BEFORE,
    fileAfter: SIPAIRS_SERVICE_UPDATE_AFTER,
  };
}

/* ------------------------------------------------------------------ */
/* Round 11 (#21/#22/#23): git / GitHub / CI fixtures                   */
/* ------------------------------------------------------------------ */

/**
 * Deterministic workspace git states for the mock (#21).
 *  - github_changes (default): GitHub remote, feature branch, 3 modified files
 *  - on_main: GitHub remote on the protected default branch (`main`)
 *  - clean: GitHub remote, feature branch, no uncommitted changes
 *  - no_repo: folder is not a git repository
 *  - other_remote: GitLab remote (v1.0 supports GitHub only)
 *  - no_remote: repository without any remote
 */
export type MockGitPreset =
  | 'github_changes'
  | 'on_main'
  | 'clean'
  | 'no_repo'
  | 'other_remote'
  | 'no_remote';

export interface MockGitWorkspaceState {
  isRepo: boolean;
  remote: GitRemote;
  branch: string | null;
  defaultBranch: string | null;
  isProtected: boolean;
  changes: GitChange[];
  diffSummary: GitDiffSummary | null;
  suggestedMessage: string | null;
  lastCommitSha: string | null;
  lastCommitSubject: string | null;
  pushed: boolean;
  pushedCommitSha: string | null;
  committedFiles: string[];
}

export const MOCK_GIT_REMOTE_GITHUB: GitRemote = {
  name: 'origin',
  url_sanitized: 'https://github.com/anadolulojistik/siparis-yonetimi.git',
  kind: 'github',
  owner: 'anadolulojistik',
  repo: 'siparis-yonetimi',
  host: 'github.com',
};

export const MOCK_GIT_REMOTE_GITLAB: GitRemote = {
  name: 'origin',
  url_sanitized: 'https://gitlab.com/anadolulojistik/siparis-yonetimi.git',
  kind: 'other',
  owner: 'anadolulojistik',
  repo: 'siparis-yonetimi',
  host: 'gitlab.com',
};

export const MOCK_GIT_BRANCH = 'duzeltme/CWE-502-order-import';
export const MOCK_GIT_DEFAULT_BRANCH = 'main';
export const MOCK_GIT_SUGGESTED_BRANCH = 'duzeltme/cwe-502-siparis-json-ice-aktarma';
export const MOCK_GIT_SUGGESTED_MESSAGE =
  "fix(guvenlik): BinaryFormatter deserialization'ı kaldır (CWE-502)";
export const MOCK_GIT_FILES = [
  'src/Siparis.Api/Services/OrderImportService.cs',
  'src/Siparis.Api/Siparis.Api.csproj',
  'src/Siparis.Web/package.json',
] as const;
export const MOCK_GIT_EVIDENCE_SUMMARY = '6 bulgu, 2 doğrulandı, 1 açık';
export const MOCK_PR_BODY = 'Bu PR, onaylı güvenlik düzeltmesini içerir.';

export const MOCK_GIT_CHANGES: GitChange[] = [
  { path: MOCK_GIT_FILES[0], status: 'modified', added: 12, removed: 4 },
  { path: MOCK_GIT_FILES[1], status: 'modified', added: 1, removed: 1 },
  { path: MOCK_GIT_FILES[2], status: 'modified', added: 1, removed: 1 },
];

export const MOCK_GIT_DIFF_SUMMARY: GitDiffSummary = {
  files_changed: 3,
  added: 14,
  removed: 6,
};

export function mockGitChangesSummary(changes: readonly GitChange[]): GitDiffSummary {
  let added = 0;
  let removed = 0;
  for (const change of changes) {
    added += change.added ?? 0;
    removed += change.removed ?? 0;
  }
  return { files_changed: changes.length, added, removed };
}

export function buildMockGitState(preset: MockGitPreset): MockGitWorkspaceState {
  const base: MockGitWorkspaceState = {
    isRepo: true,
    remote: { kind: 'none' },
    branch: null,
    defaultBranch: null,
    isProtected: false,
    changes: [],
    diffSummary: null,
    suggestedMessage: null,
    lastCommitSha: null,
    lastCommitSubject: null,
    pushed: false,
    pushedCommitSha: null,
    committedFiles: [],
  };
  switch (preset) {
    case 'no_repo':
      return { ...base, isRepo: false };
    case 'other_remote':
      return {
        ...base,
        remote: { ...MOCK_GIT_REMOTE_GITLAB },
        branch: MOCK_GIT_DEFAULT_BRANCH,
        defaultBranch: MOCK_GIT_DEFAULT_BRANCH,
        isProtected: true,
        changes: [{ path: MOCK_GIT_FILES[0], status: 'modified', added: 3, removed: 1 }],
        diffSummary: { files_changed: 1, added: 3, removed: 1 },
        suggestedMessage: MOCK_GIT_SUGGESTED_MESSAGE,
      };
    case 'no_remote':
      return {
        ...base,
        branch: MOCK_GIT_BRANCH,
        changes: [
          { path: MOCK_GIT_FILES[0], status: 'modified', added: 12, removed: 4 },
          { path: MOCK_GIT_FILES[1], status: 'modified', added: 1, removed: 1 },
        ],
        diffSummary: { files_changed: 2, added: 13, removed: 5 },
        suggestedMessage: MOCK_GIT_SUGGESTED_MESSAGE,
      };
    case 'clean':
      return {
        ...base,
        remote: { ...MOCK_GIT_REMOTE_GITHUB },
        branch: MOCK_GIT_BRANCH,
        defaultBranch: MOCK_GIT_DEFAULT_BRANCH,
        changes: [],
        diffSummary: { files_changed: 0, added: 0, removed: 0 },
      };
    case 'on_main':
      return {
        ...base,
        remote: { ...MOCK_GIT_REMOTE_GITHUB },
        branch: MOCK_GIT_DEFAULT_BRANCH,
        defaultBranch: MOCK_GIT_DEFAULT_BRANCH,
        isProtected: true,
        changes: MOCK_GIT_CHANGES.map((change) => ({ ...change })),
        diffSummary: { ...MOCK_GIT_DIFF_SUMMARY },
        suggestedMessage: MOCK_GIT_SUGGESTED_MESSAGE,
      };
    case 'github_changes':
    default:
      return {
        ...base,
        remote: { ...MOCK_GIT_REMOTE_GITHUB },
        branch: MOCK_GIT_BRANCH,
        defaultBranch: MOCK_GIT_DEFAULT_BRANCH,
        changes: MOCK_GIT_CHANGES.map((change) => ({ ...change })),
        diffSummary: { ...MOCK_GIT_DIFF_SUMMARY },
        suggestedMessage: MOCK_GIT_SUGGESTED_MESSAGE,
      };
  }
}

/* ------------------------------------------------------------------ */
/* Module D monitoring (S5b) - BE-shaped sample fixtures               */
/* ------------------------------------------------------------------ */

export const D_SAMPLE_PERIOD_ID = 'period-d-0001';
export const D_DEFAULT_RETENTION_DAYS = 30;
export const D_DEFAULT_RETENTION_MAX_EVENTS = 1_000_000;
export const D_AGENT_VERSION = APP_VERSION;

export function dDefaultExtensionStatuses(): DExtensionStatus[] {
  return [
    { browser: 'chrome', state: 'not_installed' },
    { browser: 'edge', state: 'not_installed' },
    { browser: 'firefox', state: 'not_installed' },
  ];
}

/** `d.status` before any activation (row absent -> disabled/platform/supported synthesis). */
export function dDefaultStatus(): DStatus {
  return {
    state: 'disabled',
    platform: 'windows',
    supported: true,
    service_installed: false,
    service_running: false,
    lost_events: 0,
    retention_days: D_DEFAULT_RETENTION_DAYS,
    retention_max_events: D_DEFAULT_RETENTION_MAX_EVENTS,
    extension: dDefaultExtensionStatuses(),
  };
}

/** One browser-extension submission observation (no page content, no field values). */
export function dSampleExtensionMatch(overrides: Partial<DExtensionMatch> = {}): DExtensionMatch {
  return {
    event_id: 'ext-d-evt-0003',
    browser: 'chrome',
    extension_version: '1.0.0',
    site_host: 'forms.example.com',
    kind: 'form_submit',
    field_types: ['email', 'password', 'text'],
    files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
    observed_at: '2026-12-30T08:19:57.000Z',
    ...overrides,
  };
}

/** Three deterministic outbound events of the sample monitoring period (B-21 rows). */
export function dSampleEvents(nowIso: string): DEventItem[] {
  const now = Date.parse(nowIso);
  const at = (deltaSeconds: number) => new Date(now - deltaSeconds * 1000).toISOString();
  const observed = at(152);
  return [
    {
      id: 101,
      period_id: D_SAMPLE_PERIOD_ID,
      event: {
        event_uuid: 'd-evt-0001',
        ts_utc: at(45),
        app: {
          name: 'Google Chrome',
          path: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
          signer: 'Google LLC',
        },
        pid: 4242,
        dest: {
          host: 'storage.googleapis.com',
          host_source: 'sni',
          sni: 'storage.googleapis.com',
          ip: '142.250.1.1',
          port: 443,
          protocol: 'tcp',
        },
        direction: 'outbound',
        bytes_out: 2_516_582,
        bytes_quality: 'exact',
        capture_backend: 'win_etw_kernel_network',
        content_visibility: 'not_visible',
        agent_version: D_AGENT_VERSION,
      },
    },
    {
      id: 102,
      period_id: D_SAMPLE_PERIOD_ID,
      event: {
        event_uuid: 'd-evt-0002',
        ts_utc: at(96),
        app: {
          name: 'Siparis.Web',
          path: 'C:\\Projeler\\SiparisYonetimi\\src\\Siparis.Web\\bin\\Debug\\net10.0\\Siparis.Web.exe',
        },
        pid: 8120,
        dest: {
          host: 'api.nuget.org',
          host_source: 'dns',
          ip: '13.107.246.40',
          port: 443,
          protocol: 'tcp',
        },
        direction: 'outbound',
        bytes_out: 145_820,
        bytes_quality: 'approximate',
        capture_backend: 'win_etw_kernel_network',
        content_visibility: 'not_visible',
        agent_version: D_AGENT_VERSION,
      },
    },
    {
      id: 103,
      period_id: D_SAMPLE_PERIOD_ID,
      event: {
        event_uuid: 'd-evt-0003',
        ts_utc: at(150),
        app: {
          name: 'Microsoft Edge',
          path: 'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
          signer: 'Microsoft Corporation',
        },
        pid: 6360,
        dest: {
          host: 'forms.example.com',
          host_source: 'sni',
          sni: 'forms.example.com',
          ip: '203.0.113.20',
          port: 443,
          protocol: 'tcp',
        },
        direction: 'outbound',
        bytes_out: 48_200,
        bytes_quality: 'exact',
        capture_backend: 'win_etw_kernel_network',
        content_visibility: 'not_visible',
        agent_version: D_AGENT_VERSION,
      },
      extension_match: dSampleExtensionMatch({
        event_id: 'ext-d-evt-0003',
        browser: 'edge',
        site_host: 'forms.example.com',
        observed_at: observed,
      }),
    },
  ];
}

/** Extension submissions that matched none of the page's events (independent rows). */
export function dSampleExtensionItems(nowIso: string): DExtensionMatch[] {
  const now = Date.parse(nowIso);
  return [
    dSampleExtensionMatch({
      event_id: 'ext-d-0001',
      browser: 'firefox',
      site_host: 'intranet.example.com',
      field_types: ['text', 'tel'],
      files: [],
      observed_at: new Date(now - 240_000).toISOString(),
    }),
  ];
}

/* ------------------------------------------------------------------ */
/* Application update (#32, P3) fixtures                               */
/* ------------------------------------------------------------------ */

/** Latest version reported by the mock update channel when an update is available. */
export const APP_UPDATE_AVAILABLE_VERSION = '0.1.1';
