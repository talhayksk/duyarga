// Runs the workspace's Playwright e2e tests through the resolved Playwright
// CLI: `node <cli.js> test --config <cfg> --reporter=json --output
// <run-dir>/test-results [--grep <grep>]` with a fixed argument list, no shell,
// cwd = workspace and a cleaned environment (`CI=true`,
// `PLAYWRIGHT_JSON_OUTPUT_FILE=<run-dir>/<run_id>.e2e.json`). Playwright's own
// artifacts stay under `<run-dir>` (screenshots are copied to
// `<run-dir>/shots/`), never in the workspace. Cancellation and timeout kill
// the Playwright child.

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { RunnerError } from './protocol.js';
import { computeTotals } from './vitest.js';
import { parseJsonReport } from './runUnit.js';
import {
  buildPlaywrightArgs,
  classifyFailureReason,
  discoverE2e,
  mapPlaywrightReport,
  outputExcerpt,
  reportErrors,
  resolveBundledBrowsersPath,
  resolveConfigPath,
  resolvePlaywrightCli,
} from './playwright.js';

const MAX_STDOUT_CHARS = 4 * 1024 * 1024;
const MAX_STDERR_CHARS = 256 * 1024;
const DEFAULT_TIMEOUT_MS = 600000;
const ZERO_TOTALS = { passed: 0, failed: 0, skipped: 0, total: 0 };

function safeRunId(runId) {
  return String(runId ?? 'run').replace(/[^A-Za-z0-9_-]/g, '_') || 'run';
}

function writeLog(runDir, runId, stdout, stderr) {
  if (!runDir) return;
  try {
    mkdirSync(runDir, { recursive: true });
    const log = `stdout:\n${String(stdout ?? '').slice(-64000)}\n\nstderr:\n${String(stderr ?? '').slice(-16000)}\n`;
    writeFileSync(join(runDir, `${safeRunId(runId)}.log`), log, 'utf8');
  } catch {
    // logging is best effort; never fail the run because of it
  }
}

/**
 * @param {object} options
 * @param {string} options.workspace absolute workspace path
 * @param {string} options.runDir absolute run directory (report, log, shots)
 * @param {object} options.params runner.runE2e params
 * @param {(progress: object) => void} options.emit progress callback
 * @param {(active: {runId: string, cancel: () => void} | null) => void} options.register
 */
export function runE2e({ workspace, runDir, params, emit, register }) {
  const runId = String(params?.run_id ?? '');
  const timeoutMs = Number.isFinite(params?.timeout_ms) && params.timeout_ms > 0
    ? Math.floor(params.timeout_ms)
    : DEFAULT_TIMEOUT_MS;
  let cliPath;
  let configPath;
  try {
    cliPath = resolvePlaywrightCli(workspace);
    if (!cliPath) {
      throw new RunnerError(
        'NO_PLAYWRIGHT',
        "Playwright is not installed in this workspace (node_modules/@playwright/test or node_modules/playwright); install it first.",
      );
    }
    configPath = resolveConfigPath(workspace, params?.config_path);
  } catch (error) {
    return Promise.reject(error);
  }

  const safe = safeRunId(runId);
  let reportPath;
  try {
    mkdirSync(runDir, { recursive: true });
    reportPath = join(runDir, `${safe}.e2e.json`);
    if (existsSync(reportPath)) rmSync(reportPath, { force: true });
  } catch (error) {
    return Promise.reject(new RunnerError('RUNNER_ERROR', `could not prepare the run directory: ${error?.message ?? error}`));
  }
  emit({ run_id: runId, ...ZERO_TOTALS, completed: 0, total: 0 });

  return new Promise((resolve, reject) => {
    const env = {
      ...process.env,
      CI: 'true',
      FORCE_COLOR: '0',
      PLAYWRIGHT_JSON_OUTPUT_FILE: reportPath,
    };
    // Bundled browsers (#29): use `<runner>/vendor/ms-playwright` only when the
    // caller did not set PLAYWRIGHT_BROWSERS_PATH and the directory exists.
    const bundledBrowsersPath = resolveBundledBrowsersPath(process.env);
    if (bundledBrowsersPath !== null) {
      env.PLAYWRIGHT_BROWSERS_PATH = bundledBrowsersPath;
      process.env.PLAYWRIGHT_BROWSERS_PATH = bundledBrowsersPath;
    }
    delete env.NODE_OPTIONS;
    delete env.DUYARGA_PLAYWRIGHT_CLI;
    const args = buildPlaywrightArgs(cliPath, configPath, params?.filter, runDir);
    let child;
    try {
      child = spawn(process.execPath, args, {
        cwd: workspace,
        env,
        stdio: ['ignore', 'pipe', 'pipe'],
        windowsHide: true,
      });
    } catch (error) {
      reject(new RunnerError('RUNNER_ERROR', `could not start Playwright: ${error.message}`));
      return;
    }
    let stdout = '';
    let stderr = '';
    let settled = false;
    let cancelled = false;
    let timedOut = false;
    let timer = null;

    const finish = (fn) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      register(null);
      fn();
    };
    const cancel = () => {
      if (settled) return;
      cancelled = true;
      try {
        child.kill();
      } catch {
        // already gone
      }
    };
    register({ runId, cancel });
    timer = setTimeout(() => {
      timedOut = true;
      try {
        child.kill();
      } catch {
        // already gone
      }
    }, timeoutMs);

    child.stdout.on('data', (chunk) => {
      if (stdout.length < MAX_STDOUT_CHARS) {
        stdout += chunk.toString('utf8').slice(0, MAX_STDOUT_CHARS - stdout.length);
      }
    });
    child.stderr.on('data', (chunk) => {
      if (stderr.length < MAX_STDERR_CHARS) {
        stderr += chunk.toString('utf8').slice(0, MAX_STDERR_CHARS - stderr.length);
      }
    });
    child.on('error', (error) => {
      finish(() => reject(new RunnerError('RUNNER_ERROR', `could not start Playwright: ${error.message}`)));
    });
    child.on('close', (code, signal) => {
      finish(() => {
        writeLog(runDir, runId, stdout, stderr);
        if (cancelled) {
          resolve({ status: 'cancelled', build_ok: true, totals: { ...ZERO_TOTALS }, results: [] });
          return;
        }
        if (timedOut) {
          reject(new RunnerError('TIMEOUT', `The Playwright e2e run exceeded its ${timeoutMs} ms time limit.`));
          return;
        }
        let report = null;
        if (existsSync(reportPath)) {
          try {
            report = parseJsonReport(readFileSync(reportPath, 'utf8'));
          } catch {
            report = null;
          }
        }
        if (!report) {
          report = parseJsonReport(stdout);
        }
        if (!report) {
          const excerpt = outputExcerpt(stdout, stderr, 2000);
          if (signal) {
            reject(new RunnerError('BROWSER_CRASH', `playwright test was terminated (${signal}). ${excerpt}`.trim()));
            return;
          }
          if (code !== 0) {
            const reason = classifyFailureReason(stdout, stderr);
            reject(new RunnerError(reason, excerpt || `playwright test exited with code ${code}.`));
            return;
          }
          emit({ run_id: runId, ...ZERO_TOTALS, completed: 0, total: 0 });
          resolve({ status: 'completed', build_ok: true, totals: { ...ZERO_TOTALS }, results: [] });
          return;
        }
        const results = mapPlaywrightReport(report, workspace, runDir);
        const hasGrep = typeof params?.filter?.grep === 'string' && params.filter.grep.trim() !== '';
        if (results.length === 0) {
          const errors = reportErrors(report);
          if (/no tests found/i.test(errors)) {
            if (hasGrep) {
              emit({ run_id: runId, ...ZERO_TOTALS, completed: 0, total: 0 });
              resolve({ status: 'completed', build_ok: true, totals: { ...ZERO_TOTALS }, results: [] });
              return;
            }
            reject(new RunnerError('NO_E2E_TESTS', 'Playwright found no e2e tests to run.'));
            return;
          }
          if (errors !== '') {
            const reason = classifyFailureReason(errors, stderr);
            reject(new RunnerError(reason, errors.slice(0, 2000)));
            return;
          }
          if (code !== 0) {
            const reason = classifyFailureReason(stdout, stderr);
            reject(new RunnerError(reason, outputExcerpt(stdout, stderr, 2000) || `playwright test exited with code ${code}.`));
            return;
          }
        }
        const totals = computeTotals(results);
        const excerpt = outputExcerpt(stdout, stderr);
        if (excerpt !== '' && totals.failed > 0) {
          for (const result of results) {
            if (result.outcome === 'failed') result.output_excerpt = excerpt;
          }
        }
        emit({ run_id: runId, ...totals, completed: totals.total, total: totals.total });
        resolve({ status: 'completed', build_ok: true, totals, results });
      });
    });
  });
}

export { discoverE2e };
