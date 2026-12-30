// Real sidecar tests: spawn the actual runner.js via child_process against a
// temp workspace with angular.json + a stub node_modules/@angular/cli/bin/ng.js
// that prints a canned Vitest JSON report. No real Angular CLI is executed.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { resolveBundledBrowsersPath } from '../src/playwright.js';

const here = dirname(fileURLToPath(import.meta.url));
const runnerPath = join(here, '..', 'runner.js');

const VITEST_ANGULAR = {
  projects: {
    app: {
      root: '',
      targets: {
        test: { builder: '@angular/build:unit-test' },
      },
    },
  },
};

const VITEST_EXPLICIT = {
  projects: {
    app: {
      root: '',
      targets: {
        test: { builder: '@angular/build:unit-test', options: { runner: 'vitest' } },
      },
    },
  },
};

const KARMA_ANGULAR = {
  projects: {
    app: {
      root: '',
      targets: {
        test: { builder: '@angular-devkit/build-angular:karma', options: { main: 'src/test.ts' } },
      },
    },
  },
};

const OTHER_ANGULAR = {
  projects: {
    app: {
      root: '',
      targets: {
        test: { builder: '@angular/build:unit-test', options: { runner: 'jest' } },
      },
    },
  },
};

const NO_TARGET_ANGULAR = {
  projects: {
    app: {
      root: '',
      targets: {
        build: { builder: '@angular/build:application' },
      },
    },
  },
};

function tempDir(prefix) {
  return mkdtempSync(join(tmpdir(), `duyarga-runner-${prefix}-`));
}

function makeWorkspace({ angular = VITEST_ANGULAR, withAngular = true, stub = null, withNg = true } = {}) {
  const workspace = tempDir('ws');
  if (withAngular) {
    writeFileSync(join(workspace, 'angular.json'), JSON.stringify(angular), 'utf8');
  }
  if (withNg) {
    const ngDir = join(workspace, 'node_modules', '@angular', 'cli', 'bin');
    mkdirSync(ngDir, { recursive: true });
    writeFileSync(join(ngDir, 'ng.js'), stub ?? 'process.exit(0);\n', 'utf8');
  }
  return workspace;
}

function reportStub(report, exitCode = 0) {
  return `process.stdout.write(${JSON.stringify(JSON.stringify(report))});\nprocess.exit(${exitCode});\n`;
}

function hangStub() {
  return 'setInterval(() => {}, 1000);\n';
}

class Sidecar {
  constructor(workspace, runDir, extraEnv = {}) {
    this.workspace = workspace;
    this.runDir = runDir;
    this.pending = new Map();
    this.notifications = [];
    this.nextId = 0;
    this.stderr = '';
    this.buffer = '';
    this.child = spawn(
      process.execPath,
      [runnerPath, '--workspace', workspace, '--run-dir', runDir, '--protocol', '1'],
      { cwd: workspace, env: { ...process.env, ...extraEnv }, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true },
    );
    this.child.stdout.setEncoding('utf8');
    this.child.stderr.setEncoding('utf8');
    this.child.stderr.on('data', (chunk) => {
      this.stderr += chunk;
    });
    this.child.stdout.on('data', (chunk) => {
      this.buffer += chunk;
      let index;
      while ((index = this.buffer.indexOf('\n')) >= 0) {
        const line = this.buffer.slice(0, index);
        this.buffer = this.buffer.slice(index + 1);
        this.onLine(line);
      }
    });
    this.exited = new Promise((resolve) => {
      this.child.on('exit', (code, signal) => resolve({ code, signal }));
    });
  }

  onLine(line) {
    const trimmed = line.trim();
    if (trimmed === '') return;
    const message = JSON.parse(trimmed);
    if (Object.prototype.hasOwnProperty.call(message, 'id') && message.id !== null) {
      const entry = this.pending.get(message.id);
      if (entry) {
        this.pending.delete(message.id);
        clearTimeout(entry.timer);
        entry.resolve(message);
      }
      return;
    }
    this.notifications.push(message);
    if (this.waiters) {
      for (const waiter of [...this.waiters]) {
        if (waiter.predicate(message)) {
          this.waiters.delete(waiter);
          clearTimeout(waiter.timer);
          waiter.resolve(message);
        }
      }
    }
  }

  write(message) {
    this.child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  request(method, params, timeoutMs = 10000) {
    this.nextId += 1;
    const id = this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`no response to ${method} within ${timeoutMs} ms (stderr: ${this.stderr})`));
      }, timeoutMs);
      this.pending.set(id, { resolve, timer });
      this.write({ jsonrpc: '2.0', id, method, params });
    });
  }

  notify(method, params) {
    this.write({ jsonrpc: '2.0', method, params });
  }

  waitForNotification(predicate, timeoutMs = 10000) {
    const existing = this.notifications.find(predicate);
    if (existing) return Promise.resolve(existing);
    if (!this.waiters) this.waiters = new Set();
    return new Promise((resolve, reject) => {
      const waiter = { predicate, resolve, timer: null };
      waiter.timer = setTimeout(() => {
        this.waiters.delete(waiter);
        reject(new Error('timed out waiting for a sidecar notification'));
      }, timeoutMs);
      this.waiters.add(waiter);
    });
  }

  async close() {
    if (this.child.exitCode === null) {
      try {
        this.child.kill();
      } catch {
        // already gone
      }
    }
    await this.exited;
  }
}

function cleanup(...dirs) {
  for (const dir of dirs) {
    try {
      rmSync(dir, { recursive: true, force: true });
    } catch {
      // best effort
    }
  }
}

test('hello, discoverUnit and shutdown follow the NDJSON protocol', async () => {
  const workspace = makeWorkspace({ angular: VITEST_EXPLICIT });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const hello = await sidecar.request('runner.hello', { protocol: 1 });
    assert.equal(hello.jsonrpc, '2.0');
    assert.equal(hello.result.protocol, 1);
    assert.equal(hello.result.runner_version, '0.1.0');
    assert.equal(hello.result.node_version, process.version);
    assert.equal(hello.result.playwright_version, null);
    assert.deepEqual(hello.result.browsers, []);

    const discovery = await sidecar.request('runner.discoverUnit', { workspace });
    assert.equal(discovery.result.supported, true);
    assert.equal(discovery.result.runner, 'vitest');
    assert.deepEqual(discovery.result.projects, [{ name: 'app', root: '' }]);

    const badProtocol = await sidecar.request('runner.hello', { protocol: 2 });
    assert.equal(badProtocol.error.code, -32602);

    // E2E discovery is implemented but this workspace has no Playwright: NO_PLAYWRIGHT.
    const e2e = await sidecar.request('runner.discoverE2e', { workspace });
    assert.deepEqual(e2e.result, { supported: false, reason: 'NO_PLAYWRIGHT' });

    // Truly unknown methods still answer JSON-RPC method-not-found.
    const unknown = await sidecar.request('runner.noSuchMethod', {});
    assert.equal(unknown.error.code, -32601);
    assert.match(unknown.error.message, /Method not found/);

    const shutdown = await sidecar.request('runner.shutdown', {});
    assert.deepEqual(shutdown.result, {});
    const exit = await sidecar.exited;
    assert.equal(exit.code, 0);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('runUnit maps a Vitest JSON report: passed / failed / pending / todo, failure location, progress and totals', async () => {
  const report = {
    numTotalTests: 4,
    success: false,
    testResults: [
      {
        name: 'src/app/orders.spec.ts', // relative path in the stub; the runner also handles absolute paths
        status: 'failed',
        assertionResults: [
          {
            ancestorTitles: ['OrdersComponent'],
            title: 'filters by status',
            fullName: 'OrdersComponent filters by status',
            status: 'passed',
            duration: 12.4,
            failureMessages: [],
          },
          {
            ancestorTitles: ['OrdersComponent'],
            title: 'shows an error',
            fullName: 'OrdersComponent shows an error',
            status: 'failed',
            duration: 30,
            failureMessages: [
              "AssertionError: expected 'Hata' to be 'Hata!'\n    at src/app/orders.spec.ts:42:17\n    at file:///node_modules/vitest/dist/chunk.js:1:1",
            ],
          },
          {
            ancestorTitles: ['OrdersComponent'],
            title: 'pending case',
            fullName: 'OrdersComponent pending case',
            status: 'pending',
            duration: null,
            failureMessages: [],
          },
          {
            ancestorTitles: ['OrdersComponent'],
            title: 'todo case',
            fullName: 'OrdersComponent todo case',
            status: 'todo',
            duration: null,
            failureMessages: [],
          },
        ],
      },
    ],
  };
  const workspace = makeWorkspace({ angular: VITEST_ANGULAR, stub: reportStub(report, 1) });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const response = await sidecar.request('runner.runUnit', {
      run_id: 'run-001',
      workspace,
      project: 'app',
      timeout_ms: 10000,
    });
    assert.equal(response.error, undefined, JSON.stringify(response));
    const result = response.result;
    assert.equal(result.status, 'completed');
    assert.equal(result.build_ok, true);
    assert.deepEqual(result.totals, { passed: 1, failed: 1, skipped: 2, total: 4 });
    assert.equal(result.results.length, 4);
    const [passed, failed, pending, todo] = result.results;
    assert.equal(passed.outcome, 'passed');
    assert.equal(passed.test_key, 'src/app/orders.spec.ts > OrdersComponent filters by status');
    assert.equal(passed.test_name, 'filters by status');
    assert.equal(passed.full_name, 'OrdersComponent filters by status');
    assert.equal(passed.suite, 'OrdersComponent');
    assert.equal(passed.duration_ms, 12);
    assert.equal(passed.failure, null);

    assert.equal(failed.outcome, 'failed');
    assert.equal(failed.failure.file, 'src/app/orders.spec.ts');
    assert.equal(failed.failure.line, 42);
    assert.match(failed.failure.message, /expected 'Hata' to be 'Hata!'/);
    assert.match(failed.failure.stack, /orders\.spec\.ts:42/);

    assert.equal(pending.outcome, 'skipped');
    assert.equal(todo.outcome, 'skipped', 'todo is skipped, never passed');
    assert.equal(pending.failure, null);

    // runner.progress notifications: an initial zero counter and a final counter matching the totals.
    const progress = sidecar.notifications
      .filter((n) => n.method === 'runner.progress' && n.params.run_id === 'run-001')
      .map((n) => n.params);
    assert.ok(progress.length >= 2, `expected at least 2 progress notifications, got ${progress.length}`);
    assert.deepEqual(progress[0], {
      run_id: 'run-001',
      passed: 0,
      failed: 0,
      skipped: 0,
      completed: 0,
      total: 0,
    });
    const last = progress[progress.length - 1];
    assert.deepEqual(last, {
      run_id: 'run-001',
      passed: 1,
      failed: 1,
      skipped: 2,
      completed: 4,
      total: 4,
    });

    // Sidecar log written under --run-dir.
    assert.ok(existsSync(join(runDir, 'run-001.log')));
    assert.match(readFileSync(join(runDir, 'run-001.log'), 'utf8'), /stdout:/);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('runUnit maps absolute report paths relative to the workspace and applies the filter', async () => {
  const workspace = makeWorkspace();
  let report = null;
  const absoluteFile = join(workspace, 'src', 'app', 'a.spec.ts').replace(/\\/g, '/');
  report = {
    testResults: [
      {
        name: absoluteFile,
        assertionResults: [
          { ancestorTitles: ['A'], title: 'shows one', fullName: 'A shows one', status: 'passed', duration: 5, failureMessages: [] },
          { ancestorTitles: ['A'], title: 'hides two', fullName: 'A hides two', status: 'passed', duration: 6, failureMessages: [] },
          { ancestorTitles: ['A'], title: 'shows three', fullName: 'A shows three', status: 'skipped', duration: 0, failureMessages: [] },
        ],
      },
    ],
  };
  writeFileSync(
    join(workspace, 'node_modules', '@angular', 'cli', 'bin', 'ng.js'),
    reportStub(report, 0),
    'utf8',
  );
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const unfiltered = await sidecar.request('runner.runUnit', {
      run_id: 'run-002',
      workspace,
      project: 'app',
      timeout_ms: 10000,
    });
    assert.equal(unfiltered.result.totals.total, 3);
    assert.equal(unfiltered.result.results[0].test_key, 'src/app/a.spec.ts > A shows one');

    const filtered = await sidecar.request('runner.runUnit', {
      run_id: 'run-003',
      workspace,
      project: 'app',
      filter: { test_key: 'shows' },
      timeout_ms: 10000,
    });
    assert.equal(filtered.result.status, 'completed');
    assert.deepEqual(filtered.result.totals, { passed: 1, failed: 0, skipped: 1, total: 2 });
    assert.deepEqual(
      filtered.result.results.map((r) => r.test_name),
      ['shows one', 'shows three'],
    );
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('runUnit reports a build failure as build_ok:false with the compiler error excerpt', async () => {
  const stub = [
    'process.stdout.write("Application bundle generation failed. [0.412 seconds]\\n");',
    'process.stderr.write("src/app/app.ts(3,7): error TS2322: Type \'number\' is not assignable to type \'string\'.\\n");',
    'process.exit(1);',
  ].join('\n');
  const workspace = makeWorkspace({ stub });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const response = await sidecar.request('runner.runUnit', {
      run_id: 'run-build',
      workspace,
      project: 'app',
      timeout_ms: 10000,
    });
    assert.equal(response.error, undefined, JSON.stringify(response));
    assert.equal(response.result.status, 'completed');
    assert.equal(response.result.build_ok, false);
    assert.deepEqual(response.result.totals, { passed: 0, failed: 0, skipped: 0, total: 0 });
    assert.deepEqual(response.result.results, []);
    assert.match(response.result.error_message, /TS2322/);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('runUnit times out a hanging Angular CLI and reports reason TIMEOUT', async () => {
  const workspace = makeWorkspace({ stub: hangStub() });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const started = Date.now();
    const response = await sidecar.request(
      'runner.runUnit',
      { run_id: 'run-timeout', workspace, project: 'app', timeout_ms: 250 },
      10000,
    );
    assert.equal(response.result, undefined);
    assert.equal(response.error.data.reason, 'TIMEOUT');
    assert.ok(Date.now() - started < 8000, 'timeout must end the run promptly');
    // The sidecar stays usable after a timed-out run.
    const again = await sidecar.request('runner.discoverUnit', { workspace });
    assert.equal(again.result.supported, true);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('runner.cancel kills the Angular CLI child and resolves runUnit as cancelled', async () => {
  const workspace = makeWorkspace({ stub: hangStub() });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const runPromise = sidecar.request('runner.runUnit', {
      run_id: 'run-cancel',
      workspace,
      project: 'app',
      timeout_ms: 60000,
    });
    await sidecar.waitForNotification(
      (n) => n.method === 'runner.progress' && n.params.run_id === 'run-cancel',
    );
    const cancel = await sidecar.request('runner.cancel', { run_id: 'run-cancel' });
    assert.deepEqual(cancel.result, { cancelled: true });
    const cancelledNotification = await sidecar.waitForNotification(
      (n) => n.method === 'runner.cancelled' && n.params.run_id === 'run-cancel',
    );
    assert.equal(cancelledNotification.params.run_id, 'run-cancel');
    const response = await runPromise;
    assert.equal(response.result.status, 'cancelled');
    assert.equal(response.result.build_ok, true);
    assert.deepEqual(response.result.totals, { passed: 0, failed: 0, skipped: 0, total: 0 });
    assert.deepEqual(response.result.results, []);

    // Cancelling an unknown run id is a harmless no-op.
    const unknown = await sidecar.request('runner.cancel', { run_id: 'nope' });
    assert.deepEqual(unknown.result, { cancelled: false });
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('discoverUnit and runUnit report KARMA_UNSUPPORTED, UNSUPPORTED_RUNNER, NO_TEST_TARGET, NOT_ANGULAR and NPM_DEPS_MISSING', async () => {
  const cases = [
    { angular: KARMA_ANGULAR, withAngular: true, discover: 'KARMA_UNSUPPORTED', run: 'KARMA_UNSUPPORTED' },
    { angular: OTHER_ANGULAR, withAngular: true, discover: 'UNSUPPORTED_RUNNER', run: 'UNSUPPORTED_RUNNER' },
    { angular: NO_TARGET_ANGULAR, withAngular: true, discover: 'NO_TEST_TARGET', run: 'NO_TEST_TARGET' },
    { withAngular: false, discover: 'NOT_ANGULAR', run: 'NOT_ANGULAR' },
  ];
  for (const item of cases) {
    const workspace = makeWorkspace({ angular: item.angular, withAngular: item.withAngular });
    const runDir = tempDir('run');
    const sidecar = new Sidecar(workspace, runDir);
    try {
      const discovery = await sidecar.request('runner.discoverUnit', { workspace });
      assert.equal(discovery.result.supported, false, item.discover);
      assert.equal(discovery.result.reason, item.discover);
      const run = await sidecar.request('runner.runUnit', {
        run_id: 'run-err',
        workspace,
        project: 'app',
        timeout_ms: 5000,
      });
      assert.equal(run.error.code, -32000, item.run);
      assert.equal(run.error.data.reason, item.run);
    } finally {
      await sidecar.close();
      cleanup(workspace, runDir);
    }
  }

  // Supported angular.json but node_modules/@angular/cli is missing.
  const workspace = makeWorkspace({ withNg: false });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const run = await sidecar.request('runner.runUnit', {
      run_id: 'run-deps',
      workspace,
      project: 'app',
      timeout_ms: 5000,
    });
    assert.equal(run.error.data.reason, 'NPM_DEPS_MISSING');
    // A non-zero exit without a JSON report or build error is a runner error.
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

test('runUnit reports RUNNER_ERROR for a crashing Angular CLI and rejects unknown projects', async () => {
  const stub = 'process.stderr.write("boom: unexpected crash\\n"); process.exit(3);';
  const workspace = makeWorkspace({ stub });
  const runDir = tempDir('run');
  const sidecar = new Sidecar(workspace, runDir);
  try {
    const crashed = await sidecar.request('runner.runUnit', {
      run_id: 'run-crash',
      workspace,
      project: 'app',
      timeout_ms: 10000,
    });
    assert.equal(crashed.error.data.reason, 'RUNNER_ERROR');
    assert.match(crashed.error.message, /boom: unexpected crash/);

    const unknown = await sidecar.request('runner.runUnit', {
      run_id: 'run-unknown',
      workspace,
      project: 'does-not-exist',
      timeout_ms: 5000,
    });
    assert.equal(unknown.error.data.reason, 'NO_TEST_TARGET');
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir);
  }
});

// ---------------------------------------------------------------------------
// #17 Angular e2e (Playwright) through the real sidecar + a stub Playwright CLI
// (`DUYARGA_PLAYWRIGHT_CLI` selects the stub script; no real Playwright runs)
// ---------------------------------------------------------------------------

const ORDERS_SPEC_SOURCE = `import { test, expect } from '@playwright/test';

test('Sipariş listesi', async ({ page }) => {
  await test.step('Sipariş sayfasını aç', async () => { await page.goto('/'); });
  await test.step('Satırı seç', async () => {});
  await test.step('Detayı doğrula', async () => {});
});
`;

const CHECKOUT_SPEC_SOURCE = `import { test, expect } from '@playwright/test';

test('Ödeme', async ({ page }) => {
  await test.step('Ödeme formunu doldur', async () => {});
  await test.step('Banka seç', async () => {});
  await test.step('Onayla', async () => {});
});
`;

const DERIVED_SPEC_SOURCE = `import { test, expect } from '@playwright/test';

test('türetilmiş', async ({ page }) => {});
`;

function makeE2eWorkspace({ withConfig = true, specs = { 'e2e/orders.spec.ts': ORDERS_SPEC_SOURCE }, projectPlaywright = false } = {}) {
  const workspace = tempDir('e2e-ws');
  writeFileSync(join(workspace, 'angular.json'), JSON.stringify(VITEST_ANGULAR), 'utf8');
  if (withConfig) {
    writeFileSync(
      join(workspace, 'playwright.config.ts'),
      "import { defineConfig } from '@playwright/test';\nexport default defineConfig({ testDir: './e2e' });\n",
      'utf8',
    );
  }
  for (const [rel, content] of Object.entries(specs)) {
    const path = join(workspace, ...rel.split('/'));
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content, 'utf8');
  }
  if (projectPlaywright) {
    const pkgDir = join(workspace, 'node_modules', '@playwright', 'test');
    mkdirSync(pkgDir, { recursive: true });
    writeFileSync(join(pkgDir, 'cli.js'), 'process.exit(0);\n', 'utf8');
    writeFileSync(join(pkgDir, 'package.json'), JSON.stringify({ name: '@playwright/test', version: '1.55.0' }), 'utf8');
  }
  return workspace;
}

function writeStubCli(script) {
  const dir = tempDir('pwcli');
  const cliPath = join(dir, 'cli.js');
  writeFileSync(cliPath, script, 'utf8');
  return { dir, cliPath };
}

function playwrightStub({
  report = null,
  argsLog = null,
  files = {},
  stdout = '',
  stderr = '',
  exitCode = 0,
  hang = false,
} = {}) {
  const lines = [
    "import { mkdirSync, writeFileSync } from 'node:fs';",
    "import { dirname } from 'node:path';",
  ];
  if (argsLog) {
    lines.push(`writeFileSync(${JSON.stringify(argsLog)}, JSON.stringify(process.argv.slice(2)));`);
  }
  for (const [rel, content] of Object.entries(files)) {
    lines.push(
      `{ const p = ${JSON.stringify(rel)}; mkdirSync(dirname(p), { recursive: true }); writeFileSync(p, ${JSON.stringify(content)}); }`,
    );
  }
  if (stdout) lines.push(`process.stdout.write(${JSON.stringify(stdout)});`);
  if (stderr) lines.push(`process.stderr.write(${JSON.stringify(stderr)});`);
  if (report !== null) {
    lines.push(`writeFileSync(process.env.PLAYWRIGHT_JSON_OUTPUT_FILE, ${JSON.stringify(JSON.stringify(report))});`);
  }
  if (hang) {
    lines.push('setInterval(() => {}, 1000);');
  } else {
    lines.push(`process.exit(${exitCode});`);
  }
  return lines.join('\n');
}

test('hello reports playwright_version and browsers only when Playwright is resolvable', async () => {
  const absentWs = makeE2eWorkspace();
  const absentRun = tempDir('run');
  const absent = new Sidecar(absentWs, absentRun, { DUYARGA_PLAYWRIGHT_CLI: '' });
  try {
    const hello = await absent.request('runner.hello', { protocol: 1 });
    assert.equal(hello.result.playwright_version, null);
    assert.deepEqual(hello.result.browsers, []);
  } finally {
    await absent.close();
    cleanup(absentWs, absentRun);
  }

  const presentWs = makeE2eWorkspace({ projectPlaywright: true });
  const presentRun = tempDir('run');
  const present = new Sidecar(presentWs, presentRun, { DUYARGA_PLAYWRIGHT_CLI: '' });
  try {
    const hello = await present.request('runner.hello', { protocol: 1 });
    assert.equal(hello.result.playwright_version, '1.55.0');
    assert.deepEqual(hello.result.browsers, ['chromium']);
  } finally {
    await present.close();
    cleanup(presentWs, presentRun);
  }
});

test('discoverE2e reports NO_PLAYWRIGHT, NO_E2E_CONFIG, NO_E2E_TESTS and supported config_path', async () => {
  const { dir: stubDir, cliPath } = writeStubCli('process.exit(0);\n');
  try {
    // No Playwright anywhere -> NO_PLAYWRIGHT (even with config + tests).
    const noPwWs = makeE2eWorkspace();
    const noPwRun = tempDir('run');
    const noPw = new Sidecar(noPwWs, noPwRun, { DUYARGA_PLAYWRIGHT_CLI: '' });
    try {
      const discovery = await noPw.request('runner.discoverE2e', { workspace: noPwWs });
      assert.deepEqual(discovery.result, { supported: false, reason: 'NO_PLAYWRIGHT' });
    } finally {
      await noPw.close();
      cleanup(noPwWs, noPwRun);
    }

    // With the stub CLI: no config -> NO_E2E_CONFIG.
    for (const scenario of [
      { opts: { withConfig: false }, reason: 'NO_E2E_CONFIG' },
      { opts: { specs: {} }, reason: 'NO_E2E_TESTS' },
      { opts: {}, expected: { supported: true, config_path: 'playwright.config.ts' } },
    ]) {
      const workspace = makeE2eWorkspace(scenario.opts);
      const runDir = tempDir('run');
      const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
      try {
        const discovery = await sidecar.request('runner.discoverE2e', { workspace });
        if (scenario.expected) {
          assert.deepEqual(discovery.result, scenario.expected);
        } else {
          assert.deepEqual(discovery.result, { supported: false, reason: scenario.reason });
        }
      } finally {
        await sidecar.close();
        cleanup(workspace, runDir);
      }
    }
  } finally {
    cleanup(stubDir);
  }
});

test('runE2e maps Playwright JSON (passed/unexpected/flaky/skipped), steps, screenshot, progress, log and fixed args', async () => {
  const workspace = makeE2eWorkspace({
    specs: {
      'e2e/orders.spec.ts': ORDERS_SPEC_SOURCE,
      'e2e/checkout.spec.ts': CHECKOUT_SPEC_SOURCE,
    },
  });
  const runDir = tempDir('run');
  const argsLog = join(workspace, 'stub-args.json');
  const report = {
    config: {},
    suites: [
      {
        title: 'e2e/orders.spec.ts',
        file: 'e2e/orders.spec.ts',
        specs: [
          {
            title: 'Sipariş listesi',
            file: 'e2e/orders.spec.ts',
            tests: [
              {
                projectName: 'chromium',
                status: 'expected',
                expectedStatus: 'passed',
                results: [{ status: 'passed', duration: 120.4 }],
              },
            ],
          },
          {
            title: 'Sipariş detayı',
            file: 'e2e/orders.spec.ts',
            tests: [
              {
                projectName: 'chromium',
                status: 'unexpected',
                expectedStatus: 'passed',
                results: [
                  {
                    status: 'failed',
                    duration: 250,
                    error: {
                      message:
                        "expect(locator).toBeVisible() failed\n1) e2e/orders.spec.ts:12:5 › Sipariş detayı › Satırı seç › Detayı doğrula",
                      stack: 'Error: expect(locator).toBeVisible() failed\n    at e2e/orders.spec.ts:14:9',
                      location: { file: 'e2e/orders.spec.ts', line: 14, column: 9 },
                    },
                    attachments: [
                      {
                        name: 'screenshot',
                        contentType: 'image/png',
                        path: 'test-results/orders-detail/test-failed-1.png',
                      },
                    ],
                  },
                ],
              },
            ],
          },
          {
            title: 'Satır atlama',
            file: 'e2e/orders.spec.ts',
            tests: [{ projectName: 'chromium', status: 'skipped', results: [{ status: 'skipped' }] }],
          },
        ],
      },
      {
        title: 'e2e/checkout.spec.ts',
        file: 'e2e/checkout.spec.ts',
        specs: [
          {
            title: 'Ödeme',
            file: 'e2e/checkout.spec.ts',
            tests: [
              {
                projectName: 'chromium',
                status: 'flaky',
                expectedStatus: 'passed',
                results: [
                  {
                    status: 'failed',
                    duration: 50,
                    error: {
                      message:
                        'expect(locator).toBeEnabled() failed\n1) e2e/checkout.spec.ts:9:5 › Ödeme › Ödeme formunu doldur › Banka seç',
                      stack: 'Error: first attempt\n    at e2e/checkout.spec.ts:11:7',
                      location: { file: 'e2e/checkout.spec.ts', line: 11, column: 7 },
                    },
                  },
                  { status: 'passed', duration: 40 },
                ],
              },
            ],
          },
        ],
      },
    ],
    errors: [],
    stats: {},
  };
  const stub = playwrightStub({
    report,
    argsLog,
    stdout: 'Running 4 tests using 1 worker\n1 failed\n',
    files: { 'test-results/orders-detail/test-failed-1.png': 'PNGDATA-1' },
    exitCode: 1,
  });
  const { dir: stubDir, cliPath } = writeStubCli(stub);
  const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
  try {
    const response = await sidecar.request('runner.runE2e', {
      run_id: 'run-e2e-1',
      workspace,
      config_path: 'playwright.config.ts',
      timeout_ms: 15000,
    });
    assert.equal(response.error, undefined, JSON.stringify(response));
    const result = response.result;
    assert.equal(result.status, 'completed');
    assert.equal(result.build_ok, true);
    assert.deepEqual(result.totals, { passed: 1, failed: 2, skipped: 1, total: 4 });
    assert.equal(result.results.length, 4);

    const [passed, failed, skipped, flaky] = result.results;
    assert.equal(passed.outcome, 'passed');
    assert.equal(passed.test_key, 'e2e/orders.spec.ts > Sipariş listesi');
    assert.equal(passed.test_name, 'Sipariş listesi');
    assert.equal(passed.full_name, 'Sipariş listesi');
    assert.equal(passed.suite, '');
    assert.equal(passed.duration_ms, 120);
    assert.equal(passed.failure, null);
    assert.equal(passed.screenshot_path, undefined);
    assert.equal(passed.remaining_steps, undefined);
    assert.equal(passed.output_excerpt, undefined);

    assert.equal(failed.outcome, 'failed');
    assert.equal(failed.test_key, 'e2e/orders.spec.ts > Sipariş detayı');
    assert.equal(failed.test_name, 'Sipariş detayı');
    assert.equal(failed.duration_ms, 250);
    assert.match(failed.failure.message, /toBeVisible\(\) failed/);
    assert.equal(failed.failure.file, 'e2e/orders.spec.ts');
    assert.equal(failed.failure.line, 14);
    assert.match(failed.failure.stack, /orders\.spec\.ts:14:9/);
    assert.deepEqual(failed.failure.remaining_steps, ['Detayı doğrula']);
    assert.deepEqual(failed.remaining_steps, ['Detayı doğrula']);
    assert.match(failed.output_excerpt, /Running 4 tests/);
    assert.match(failed.screenshot_path, /^shots\/[0-9a-f]{16}\.png$/);
    const shotFile = join(runDir, ...failed.screenshot_path.split('/'));
    assert.ok(existsSync(shotFile), 'screenshot copied under <run-dir>/shots/');
    assert.equal(readFileSync(shotFile, 'utf8'), 'PNGDATA-1');

    assert.equal(skipped.outcome, 'skipped');
    assert.equal(skipped.test_key, 'e2e/orders.spec.ts > Satır atlama');
    assert.equal(skipped.failure, null);

    assert.equal(flaky.outcome, 'failed', 'flaky is counted failed, never passed');
    assert.equal(flaky.test_key, 'e2e/checkout.spec.ts > Ödeme');
    assert.match(flaky.failure.message, /toBeEnabled\(\) failed/);
    assert.match(flaky.failure.message, /Kanıt: ilk denemede kaldı/);
    assert.match(flaky.failure.stack, /first attempt/);
    assert.equal(flaky.failure.file, 'e2e/checkout.spec.ts');
    assert.equal(flaky.failure.line, 11);
    assert.deepEqual(flaky.failure.remaining_steps, ['Banka seç', 'Onayla']);
    assert.match(flaky.failure.stack, /checkout\.spec\.ts:11:7/);

    // Fixed Playwright CLI argument list (no shell): test --config <cfg> --reporter=json --output <run-dir>/test-results
    assert.deepEqual(JSON.parse(readFileSync(argsLog, 'utf8')), [
      'test',
      '--config',
      'playwright.config.ts',
      '--reporter=json',
      '--output',
      join(runDir, 'test-results'),
    ]);

    // Progress: an initial zero counter and a final counter matching the totals.
    const progress = sidecar.notifications
      .filter((n) => n.method === 'runner.progress' && n.params.run_id === 'run-e2e-1')
      .map((n) => n.params);
    assert.ok(progress.length >= 2, `expected at least 2 progress notifications, got ${progress.length}`);
    assert.deepEqual(progress[0], {
      run_id: 'run-e2e-1',
      passed: 0,
      failed: 0,
      skipped: 0,
      completed: 0,
      total: 0,
    });
    assert.deepEqual(progress[progress.length - 1], {
      run_id: 'run-e2e-1',
      passed: 1,
      failed: 2,
      skipped: 1,
      completed: 4,
      total: 4,
    });

    // Sidecar log and Playwright JSON report stay under --run-dir.
    assert.ok(existsSync(join(runDir, 'run-e2e-1.log')));
    assert.match(readFileSync(join(runDir, 'run-e2e-1.log'), 'utf8'), /stdout:/);
    assert.ok(existsSync(join(runDir, 'run-e2e-1.e2e.json')));
    // The log never carries the test-hook environment variable value or prompt text.
    assert.ok(!readFileSync(join(runDir, 'run-e2e-1.log'), 'utf8').includes(cliPath));
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir, stubDir);
  }
});

test('runE2e derives outcomes without test.status, passes --grep and never counts a skipped test as passed', async () => {
  const workspace = makeE2eWorkspace({ specs: { 'e2e/derived.spec.ts': DERIVED_SPEC_SOURCE } });
  const runDir = tempDir('run');
  const argsLog = join(workspace, 'stub-args.json');
  const report = {
    suites: [
      {
        title: 'e2e/derived.spec.ts',
        file: 'e2e/derived.spec.ts',
        specs: [
          {
            title: 'retried pass',
            tests: [
              {
                expectedStatus: 'passed',
                results: [
                  {
                    status: 'failed',
                    duration: 20,
                    error: { message: 'first try', location: { file: 'e2e/derived.spec.ts', line: 3 } },
                  },
                  { status: 'passed', duration: 10 },
                ],
              },
            ],
          },
          {
            title: 'clean pass',
            tests: [{ expectedStatus: 'passed', results: [{ status: 'passed', duration: 5 }] }],
          },
          {
            title: 'not run',
            tests: [{ expectedStatus: 'passed', results: [{ status: 'skipped' }] }],
          },
        ],
      },
    ],
    errors: [],
  };
  const { dir: stubDir, cliPath } = writeStubCli(playwrightStub({ report, argsLog }));
  const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
  try {
    const response = await sidecar.request('runner.runE2e', {
      run_id: 'run-e2e-2',
      workspace,
      config_path: 'playwright.config.ts',
      filter: { grep: 'pass' },
      base_url: 'https://staging.example.com',
      timeout_ms: 15000,
    });
    assert.equal(response.error, undefined, JSON.stringify(response));
    const result = response.result;
    assert.deepEqual(result.totals, { passed: 1, failed: 1, skipped: 1, total: 3 });
    const [retried, clean, notRun] = result.results;
    assert.equal(retried.outcome, 'failed');
    assert.match(retried.failure.message, /Kanıt: ilk denemede kaldı/);
    assert.equal(clean.outcome, 'passed');
    assert.equal(notRun.outcome, 'skipped');
    assert.deepEqual(JSON.parse(readFileSync(argsLog, 'utf8')), [
      'test',
      '--config',
      'playwright.config.ts',
      '--reporter=json',
      '--output',
      join(runDir, 'test-results'),
      '--grep',
      'pass',
    ]);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir, stubDir);
  }
});

test('runE2e times out a hanging Playwright CLI with reason TIMEOUT', async () => {
  const workspace = makeE2eWorkspace();
  const runDir = tempDir('run');
  const { dir: stubDir, cliPath } = writeStubCli(playwrightStub({ hang: true }));
  const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
  try {
    const started = Date.now();
    const response = await sidecar.request(
      'runner.runE2e',
      { run_id: 'run-e2e-timeout', workspace, config_path: 'playwright.config.ts', timeout_ms: 250 },
      10000,
    );
    assert.equal(response.result, undefined);
    assert.equal(response.error.data.reason, 'TIMEOUT');
    assert.ok(Date.now() - started < 8000, 'timeout must end the run promptly');
    // The sidecar stays usable after a timed-out run.
    const again = await sidecar.request('runner.discoverE2e', { workspace });
    assert.equal(again.result.supported, true);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir, stubDir);
  }
});

test('runner.cancel kills the Playwright child and resolves runE2e as cancelled with no results', async () => {
  const workspace = makeE2eWorkspace();
  const runDir = tempDir('run');
  const { dir: stubDir, cliPath } = writeStubCli(playwrightStub({ hang: true }));
  const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
  try {
    const runPromise = sidecar.request('runner.runE2e', {
      run_id: 'run-e2e-cancel',
      workspace,
      config_path: 'playwright.config.ts',
      timeout_ms: 60000,
    });
    await sidecar.waitForNotification(
      (n) => n.method === 'runner.progress' && n.params.run_id === 'run-e2e-cancel',
    );
    const cancel = await sidecar.request('runner.cancel', { run_id: 'run-e2e-cancel' });
    assert.deepEqual(cancel.result, { cancelled: true });
    const cancelledNotification = await sidecar.waitForNotification(
      (n) => n.method === 'runner.cancelled' && n.params.run_id === 'run-e2e-cancel',
    );
    assert.equal(cancelledNotification.params.run_id, 'run-e2e-cancel');
    const response = await runPromise;
    assert.equal(response.error, undefined, JSON.stringify(response));
    assert.equal(response.result.status, 'cancelled');
    assert.equal(response.result.build_ok, true);
    assert.deepEqual(response.result.totals, { passed: 0, failed: 0, skipped: 0, total: 0 });
    assert.deepEqual(response.result.results, []);
  } finally {
    await sidecar.close();
    cleanup(workspace, runDir, stubDir);
  }
});

test('runE2e reports NO_E2E_CONFIG, NO_E2E_TESTS, BROWSER_MISSING, NPM_DEPS_MISSING and E2E_RUN_FAILED', async () => {
  // Missing config -> NO_E2E_CONFIG.
  {
    const workspace = makeE2eWorkspace({ withConfig: false });
    const runDir = tempDir('run');
    const { dir: stubDir, cliPath } = writeStubCli('process.exit(0);\n');
    const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
    try {
      const response = await sidecar.request('runner.runE2e', {
        run_id: 'run-e2e-nocfg',
        workspace,
        config_path: 'playwright.config.ts',
        timeout_ms: 5000,
      });
      assert.equal(response.error.data.reason, 'NO_E2E_CONFIG');
    } finally {
      await sidecar.close();
      cleanup(workspace, runDir, stubDir);
    }
  }

  const cases = [
    {
      reason: 'NO_E2E_TESTS',
      stub: { report: { suites: [], errors: [{ message: 'Error: No tests found' }] }, exitCode: 1 },
    },
    {
      reason: 'BROWSER_MISSING',
      stub: {
        stderr: "Executable doesn't exist at C:\\Users\\x\\AppData\\Local\\ms-playwright\\chromium-1\\chrome.exe\nPlease run the following command to download new browsers: npx playwright install\n",
        exitCode: 1,
      },
    },
    {
      reason: 'NPM_DEPS_MISSING',
      stub: { stderr: "Error: Cannot find module '@playwright/test'\n", exitCode: 1 },
    },
    {
      reason: 'E2E_RUN_FAILED',
      stub: { stderr: 'boom: unexpected failure\n', exitCode: 3 },
    },
  ];
  for (const item of cases) {
    const workspace = makeE2eWorkspace();
    const runDir = tempDir('run');
    const { dir: stubDir, cliPath } = writeStubCli(playwrightStub(item.stub));
    const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath });
    try {
      const response = await sidecar.request('runner.runE2e', {
        run_id: `run-e2e-${item.reason.toLowerCase()}`,
        workspace,
        config_path: 'playwright.config.ts',
        timeout_ms: 5000,
      });
      assert.equal(response.result, undefined, item.reason);
      assert.equal(response.error.data.reason, item.reason, JSON.stringify(response));
    } finally {
      await sidecar.close();
      cleanup(workspace, runDir, stubDir);
    }
  }
});

// ---------------------------------------------------------------------------
// Bundled Playwright vendor browsers path (P1 note): PLAYWRIGHT_BROWSERS_PATH
// is set to <runner>/vendor/ms-playwright only when the caller did not set it.
// ---------------------------------------------------------------------------

test('resolveBundledBrowsersPath uses vendor/ms-playwright only when env is unset and the dir exists', () => {
  const root = mkdtempSync(join(tmpdir(), 'duyarga-runner-vendor-'));
  try {
    assert.equal(resolveBundledBrowsersPath({}, root), null, 'absent directory leaves env untouched');
    mkdirSync(join(root, 'vendor'), { recursive: true });
    writeFileSync(join(root, 'vendor', 'ms-playwright'), 'not a directory', 'utf8');
    assert.equal(resolveBundledBrowsersPath({}, root), null, 'a file is not a browsers directory');
    rmSync(join(root, 'vendor', 'ms-playwright'), { force: true });
    mkdirSync(join(root, 'vendor', 'ms-playwright'), { recursive: true });
    const expected = join(root, 'vendor', 'ms-playwright');
    assert.equal(resolveBundledBrowsersPath({}, root), expected);
    assert.equal(resolveBundledBrowsersPath({ PLAYWRIGHT_BROWSERS_PATH: '' }, root), expected, 'empty value counts as unset');
    assert.equal(resolveBundledBrowsersPath({ PLAYWRIGHT_BROWSERS_PATH: '   ' }, root), expected);
    assert.equal(
      resolveBundledBrowsersPath({ PLAYWRIGHT_BROWSERS_PATH: 'C:/custom/browsers' }, root),
      null,
      'explicit env value is never overridden',
    );
    assert.equal(resolveBundledBrowsersPath({ PLAYWRIGHT_BROWSERS_PATH: '0' }, root), null);
  } finally {
    cleanup(root);
  }
});

test('runE2e passes the bundled browsers path to Playwright only when unset and the vendor directory exists', async () => {
  const runnerRoot = join(here, '..');
  const vendorRoot = join(runnerRoot, 'vendor');
  const vendorDir = join(vendorRoot, 'ms-playwright');
  const hadVendorDir = existsSync(vendorDir);
  const hadVendorRoot = existsSync(vendorRoot);
  const workspace = makeE2eWorkspace();
  const runDir = tempDir('run');
  const argsLog = join(workspace, 'env-log.txt');
  const stub = `import { writeFileSync } from 'node:fs';\nconst value = process.env.PLAYWRIGHT_BROWSERS_PATH;\nwriteFileSync(${JSON.stringify(argsLog)}, value === undefined || value === '' ? 'MISSING' : value);\nprocess.exit(0);\n`;
  const { dir: stubDir, cliPath } = writeStubCli(stub);
  const runOnce = async (extraEnv) => {
    rmSync(argsLog, { force: true });
    const sidecar = new Sidecar(workspace, runDir, { DUYARGA_PLAYWRIGHT_CLI: cliPath, ...extraEnv });
    try {
      const response = await sidecar.request('runner.runE2e', {
        run_id: 'run-vendor',
        workspace,
        config_path: 'playwright.config.ts',
        timeout_ms: 10000,
      });
      assert.equal(response.error, undefined, JSON.stringify(response));
      return readFileSync(argsLog, 'utf8');
    } finally {
      await sidecar.close();
    }
  };
  try {
    // 1) Env unset, no vendor directory -> the variable stays absent.
    if (!hadVendorDir) {
      assert.equal(await runOnce({ PLAYWRIGHT_BROWSERS_PATH: '' }), 'MISSING');
    }
    // 2) Env unset, vendor/ms-playwright directory present -> child receives it.
    mkdirSync(vendorDir, { recursive: true });
    assert.equal(await runOnce({ PLAYWRIGHT_BROWSERS_PATH: '' }), vendorDir);
    // 3) Env explicitly provided -> preserved even though the vendor directory exists.
    assert.equal(await runOnce({ PLAYWRIGHT_BROWSERS_PATH: 'C:/custom/browsers' }), 'C:/custom/browsers');
  } finally {
    await Promise.resolve();
    cleanup(workspace, runDir, stubDir);
    if (!hadVendorDir) {
      rmSync(vendorDir, { recursive: true, force: true });
      if (!hadVendorRoot) {
        try {
          rmSync(vendorRoot, { recursive: true, force: true });
        } catch {
          // best effort
        }
      }
    }
  }
});
