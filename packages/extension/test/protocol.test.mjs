// Cross-layer contract tests: the native-messaging wire payloads emitted by
// the extension must match crates/contract (d_ipc.rs) and the §13.2 D event
// domain (d_event.rs) exactly. Read-only against the contract sources.
import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { readFileSync } from 'node:fs';
import { webcrypto } from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const REPO_ROOT = path.resolve(ROOT, '..', '..');
const read = (rel) => readFileSync(path.join(REPO_ROOT, rel), 'utf8');

const D_IPC = read('crates/contract/src/d_ipc.rs');
const D_EVENT = read('crates/contract/src/d_event.rs');
const NM_INSTALL = read('crates/d_client/src/nm_install.rs');
const BG_SRC = readFileSync(path.join(ROOT, 'src', 'background.js'), 'utf8');
const CHROME_MANIFEST = JSON.parse(readFileSync(path.join(ROOT, 'src', 'manifest.chrome.json'), 'utf8'));
const FIREFOX_MANIFEST = JSON.parse(readFileSync(path.join(ROOT, 'src', 'manifest.firefox.json'), 'utf8'));

function loadBackgroundApi() {
  const sandbox = { console, atob, TextEncoder, setTimeout, clearTimeout, crypto: webcrypto };
  sandbox.globalThis = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(BG_SRC, sandbox, { filename: 'background.js' });
  return sandbox.DuyargaBackground;
}
const API = loadBackgroundApi();

function rustStructWireFields(source, name) {
  const match = new RegExp(`pub struct ${name}\\s*\\{([\\s\\S]*?)\\n\\}`).exec(source);
  assert.ok(match, `contract struct ${name} must exist`);
  const fields = [];
  let rename = null;
  for (const rawLine of match[1].split('\n')) {
    const line = rawLine.trim();
    if (!line) continue;
    const renameMatch = /^#\[serde\(rename = "([^"]+)"\)\]/.exec(line);
    if (renameMatch) {
      rename = renameMatch[1];
      continue;
    }
    const fieldMatch = /^pub\s+(\w+)\s*:\s*(.+?),?\s*$/.exec(line);
    if (fieldMatch) {
      fields.push({ wire: rename || fieldMatch[1], rust: fieldMatch[1], type: fieldMatch[2].replace(/,$/, '') });
      rename = null;
    }
  }
  return fields;
}

function rustWireEnum(source, name) {
  const match = new RegExp(`d_string_enum!\\(${name}\\s*\\{([\\s\\S]*?)\\}\\);`).exec(source);
  assert.ok(match, `contract enum ${name} must exist`);
  return [...match[1].matchAll(/=>\s*"([^"]+)"/g)].map((m) => m[1]);
}

const NmHelloFields = rustStructWireFields(D_IPC, 'NmHello');
const NmPageSubmitFields = rustStructWireFields(D_IPC, 'NmPageSubmit');
const NmConfigFields = rustStructWireFields(D_IPC, 'NmConfig');
const NmAckFields = rustStructWireFields(D_IPC, 'NmAck');
const DExtensionFileFields = rustStructWireFields(D_EVENT, 'DExtensionFile');
const DExtensionEventFields = rustStructWireFields(D_EVENT, 'DExtensionEvent');

const browsers = rustWireEnum(D_EVENT, 'DBrowser');
const kinds = rustWireEnum(D_EVENT, 'DExtensionKind');
const fieldTypes = rustWireEnum(D_EVENT, 'DFieldType');

test('contract constants match the extension (host name, firefox id, 8 KiB, protocol version)', () => {
  const hostName = /pub const NM_HOST_NAME: &str = "([^"]+)";/.exec(NM_INSTALL);
  const firefoxId = /pub const FIREFOX_EXTENSION_ID: &str = "([^"]+)";/.exec(NM_INSTALL);
  assert.ok(hostName && firefoxId, 'nm_install.rs constants found');
  assert.equal(hostName[1], 'com.duyarga.bridge');
  assert.equal(hostName[1], API.HOST_NAME);
  assert.equal(firefoxId[1], 'duyarga@duyarga.app');
  assert.equal(firefoxId[1], API.FIREFOX_EXTENSION_ID);
  assert.equal(firefoxId[1], FIREFOX_MANIFEST.browser_specific_settings.gecko.id);
  assert.equal(API.HOST_NAME, 'com.duyarga.bridge');

  const maxBytes = /pub const D_NM_MAX_MESSAGE_BYTES: usize = 8 \* 1024;/.exec(D_IPC);
  assert.ok(maxBytes, 'D_NM_MAX_MESSAGE_BYTES is 8 * 1024');
  assert.equal(API.MAX_MESSAGE_BYTES, 8 * 1024);
  assert.ok(/pub const D_IPC_PROTOCOL_VERSION: u32 = 1;/.test(D_IPC));
  assert.equal(API.PROTOCOL_VERSION, 1);
  for (const wire of ['hello', 'page_submit', 'config', 'ack']) {
    assert.ok(new RegExp(`wire_tag!\\(D\\w+, "${wire}"\\);`).test(D_IPC), `wire tag ${wire}`);
  }
});

test('closed vocabulary from §13.2 matches the contract enums', () => {
  assert.deepEqual([...API.BROWSERS], browsers);
  assert.deepEqual([...API.KINDS], kinds);
  assert.deepEqual([...API.FIELD_TYPES], fieldTypes);
  assert.deepEqual(browsers, ['chrome', 'edge', 'firefox']);
  assert.deepEqual(kinds, ['form_submit', 'xhr_submit']);
  assert.deepEqual(fieldTypes, ['password', 'email', 'tel', 'number', 'search', 'files', 'text']);
  assert.deepEqual(DExtensionFileFields.map((f) => f.wire), ['name', 'mime']);
});

test('hello payload keys equal contract NmHello fields exactly', () => {
  assert.deepEqual(NmHelloFields.map((f) => f.wire).sort(), ['browser', 'ext_id', 'ext_version', 'type', 'v']);
  const hello = API.buildHello('chrome', CHROME_MANIFEST.version, 'ocjmidhlcjendanhhifhfbfebmoldoin');
  assert.deepEqual(Object.keys(hello).sort(), NmHelloFields.map((f) => f.wire).sort());
  assert.equal(hello.v, 1);
  assert.equal(hello.type, 'hello');
  assert.equal(hello.ext_version, CHROME_MANIFEST.version);
});

test('page_submit payload keys equal contract NmPageSubmit fields exactly (no unknown fields)', () => {
  assert.deepEqual(NmPageSubmitFields.map((f) => f.wire).sort(), [
    'browser',
    'field_types',
    'files',
    'kind',
    'observed_at',
    'site_host',
    'type',
    'v',
  ]);
  const built = API.buildPageSubmitMessage(
    {
      observed_at: '2026-12-21T14:32:10.123Z',
      site_host: 'app.example.com',
      kind: 'form_submit',
      field_types: ['email', 'password', 'text'],
      files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
    },
    'firefox',
  );
  assert.equal(built.error, undefined);
  assert.deepEqual(Object.keys(built.message).sort(), NmPageSubmitFields.map((f) => f.wire).sort());
  assert.deepEqual(Object.keys(built.message.files[0]).sort(), DExtensionFileFields.map((f) => f.wire).sort());
  // Value domains come from the §13.2 enums.
  assert.ok(browsers.includes(built.message.browser));
  assert.ok(kinds.includes(built.message.kind));
  for (const type of built.message.field_types) assert.ok(fieldTypes.includes(type));
});

test('page_submit carries the §13.2 DExtensionEvent domain without page content', () => {
  // DExtensionEvent is the core-side stored row: it adds id/period_id/ts_utc and
  // extension_version. On the wire, extension_version travels in hello and
  // observed_at is mapped to ts_utc by nm-host/core; no extra fields may appear.
  const eventWire = DExtensionEventFields.map((f) => f.wire);
  for (const expected of ['id', 'ts_utc', 'browser', 'extension_version', 'site_host', 'kind', 'field_types', 'files']) {
    assert.ok(eventWire.includes(expected), `DExtensionEvent has ${expected}`);
  }
  const pageSubmitWire = NmPageSubmitFields.map((f) => f.wire);
  for (const coreOnly of ['id', 'period_id', 'ts_utc', 'extension_version']) {
    assert.equal(pageSubmitWire.includes(coreOnly), false, `wire payload must not carry ${coreOnly}`);
  }
  const built = API.buildPageSubmitMessage(
    {
      observed_at: '2026-12-21T14:32:10.123Z',
      site_host: 'app.example.com',
      kind: 'form_submit',
      field_types: ['text'],
      files: [],
    },
    'chrome',
  );
  assert.equal(built.error, undefined);
  assert.equal(Object.prototype.hasOwnProperty.call(built.message, 'extension_version'), false);
  // observed_at is the strict ISO-8601 UTC form produced by Date.toISOString().
  assert.match(built.message.observed_at, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/);
  assert.equal(new Date(built.message.observed_at).toISOString(), built.message.observed_at);
  // Unknown top-level fields are rejected (deny_unknown_fields equivalent).
  const rejected = API.buildPageSubmitMessage(
    {
      observed_at: '2026-12-21T14:32:10.123Z',
      site_host: 'app.example.com',
      kind: 'form_submit',
      field_types: ['text'],
      files: [],
      page_content: 'SECRET',
    },
    'chrome',
  );
  assert.deepEqual(JSON.parse(JSON.stringify(rejected)), { error: 'INVALID_PARAMS' });
});

test('host->extension messages (config, ack) use the contract NmConfig/NmAck field names', () => {
  assert.deepEqual(NmConfigFields.map((f) => f.wire).sort(), ['collect', 'd_enabled', 'type', 'v']);
  assert.deepEqual(NmAckFields.map((f) => f.wire).sort(), ['error_code', 'ok', 'type', 'v']);
  // The background script reads exactly these field names.
  for (const name of ['d_enabled', 'collect']) {
    assert.ok(BG_SRC.includes(`message.${name}`), `background reads config.${name}`);
  }
  for (const name of ['ok', 'error_code']) {
    assert.ok(BG_SRC.includes(`message.${name}`), `background reads ack.${name}`);
  }
  assert.ok(BG_SRC.includes("message.type === 'config'"));
  assert.ok(BG_SRC.includes("message.type === 'ack'"));
  assert.ok(BG_SRC.includes("type: 'page_submit'"));
  assert.ok(BG_SRC.includes("type: 'hello'"));
});
