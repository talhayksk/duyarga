// JSON-RPC 2.0 over NDJSON stdio helpers (protocol §5.7) and sidecar error type.
// One JSON object per line, UTF-8, '\n' terminated; no port is opened.

export const PROTOCOL_VERSION = 1;

/** Typed sidecar error whose `reason` becomes `test_runs.error_code`. */
export class RunnerError extends Error {
  /**
   * @param {string} reason stable reason code (NOT_ANGULAR, KARMA_UNSUPPORTED,
   *   UNSUPPORTED_RUNNER, NPM_DEPS_MISSING, BROWSER_CRASH, TIMEOUT, ...)
   * @param {string} message English diagnostic message
   */
  constructor(reason, message) {
    super(message);
    this.name = 'RunnerError';
    this.reason = reason;
  }
}

export function writeMessage(stream, message) {
  stream.write(`${JSON.stringify(message)}\n`);
}

export function reply(stream, id, result) {
  writeMessage(stream, { jsonrpc: '2.0', id, result });
}

export function replyError(stream, id, code, message, reason) {
  const error = { code, message };
  if (reason) {
    error.data = { reason };
  }
  writeMessage(stream, { jsonrpc: '2.0', id, error });
}

export function notify(stream, method, params) {
  writeMessage(stream, { jsonrpc: '2.0', method, params });
}

/** Parses CLI arguments: --workspace <abs> --run-dir <abs> --protocol <n>. */
export function parseArgs(argv) {
  const args = { workspace: null, runDir: null, protocol: null };
  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    const value = i + 1 < argv.length ? argv[i + 1] : null;
    if (key === '--workspace' && value !== null) {
      args.workspace = value;
      i += 1;
    } else if (key === '--run-dir' && value !== null) {
      args.runDir = value;
      i += 1;
    } else if (key === '--protocol' && value !== null) {
      args.protocol = value;
      i += 1;
    }
  }
  return args;
}
