// Runs the user's existing Angular unit tests through the project's Angular
// CLI: `node <workspace>/node_modules/@angular/cli/bin/ng.js test <project>
// --no-watch --reporters json` (fixed argument list, no shell, cwd = workspace,
// cleaned environment). The Vitest JSON report is read from stdout, mapped to
// protocol results and returned as `{status:"completed", build_ok, totals,
// results}`; `runner.progress` notifications are emitted before and after the
// run. Cancellation and timeout kill the Angular CLI child.

import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { RunnerError } from './protocol.js';
import { locateNgCli, resolveProject } from './angular.js';
import { computeTotals, mapVitestReport } from './vitest.js';

const MAX_STDOUT_CHARS = 32 * 1024 * 1024;
const MAX_STDERR_CHARS = 256 * 1024;
const DEFAULT_TIMEOUT_MS = 600000;
const ZERO_TOTALS = { passed: 0, failed: 0, skipped: 0, total: 0 };

/** Extracts the JSON report from ng stdout (it may be preceded by CLI log lines). */
export function parseJsonReport(stdout) {
  const trimmed = String(stdout ?? '').trim();
  if (trimmed === '') return null;
  try {
    const value = JSON.parse(trimmed);
    return value && typeof value === 'object' ? value : null;
  } catch {
    // fall through: locate the outermost JSON object
  }
  const first = trimmed.indexOf('{');
  const last = trimmed.lastIndexOf('}');
  if (first === -1 || last <= first) return null;
  try {
    const value = JSON.parse(trimmed.slice(first, last + 1));
    return value && typeof value === 'object' ? value : null;
  } catch {
    return null;
  }
}

function excerpt(stdout, stderr, max = 2000) {
  const combined = [String(stdout ?? '').trim(), String(stderr ?? '').trim()].filter(Boolean).join('\n');
  if (combined.length <= max) return combined;
  return `…${combined.slice(combined.length - (max - 1))}`;
}

function writeLog(runDir, runId, stdout, stderr) {
  if (!runDir) return;
  try {
    mkdirSync(runDir, { recursive: true });
    const safe = String(runId ?? 'run').replace(/[^A-Za-z0-9_-]/g, '_');
    const log = `stdout:\n${String(stdout ?? '').slice(-64000)}\n\nstderr:\n${String(stderr ?? '').slice(-16000)}\n`;
    writeFileSync(join(runDir, `${safe}.log`), log, 'utf8');
  } catch {
    // logging is best effort; never fail the run because of it
  }
}

/**
 * @param {object} options
 * @param {string} options.workspace absolute workspace path
 * @param {string} options.runDir absolute run directory (sidecar logs)
 * @param {object} options.params runner.runUnit params
 * @param {(progress: object) => void} options.emit progress callback
 * @param {(active: {runId: string, cancel: () => void} | null) => void} options.register active-run registration
 */
export function runUnit({ workspace, runDir, params, emit, register }) {
  const runId = String(params?.run_id ?? '');
  const timeoutMs = Number.isFinite(params?.timeout_ms) && params.timeout_ms > 0
    ? Math.floor(params.timeout_ms)
    : DEFAULT_TIMEOUT_MS;
  let project;
  try {
    project = resolveProject(workspace, params?.project);
  } catch (error) {
    return Promise.reject(error);
  }
  const ngPath = locateNgCli(workspace);
  if (!ngPath) {
    return Promise.reject(new RunnerError(
      'NPM_DEPS_MISSING',
      "The Angular CLI was not found under node_modules/@angular/cli. Run 'npm install' in the project first.",
    ));
  }
  emit({ run_id: runId, ...ZERO_TOTALS, completed: 0, total: 0 });

  return new Promise((resolve, reject) => {
    const env = { ...process.env, CI: 'true', NG_CLI_ANALYTICS: 'false', FORCE_COLOR: '0' };
    delete env.NODE_OPTIONS;
    const args = [ngPath, 'test', project.name, '--no-watch', '--reporters', 'json'];
    let child;
    try {
      child = spawn(process.execPath, args, {
        cwd: workspace,
        env,
        stdio: ['ignore', 'pipe', 'pipe'],
        windowsHide: true,
      });
    } catch (error) {
      reject(new RunnerError('RUNNER_ERROR', `could not start the Angular CLI: ${error.message}`));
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
      finish(() => reject(new RunnerError('RUNNER_ERROR', `could not start the Angular CLI: ${error.message}`)));
    });
    child.on('close', (code, signal) => {
      finish(() => {
        writeLog(runDir, runId, stdout, stderr);
        if (cancelled) {
          resolve({ status: 'cancelled', build_ok: true, totals: { ...ZERO_TOTALS }, results: [] });
          return;
        }
        if (timedOut) {
          reject(new RunnerError('TIMEOUT', `The Angular test run exceeded its ${timeoutMs} ms time limit.`));
          return;
        }
        const report = parseJsonReport(stdout);
        if (report) {
          const results = mapVitestReport(report, workspace, params?.filter);
          const totals = computeTotals(results);
          emit({ run_id: runId, ...totals, completed: totals.total });
          resolve({ status: 'completed', build_ok: true, totals, results });
          return;
        }
        const combined = `${stdout}\n${stderr}`;
        const buildFailed = /error TS\d+|Application bundle generation failed|Build failed|\[ERROR\]/i.test(combined);
        if (buildFailed) {
          resolve({
            status: 'completed',
            build_ok: false,
            totals: { ...ZERO_TOTALS },
            results: [],
            error_message: excerpt(stdout, stderr),
          });
          return;
        }
        if (signal) {
          reject(new RunnerError('BROWSER_CRASH', `ng test was terminated (${signal}). ${excerpt(stdout, stderr)}`.trim()));
          return;
        }
        if (code !== 0) {
          reject(new RunnerError('RUNNER_ERROR', excerpt(stdout, stderr) || `ng test exited with code ${code}.`));
          return;
        }
        emit({ run_id: runId, ...ZERO_TOTALS, completed: 0, total: 0 });
        resolve({ status: 'completed', build_ok: true, totals: { ...ZERO_TOTALS }, results: [] });
      });
    });
  });
}
