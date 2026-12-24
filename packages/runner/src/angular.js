// Angular unit-test discovery (file-based, reads <workspace>/angular.json).
// Supported: builder `@angular/build:unit-test` with `options.runner` absent
// or `vitest`. Karma or any other builder/runner is reported as unsupported.

import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { RunnerError } from './protocol.js';

export const REASON_KARMA_UNSUPPORTED = 'KARMA_UNSUPPORTED';
export const REASON_UNSUPPORTED_RUNNER = 'UNSUPPORTED_RUNNER';
export const REASON_NO_TEST_TARGET = 'NO_TEST_TARGET';

function classifyTestTarget(builderRaw, runnerRaw) {
  const builder = String(builderRaw ?? '').trim().toLowerCase();
  if (builder === '@angular/build:unit-test') {
    const runner = String(runnerRaw ?? '').trim().toLowerCase();
    if (runner === '' || runner === 'vitest' || runner.includes('vitest')) {
      return { runner: 'vitest', supported: true, reason: null };
    }
    if (runner.includes('karma')) {
      return { runner: 'karma', supported: false, reason: REASON_KARMA_UNSUPPORTED };
    }
    return { runner: 'other', supported: false, reason: REASON_UNSUPPORTED_RUNNER };
  }
  if (builder.includes('karma')) {
    return { runner: 'karma', supported: false, reason: REASON_KARMA_UNSUPPORTED };
  }
  return { runner: 'other', supported: false, reason: REASON_UNSUPPORTED_RUNNER };
}

/**
 * Reads and classifies every project of `<workspace>/angular.json`.
 * @returns {{exists: boolean, projects: Array<{name: string, root: string, runner: string, supported: boolean, reason: string|null}>}}
 */
export function readAngularConfig(workspace) {
  const configPath = join(workspace, 'angular.json');
  if (!existsSync(configPath)) {
    return { exists: false, projects: [] };
  }
  let parsed;
  try {
    parsed = JSON.parse(readFileSync(configPath, 'utf8'));
  } catch {
    return { exists: false, projects: [] };
  }
  const projects = parsed && typeof parsed === 'object' ? parsed.projects : null;
  if (!projects || typeof projects !== 'object') {
    return { exists: false, projects: [] };
  }
  const out = [];
  for (const name of Object.keys(projects).sort()) {
    const project = projects[name] ?? {};
    const root = typeof project.root === 'string' ? project.root : '.';
    const targets = project.targets && typeof project.targets === 'object'
      ? project.targets
      : project.architect && typeof project.architect === 'object'
        ? project.architect
        : null;
    const testTarget = targets && typeof targets.test === 'object' ? targets.test : null;
    if (!testTarget) {
      out.push({ name, root, runner: 'none', supported: false, reason: REASON_NO_TEST_TARGET });
      continue;
    }
    const options = testTarget.options && typeof testTarget.options === 'object' ? testTarget.options : {};
    const classified = classifyTestTarget(testTarget.builder, options.runner);
    out.push({ name, root, runner: classified.runner, supported: classified.supported, reason: classified.reason });
  }
  return { exists: true, projects: out };
}

/** `runner.discoverUnit` result object (protocol §5.7). */
export function discoverUnit(workspace) {
  const config = readAngularConfig(workspace);
  if (!config.exists) {
    return { supported: false, reason: 'NOT_ANGULAR' };
  }
  const supported = config.projects.filter((p) => p.supported);
  if (supported.length > 0) {
    return {
      supported: true,
      projects: supported.map((p) => ({ name: p.name, root: p.root })),
      runner: 'vitest',
    };
  }
  if (config.projects.some((p) => p.reason === REASON_KARMA_UNSUPPORTED)) {
    return { supported: false, reason: REASON_KARMA_UNSUPPORTED };
  }
  if (config.projects.some((p) => p.reason === REASON_UNSUPPORTED_RUNNER)) {
    return { supported: false, reason: REASON_UNSUPPORTED_RUNNER };
  }
  return { supported: false, reason: REASON_NO_TEST_TARGET };
}

/**
 * Resolves the project of a `runner.runUnit` call; throws `RunnerError` with
 * the stable reason code when the project is missing or unsupported.
 */
export function resolveProject(workspace, projectName) {
  const config = readAngularConfig(workspace);
  if (!config.exists) {
    throw new RunnerError('NOT_ANGULAR', 'No angular.json was found in the workspace.');
  }
  const name = String(projectName ?? '').trim();
  const project = config.projects.find((p) => p.name === name);
  if (!project) {
    throw new RunnerError('NO_TEST_TARGET', `No Angular project named '${name}' exists in angular.json.`);
  }
  if (!project.supported) {
    throw new RunnerError(
      project.reason ?? REASON_UNSUPPORTED_RUNNER,
      project.reason === REASON_KARMA_UNSUPPORTED
        ? `The Angular project '${name}' uses Karma, which this runner does not support.`
        : `The Angular project '${name}' does not use the supported @angular/build:unit-test (Vitest) runner.`,
    );
  }
  return project;
}

/** Locates `@angular/cli`'s ng.js under the workspace's node_modules. */
export function locateNgCli(workspace) {
  const candidates = [
    join(workspace, 'node_modules', '@angular', 'cli', 'bin', 'ng.js'),
  ];
  for (const candidate of candidates) {
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  return null;
}
