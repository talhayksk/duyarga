// Duyarga background script (Chrome/Edge MV3 service worker, Firefox MV2
// background page).
//
// Owns the native messaging connection to `com.duyarga.bridge` (§5.8, §13.4):
//   - sends `hello` on every (re)connection,
//   - caches the host's `config { d_enabled, collect }`,
//   - gates content-script submissions on `collect` (fail-closed until a
//     config message arrives),
//   - forwards `page_submit` payloads and relays the host `ack`,
//   - refuses messages larger than 8 KiB (never posts them to the host).
//
// The background script never sees field values or file contents: the payload
// schema is rebuilt from a whitelist, so unknown keys are rejected and never
// forwarded. When the native host is not installed the connection fails
// silently and collection stays off.
(function (root) {
  'use strict';

  const HOST_NAME = 'com.duyarga.bridge';
  const PROTOCOL_VERSION = 1;
  const MAX_MESSAGE_BYTES = 8 * 1024; // architecture §13.4: extension message <= 8 KiB
  const FIREFOX_EXTENSION_ID = 'duyarga@duyarga.app';

  const FIELD_TYPES = Object.freeze(['password', 'email', 'tel', 'number', 'search', 'files', 'text']);
  const KINDS = Object.freeze(['form_submit', 'xhr_submit']);
  const BROWSERS = Object.freeze(['chrome', 'edge', 'firefox']);
  const MAX_FILES = 20;
  const MAX_FILE_NAME_LENGTH = 255;
  const MAX_FILE_MIME_LENGTH = 100;
  const MAX_HOST_LENGTH = 253;

  const STORAGE_ENABLED_KEY = 'enabled';
  const STORAGE_LAST_KEY = 'last_submission';

  const MSG_GATE = 'duyarga.gate';
  const MSG_PAGE_SUBMIT = 'duyarga.page_submit';
  const MSG_STATUS = 'duyarga.status';
  const MSG_SET_ENABLED = 'duyarga.set_enabled';

  const DEFAULT_GATE_TIMEOUT_MS = 750;
  const DEFAULT_ACK_TIMEOUT_MS = 3000;

  const HOST_PATTERN = /^[a-z0-9.-]+$/;
  const OBSERVED_AT_PATTERN = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/;
  const PAYLOAD_KEYS = Object.freeze(['observed_at', 'site_host', 'kind', 'field_types', 'files']);

  function utf8ByteLength(text) {
    return new TextEncoder().encode(text).length;
  }

  function base64ToBytes(base64) {
    const binary = atob(base64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }

  /** First 16 bytes of the SHA-256 digest, hex nibbles mapped to a..p. */
  function chromeIdFromSha256Digest(digest) {
    const bytes = digest instanceof Uint8Array ? digest : new Uint8Array(digest);
    let id = '';
    for (let i = 0; i < 16; i += 1) {
      const b = bytes[i];
      id += String.fromCharCode(97 + (b >> 4));
      id += String.fromCharCode(97 + (b & 0x0f));
    }
    return id;
  }

  async function chromeExtensionIdFromKey(keyBase64, cryptoImpl) {
    const der = base64ToBytes(keyBase64);
    const digest = await cryptoImpl.subtle.digest('SHA-256', der);
    return chromeIdFromSha256Digest(new Uint8Array(digest));
  }

  function detectBrowser(nav) {
    const ua = String((nav && (nav.userAgent || (nav.userAgentData && nav.userAgentData.ua))) || '');
    if (/Firefox\//i.test(ua)) return 'firefox';
    if (/Edg(iOS)?\/|Edge\//.test(ua)) return 'edge';
    return 'chrome';
  }

  function isValidSiteHost(host) {
    return (
      typeof host === 'string' &&
      host.length >= 1 &&
      host.length <= MAX_HOST_LENGTH &&
      HOST_PATTERN.test(host) &&
      host.indexOf('..') === -1
    );
  }

  function isValidObservedAt(value) {
    return typeof value === 'string' && OBSERVED_AT_PATTERN.test(value) && !Number.isNaN(Date.parse(value));
  }

  function sanitizeFieldTypes(value) {
    if (!Array.isArray(value)) return null;
    const out = [];
    for (let i = 0; i < value.length; i += 1) {
      if (typeof value[i] !== 'string' || FIELD_TYPES.indexOf(value[i]) === -1) return null;
      out.push(value[i]);
    }
    return out;
  }

  function sanitizeFiles(value) {
    if (value === undefined) return [];
    if (!Array.isArray(value) || value.length > MAX_FILES) return null;
    const out = [];
    for (let i = 0; i < value.length; i += 1) {
      const file = value[i];
      if (!file || typeof file !== 'object' || Array.isArray(file)) return null;
      const keys = Object.keys(file);
      for (const key of keys) {
        if (key !== 'name' && key !== 'mime') return null; // no content, no extra fields
      }
      const name = file.name;
      const mime = file.mime;
      if (typeof name !== 'string' || name.length === 0 || name.length > MAX_FILE_NAME_LENGTH) return null;
      if (typeof mime !== 'string' || mime.length === 0 || mime.length > MAX_FILE_MIME_LENGTH) return null;
      out.push({ name, mime });
    }
    return out;
  }

  /**
   * Validates a content-script payload and rebuilds the exact wire message
   * (contract `NmPageSubmit`: v, type, observed_at, browser, site_host, kind,
   * field_types, files). Any unknown key or invalid value -> { error }.
   */
  function buildPageSubmitMessage(payload, browser) {
    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return { error: 'INVALID_PARAMS' };
    if (BROWSERS.indexOf(browser) === -1) return { error: 'INVALID_PARAMS' };
    const keys = Object.keys(payload);
    for (const key of keys) {
      if (PAYLOAD_KEYS.indexOf(key) === -1) return { error: 'INVALID_PARAMS' };
    }
    if (!isValidObservedAt(payload.observed_at)) return { error: 'INVALID_PARAMS' };
    if (!isValidSiteHost(payload.site_host)) return { error: 'INVALID_PARAMS' };
    if (KINDS.indexOf(payload.kind) === -1) return { error: 'INVALID_PARAMS' };
    const fieldTypes = sanitizeFieldTypes(payload.field_types);
    if (!fieldTypes) return { error: 'INVALID_PARAMS' };
    const files = sanitizeFiles(payload.files);
    if (!files) return { error: 'INVALID_PARAMS' };
    return {
      message: {
        v: PROTOCOL_VERSION,
        type: 'page_submit',
        observed_at: payload.observed_at,
        browser,
        site_host: payload.site_host,
        kind: payload.kind,
        field_types: fieldTypes,
        files,
      },
    };
  }

  function buildHello(browser, extVersion, extId) {
    return {
      v: PROTOCOL_VERSION,
      type: 'hello',
      browser,
      ext_version: extVersion,
      ext_id: extId,
    };
  }

  /** Callback/promise dual wrapper (Chrome MV3 promises, Firefox callbacks). */
  function invokeApi(fn, args, runtime) {
    return new Promise((resolve, reject) => {
      let settled = false;
      const callback = (result) => {
        if (settled) return;
        settled = true;
        const err = runtime && runtime.lastError;
        if (err) reject(new Error(err.message || String(err)));
        else resolve(result);
      };
      let ret;
      try {
        ret = fn(...args, callback);
      } catch (error) {
        reject(error);
        return;
      }
      if (ret && typeof ret.then === 'function') {
        ret.then(
          (value) => {
            if (!settled) {
              settled = true;
              resolve(value);
            }
          },
          (error) => {
            if (!settled) {
              settled = true;
              reject(error);
            }
          },
        );
      }
    });
  }

  /**
   * Creates the background controller. `env` = { chrome, navigator, crypto,
   * setTimeout, clearTimeout, gateTimeoutMs?, ackTimeoutMs? }.
   */
  function createBackground(env) {
    const chromeApi = env.chrome;
    const runtime = chromeApi.runtime;
    const storageLocal = chromeApi.storage.local;
    const setT = env.setTimeout || setTimeout;
    const clearT = env.clearTimeout || clearTimeout;
    const gateTimeoutMs = typeof env.gateTimeoutMs === 'number' ? env.gateTimeoutMs : DEFAULT_GATE_TIMEOUT_MS;
    const ackTimeoutMs = typeof env.ackTimeoutMs === 'number' ? env.ackTimeoutMs : DEFAULT_ACK_TIMEOUT_MS;

    const state = {
      browser: detectBrowser(env.navigator),
      extId: null,
      enabled: true,
      loaded: false,
      connected: false,
      helloPosted: false,
      configReceived: false,
      dEnabled: false,
      hostCollect: false,
      lastSubmission: null,
    };

    let port = null;
    let connectGeneration = 0;
    let configWaiters = [];
    let pendingAcks = [];

    function storageGet(keys) {
      return invokeApi(storageLocal.get.bind(storageLocal), [keys], runtime);
    }

    function storageSet(values) {
      return invokeApi(storageLocal.set.bind(storageLocal), [values], runtime);
    }

    function manifest() {
      try {
        return runtime.getManifest() || {};
      } catch {
        return {};
      }
    }

    async function ensureExtId() {
      if (state.extId) return state.extId;
      if (state.browser === 'firefox') {
        state.extId = FIREFOX_EXTENSION_ID;
        return state.extId;
      }
      const { key } = manifest();
      if (!key) {
        state.extId = '';
        return state.extId;
      }
      state.extId = await chromeExtensionIdFromKey(key, env.crypto);
      return state.extId;
    }

    function effectiveCollect() {
      return state.enabled && !!port && state.connected && state.configReceived && state.hostCollect;
    }

    function postToHost(message) {
      if (!port) return false;
      const json = JSON.stringify(message);
      if (utf8ByteLength(json) > MAX_MESSAGE_BYTES) return false;
      try {
        port.postMessage(message);
        return true;
      } catch {
        return false;
      }
    }

    function resolveConfigWaiters(result) {
      const waiters = configWaiters;
      configWaiters = [];
      for (const waiter of waiters) waiter(result);
    }

    function failPendingAcks(result) {
      const acks = pendingAcks;
      pendingAcks = [];
      for (const entry of acks) entry.finish(result, true);
    }

    function clearConnectionState() {
      state.connected = false;
      state.helloPosted = false;
      state.configReceived = false;
      state.dEnabled = false;
      state.hostCollect = false;
    }

    function disconnectPort() {
      const current = port;
      port = null;
      connectGeneration += 1;
      clearConnectionState();
      resolveConfigWaiters(false);
      failPendingAcks({ ok: false, error_code: 'HOST_DISCONNECTED' });
      if (current) {
        try {
          current.disconnect();
        } catch {
          // Already disconnected; nothing to do.
        }
      }
    }

    function handleHostMessage(message, fromPort) {
      if (fromPort !== port || !message || typeof message !== 'object') return;
      if (message.v !== PROTOCOL_VERSION) return;
      if (message.type === 'config') {
        if (typeof message.d_enabled !== 'boolean' || typeof message.collect !== 'boolean') return;
        state.configReceived = true;
        state.dEnabled = message.d_enabled;
        state.hostCollect = message.collect;
        resolveConfigWaiters(true);
        return;
      }
      if (message.type === 'ack') {
        const result = message.ok === true
          ? { ok: true }
          : {
              ok: false,
              error_code: typeof message.error_code === 'string' && message.error_code ? message.error_code : 'HOST_REJECTED',
            };
        const waiter = pendingAcks.shift();
        if (waiter) waiter.finish(result, true);
      }
    }

    function connectNative() {
      if (!state.enabled) return null;
      if (port) return port;
      let candidate;
      try {
        candidate = runtime.connectNative(HOST_NAME);
      } catch {
        clearConnectionState();
        return null;
      }
      if (!candidate || typeof candidate.postMessage !== 'function' || !candidate.onMessage || !candidate.onDisconnect) {
        clearConnectionState();
        return null;
      }
      const myPort = candidate;
      const generation = ++connectGeneration;
      port = myPort;
      clearConnectionState();
      state.connected = true;
      myPort.onDisconnect.addListener(() => {
        if (port !== myPort) return;
        port = null;
        clearConnectionState();
        resolveConfigWaiters(false);
        failPendingAcks({ ok: false, error_code: 'HOST_DISCONNECTED' });
      });
      myPort.onMessage.addListener((message) => handleHostMessage(message, myPort));
      const sendHello = (extId) => {
        if (port !== myPort || generation !== connectGeneration) return;
        if (postToHost(buildHello(state.browser, String(manifest().version || ''), extId))) {
          state.helloPosted = true;
        }
      };
      ensureExtId().then(
        (extId) => sendHello(extId),
        () => sendHello(''),
      );
      return myPort;
    }

    function waitForConfig(timeoutMs) {
      if (state.configReceived) return Promise.resolve(true);
      if (!port) return Promise.resolve(false);
      return new Promise((resolve) => {
        let done = false;
        const finish = (result) => {
          if (done) return;
          done = true;
          clearT(timer);
          configWaiters = configWaiters.filter((w) => w !== finish);
          resolve(result);
        };
        configWaiters.push(finish);
        const timer = setT(() => finish(false), timeoutMs);
      });
    }

    function createAckWaiter(timeoutMs) {
      let done = false;
      let resolveFn;
      const promise = new Promise((resolve) => {
        resolveFn = resolve;
      });
      const entry = {
        promise,
        finish(result, alreadyRemoved) {
          if (done) return;
          done = true;
          clearT(timer);
          if (!alreadyRemoved) pendingAcks = pendingAcks.filter((e) => e !== entry);
          resolveFn(result);
        },
      };
      const timer = setT(() => entry.finish({ ok: false, error_code: 'HOST_TIMEOUT' }), timeoutMs);
      pendingAcks.push(entry);
      return entry;
    }

    async function loadState() {
      let items = {};
      try {
        items = (await storageGet([STORAGE_ENABLED_KEY, STORAGE_LAST_KEY])) || {};
      } catch {
        items = {};
      }
      state.enabled = items[STORAGE_ENABLED_KEY] !== false;
      state.lastSubmission = items[STORAGE_LAST_KEY] && typeof items[STORAGE_LAST_KEY] === 'object' ? items[STORAGE_LAST_KEY] : null;
      state.loaded = true;
    }

    async function recordSubmission(summary) {
      state.lastSubmission = summary;
      try {
        await storageSet({ [STORAGE_LAST_KEY]: summary });
      } catch {
        // The summary is best-effort; collection itself is unaffected.
      }
    }

    function isContentSender(sender) {
      if (!sender || !sender.tab || typeof sender.tab !== 'object') return false;
      if (sender.id && runtime.id && sender.id !== runtime.id) return false;
      return true;
    }

    function status() {
      return {
        enabled: state.enabled,
        connected: state.connected,
        d_enabled: state.dEnabled,
        collect: effectiveCollect(),
        last_submission: state.lastSubmission,
        browser: state.browser,
      };
    }

    async function setEnabled(enabled) {
      state.enabled = enabled === true;
      try {
        await storageSet({ [STORAGE_ENABLED_KEY]: state.enabled });
      } catch {
        // Keep the in-memory flag even when storage fails.
      }
      if (!state.enabled) disconnectPort();
      else connectNative();
      return status();
    }

    async function handleGate(sender) {
      if (!isContentSender(sender)) return { collect: false };
      if (!state.enabled) return { collect: false };
      if (!port) connectNative();
      if (port && !state.configReceived) await waitForConfig(gateTimeoutMs);
      return { collect: effectiveCollect() };
    }

    async function handlePageSubmit(message, sender) {
      if (!isContentSender(sender)) return { ok: false, error_code: 'INVALID_PARAMS' };
      if (!state.enabled) return { ok: false, error_code: 'EXTENSION_DISABLED' };
      const built = buildPageSubmitMessage(message.payload, state.browser);
      if (built.error) return { ok: false, error_code: built.error };
      const json = JSON.stringify(built.message);
      if (utf8ByteLength(json) > MAX_MESSAGE_BYTES) return { ok: false, error_code: 'MESSAGE_TOO_LARGE' };
      if (!effectiveCollect()) return { ok: false, error_code: 'NOT_COLLECTING' };
      if (!port) connectNative();
      if (!port || !state.connected) return { ok: false, error_code: 'HOST_UNAVAILABLE' };
      const ackWaiter = createAckWaiter(ackTimeoutMs);
      if (!postToHost(built.message)) {
        ackWaiter.finish({ ok: false, error_code: 'HOST_UNAVAILABLE' });
      }
      const ack = await ackWaiter.promise;
      const summary = {
        observed_at: built.message.observed_at,
        site_host: built.message.site_host,
        kind: built.message.kind,
        field_types: built.message.field_types.slice(),
        file_count: built.message.files.length,
        ok: ack.ok === true,
      };
      if (!ack.ok) summary.error_code = ack.error_code;
      await recordSubmission(summary);
      return ack.ok ? { ok: true } : { ok: false, error_code: ack.error_code };
    }

    async function handleContentMessage(message, sender) {
      if (!message || typeof message !== 'object') return { ok: false, error_code: 'INVALID_PARAMS' };
      if (message.type === MSG_GATE) return handleGate(sender);
      if (message.type === MSG_PAGE_SUBMIT) return handlePageSubmit(message, sender);
      if (message.type === MSG_STATUS) return status();
      if (message.type === MSG_SET_ENABLED) return setEnabled(message.enabled === true);
      return { ok: false, error_code: 'INVALID_PARAMS' };
    }

    let readyResolve;
    const ready = new Promise((resolve) => {
      readyResolve = resolve;
    });

    async function init() {
      await loadState();
      if (state.enabled) connectNative();
      readyResolve();
    }

    return {
      ready,
      init,
      handleContentMessage,
      status,
      setEnabled,
      connectNative,
      disconnectPort,
      state,
      constants: {
        HOST_NAME,
        PROTOCOL_VERSION,
        MAX_MESSAGE_BYTES,
        FIREFOX_EXTENSION_ID,
        FIELD_TYPES,
        KINDS,
        BROWSERS,
        MAX_FILES,
        MAX_FILE_NAME_LENGTH,
        MAX_FILE_MIME_LENGTH,
        STORAGE_ENABLED_KEY,
        STORAGE_LAST_KEY,
        MSG_GATE,
        MSG_PAGE_SUBMIT,
        MSG_STATUS,
        MSG_SET_ENABLED,
      },
    };
  }

  const api = {
    HOST_NAME,
    PROTOCOL_VERSION,
    MAX_MESSAGE_BYTES,
    FIREFOX_EXTENSION_ID,
    FIELD_TYPES,
    KINDS,
    BROWSERS,
    STORAGE_ENABLED_KEY,
    STORAGE_LAST_KEY,
    MSG_GATE,
    MSG_PAGE_SUBMIT,
    MSG_STATUS,
    MSG_SET_ENABLED,
    utf8ByteLength,
    base64ToBytes,
    chromeIdFromSha256Digest,
    chromeExtensionIdFromKey,
    detectBrowser,
    isValidSiteHost,
    isValidObservedAt,
    sanitizeFieldTypes,
    sanitizeFiles,
    buildPageSubmitMessage,
    buildHello,
    createBackground,
  };

  if (typeof root !== 'undefined' && root) {
    root.DuyargaBackground = api;
  }

  if (
    root &&
    root.chrome &&
    root.chrome.runtime &&
    typeof root.chrome.runtime.connectNative === 'function' &&
    root.chrome.storage &&
    root.chrome.storage.local &&
    typeof root.chrome.runtime.onMessage === 'object' &&
    root.chrome.runtime.onMessage &&
    typeof root.chrome.runtime.onMessage.addListener === 'function' &&
    !root.__duyargaBackgroundCreated
  ) {
    root.__duyargaBackgroundCreated = true;
    const background = createBackground({
      chrome: root.chrome,
      navigator: root.navigator,
      crypto: root.crypto,
      setTimeout: root.setTimeout ? root.setTimeout.bind(root) : setTimeout,
      clearTimeout: root.clearTimeout ? root.clearTimeout.bind(root) : clearTimeout,
    });
    api.instance = background;
    root.chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
      const respond = (response) => {
        try {
          sendResponse(response);
        } catch {
          // The sender (tab or popup) may already be gone; nothing to do.
        }
      };
      background.ready
        .then(() => background.handleContentMessage(message, sender))
        .then(respond, () => respond({ ok: false, error_code: 'INTERNAL' }));
      return true;
    });
    background.init();
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
