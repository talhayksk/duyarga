// Vitest JSON report mapping (mirrors crates/testkit/src/vitest.rs).
// Outcomes: passed -> passed; failed -> failed; pending/todo/skipped/disabled
// and anything unknown -> skipped (never "passed").

export function mapVitestStatus(raw) {
  const status = String(raw ?? '').trim().toLowerCase();
  if (status === 'passed') return 'passed';
  if (status === 'failed') return 'failed';
  return 'skipped';
}

/** Normalizes a path to forward slashes, relative to `workspace` when inside it. */
export function normalizePath(raw, workspace) {
  let text = String(raw ?? '').trim().replace(/^"|"$/g, '').replace(/\\/g, '/');
  if (workspace) {
    const ws = String(workspace).replace(/\\/g, '/').replace(/\/+$/, '');
    if (text.startsWith(`${ws}/`)) {
      text = text.slice(ws.length + 1);
    }
  }
  while (text.startsWith('./')) {
    text = text.slice(2);
  }
  return text;
}

function parseLocation(messages, testFile) {
  const baseOfTest = testFile ? testFile.split('/').pop() : null;
  let first = null;
  let preferred = null;
  const re = /(?:^|[\s(])((?:[A-Za-z]:)?[^\s():]+\.(?:ts|tsx|mts|cts|js|mjs|cjs|jsx)):(\d+)(?::\d+)?/g;
  for (const message of messages) {
    for (const line of String(message).split(/\r?\n/)) {
      re.lastIndex = 0;
      let match;
      while ((match = re.exec(line)) !== null) {
        const file = normalizePath(match[1], null);
        const lineNo = Number.parseInt(match[2], 10);
        if (!Number.isFinite(lineNo) || lineNo <= 0) continue;
        const candidate = { file, line: lineNo };
        if (first === null) first = candidate;
        const endsWithBase = baseOfTest !== null && (file === testFile || file.endsWith(`/${baseOfTest}`) || file === baseOfTest);
        if (endsWithBase && preferred === null) preferred = candidate;
      }
    }
  }
  return preferred ?? first;
}

function truncate(text, max) {
  const value = String(text ?? '');
  if (value.length <= max) return value;
  return `${value.slice(0, max - 1)}…`;
}

export const MAX_MESSAGE_CHARS = 8000;
export const MAX_STACK_CHARS = 4000;

/**
 * Maps a parsed Vitest JSON report into protocol results
 * (`{test_key, test_name, full_name, suite, outcome, duration_ms, failure}`).
 */
export function mapVitestReport(report, workspace, filter) {
  const results = [];
  const files = report && Array.isArray(report.testResults) ? report.testResults : [];
  for (const file of files) {
    const rawName = typeof file.name === 'string' ? file.name : '';
    const relFile = rawName ? normalizePath(rawName, workspace) : '';
    const assertions = Array.isArray(file.assertionResults) ? file.assertionResults : [];
    for (const assertion of assertions) {
      const title = typeof assertion.title === 'string' ? assertion.title.trim() : '';
      const ancestors = Array.isArray(assertion.ancestorTitles)
        ? assertion.ancestorTitles.filter((t) => typeof t === 'string')
        : [];
      let fullName = typeof assertion.fullName === 'string' ? assertion.fullName.trim() : '';
      if (!fullName) {
        fullName = [...ancestors, title].filter((p) => p).join(' ');
      }
      if (!fullName) continue;
      const outcome = mapVitestStatus(assertion.status);
      let durationMs = null;
      if (typeof assertion.duration === 'number' && Number.isFinite(assertion.duration) && assertion.duration >= 0) {
        durationMs = Math.round(assertion.duration);
      }
      const messages = Array.isArray(assertion.failureMessages)
        ? assertion.failureMessages.filter((m) => typeof m === 'string' && m.trim() !== '')
        : [];
      let failure = null;
      if (outcome === 'failed') {
        const joined = messages.join('\n\n').trim();
        if (joined !== '') {
          const location = parseLocation(messages, relFile);
          failure = {
            message: truncate(joined, MAX_MESSAGE_CHARS),
            file: location ? location.file : null,
            line: location ? location.line : null,
            stack: truncate(joined, MAX_STACK_CHARS),
          };
        }
      }
      const testKey = relFile ? `${relFile} > ${fullName}` : fullName;
      results.push({
        test_key: testKey,
        test_name: title || fullName,
        full_name: fullName,
        suite: ancestors.join(' > '),
        outcome,
        duration_ms: durationMs,
        failure,
      });
    }
  }
  if (filter && typeof filter.test_key === 'string' && filter.test_key.trim() !== '') {
    const needle = filter.test_key.trim();
    return results.filter((r) => r.test_key.includes(needle) || r.full_name.includes(needle));
  }
  return results;
}

export function computeTotals(results) {
  const totals = { passed: 0, failed: 0, skipped: 0, total: 0 };
  for (const result of results) {
    if (result.outcome === 'passed') totals.passed += 1;
    else if (result.outcome === 'failed') totals.failed += 1;
    else totals.skipped += 1;
  }
  totals.total = totals.passed + totals.failed + totals.skipped;
  return totals;
}
