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
  constructor(workspace, runDir) {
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
      { cwd: workspace, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true },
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

    // E2E methods are not implemented in this round: JSON-RPC method not found.
    const e2e = await sidecar.request('runner.discoverE2e', { workspace });
    assert.equal(e2e.error.code, -32601);
    assert.match(e2e.error.message, /Method not found/);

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
