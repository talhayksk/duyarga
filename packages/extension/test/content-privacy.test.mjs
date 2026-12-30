// Content script tests (architecture §5.8, §13.5 S4a): attributes only,
// `.value` / file contents never read, form untouched when collect=false.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';

const CONTENT_SRC = readFileSync(new URL('../src/content.js', import.meta.url), 'utf8');
const FIXED_ISO = '2026-12-21T14:32:10.123Z';
const CLOSED_FIELD_TYPES = ['password', 'email', 'tel', 'number', 'search', 'files', 'text'];

const tick = (ms = 5) => new Promise((resolve) => setTimeout(resolve, ms));
// Payloads are built in the jsdom realm; normalise to plain objects before
// deepStrictEqual so prototype identity does not matter.
const plain = (value) => JSON.parse(JSON.stringify(value));

function createPage({ html = '', url = 'https://app.example.com/checkout', gate = true, runtimeImpl, fixedIso = FIXED_ISO } = {}) {
  const dom = new JSDOM(`<!doctype html><html><body>${html}</body></html>`, { url, runScripts: 'outside-only' });
  const { window } = dom;
  const RealDate = window.Date;
  const fixedMs = new RealDate(fixedIso).getTime();
  class FixedDate extends RealDate {
    constructor(...args) {
      if (args.length === 0) super(fixedMs);
      else super(...args);
    }
    static now() {
      return fixedMs;
    }
  }
  window.Date = FixedDate;
  const sent = [];
  const runtime = {
    lastError: undefined,
    sendMessage(message, callback) {
      sent.push(message);
      if (runtimeImpl) return runtimeImpl(message, callback);
      if (message.type === 'duyarga.gate') {
        if (callback) callback({ collect: gate });
        return undefined;
      }
      if (message.type === 'duyarga.page_submit') {
        if (callback) callback({ ok: true });
        return undefined;
      }
      return undefined;
    },
  };
  window.chrome = { runtime };
  window.eval(CONTENT_SRC);
  return { dom, window, document: window.document, sent };
}

function submit(window, form) {
  form.dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
}

function pageSubmits(sent) {
  return sent.filter((message) => message && message.type === 'duyarga.page_submit');
}

function assertPayloadShape(payload) {
  assert.deepEqual(Object.keys(payload).sort(), ['field_types', 'files', 'kind', 'observed_at', 'site_host']);
  assert.equal(payload.kind, 'form_submit');
  for (const type of payload.field_types) {
    assert.ok(CLOSED_FIELD_TYPES.includes(type), `field type ${type} must be in the closed list`);
  }
  assert.ok(Array.isArray(payload.files));
  for (const file of payload.files) {
    assert.deepEqual(Object.keys(file).sort(), ['mime', 'name']);
  }
}

test('submit reads only field types and file metadata; .value and file contents are never read', async () => {
  const { window, document, sent } = createPage({
    html: `
      <form id="f" action="https://api.other.test/submit" method="post" enctype="multipart/form-data">
        <input id="pw" type="password" name="password" value="SECRET-ATTR-VALUE">
        <input id="mail" type="email" name="email" value="SECRET-ATTR-VALUE">
        <input id="ac" type="text" autocomplete="section-blue email" name="ac" value="SECRET-ATTR-VALUE">
        <input id="tel" type="tel" value="SECRET-ATTR-VALUE">
        <input id="num" type="number" value="SECRET-ATTR-VALUE">
        <input id="search" type="search" value="SECRET-ATTR-VALUE">
        <input id="file" type="file" name="attachment">
        <input id="text" type="text" name="note" value="SECRET-ATTR-VALUE">
        <input id="hidden" type="hidden" name="token" value="SECRET-ATTR-VALUE">
        <input id="check" type="checkbox" name="ok">
        <textarea id="ta" name="comment">SECRET-TEXTAREA-CONTENT</textarea>
        <select id="sel" name="country"><option value="SECRET-OPTION">TR</option></select>
        <input id="sub" type="submit" value="Gönder">
        <input id="btn" type="button" value="Button">
        <input id="reset" type="reset">
        <input id="img" type="image" alt="img">
      </form>
    `,
  });
  const valueReads = [];
  const trapValue = (id) => {
    const el = document.getElementById(id);
    Object.defineProperty(el, 'value', {
      configurable: true,
      get() {
        valueReads.push(`${id}.value`);
        return 'TRAPPED-SECRET-VALUE';
      },
      set() {},
    });
  };
  for (const id of ['pw', 'mail', 'ac', 'tel', 'num', 'search', 'file', 'text', 'hidden', 'check', 'ta', 'sel']) trapValue(id);

  const fileContentReads = [];
  const realFile = new window.File(['TOPSECRET-FILE-CONTENT'], 'teklif-2026.pdf', { type: 'application/pdf' });
  for (const method of ['text', 'arrayBuffer', 'stream', 'slice']) {
    Object.defineProperty(realFile, method, {
      configurable: true,
      value() {
        fileContentReads.push(`file.${method}`);
        return 'TOPSECRET-FILE-CONTENT';
      },
    });
  }
  const fileInput = document.getElementById('file');
  Object.defineProperty(fileInput, 'files', {
    configurable: true,
    get() {
      fileInput.__filesRead = (fileInput.__filesRead || 0) + 1;
      return [realFile];
    },
  });

  submit(window, document.getElementById('f'));
  await tick(10);

  const submits = pageSubmits(sent);
  assert.equal(submits.length, 1);
  const { payload } = submits[0];
  assertPayloadShape(payload);
  assert.deepEqual(plain(payload.field_types), [
    'password',
    'email',
    'email',
    'tel',
    'number',
    'search',
    'files',
    'text',
    'text',
    'text',
    'text',
    'text',
  ]);
  assert.deepEqual(plain(payload.files), [{ name: 'teklif-2026.pdf', mime: 'application/pdf' }]);
  assert.equal(payload.site_host, 'api.other.test');
  assert.equal(payload.observed_at, FIXED_ISO);

  // Privacy proof: traps were never touched and no secret string leaked.
  assert.deepEqual(valueReads, [], 'no .value getter was read');
  assert.deepEqual(fileContentReads, [], 'no file content method was called');
  assert.equal(fileInput.__filesRead, 1, 'file metadata list was read once');
  const serialized = JSON.stringify(sent);
  for (const forbidden of ['SECRET-ATTR-VALUE', 'TRAPPED-SECRET-VALUE', 'SECRET-TEXTAREA-CONTENT', 'SECRET-OPTION', 'TOPSECRET-FILE-CONTENT']) {
    assert.equal(serialized.includes(forbidden), false, `payload must not contain ${forbidden}`);
  }
  assert.equal(sent.some((message) => message.type === 'duyarga.gate'), true, 'gate queried first');
});

test('collect=false: the form is never accessed and no page_submit message is sent', async () => {
  const { window, document, sent } = createPage({
    html: '<form id="f"><input id="pw" type="password" value="SECRET"><input type="email"></form>',
    gate: false,
  });
  const form = document.getElementById('f');
  const elementsGetter = Object.getOwnPropertyDescriptor(window.HTMLFormElement.prototype, 'elements').get;
  let elementsReads = 0;
  Object.defineProperty(form, 'elements', {
    configurable: true,
    get() {
      elementsReads += 1;
      return elementsGetter.call(form);
    },
  });
  let getAttributeReads = 0;
  const originalGetAttribute = form.getAttribute.bind(form);
  form.getAttribute = (name) => {
    getAttributeReads += 1;
    return originalGetAttribute(name);
  };
  const inputValue = [];
  const pw = document.getElementById('pw');
  Object.defineProperty(pw, 'value', {
    configurable: true,
    get() {
      inputValue.push('pw.value');
      return 'SECRET';
    },
  });

  submit(window, form);
  await tick(10);

  assert.equal(elementsReads, 0, 'form.elements must not be read when collect=false');
  assert.equal(getAttributeReads, 0, 'form attributes must not be read when collect=false');
  assert.deepEqual(inputValue, []);
  assert.equal(pageSubmits(sent).length, 0);
  assert.equal(sent.filter((message) => message.type === 'duyarga.gate').length, 1);
  assert.equal(JSON.stringify(sent).includes('SECRET'), false);
});

test('no gate response (background asleep, unavailable or throwing): silent, no page_submit, no form access', async () => {
  for (const runtimeImpl of [
    (message, callback) => {
      if (message.type === 'duyarga.gate') {
        if (callback) callback(undefined);
      }
      return undefined;
    },
    () => {
      throw new Error('no receiver');
    },
    (message, callback) => {
      if (message.type === 'duyarga.gate') {
        if (callback) callback({ collect: false });
      }
    },
    (message, callback) => {
      if (message.type === 'duyarga.gate') {
        if (callback) callback({});
      }
    },
  ]) {
    const { window, document, sent } = createPage({ html: '<form id="f"><input type="email"></form>', runtimeImpl });
    const form = document.getElementById('f');
    let elementsReads = 0;
    const elementsGetter = Object.getOwnPropertyDescriptor(window.HTMLFormElement.prototype, 'elements').get;
    Object.defineProperty(form, 'elements', {
      configurable: true,
      get() {
        elementsReads += 1;
        return elementsGetter.call(form);
      },
    });
    submit(window, form);
    await tick(10);
    assert.equal(pageSubmits(sent).length, 0);
    assert.equal(elementsReads, 0);
  }
});

test('site_host prefers a valid action host and falls back to the page host', async () => {
  const cases = [
    { action: 'https://API.Other.TEST/x', pageUrl: 'https://app.example.com/checkout', expected: 'api.other.test' },
    { action: '/relative/path', pageUrl: 'https://app.example.com/checkout', expected: 'app.example.com' },
    { action: '?query=1', pageUrl: 'https://app.example.com/checkout', expected: 'app.example.com' },
    { action: '', pageUrl: 'https://shop.example.org/cart', expected: 'shop.example.org' },
    { action: 'javascript:void(0)', pageUrl: 'https://app.example.com/', expected: 'app.example.com' },
    { action: 'https://sub.example.net:8443/post', pageUrl: 'https://app.example.com/', expected: 'sub.example.net' },
  ];
  for (const item of cases) {
    const html = item.action === undefined
      ? '<form id="f"><input type="text"></form>'
      : `<form id="f" action="${item.action}"><input type="text"></form>`;
    const { window, document, sent } = createPage({ html, url: item.pageUrl });
    submit(window, document.getElementById('f'));
    await tick(10);
    const submits = pageSubmits(sent);
    assert.equal(submits.length, 1, JSON.stringify(item));
    assert.equal(submits[0].payload.site_host, item.expected, JSON.stringify(item));
  }
  // No action attribute at all -> page host.
  const { window, document, sent } = createPage({ html: '<form id="f"><input type="text"></form>', url: 'https://noaction.example.com/x' });
  submit(window, document.getElementById('f'));
  await tick(10);
  assert.equal(pageSubmits(sent)[0].payload.site_host, 'noaction.example.com');
});

test('files: at most 20 entries, name/mime truncated to host limits, empty name skipped, empty mime defaulted', async () => {
  const { window, document, sent } = createPage({
    html: '<form id="f"><input id="file" type="file"></form>',
  });
  const many = [];
  for (let i = 0; i < 25; i += 1) {
    many.push({ name: `dosya-${i}.txt`, type: 'text/plain' });
  }
  const fileInput = document.getElementById('file');
  Object.defineProperty(fileInput, 'files', { configurable: true, get: () => many });
  submit(window, document.getElementById('f'));
  await tick(10);
  let payload = pageSubmits(sent)[0].payload;
  assert.equal(payload.files.length, 20);
  assert.deepEqual(plain(payload.files[0]), { name: 'dosya-0.txt', mime: 'text/plain' });
  assert.deepEqual(plain(payload.files[19]), { name: 'dosya-19.txt', mime: 'text/plain' });

  const second = createPage({ html: '<form id="f"><input id="file" type="file"></form>' });
  const edgeFiles = [];
  Object.defineProperty(edgeFiles, '0', { get() { return { name: 'x'.repeat(300), type: 'y'.repeat(150) }; } });
  Object.defineProperty(edgeFiles, '1', { get() { return { name: '', type: 'text/plain' }; } });
  Object.defineProperty(edgeFiles, '2', { get() { return { name: 'rapor.csv', type: '' }; } });
  edgeFiles.length = 3;
  const input2 = second.document.getElementById('file');
  Object.defineProperty(input2, 'files', { configurable: true, get: () => edgeFiles });
  submit(second.window, second.document.getElementById('f'));
  await tick(10);
  payload = pageSubmits(second.sent)[0].payload;
  assert.equal(payload.files.length, 2);
  assert.equal(payload.files[0].name.length, 255);
  assert.equal(payload.files[0].mime.length, 100);
  assert.deepEqual(plain(payload.files[1]), { name: 'rapor.csv', mime: 'application/octet-stream' });
});

test('content-domain helpers: field type mapping, host validation, closed list', async () => {
  const { window } = createPage();
  const api = window.DuyargaContent;
  assert.deepEqual(Array.from(api.FIELD_TYPES), CLOSED_FIELD_TYPES);
  assert.equal(api.mapFieldType('INPUT', 'password', ''), 'password');
  assert.equal(api.mapFieldType('INPUT', 'EMAIL', ''), 'email');
  assert.equal(api.mapFieldType('INPUT', 'text', 'email'), 'email');
  assert.equal(api.mapFieldType('INPUT', undefined, 'section-a email'), 'email');
  assert.equal(api.mapFieldType('INPUT', 'tel', ''), 'tel');
  assert.equal(api.mapFieldType('INPUT', 'number', ''), 'number');
  assert.equal(api.mapFieldType('INPUT', 'search', ''), 'search');
  assert.equal(api.mapFieldType('INPUT', 'file', ''), 'files');
  assert.equal(api.mapFieldType('INPUT', 'text', 'given-name'), 'text');
  assert.equal(api.mapFieldType('INPUT', 'date', ''), 'text');
  assert.equal(api.mapFieldType('INPUT', 'bogus-type', ''), 'text');
  assert.equal(api.mapFieldType('INPUT', undefined, ''), 'text');
  assert.equal(api.mapFieldType('TEXTAREA', 'email', 'email'), 'text');
  assert.equal(api.mapFieldType('SELECT', '', ''), 'text');

  assert.equal(api.normalizeHost('App.Example.COM'), 'app.example.com');
  assert.equal(api.normalizeHost('a..b.test'), null);
  assert.equal(api.normalizeHost('bad_host.test'), null);
  assert.equal(api.normalizeHost(''), null);
  assert.equal(api.normalizeHost('a'.repeat(254)), null);
  assert.equal(api.normalizeHost('[::1]'), null);
  assert.equal(api.resolveSiteHost('/x', 'https://page.test/a', 'page.test'), 'page.test');
  assert.equal(api.resolveSiteHost('', 'https://page.test/a', 'page.test'), 'page.test');
  assert.equal(api.normalizeHost('xn--bcher-kva.example'), 'xn--bcher-kva.example');
});

test('invalid page host (no valid action host) produces no submission', async () => {
  const { window, document, sent } = createPage({ url: 'about:blank' });
  const form = document.createElement('form');
  form.innerHTML = '<input type="email">';
  document.body.appendChild(form);
  // jsdom forbids some URLs; build the submission purely through the helper.
  const payload = window.DuyargaContent.buildSubmission(form, {
    locationHref: 'file:///C:/page.html',
    pageHostname: '',
    observedAt: FIXED_ISO,
  });
  assert.equal(payload, null);
  assert.equal(pageSubmits(sent).length, 0);
});

test('content.js source never touches value/content APIs (static scan, comments stripped)', () => {
  const code = CONTENT_SRC.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/[^\n]*/g, '');
  for (const pattern of [/\.value\b/, /\.text\(\)/, /\.arrayBuffer\(/, /\.stream\(/, /document\.cookie/, /localStorage/, /sessionStorage/, /\.innerHTML\b/, /XMLHttpRequest/, /\bfetch\(/]) {
    assert.equal(pattern.test(code), false, `content.js must not match ${pattern}`);
  }
});
