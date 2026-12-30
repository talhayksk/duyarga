// Duyarga content script (Chrome/Edge MV3 and Firefox MV2).
//
// Captures form `submit` events in the capture phase and reports ONLY the
// types of the submitted fields plus file metadata (name + MIME type) to the
// background script. Field `.value`, `<textarea>`/`<select>` contents, file
// contents and page content are never read (architecture §5.8, §13.2, #28).
//
// Privacy gate: nothing is read from the form until the background script
// answers that collection is active (`collect === true`). When D is disabled,
// the extension is disabled by the user, or the native host is not connected,
// the background script answers `{ collect: false }` and no payload is built.
//
// Deliberate v1 limits (see README):
// - `kind` is always "form_submit"; XHR/fetch submissions are not detected
//   (xhr_submit) because observing them would require reading request bodies,
//   which are page content.
// - Only submit events fired on the document are seen; HTMLFormElement.submit()
//   (which fires no event) and top-level frame only (all_frames is off).
(function (root) {
  'use strict';

  const FIELD_TYPES = Object.freeze(['password', 'email', 'tel', 'number', 'search', 'files', 'text']);
  const SKIP_INPUT_TYPES = new Set(['submit', 'button', 'reset', 'image']);
  const MAX_FILES = 20;
  const MAX_FILE_NAME_LENGTH = 255;
  const MAX_FILE_MIME_LENGTH = 100;
  const MAX_HOST_LENGTH = 253;
  const DEFAULT_FILE_MIME = 'application/octet-stream';
  const HOST_PATTERN = /^[a-z0-9.-]+$/;

  const MSG_GATE = 'duyarga.gate';
  const MSG_PAGE_SUBMIT = 'duyarga.page_submit';

  /**
   * Maps one form control to the closed `field_types` list (§5.8).
   * `typeAttr` / `autocompleteAttr` are attribute values, never values.
   */
  function mapFieldType(tagName, typeAttr, autocompleteAttr) {
    const tag = String(tagName || '').toUpperCase();
    if (tag !== 'INPUT') return 'text'; // textarea, select and anything else -> text
    const type = String(typeAttr || 'text').trim().toLowerCase() || 'text';
    if (type === 'password') return 'password';
    if (type === 'email') return 'email';
    if (type === 'tel') return 'tel';
    if (type === 'number') return 'number';
    if (type === 'search') return 'search';
    if (type === 'file') return 'files';
    const tokens = String(autocompleteAttr || '').toLowerCase().split(/\s+/);
    if (tokens.indexOf('email') !== -1) return 'email';
    return 'text';
  }

  /** Lower-cases and validates a host name for the `site_host` field. */
  function normalizeHost(host) {
    const value = String(host || '').trim().toLowerCase();
    if (!value || value.length > MAX_HOST_LENGTH) return null;
    if (!HOST_PATTERN.test(value) || value.indexOf('..') !== -1) return null;
    return value;
  }

  /**
   * `site_host` = form `action` host when it resolves to a valid host,
   * otherwise the page host (§5.8).
   */
  function resolveSiteHost(actionAttr, locationHref, pageHostname) {
    const pageHost = normalizeHost(pageHostname);
    const action = typeof actionAttr === 'string' ? actionAttr.trim() : '';
    if (action) {
      try {
        const resolved = new URL(action, locationHref);
        const host = normalizeHost(resolved.hostname);
        if (host) return host;
      } catch {
        // An unparsable action falls back to the page host.
      }
    }
    return pageHost;
  }

  function readFileMeta(file) {
    if (!file) return null;
    // Only `name` and `type` are read; no content, no size, no dates.
    const rawName = typeof file.name === 'string' ? file.name : '';
    if (!rawName) return null;
    const rawMime = typeof file.type === 'string' && file.type ? file.type : DEFAULT_FILE_MIME;
    return {
      name: rawName.slice(0, MAX_FILE_NAME_LENGTH),
      mime: rawMime.slice(0, MAX_FILE_MIME_LENGTH),
    };
  }

  /**
   * Builds the `page_submit` payload (before the background script adds the
   * protocol envelope and `browser`). Returns null when the host is invalid.
   *
   * `env` = { locationHref, pageHostname, observedAt }.
   */
  function buildSubmission(form, env) {
    const fieldTypes = [];
    const files = [];
    let controls;
    try {
      controls = form.elements ? Array.prototype.slice.call(form.elements) : [];
    } catch {
      controls = [];
    }
    for (let i = 0; i < controls.length; i += 1) {
      const el = controls[i];
      const tag = String(el && el.tagName ? el.tagName : '').toUpperCase();
      if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') continue;
      if (tag !== 'INPUT') {
        fieldTypes.push('text');
        continue;
      }
      const typeAttr = el.getAttribute('type');
      const type = String(typeAttr || 'text').trim().toLowerCase() || 'text';
      if (SKIP_INPUT_TYPES.has(type)) continue;
      const fieldType = mapFieldType('INPUT', type, el.getAttribute('autocomplete'));
      fieldTypes.push(fieldType);
      if (fieldType === 'files') {
        const list = el.files; // FileList metadata only; contents are never read
        if (list && typeof list.length === 'number') {
          for (let j = 0; j < list.length && files.length < MAX_FILES; j += 1) {
            const meta = readFileMeta(list[j]);
            if (meta) files.push(meta);
          }
        }
      }
    }
    const siteHost = resolveSiteHost(form.getAttribute('action'), env.locationHref, env.pageHostname);
    if (!siteHost) return null;
    return {
      observed_at: env.observedAt,
      site_host: siteHost,
      kind: 'form_submit',
      field_types: fieldTypes,
      files,
    };
  }

  /** Callback/promise dual wrapper around chrome.runtime.sendMessage. */
  function sendRuntimeMessage(runtime, message) {
    return new Promise((resolve) => {
      let settled = false;
      const done = (value) => {
        if (settled) return;
        settled = true;
        resolve(value);
      };
      try {
        const ret = runtime.sendMessage(message, (response) => {
          const err = runtime.lastError;
          if (err) done(undefined);
          else done(response);
        });
        if (ret && typeof ret.then === 'function') {
          ret.then(done, () => done(undefined));
        }
      } catch {
        done(undefined);
      }
    });
  }

  /**
   * Registers the submit listener. `env` = { window, location, runtime, now }.
   */
  function init(env) {
    if (!env || !env.window || typeof env.window.addEventListener !== 'function') return false;
    async function onSubmit(event) {
      const form = event && event.target;
      const targetTag = form && form.tagName ? String(form.tagName).toUpperCase() : '';
      if (targetTag !== 'FORM') return;
      // Snapshot location and clock at event time (no form access yet).
      const locationHref = env.location.href;
      const pageHostname = env.location.hostname;
      const observedAt = new Date(env.now()).toISOString();
      try {
        const gate = await sendRuntimeMessage(env.runtime, { type: MSG_GATE });
        if (!gate || gate.collect !== true) return;
        const payload = buildSubmission(form, { locationHref, pageHostname, observedAt });
        if (!payload) return;
        await sendRuntimeMessage(env.runtime, { type: MSG_PAGE_SUBMIT, payload });
      } catch {
        // Never break the page: collection failures are silent.
      }
    }
    env.window.addEventListener('submit', (event) => {
      // Never block or cancel the page's own submission.
      onSubmit(event);
    }, true);
    return true;
  }

  const api = {
    FIELD_TYPES,
    MAX_FILES,
    mapFieldType,
    normalizeHost,
    resolveSiteHost,
    readFileMeta,
    buildSubmission,
    sendRuntimeMessage,
    init,
  };

  if (typeof root !== 'undefined' && root) {
    root.DuyargaContent = api;
  }
  if (
    root &&
    typeof window !== 'undefined' &&
    typeof document !== 'undefined' &&
    !root.__duyargaContentInitialized &&
    root.chrome &&
    root.chrome.runtime &&
    typeof root.chrome.runtime.sendMessage === 'function'
  ) {
    root.__duyargaContentInitialized = true;
    init({
      window,
      location: window.location,
      runtime: root.chrome.runtime,
      now: () => Date.now(),
    });
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
