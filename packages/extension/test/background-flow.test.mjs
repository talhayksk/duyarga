// Background script tests (architecture §5.8, §13.4, §13.5 S4a):
// hello/config/ack flow, collect gating, 8 KiB limit, fail-closed states.
import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';

const BG_SRC = readFileSync(new URL('../src/background.js', import.meta.url), 'utf8');
const KEYS = JSON.parse(readFileSync(new URL('../keys/chrome-key.json', import.meta.url), 'utf8'));

const CHROME_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36';
const EDGE_UA = `${CHROME_UA} Edg/120.0.0.0`;
const FIREFOX_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0';
const CHROME_MANIFEST = { version: '0.1.0', key: KEYS.key };
const FIREFOX_MANIFEST = { version: '0.1.0' };
const CONTENT_SENDER = { id: 'duyarga-test-extension', tab: { id: 1 } };
const POPUP_SENDER = {};

const flush = (ms = 5) => new Promise((resolve) => setTimeout(resolve, ms));
// Objects created inside the vm context have a different prototype; compare
// plain JSON copies so deepStrictEqual only checks structure and values.
const plain = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
const same = (actual, expected, message) => assert.deepEqual(plain(actual), plain(expected), message);

function loadBackgroundApi() {
  const sandbox = { console, atob, TextEncoder, setTimeout, clearTimeout, crypto: webcrypto };
  sandbox.globalThis = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(BG_SRC, sandbox, { filename: 'background.js' });
  return sandbox.DuyargaBackground;
}
const API = loadBackgroundApi();

function createFakeChrome({ manifest, storage = {}, connectNativeImpl } = {}) {
  const messageListeners = [];
  const calls = { connectNative: [], storageSet: [], storageGet: [] };
  const state = { storage: { ...storage } };
  const runtime = {
    id: 'duyarga-test-extension',
    onMessage: { addListener: (fn) => messageListeners.push(fn) },
    getManifest: () => manifest,
    connectNative: (name) => {
      calls.connectNative.push(name);
      if (connectNativeImpl) return connectNativeImpl(name);
      throw new Error('Specified native messaging host not found.');
    },
  };
  const local = {
    get(keys, callback) {
      calls.storageGet.push(keys);
      const out = {};
      for (const key of keys) {
        if (Object.prototype.hasOwnProperty.call(state.storage, key)) out[key] = state.storage[key];
      }
      if (callback) callback(out);
      return Promise.resolve(out);
    },
    set(values, callback) {
      calls.storageSet.push({ ...values });
      Object.assign(state.storage, values);
      if (callback) callback();
      return Promise.resolve();
    },
  };
  return { chrome: { runtime, storage: { local } }, messageListeners, calls, state };
}

function createFakePort({ onPost } = {}) {
  const messageListeners = [];
  const disconnectListeners = [];
  const port = {
    posted: [],
    disconnectCalls: 0,
    postError: null,
    postMessage(message) {
      if (port.postError) throw port.postError;
      port.posted.push(JSON.parse(JSON.stringify(message)));
      if (onPost) onPost(port, message);
    },
    disconnect() {
      port.disconnectCalls += 1;
    },
    onMessage: { addListener: (fn) => messageListeners.push(fn) },
    onDisconnect: { addListener: (fn) => disconnectListeners.push(fn) },
    emit(message) {
      for (const fn of messageListeners.slice()) fn(message);
    },
    emitDisconnect() {
      for (const fn of disconnectListeners.slice()) fn();
    },
  };
  return port;
}

function autoHost({ collect = true, dEnabled = true, ackOk = true, ackErrorCode } = {}) {
  const controller = { port: null, collect, dEnabled, ackOk, ackErrorCode };
  const connectNativeImpl = () => {
    const port = createFakePort({
      onPost(p, message) {
        if (message.type === 'hello') {
          p.emit({ v: 1, type: 'config', d_enabled: controller.dEnabled, collect: controller.collect });
        } else if (message.type === 'page_submit') {
          const ack = { v: 1, type: 'ack', ok: controller.ackOk };
          if (!controller.ackOk) ack.error_code = controller.ackErrorCode ?? 'INVALID_PARAMS';
          p.emit(ack);
        }
      },
    });
    controller.port = port;
    return port;
  };
  return { controller, connectNativeImpl };
}

async function setupBackground({
  ua = CHROME_UA,
  manifest = CHROME_MANIFEST,
  storage,
  connectNativeImpl,
  gateTimeoutMs,
  ackTimeoutMs,
} = {}) {
  const fake = createFakeChrome({ manifest, storage, connectNativeImpl });
  const env = {
    chrome: fake.chrome,
    navigator: { userAgent: ua },
    crypto: webcrypto,
    setTimeout,
    clearTimeout,
  };
  if (gateTimeoutMs !== undefined) env.gateTimeoutMs = gateTimeoutMs;
  if (ackTimeoutMs !== undefined) env.ackTimeoutMs = ackTimeoutMs;
  const bg = API.createBackground(env);
  await bg.init();
  // Wait for the hello handshake to settle (the chrome id is derived with
  // WebCrypto, so posting hello is asynchronous). `helloPosted` flips after
  // postMessage returns, which for autoHost already includes the sync config.
  for (let i = 0; i < 400; i += 1) {
    if (!bg.state.connected || bg.state.helloPosted) break;
    await flush(5);
  }
  await flush(0);
  return { bg, ...fake };
}

async function waitForHello(hostController) {
  for (let i = 0; i < 400; i += 1) {
    if (hostController.port && hostController.port.posted.length > 0) return hostController.port;
    await flush(5);
  }
  return hostController.port;
}

function validPayload(overrides = {}) {
  return {
    observed_at: '2026-12-21T14:32:10.123Z',
    site_host: 'app.example.com',
    kind: 'form_submit',
    field_types: ['email', 'password', 'text'],
    files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
    ...overrides,
  };
}

function payloadWithJsonLength(target) {
  const make = (k, nameLen) => ({
    observed_at: '2026-12-21T14:32:10.123Z',
    site_host: 'app.example.com',
    kind: 'form_submit',
    field_types: new Array(k).fill('text'),
    files: [{ name: 'a'.repeat(nameLen), mime: 'application/pdf' }],
  });
  for (let k = 0; k < 2000; k += 1) {
    const built = API.buildPageSubmitMessage(make(k, 1), 'chrome');
    assert.ok(built.message, 'builder accepts the probe payload');
    const len = API.utf8ByteLength(JSON.stringify(built.message));
    const nameLen = target - (len - 1);
    if (nameLen >= 1 && nameLen <= 255) return make(k, nameLen);
  }
  throw new Error(`cannot build a payload of exactly ${target} bytes`);
}

test('hello is sent on connect to com.duyarga.bridge with the fixed extension ids', async () => {
  const chromeHost = autoHost();
  const chrome = await setupBackground({ connectNativeImpl: chromeHost.connectNativeImpl });
  same(chrome.calls.connectNative, ['com.duyarga.bridge']);
  const hello = chromeHost.controller.port.posted[0];
  same(hello, {
    v: 1,
    type: 'hello',
    browser: 'chrome',
    ext_version: '0.1.0',
    ext_id: KEYS.id,
  });
  same(Object.keys(hello).sort(), ['browser', 'ext_id', 'ext_version', 'type', 'v']);

  const edgeHost = autoHost();
  const edge = await setupBackground({ ua: EDGE_UA, connectNativeImpl: edgeHost.connectNativeImpl });
  assert.equal(edgeHost.controller.port.posted[0].browser, 'edge');
  assert.equal(edgeHost.controller.port.posted[0].ext_id, KEYS.id);
  assert.equal(edge.bg.status().browser, 'edge');

  const firefoxHost = autoHost();
  const firefox = await setupBackground({ ua: FIREFOX_UA, manifest: FIREFOX_MANIFEST, connectNativeImpl: firefoxHost.connectNativeImpl });
  same(firefoxHost.controller.port.posted[0], {
    v: 1,
    type: 'hello',
    browser: 'firefox',
    ext_version: '0.1.0',
    ext_id: 'duyarga@duyarga.app',
  });
  assert.equal(firefox.bg.status().browser, 'firefox');
});

test('config controls collection: gate and page_submit obey collect, live config pushes apply', async () => {
  const host = autoHost({ collect: true, dEnabled: true });
  const { bg, state } = await setupBackground({ connectNativeImpl: host.connectNativeImpl });

  let gate = await bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  same(gate, { collect: true });
  const status = bg.status();
  assert.equal(status.connected, true);
  assert.equal(status.d_enabled, true);
  assert.equal(status.collect, true);

  // Live config push: D off -> collecting stops immediately.
  host.controller.port.emit({ v: 1, type: 'config', d_enabled: false, collect: false });
  gate = await bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  same(gate, { collect: false });
  assert.equal(bg.status().d_enabled, false);
  assert.equal(bg.status().collect, false);

  // Extension disabled for this browser in the app (d_enabled true, collect false).
  host.controller.port.emit({ v: 1, type: 'config', d_enabled: true, collect: false });
  gate = await bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  same(gate, { collect: false });
  const postedBefore = host.controller.port.posted.length;
  const result = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
  );
  same(result, { ok: false, error_code: 'NOT_COLLECTING' });
  assert.equal(host.controller.port.posted.length, postedBefore, 'nothing is posted when collect=false');
  assert.equal(state.storage.last_submission, undefined);
});

test('page_submit is forwarded with the exact contract shape, ack relayed, summary stored without file names', async () => {
  const host = autoHost({ collect: true, ackOk: true });
  const { bg, state } = await setupBackground({ connectNativeImpl: host.connectNativeImpl });

  const result = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
  );
  same(result, { ok: true });

  const posted = host.controller.port.posted;
  assert.equal(posted.length, 2, 'hello + one page_submit');
  const forwarded = posted[1];
  same(forwarded, {
    v: 1,
    type: 'page_submit',
    observed_at: '2026-12-21T14:32:10.123Z',
    browser: 'chrome',
    site_host: 'app.example.com',
    kind: 'form_submit',
    field_types: ['email', 'password', 'text'],
    files: [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }],
  });
  same(Object.keys(forwarded).sort(), [
    'browser',
    'field_types',
    'files',
    'kind',
    'observed_at',
    'site_host',
    'type',
    'v',
  ]);

  const summary = {
    observed_at: '2026-12-21T14:32:10.123Z',
    site_host: 'app.example.com',
    kind: 'form_submit',
    field_types: ['email', 'password', 'text'],
    file_count: 1,
    ok: true,
  };
  same(state.storage.last_submission, summary);
  same(bg.status().last_submission, summary);
  assert.equal(JSON.stringify(summary).includes('teklif'), false, 'summary never carries file names');
});

test('host ack ok:false is relayed and recorded', async () => {
  const host = autoHost({ collect: true, ackOk: false, ackErrorCode: 'INVALID_PARAMS' });
  const { bg, state } = await setupBackground({ connectNativeImpl: host.connectNativeImpl });
  const result = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
  );
  same(result, { ok: false, error_code: 'INVALID_PARAMS' });
  assert.equal(state.storage.last_submission.ok, false);
  assert.equal(state.storage.last_submission.error_code, 'INVALID_PARAMS');

  const hostNoCode = autoHost({ collect: true, ackOk: false, ackErrorCode: '' });
  const second = await setupBackground({ connectNativeImpl: hostNoCode.connectNativeImpl });
  const result2 = await second.bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
  );
  same(result2, { ok: false, error_code: 'HOST_REJECTED' });
});

test('invalid payloads are rejected with INVALID_PARAMS and never forwarded', async () => {
  const host = autoHost({ collect: true });
  const { bg, state } = await setupBackground({ connectNativeImpl: host.connectNativeImpl });
  const postedBefore = host.controller.port.posted.length;

  const tooManyFiles = Array.from({ length: 21 }, (_, i) => ({ name: `f${i}.txt`, mime: 'text/plain' }));
  const badPayloads = [
    null,
    'string',
    { ...validPayload(), values: ['SECRET-FIELD-VALUE'] },
    { ...validPayload(), extension_version: '0.1.0' },
    validPayload({ files: [{ name: 'a.pdf', mime: 'application/pdf', content: 'SECRET-FILE-CONTENT' }] }),
    validPayload({ field_types: ['email', 'hidden'] }),
    validPayload({ field_types: ['text', 'date'] }),
    validPayload({ field_types: 'email' }),
    validPayload({ files: tooManyFiles }),
    validPayload({ files: [{ name: 'x'.repeat(256), mime: 'text/plain' }] }),
    validPayload({ files: [{ name: 'a.txt', mime: '' }] }),
    validPayload({ files: [{ name: 'a.txt', mime: 'm'.repeat(101) }] }),
    validPayload({ files: [{ name: '', mime: 'text/plain' }] }),
    validPayload({ site_host: 'App.example.com' }),
    validPayload({ site_host: 'a..b.test' }),
    validPayload({ site_host: 'a'.repeat(254) }),
    validPayload({ site_host: 'bad_host' }),
    validPayload({ kind: 'other_kind' }),
    validPayload({ observed_at: '2026-12-21 14:32:10' }),
    validPayload({ observed_at: '2026-12-21T14:32:10Z' }),
    validPayload({ observed_at: '2026-12-21T14:32:10.123+03:00' }),
    validPayload({ field_types: undefined }),
  ];
  for (const payload of badPayloads) {
    const result = await bg.handleContentMessage(
      { type: 'duyarga.page_submit', payload },
      CONTENT_SENDER,
    );
    same(result, { ok: false, error_code: 'INVALID_PARAMS' }, JSON.stringify(payload));
  }
  // Unknown top-level fields such as `type` must not be smuggled either.
  const smuggled = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload(), extra: 'SECRET' },
    CONTENT_SENDER,
  );
  same(smuggled, { ok: true }, 'message-level extras do not reach the payload');
  const forwarded = host.controller.port.posted[postedBefore];
  assert.equal(host.controller.port.posted.length, postedBefore + 1);
  same(Object.keys(forwarded).sort(), [
    'browser',
    'field_types',
    'files',
    'kind',
    'observed_at',
    'site_host',
    'type',
    'v',
  ]);
  assert.equal(JSON.stringify(host.controller.port.posted).includes('SECRET'), false);
  assert.equal(state.storage.last_submission.ok, true);
});

test('8 KiB limit: exactly 8192 bytes is forwarded, 8193 bytes is rejected locally and never posted', async () => {
  const host = autoHost({ collect: true });
  const { bg, state } = await setupBackground({ connectNativeImpl: host.connectNativeImpl });

  const exactPayload = payloadWithJsonLength(8192);
  const exactResult = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: exactPayload },
    CONTENT_SENDER,
  );
  same(exactResult, { ok: true });
  const forwarded = host.controller.port.posted[1];
  assert.equal(API.utf8ByteLength(JSON.stringify(forwarded)), 8192);

  const postedBefore = host.controller.port.posted.length;
  const summaryBefore = state.storage.last_submission;
  const overPayload = payloadWithJsonLength(8193);
  const overResult = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: overPayload },
    CONTENT_SENDER,
  );
  same(overResult, { ok: false, error_code: 'MESSAGE_TOO_LARGE' });
  assert.equal(host.controller.port.posted.length, postedBefore, 'oversize message is not posted');
  same(state.storage.last_submission, summaryBefore);
  assert.equal(API.MAX_MESSAGE_BYTES, 8192);
});

test('host unavailable: connectNative throwing is silent and collection stays off', async () => {
  const { bg, calls } = await setupBackground();
  assert.ok(calls.connectNative.length >= 1);
  const status = bg.status();
  assert.equal(status.connected, false);
  assert.equal(status.collect, false);
  const gate = await bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  same(gate, { collect: false });
  const result = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
  );
  same(result, { ok: false, error_code: 'NOT_COLLECTING' });
});

test('host disconnecting during the handshake resolves the gate fail-closed without waiting the timeout', async () => {
  const connectNativeImpl = () =>
    createFakePort({
      onPost(port, message) {
        if (message.type === 'hello') port.emitDisconnect();
      },
    });
  const { bg, calls } = await setupBackground({ connectNativeImpl, gateTimeoutMs: 5000 });
  const connectsAfterInit = calls.connectNative.length;
  assert.equal(connectsAfterInit, 1);
  assert.equal(bg.status().connected, false);
  assert.equal(bg.status().collect, false);
  const started = Date.now();
  const gate = await bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  const elapsed = Date.now() - started;
  same(gate, { collect: false });
  assert.ok(elapsed < 1500, `gate should settle on disconnect, took ${elapsed} ms`);
});

test('disconnect after config stops collection; in-flight page_submit resolves HOST_DISCONNECTED', async () => {
  let holdAck = false;
  const ports = [];
  const connectNativeImpl = () => {
    const port = createFakePort({
      onPost(p, message) {
        if (message.type === 'hello') {
          p.emit({ v: 1, type: 'config', d_enabled: true, collect: true });
        } else if (message.type === 'page_submit' && !holdAck) {
          p.emit({ v: 1, type: 'ack', ok: true });
        }
      },
    });
    ports.push(port);
    return port;
  };
  const { bg, state } = await setupBackground({ connectNativeImpl });
  assert.equal((await bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER)).collect, true);

  holdAck = true;
  const pending = bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload({ files: [] }) },
    CONTENT_SENDER,
  );
  await flush();
  ports[0].emitDisconnect();
  const result = await pending;
  same(result, { ok: false, error_code: 'HOST_DISCONNECTED' });
  assert.equal(state.storage.last_submission.ok, false);
  assert.equal(state.storage.last_submission.file_count, 0);
  assert.equal(bg.status().connected, false);
  assert.equal(bg.status().collect, false);
  assert.equal(bg.status().enabled, true);
  // A later page_submit without an active handshake is refused locally.
  same(
    await bg.handleContentMessage({ type: 'duyarga.page_submit', payload: validPayload() }, CONTENT_SENDER),
    { ok: false, error_code: 'NOT_COLLECTING' },
  );
  assert.equal(ports[0].posted.filter((m) => m.type === 'page_submit').length, 1, 'only the first submit was posted');
});

test('missing host ack times out with HOST_TIMEOUT', async () => {
  const port = createFakePort({
    onPost(p, message) {
      if (message.type === 'hello') p.emit({ v: 1, type: 'config', d_enabled: true, collect: true });
    },
  });
  const { bg, state } = await setupBackground({ connectNativeImpl: () => port, ackTimeoutMs: 20 });
  const result = await bg.handleContentMessage(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
  );
  same(result, { ok: false, error_code: 'HOST_TIMEOUT' });
  assert.equal(state.storage.last_submission.error_code, 'HOST_TIMEOUT');
});

test('gate waits for the config handshake up to the gate timeout, then fails closed', async () => {
  const held = createFakePort();
  const { bg } = await setupBackground({ connectNativeImpl: () => held, gateTimeoutMs: 300 });
  // hello was posted; no config yet.
  const gatePromise = bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  await flush(10);
  held.emit({ v: 1, type: 'config', d_enabled: true, collect: true });
  same(await gatePromise, { collect: true });

  const silent = createFakePort();
  const second = await setupBackground({ connectNativeImpl: () => silent, gateTimeoutMs: 25 });
  const started = Date.now();
  const gate = await second.bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER);
  const elapsed = Date.now() - started;
  same(gate, { collect: false });
  assert.ok(elapsed >= 15 && elapsed < 1000, `expected timeout wait, got ${elapsed} ms`);
});

test('enabled flag in storage.local gates everything; toggle disconnects and reconnects', async () => {
  const host = autoHost({ collect: true });
  const disabled = await setupBackground({ storage: { enabled: false }, connectNativeImpl: host.connectNativeImpl });
  assert.equal(disabled.calls.connectNative.length, 0, 'disabled extension does not connect');
  assert.equal(disabled.bg.status().enabled, false);
  assert.equal(disabled.bg.status().collect, false);
  same(await disabled.bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER), { collect: false });
  same(
    await disabled.bg.handleContentMessage({ type: 'duyarga.page_submit', payload: validPayload() }, CONTENT_SENDER),
    { ok: false, error_code: 'EXTENSION_DISABLED' },
  );

  // Enable via popup message (no sender.tab).
  const enabledStatus = await disabled.bg.handleContentMessage({ type: 'duyarga.set_enabled', enabled: true }, POPUP_SENDER);
  assert.equal(enabledStatus.enabled, true);
  await waitForHello(host.controller);
  assert.equal(disabled.calls.connectNative.length, 1);
  assert.equal(host.controller.port.posted[0].type, 'hello');
  same(await disabled.bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER), { collect: true });

  // Disable again: port is disconnected and collection stops at once.
  const offStatus = await disabled.bg.handleContentMessage({ type: 'duyarga.set_enabled', enabled: false }, POPUP_SENDER);
  assert.equal(offStatus.enabled, false);
  assert.equal(offStatus.collect, false);
  assert.equal(host.controller.port.disconnectCalls, 1);
  assert.equal(offStatus.connected, false);
  same(disabled.calls.storageSet.at(-1), { enabled: false });
  same(await disabled.bg.handleContentMessage({ type: 'duyarga.gate' }, CONTENT_SENDER), { collect: false });
  same(disabled.state.storage.enabled, false);
});

test('status message shape, sender checks and unknown messages', async () => {
  const host = autoHost({ collect: true, dEnabled: true });
  const { bg } = await setupBackground({ connectNativeImpl: host.connectNativeImpl });
  const status = await bg.handleContentMessage({ type: 'duyarga.status' }, POPUP_SENDER);
  same(Object.keys(status).sort(), [
    'browser',
    'collect',
    'connected',
    'd_enabled',
    'enabled',
    'last_submission',
  ]);
  assert.equal(status.collect, true);
  assert.equal(status.last_submission, null);

  same(await bg.handleContentMessage({ type: 'duyarga.gate' }, POPUP_SENDER), { collect: false });
  same(await bg.handleContentMessage({ type: 'duyarga.gate' }, undefined), { collect: false });
  same(
    await bg.handleContentMessage({ type: 'duyarga.gate' }, { id: 'other-extension', tab: { id: 1 } }),
    { collect: false },
  );
  same(
    await bg.handleContentMessage({ type: 'duyarga.page_submit', payload: validPayload() }, POPUP_SENDER),
    { ok: false, error_code: 'INVALID_PARAMS' },
  );
  same(await bg.handleContentMessage({ type: 'unknown' }, CONTENT_SENDER), {
    ok: false,
    error_code: 'INVALID_PARAMS',
  });
  same(await bg.handleContentMessage(null, CONTENT_SENDER), { ok: false, error_code: 'INVALID_PARAMS' });
});

test('auto-init wires the runtime.onMessage listener, hello and async sendResponse', async () => {
  const fake = createFakeChrome({ manifest: CHROME_MANIFEST, connectNativeImpl: autoHost({ collect: true }).connectNativeImpl });
  const sandbox = {
    console,
    atob,
    TextEncoder,
    setTimeout,
    clearTimeout,
    crypto: webcrypto,
    navigator: { userAgent: CHROME_UA },
    chrome: fake.chrome,
  };
  sandbox.globalThis = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(BG_SRC, sandbox, { filename: 'background.js' });
  const api = sandbox.DuyargaBackground;
  assert.ok(api.instance, 'auto-init created the background instance');
  await api.instance.ready;
  for (let i = 0; i < 400 && !api.instance.state.helloPosted; i += 1) await flush(5);
  await flush();
  assert.equal(api.instance.state.helloPosted, true, 'hello was posted during auto-init');
  assert.equal(fake.messageListeners.length, 1);

  const responses = [];
  const listener = fake.messageListeners[0];
  const returned = listener({ type: 'duyarga.status' }, POPUP_SENDER, (response) => responses.push(response));
  assert.equal(returned, true, 'listener keeps the channel open for the async response');
  await flush();
  assert.equal(responses.length, 1);
  assert.equal(responses[0].collect, true);
  assert.equal(responses[0].connected, true);
  assert.equal(fake.calls.connectNative[0], 'com.duyarga.bridge');

  responses.length = 0;
  const returned2 = listener(
    { type: 'duyarga.page_submit', payload: validPayload() },
    CONTENT_SENDER,
    (response) => responses.push(response),
  );
  assert.equal(returned2, true);
  await flush();
  same(responses[0], { ok: true });

  responses.length = 0;
  listener({ type: 'nope' }, CONTENT_SENDER, (response) => responses.push(response));
  await flush();
  same(responses[0], { ok: false, error_code: 'INVALID_PARAMS' });
});

test('background.js source has no network or dynamic-code primitives', () => {
  const code = BG_SRC.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/[^\n]*/g, '');
  for (const pattern of [/\bfetch\(/, /XMLHttpRequest/, /WebSocket/, /\bimportScripts\b/, /\beval\(/, /new Function/, /<script/i, /https?:\/\//]) {
    assert.equal(pattern.test(code), false, `background.js must not match ${pattern}`);
  }
});
