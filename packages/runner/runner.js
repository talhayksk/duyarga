#!/usr/bin/env node
// Duyarga test runner sidecar (protocol §5.7): JSON-RPC 2.0 over NDJSON stdio.
//
// Usage: node runner.js --workspace <abs> --run-dir <abs> --protocol 1
//
// Methods (#13/#15 unit tests, #17 Playwright e2e):
//   runner.hello          {protocol:1} -> {protocol, runner_version, playwright_version, node_version, browsers}
//   runner.discoverUnit   {workspace}  -> {supported:true, projects, runner:"vitest"} | {supported:false, reason}
//   runner.runUnit        {run_id, workspace, project, filter?, timeout_ms}
//                                     -> {status, build_ok, totals, results}
//   runner.discoverE2e    {workspace}  -> {supported:true, config_path} | {supported:false, reason}
//   runner.runE2e         {run_id, workspace, config_path, filter?{grep}, base_url?, timeout_ms}
//                                     -> {status, build_ok, totals, results}
//   runner.cancel         {run_id}     -> {cancelled}          (notification: runner.cancelled)
//   runner.shutdown       {}           -> {} and exit
// Notifications: runner.progress {run_id, passed, failed, skipped, completed, total}.
//
// No port is opened; stdio only; the child runs with the user's rights.

import { createInterface } from 'node:readline';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  PROTOCOL_VERSION,
  RunnerError,
  notify,
  parseArgs,
  reply,
  replyError,
} from './src/protocol.js';
import { discoverUnit } from './src/angular.js';
import { runUnit } from './src/runUnit.js';
import { discoverE2e, runE2e } from './src/runE2e.js';
import { playwrightHelloInfo } from './src/playwright.js';

const here = dirname(fileURLToPath(import.meta.url));
let runnerVersion = '0.1.0';
try {
  runnerVersion = JSON.parse(readFileSync(join(here, 'package.json'), 'utf8')).version ?? runnerVersion;
} catch {
  // keep default
}

const cli = parseArgs(process.argv.slice(2));
if (!cli.workspace || !cli.runDir || cli.protocol !== String(PROTOCOL_VERSION)) {
  process.stderr.write(
    'duyarga-runner: usage: node runner.js --workspace <abs> --run-dir <abs> --protocol 1\n',
  );
  process.exit(2);
}

const workspace = resolve(cli.workspace);
const runDir = resolve(cli.runDir);
let activeRun = null;
let shuttingDown = false;

function emitProgress(progress) {
  notify(process.stdout, 'runner.progress', progress);
}

function registerActive(active) {
  activeRun = active;
}

async function handleRequest(id, method, params) {
  switch (method) {
    case 'runner.hello': {
      const requested = params && params.protocol;
      if (requested !== PROTOCOL_VERSION) {
        replyError(process.stdout, id, -32602, `Unsupported protocol version: ${requested}`);
        return;
      }
      reply(process.stdout, id, {
        protocol: PROTOCOL_VERSION,
        runner_version: runnerVersion,
        ...playwrightHelloInfo(workspace),
        node_version: process.version,
      });
      return;
    }
    case 'runner.discoverUnit': {
      const target = params && typeof params.workspace === 'string' && params.workspace !== ''
        ? resolve(params.workspace)
        : workspace;
      reply(process.stdout, id, discoverUnit(target));
      return;
    }
    case 'runner.discoverE2e': {
      const target = params && typeof params.workspace === 'string' && params.workspace !== ''
        ? resolve(params.workspace)
        : workspace;
      reply(process.stdout, id, discoverE2e(target));
      return;
    }
    case 'runner.runUnit': {
      if (activeRun) {
        replyError(process.stdout, id, -32000, 'A test run is already active.', 'RUNNER_ERROR');
        return;
      }
      const request = {
        ...(params ?? {}),
        workspace: params && typeof params.workspace === 'string' && params.workspace !== ''
          ? resolve(params.workspace)
          : workspace,
      };
      try {
        const result = await runUnit({
          workspace: request.workspace,
          runDir,
          params: request,
          emit: emitProgress,
          register: registerActive,
        });
        reply(process.stdout, id, result);
      } catch (error) {
        if (error instanceof RunnerError) {
          replyError(process.stdout, id, -32000, error.message, error.reason);
        } else {
          replyError(process.stdout, id, -32603, `runner failure: ${error?.message ?? error}`, 'RUNNER_ERROR');
        }
      }
      return;
    }
    case 'runner.runE2e': {
      if (activeRun) {
        replyError(process.stdout, id, -32000, 'A test run is already active.', 'RUNNER_ERROR');
        return;
      }
      const request = {
        ...(params ?? {}),
        workspace: params && typeof params.workspace === 'string' && params.workspace !== ''
          ? resolve(params.workspace)
          : workspace,
      };
      try {
        const result = await runE2e({
          workspace: request.workspace,
          runDir,
          params: request,
          emit: emitProgress,
          register: registerActive,
        });
        reply(process.stdout, id, result);
      } catch (error) {
        if (error instanceof RunnerError) {
          replyError(process.stdout, id, -32000, error.message, error.reason);
        } else {
          replyError(process.stdout, id, -32603, `runner failure: ${error?.message ?? error}`, 'RUNNER_ERROR');
        }
      }
      return;
    }
    case 'runner.cancel': {
      const runId = params && typeof params.run_id === 'string' ? params.run_id : '';
      let cancelled = false;
      if (activeRun && activeRun.runId === runId) {
        activeRun.cancel();
        cancelled = true;
        notify(process.stdout, 'runner.cancelled', { run_id: runId });
      }
      reply(process.stdout, id, { cancelled });
      return;
    }
    case 'runner.shutdown': {
      reply(process.stdout, id, {});
      shuttingDown = true;
      setImmediate(() => process.exit(0));
      return;
    }
    default: {
      replyError(process.stdout, id, -32601, `Method not found: ${method}`);
    }
  }
}

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on('line', (line) => {
  const trimmed = line.trim();
  if (trimmed === '') return;
  let message;
  try {
    message = JSON.parse(trimmed);
  } catch {
    return; // ignore malformed input lines
  }
  if (!message || typeof message !== 'object' || message.jsonrpc !== '2.0') return;
  const { id, method, params } = message;
  if (typeof method !== 'string') return;
  if (id === undefined || id === null) {
    // Notifications from the core (only runner.cancel is expected without id).
    if (method === 'runner.cancel' && activeRun && params && activeRun.runId === params.run_id) {
      activeRun.cancel();
      notify(process.stdout, 'runner.cancelled', { run_id: params.run_id });
    }
    return;
  }
  handleRequest(id, method, params ?? {}).catch((error) => {
    replyError(process.stdout, id, -32603, `runner failure: ${error?.message ?? error}`, 'RUNNER_ERROR');
  });
});
rl.on('close', () => {
  // The core closed stdout/stdin (parent died): stop any child and exit.
  if (activeRun) {
    try {
      activeRun.cancel();
    } catch {
      // ignore
    }
  }
  if (!shuttingDown) {
    process.exit(0);
  }
});
process.stdout.on('error', () => process.exit(0));
