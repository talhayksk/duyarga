// Playwright e2e support for the Duyarga test runner sidecar (#17, protocol §5.7).
//
// Resolution rules (documented in .team/07-build-be.md §20):
//  * Playwright CLI: `DUYARGA_PLAYWRIGHT_CLI` (test/dev override, absolute path
//    to a JS CLI script run with `node`), then the project's
//    `node_modules/@playwright/test/cli.js`, `node_modules/playwright/cli.js`,
//    then the bundled placeholders under `<runner>/vendor/playwright/...`
//    (#29 packaging). None present -> `NO_PLAYWRIGHT`.
//  * Project config: `playwright.config.{ts,js,mjs,cjs,mts,cts}` at the
//    workspace root. A project must have a config and at least one e2e spec
//    file (`e2e/`, `tests/` or `playwright/` directory) before `discoverE2e`
//    reports `supported: true`; `tests.run` never writes files, Duyarga's own
//    config only arrives through an approved `test_write` write.
//
// The mapping functions are pure (plus bounded workspace reads for the spec
// source and screenshot copies) so they can be tested through the sidecar.

import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { RunnerError } from './protocol.js';
import { normalizePath } from './vitest.js';

const here = dirname(fileURLToPath(import.meta.url));
const runnerRoot = resolve(here, '..');

export const CONFIG_CANDIDATES = [
  'playwright.config.ts',
  'playwright.config.js',
  'playwright.config.mjs',
  'playwright.config.cjs',
  'playwright.config.mts',
  'playwright.config.cts',
];

const SPEC_DIRS = ['e2e', 'tests', 'playwright'];
const SPEC_SUFFIXES = ['.spec.ts', '.spec.js', '.spec.mjs', '.spec.cjs', '.test.ts', '.test.js'];
const MAX_SPEC_FILES = 500;
const MAX_SPEC_DEPTH = 5;
const MAX_SPEC_SOURCE_BYTES = 1024 * 1024;
export const MAX_SCREENSHOT_BYTES = 5 * 1024 * 1024;
/** Bundled Playwright browser cache relative to the runner root (#29 packaging). */
export const BUNDLED_BROWSERS_DIR = join('vendor', 'ms-playwright');

/**
 * Returns `<root>/vendor/ms-playwright` when `PLAYWRIGHT_BROWSERS_PATH` is not
 * set in `env` and that directory exists; otherwise `null`. An explicit env
 * value (including `"0"`) is never overridden and an absent directory is never
 * touched. `root` defaults to the runner directory and is injectable for tests.
 */
export function resolveBundledBrowsersPath(env = process.env, root = runnerRoot) {
  const current = env?.PLAYWRIGHT_BROWSERS_PATH;
  if (current !== undefined && current !== null && String(current).trim() !== '') {
    return null;
  }
  const candidate = resolve(root, BUNDLED_BROWSERS_DIR);
  try {
    if (statSync(candidate).isDirectory()) return candidate;
  } catch {
    // vendor directory absent
  }
  return null;
}
const MAX_MESSAGE_CHARS = 8000;
const MAX_STACK_CHARS = 4000;
const MAX_OUTPUT_CHARS = 2000;
const MAX_STEP_CHARS = 300;
const MAX_STEPS = 50;
export const FLAKY_PROOF = 'Kanıt: ilk denemede kaldı (son denemede geçti; flaky).';

function str(value) {
  return typeof value === 'string' ? value : '';
}

function truncate(text, max) {
  const value = String(text ?? '');
  if (value.length <= max) return value;
  return `${value.slice(0, max - 1)}…`;
}

/** Resolves the Playwright CLI script (see module header for the order). */
export function resolvePlaywrightCli(workspace) {
  const candidates = [];
  const override = process.env.DUYARGA_PLAYWRIGHT_CLI;
  if (typeof override === 'string' && override.trim() !== '') {
    candidates.push(resolve(override.trim()));
  }
  candidates.push(join(workspace, 'node_modules', '@playwright', 'test', 'cli.js'));
  candidates.push(join(workspace, 'node_modules', 'playwright', 'cli.js'));
  candidates.push(join(runnerRoot, 'vendor', 'playwright', 'node_modules', '@playwright', 'test', 'cli.js'));
  candidates.push(join(runnerRoot, 'vendor', 'playwright', 'node_modules', 'playwright', 'cli.js'));
  for (const candidate of candidates) {
    try {
      if (statSync(candidate).isFile()) return candidate;
    } catch {
      // keep looking
    }
  }
  return null;
}

/** Reads the version of the Playwright package next to the resolved CLI, if any. */
export function readPlaywrightVersion(cliPath) {
  if (!cliPath) return null;
  try {
    const parsed = JSON.parse(readFileSync(join(dirname(cliPath), 'package.json'), 'utf8'));
    const version = str(parsed.version).trim();
    return version === '' ? null : version;
  } catch {
    return null;
  }
}

/** `runner.hello` Playwright fields: version + bundled browser names. */
export function playwrightHelloInfo(workspace) {
  const cli = resolvePlaywrightCli(workspace);
  if (!cli) return { playwright_version: null, browsers: [] };
  return { playwright_version: readPlaywrightVersion(cli), browsers: ['chromium'] };
}

/** Finds the project's Playwright config at the workspace root (or null). */
export function findPlaywrightConfig(workspace) {
  for (const name of CONFIG_CANDIDATES) {
    try {
      if (statSync(join(workspace, name)).isFile()) return name;
    } catch {
      // keep looking
    }
  }
  return null;
}

function collectSpecFiles(dir, relPrefix, depth, out) {
  if (depth > MAX_SPEC_DEPTH || out.length >= MAX_SPEC_FILES) return;
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  entries.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  for (const entry of entries) {
    if (out.length >= MAX_SPEC_FILES) return;
    const name = entry.name;
    if (name.startsWith('.') || name === 'node_modules' || name === 'test-results' || name === 'playwright-report') {
      continue;
    }
    const rel = relPrefix ? `${relPrefix}/${name}` : name;
    const full = join(dir, name);
    if (entry.isDirectory()) {
      collectSpecFiles(full, rel, depth + 1, out);
    } else if (entry.isFile()) {
      const lower = name.toLowerCase();
      if (SPEC_SUFFIXES.some((suffix) => lower.endsWith(suffix))) {
        out.push(rel);
      }
    }
  }
}

/** Bounded, sorted workspace-relative list of e2e spec files. */
export function listE2eSpecFiles(workspace) {
  const out = [];
  for (const dirName of SPEC_DIRS) {
    const dir = join(workspace, dirName);
    try {
      if (statSync(dir).isDirectory()) collectSpecFiles(dir, dirName, 1, out);
    } catch {
      // directory absent
    }
  }
  out.sort();
  return out;
}

/** `runner.discoverE2e`: file-based resolution, never spawns Playwright. */
export function discoverE2e(workspace) {
  const cli = resolvePlaywrightCli(workspace);
  if (!cli) {
    return { supported: false, reason: 'NO_PLAYWRIGHT' };
  }
  const configPath = findPlaywrightConfig(workspace);
  if (!configPath) {
    return { supported: false, reason: 'NO_E2E_CONFIG' };
  }
  if (listE2eSpecFiles(workspace).length === 0) {
    return { supported: false, reason: 'NO_E2E_TESTS' };
  }
  return { supported: true, config_path: configPath };
}

/** Validates `config_path` as a workspace-relative existing file; throws RunnerError. */
export function resolveConfigPath(workspace, rawConfigPath) {
  const raw = String(rawConfigPath ?? '').trim();
  if (raw === '' || raw.includes('\\') || raw.includes(':') || raw.startsWith('/')) {
    throw new RunnerError('NO_E2E_CONFIG', 'The Playwright config path must be a workspace-relative path.');
  }
  const parts = raw.split('/');
  if (parts.some((p) => p === '' || p === '.' || p === '..')) {
    throw new RunnerError('NO_E2E_CONFIG', 'The Playwright config path must not contain empty, "." or ".." segments.');
  }
  const full = resolve(workspace, raw);
  if (!withinDir(workspace, full)) {
    throw new RunnerError('NO_E2E_CONFIG', 'The Playwright config path escapes the workspace.');
  }
  let stat;
  try {
    stat = statSync(full);
  } catch {
    throw new RunnerError('NO_E2E_CONFIG', `The Playwright config '${raw}' was not found in the workspace.`);
  }
  if (!stat.isFile()) {
    throw new RunnerError('NO_E2E_CONFIG', `The Playwright config '${raw}' is not a file.`);
  }
  return raw;
}

function withinDir(dir, candidate) {
  const rel = relative(resolve(dir), resolve(candidate));
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel));
}

function sha256Hex(text) {
  return createHash('sha256').update(text, 'utf8').digest('hex');
}

// ---------------------------------------------------------------------------
// Remaining steps heuristic (documented in .team/07-build-be.md §20)
// ---------------------------------------------------------------------------

/** Extracts ordered `test.step('name', ...)` names from a spec source text. */
export function extractTestSteps(source) {
  const steps = [];
  const re = /test\.step\(\s*(['"`])((?:\\.|(?!\1).)*)\1/g;
  let match;
  while ((match = re.exec(String(source ?? ''))) !== null) {
    const name = match[2].replace(/\\(['"`])/g, '$1').trim();
    if (name === '') continue;
    steps.push(truncate(name, MAX_STEP_CHARS));
    if (steps.length >= MAX_STEPS) break;
  }
  return steps;
}

/** Longest `›` separated step chain found in a Playwright error message/stack. */
export function extractArrowChain(text) {
  let best = [];
  for (const rawLine of String(text ?? '').split(/\r?\n/)) {
    if (!rawLine.includes('›')) continue;
    const parts = rawLine
      .split('›')
      .map((part, index) => (index === 0 ? part.replace(/^\s*\d+\)\s*/, '') : part).trim())
      .filter((part) => part !== '');
    if (parts.length > best.length) best = parts;
  }
  return best;
}

/**
 * Combines spec `test.step` names with the Playwright `›` chain: the chain's
 * last matched step is where the test failed, so that step and every step
 * after it are the remaining steps. Without spec steps the non-location chain
 * segments are used.
 */
export function computeRemainingSteps(sourceSteps, chainParts) {
  if (sourceSteps.length > 0) {
    let lastIdx = -1;
    for (const part of chainParts) {
      const idx = sourceSteps.indexOf(part);
      if (idx > lastIdx) lastIdx = idx;
    }
    const remaining = lastIdx >= 0 ? sourceSteps.slice(lastIdx) : sourceSteps.slice();
    return remaining.slice(0, MAX_STEPS).map((s) => truncate(s, MAX_STEP_CHARS));
  }
  const steps = chainParts
    .filter((p) => !/\.(?:ts|tsx|mts|cts|js|mjs|cjs)(?::\d+(?::\d+)?)?$/.test(p))
    .map((s) => truncate(s, MAX_STEP_CHARS));
  return steps.slice(0, MAX_STEPS);
}

function readSpecSource(workspace, specFile) {
  const rel = normalizePath(specFile, workspace);
  if (!rel || rel.startsWith('/') || rel.includes(':') || rel.split('/').some((p) => p === '..' || p === '')) {
    return '';
  }
  const full = resolve(workspace, rel);
  if (!withinDir(workspace, full)) return '';
  try {
    const stat = statSync(full);
    if (!stat.isFile() || stat.size > MAX_SPEC_SOURCE_BYTES) return '';
    return readFileSync(full, 'utf8');
  } catch {
    return '';
  }
}

// ---------------------------------------------------------------------------
// Playwright JSON report mapping
// ---------------------------------------------------------------------------

const FAILED_RESULT_STATUSES = new Set(['failed', 'timedOut', 'interrupted']);

function classifyTest(test, results) {
  const status = str(test.status).trim().toLowerCase();
  if (status === 'expected') return { outcome: 'passed', flaky: false };
  if (status === 'skipped') return { outcome: 'skipped', flaky: false };
  if (status === 'unexpected') return { outcome: 'failed', flaky: false };
  if (status === 'flaky') return { outcome: 'failed', flaky: true };
  if (results.length === 0) return { outcome: 'skipped', flaky: false };
  if (results.every((r) => str(r.status) === 'skipped')) return { outcome: 'skipped', flaky: false };
  const last = results[results.length - 1];
  const lastStatus = str(last.status);
  const expectedStatus = str(test.expectedStatus) || 'passed';
  if (lastStatus === 'skipped') return { outcome: 'skipped', flaky: false };
  if (lastStatus === expectedStatus || lastStatus === 'passed') {
    const earlierFailed = results.slice(0, -1).some((r) => FAILED_RESULT_STATUSES.has(str(r.status)));
    return earlierFailed ? { outcome: 'failed', flaky: true } : { outcome: 'passed', flaky: false };
  }
  return { outcome: 'failed', flaky: false };
}

function resultError(result) {
  if (result && result.error && typeof result.error === 'object') return result.error;
  if (result && Array.isArray(result.errors) && result.errors.length > 0) return result.errors[0];
  return null;
}

function parseErrorLocation(text, specFile, workspace) {
  const re = /((?:[A-Za-z]:)?[^\s():]+\.(?:ts|tsx|mts|cts|js|mjs|cjs)):(\d+)(?::(\d+))?/g;
  const baseOfSpec = specFile ? specFile.split('/').pop() : null;
  let first = null;
  for (const line of String(text ?? '').split(/\r?\n/)) {
    re.lastIndex = 0;
    let match;
    while ((match = re.exec(line)) !== null) {
      const file = normalizePath(match[1], workspace);
      const lineNo = Number.parseInt(match[2], 10);
      if (!Number.isFinite(lineNo) || lineNo <= 0) continue;
      const candidate = { file, line: lineNo };
      if (first === null) first = candidate;
      if (baseOfSpec && (file === specFile || file.endsWith(`/${baseOfSpec}`) || file === baseOfSpec)) {
        return candidate;
      }
    }
  }
  return first;
}

function locateAttachment(workspace, runDir, rawPath) {
  const norm = String(rawPath ?? '').replace(/\\/g, '/').trim();
  if (norm === '') return null;
  const candidates = [];
  if (norm.startsWith('/') || /^[A-Za-z]:\//.test(norm)) {
    candidates.push(norm);
  } else {
    candidates.push(resolve(workspace, norm));
    candidates.push(resolve(runDir, norm));
  }
  for (const candidate of candidates) {
    if (!withinDir(workspace, candidate) && !withinDir(runDir, candidate)) continue;
    try {
      if (statSync(candidate).isFile()) return candidate;
    } catch {
      // try next candidate
    }
  }
  return null;
}

/** Copies the failure screenshot (image/png attachment) under `<runDir>/shots/`. */
export function copyFailureScreenshot(workspace, runDir, testKey, results) {
  for (let i = results.length - 1; i >= 0; i -= 1) {
    const result = results[i];
    const attachments = Array.isArray(result?.attachments) ? result.attachments : [];
    for (const attachment of attachments) {
      const rawPath = str(attachment?.path);
      if (rawPath === '') continue;
      const contentType = str(attachment?.contentType).toLowerCase();
      const isPng = contentType === 'image/png' || (contentType === '' && /\.png$/i.test(rawPath));
      if (!isPng) continue;
      const source = locateAttachment(workspace, runDir, rawPath);
      if (!source) continue;
      try {
        const stat = statSync(source);
        if (!stat.isFile() || stat.size > MAX_SCREENSHOT_BYTES) continue;
        const bytes = readFileSync(source);
        if (bytes.length === 0 || bytes.length > MAX_SCREENSHOT_BYTES) continue;
        const shotsDir = join(runDir, 'shots');
        mkdirSync(shotsDir, { recursive: true });
        const name = `${sha256Hex(testKey).slice(0, 16)}.png`;
        writeFileSync(join(shotsDir, name), bytes);
        return `shots/${name}`;
      } catch {
        // try the next attachment
      }
    }
  }
  return null;
}

/**
 * Maps a parsed Playwright JSON report into the shared protocol result shape:
 * `{test_key, test_name, full_name, suite, outcome, duration_ms, failure:
 *   {message, file, line, stack, remaining_steps}, remaining_steps,
 *   screenshot_path?, output_excerpt?}` (optional fields only on failed tests).
 * `expected -> passed`; `unexpected` and `flaky` -> failed (flaky carries the
 * proof note); `skipped -> skipped`.
 */
export function mapPlaywrightReport(report, workspace, runDir) {
  const out = [];
  const specSourceCache = new Map();
  const sourceStepsFor = (file) => {
    if (!specSourceCache.has(file)) {
      specSourceCache.set(file, extractTestSteps(readSpecSource(workspace, file)));
    }
    return specSourceCache.get(file);
  };

  const processSpec = (spec, ancestors, inheritedFile) => {
    const specFile = normalizePath(str(spec?.file) || inheritedFile, workspace);
    const title = str(spec?.title).trim();
    const titlePath = [...ancestors, title].filter((p) => p !== '');
    const fullName = titlePath.join(' > ');
    if (fullName === '') return;
    const tests = Array.isArray(spec?.tests) ? spec.tests : [];
    const multi = tests.length > 1;
    tests.forEach((test) => {
      const results = Array.isArray(test?.results) ? test.results : [];
      const { outcome, flaky } = classifyTest(test, results);
      const last = results.length > 0 ? results[results.length - 1] : null;
      let durationMs = null;
      const durationRaw = flaky ? (results[results.length - 1]?.duration) : last?.duration;
      if (typeof durationRaw === 'number' && Number.isFinite(durationRaw) && durationRaw >= 0) {
        durationMs = Math.round(durationRaw);
      }
      const projectName = str(test?.projectName).trim();
      let testKey = specFile ? `${specFile} > ${fullName}` : fullName;
      if (multi && projectName !== '' && !tests.every((t) => str(t?.projectName) === '')) {
        testKey = `${testKey} [${projectName}]`;
      }
      const item = {
        test_key: testKey,
        test_name: title || fullName,
        full_name: fullName,
        suite: ancestors.join(' > '),
        outcome,
        duration_ms: durationMs,
        failure: null,
      };
      if (outcome === 'failed') {
        const failedResult = flaky
          ? (results.find((r) => FAILED_RESULT_STATUSES.has(str(r.status))) ?? last)
          : last;
        const error = resultError(failedResult);
        const rawMessage = str(error?.message).trim();
        const statusLabel = str(failedResult?.status).trim() || 'failed';
        let message = rawMessage !== '' ? rawMessage : `Playwright test ${statusLabel}.`;
        if (flaky) {
          message = `${message}\n${FLAKY_PROOF}`;
        }
        const stackRaw = str(error?.stack).trim();
        let file = null;
        let line = null;
        const loc = error?.location;
        if (loc && typeof loc === 'object' && typeof loc.file === 'string' && loc.file.trim() !== '') {
          file = normalizePath(loc.file, workspace);
          const lineNo = Number(loc.line);
          if (Number.isFinite(lineNo) && lineNo > 0) line = Math.floor(lineNo);
        }
        if (file === null || line === null) {
          const parsed = parseErrorLocation(`${stackRaw}\n${rawMessage}`, specFile, workspace);
          if (file === null && parsed) file = parsed.file;
          if (line === null && parsed) line = parsed.line;
        }
        const chain = extractArrowChain(`${rawMessage}\n${stackRaw}`);
        const remainingSteps = computeRemainingSteps(sourceStepsFor(specFile), chain);
        const failure = {
          message: truncate(message, MAX_MESSAGE_CHARS),
          file,
          line,
          stack: stackRaw !== '' ? truncate(stackRaw, MAX_STACK_CHARS) : null,
          remaining_steps: remainingSteps,
        };
        item.failure = failure;
        item.remaining_steps = remainingSteps;
        const screenshotPath = copyFailureScreenshot(workspace, runDir, testKey, results);
        if (screenshotPath) item.screenshot_path = screenshotPath;
      }
      out.push(item);
    });
  };

  const walkSuites = (suites, ancestors, inheritedFile) => {
    if (!Array.isArray(suites)) return;
    for (const suite of suites) {
      const suiteFile = normalizePath(str(suite?.file) || inheritedFile, workspace);
      const suiteTitle = str(suite?.title).trim();
      const chain = suiteTitle !== '' && suiteTitle !== suiteFile
        ? [...ancestors, suiteTitle]
        : ancestors;
      const specs = Array.isArray(suite?.specs) ? suite.specs : [];
      for (const spec of specs) processSpec(spec, chain, suiteFile);
      walkSuites(suite?.suites, chain, suiteFile);
    }
  };
  walkSuites(report?.suites, [], '');
  return out;
}

/** Top-level Playwright report errors as one bounded string (empty when none). */
export function reportErrors(report) {
  if (!Array.isArray(report?.errors)) return '';
  return report.errors
    .map((e) => (typeof e === 'string' ? e : str(e?.message)))
    .filter((m) => m.trim() !== '')
    .join('\n')
    .trim();
}

/** Bounded tail of the child stdout/stderr for `output_excerpt`. */
export function outputExcerpt(stdout, stderr, max = MAX_OUTPUT_CHARS) {
  const combined = [String(stdout ?? '').trim(), String(stderr ?? '').trim()].filter(Boolean).join('\n');
  if (combined.length <= max) return combined;
  return `…${combined.slice(combined.length - (max - 1))}`;
}

/** Classifies a failed Playwright invocation without a JSON report. */
export function classifyFailureReason(stdout, stderr) {
  const text = `${stdout}\n${stderr}`;
  if (/Cannot find module ['"](?:@playwright\/test|playwright)['"]/i.test(text)) return 'NPM_DEPS_MISSING';
  if (/Executable doesn't exist|browserType\.launch|Please run the following command to download new browsers|Looks like Playwright Test or Playwright was just installed or updated/i.test(text)) {
    return 'BROWSER_MISSING';
  }
  return 'E2E_RUN_FAILED';
}

/** Maps `runner.runE2e` params into the fixed Playwright CLI argument list. */
export function buildPlaywrightArgs(cliPath, configPath, filter, runDir) {
  const args = [cliPath, 'test', '--config', configPath, '--reporter=json', '--output', join(runDir, 'test-results')];
  const grep = str(filter?.grep).trim();
  if (grep !== '') {
    args.push('--grep', grep);
  }
  return args;
}
