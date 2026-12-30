// Popup tests: Turkish status copy, single-click disable/enable, last
// submission summary without values or file names, safe text rendering.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';

const POPUP_HTML = readFileSync(new URL('../src/popup.html', import.meta.url), 'utf8');
const POPUP_SRC = readFileSync(new URL('../src/popup.js', import.meta.url), 'utf8');

const tick = (ms = 10) => new Promise((resolve) => setTimeout(resolve, ms));

const COLLECTING = {
  enabled: true,
  connected: true,
  d_enabled: true,
  collect: true,
  last_submission: {
    observed_at: '2026-12-21T14:32:10.123Z',
    site_host: 'app.example.com',
    kind: 'form_submit',
    field_types: ['email', 'password', 'text', 'text'],
    file_count: 2,
    ok: true,
  },
  browser: 'chrome',
};

async function createPopup(respond) {
  const dom = new JSDOM(POPUP_HTML, { runScripts: 'outside-only' });
  const { window } = dom;
  const calls = [];
  window.chrome = {
    runtime: {
      lastError: undefined,
      sendMessage(message, callback) {
        calls.push(JSON.parse(JSON.stringify(message)));
        let response;
        if (respond) response = respond(message);
        if (callback) callback(response);
      },
    },
  };
  window.eval(POPUP_SRC);
  await tick();
  return { dom, window, document: window.document, calls };
}

const text = (document, id) => document.getElementById(id).textContent;

test('collecting state renders connection, D, collection, toggle and last summary', async () => {
  const { document, calls } = await createPopup(() => COLLECTING);
  assert.deepEqual(calls[0], { type: 'duyarga.status' });
  assert.equal(text(document, 'connection'), 'Bağlı');
  assert.equal(text(document, 'd-state'), 'Açık');
  assert.equal(text(document, 'collect-state'), 'Açık');
  assert.equal(text(document, 'status-message'), 'Gönderim türleri toplanıyor.');
  assert.equal(text(document, 'toggle'), 'Eklentiyi devre dışı bırak');
  assert.equal(document.getElementById('toggle').dataset.enabled, 'true');
  assert.equal(document.getElementById('last').hidden, false);
  assert.equal(document.getElementById('last-empty').hidden, true);
  assert.equal(text(document, 'last-host'), 'app.example.com');
  assert.equal(text(document, 'last-kind'), 'Form gönderimi');
  assert.equal(text(document, 'last-fields'), '4 alan: e-posta, parola, metin');
  assert.equal(text(document, 'last-files'), '2 dosya');
  assert.equal(document.getElementById('last-result-row').hidden, true);
  assert.ok(text(document, 'last-time').length > 0 && text(document, 'last-time') !== '—');
});

test('state copy: extension disabled, host disconnected, D off, extension disabled in app', async () => {
  const disabled = await createPopup(() => ({ ...COLLECTING, enabled: false, connected: false, collect: false, last_submission: null }));
  assert.equal(text(disabled.document, 'connection'), 'Bağlı değil');
  assert.equal(text(disabled.document, 'd-state'), 'Bilinmiyor');
  assert.equal(text(disabled.document, 'collect-state'), 'Kapalı');
  assert.equal(text(disabled.document, 'status-message'), 'Eklenti devre dışı. İçerik bilgisi toplanmıyor.');
  assert.equal(text(disabled.document, 'toggle'), 'Eklentiyi etkinleştir');
  assert.equal(text(disabled.document, 'last-empty'), 'Henüz gönderim yok.');
  assert.equal(disabled.document.getElementById('last').hidden, true);
  assert.equal(disabled.document.getElementById('last-empty').hidden, false);

  const offline = await createPopup(() => ({ ...COLLECTING, connected: false, d_enabled: false, collect: false, last_submission: null }));
  assert.equal(text(offline.document, 'connection'), 'Bağlı değil');
  assert.equal(text(offline.document, 'd-state'), 'Bilinmiyor');
  assert.equal(text(offline.document, 'status-message'), 'Yerel uygulamaya bağlanılamadı. Bağlantı kurulunca toplama başlar.');

  const dOff = await createPopup(() => ({ ...COLLECTING, d_enabled: false, collect: false, last_submission: null }));
  assert.equal(text(dOff.document, 'connection'), 'Bağlı');
  assert.equal(text(dOff.document, 'd-state'), 'Kapalı');
  assert.equal(text(dOff.document, 'collect-state'), 'Kapalı');
  assert.equal(text(dOff.document, 'status-message'), 'D izleme kapalı. Toplama yapılmıyor.');

  const appOff = await createPopup(() => ({ ...COLLECTING, d_enabled: true, collect: false, last_submission: null }));
  assert.equal(text(appOff.document, 'd-state'), 'Açık');
  assert.equal(text(appOff.document, 'collect-state'), 'Kapalı');
  assert.equal(text(appOff.document, 'status-message'), 'Bu tarayıcı için eklenti uygulamada devre dışı. Toplama yapılmıyor.');
});

test('last summary shows only whitelisted metadata: no file names, no values, failures show the code', async () => {
  const status = {
    ...COLLECTING,
    last_submission: {
      observed_at: '2026-12-21T14:32:10.123Z',
      site_host: '<img src=x onerror="window.__xss=1">',
      kind: 'form_submit',
      field_types: ['password', 'files', 'bogus'],
      file_count: 1,
      ok: false,
      error_code: 'INVALID_PARAMS',
      files: [{ name: 'gizli-sozlesme.pdf', mime: 'application/pdf' }],
      values: ['SECRET-FIELD-VALUE'],
      field_values: ['SECRET-FIELD-VALUE'],
    },
  };
  const { document, window } = await createPopup(() => status);
  const bodyText = document.body.textContent;
  assert.equal(bodyText.includes('gizli-sozlesme.pdf'), false, 'file names must not be rendered');
  assert.equal(bodyText.includes('SECRET-FIELD-VALUE'), false, 'field values must not be rendered');
  assert.equal(document.querySelectorAll('img').length, 0, 'host string is rendered as text, not HTML');
  assert.equal(window.__xss, undefined);
  assert.equal(text(document, 'last-host'), '<img src=x onerror="window.__xss=1">');
  assert.equal(text(document, 'last-fields'), '3 alan: parola, dosya, diğer');
  assert.equal(text(document, 'last-files'), '1 dosya');
  assert.equal(document.getElementById('last-result-row').hidden, false);
  assert.equal(text(document, 'last-result'), 'Gönderilemedi (INVALID_PARAMS)');
});

test('unknown kind and zero files render safe fallbacks', async () => {
  const status = {
    ...COLLECTING,
    last_submission: {
      observed_at: 'not-a-date',
      site_host: '',
      kind: 'exotic_kind',
      field_types: [],
      file_count: 0,
      ok: true,
    },
  };
  const { document } = await createPopup(() => status);
  assert.equal(text(document, 'last-host'), '—');
  assert.equal(text(document, 'last-kind'), 'Bilinmeyen');
  assert.equal(text(document, 'last-time'), '—');
  assert.equal(text(document, 'last-fields'), 'Alan yok');
  assert.equal(text(document, 'last-files'), 'Dosya yok');
});

test('one click toggles enabled via the background and re-renders', async () => {
  let enabled = true;
  const respond = (message) => {
    if (message.type === 'duyarga.status') {
      return enabled ? COLLECTING : { ...COLLECTING, enabled: false, connected: false, d_enabled: false, collect: false };
    }
    if (message.type === 'duyarga.set_enabled') {
      enabled = message.enabled === true;
      return enabled ? COLLECTING : { ...COLLECTING, enabled: false, connected: false, d_enabled: false, collect: false };
    }
    return undefined;
  };
  const { document, calls } = await createPopup(respond);
  assert.equal(text(document, 'toggle'), 'Eklentiyi devre dışı bırak');
  document.getElementById('toggle').click();
  await tick();
  assert.deepEqual(calls.at(-1), { type: 'duyarga.set_enabled', enabled: false });
  assert.equal(text(document, 'toggle'), 'Eklentiyi etkinleştir');
  assert.equal(text(document, 'collect-state'), 'Kapalı');
  assert.equal(text(document, 'status-message'), 'Eklenti devre dışı. İçerik bilgisi toplanmıyor.');

  document.getElementById('toggle').click();
  await tick();
  assert.deepEqual(calls.at(-1), { type: 'duyarga.set_enabled', enabled: true });
  assert.equal(text(document, 'toggle'), 'Eklentiyi devre dışı bırak');
  assert.equal(text(document, 'collect-state'), 'Açık');
  assert.equal(document.getElementById('toggle').disabled, false);
});

test('background unavailable or throwing falls back to a safe closed state', async () => {
  const thrown = await createPopup(() => {
    throw new Error('Could not establish connection');
  });
  assert.equal(text(thrown.document, 'connection'), 'Bilinmiyor');
  assert.equal(text(thrown.document, 'd-state'), 'Bilinmiyor');
  assert.equal(text(thrown.document, 'collect-state'), 'Kapalı');
  assert.equal(text(thrown.document, 'status-message'), 'Duyarga uygulamasına ulaşılamadı. Toplama kapalı.');
  assert.equal(text(thrown.document, 'toggle'), 'Eklentiyi devre dışı bırak');

  const empty = await createPopup(() => undefined);
  assert.equal(text(empty.document, 'connection'), 'Bilinmiyor');
  assert.equal(text(empty.document, 'collect-state'), 'Kapalı');
  assert.equal(text(empty.document, 'status-message'), 'Duyarga uygulamasına ulaşılamadı. Toplama kapalı.');
});

test('popup copy helpers and label tables', async () => {
  const { window } = await createPopup(() => COLLECTING);
  const api = window.DuyargaPopup;
  assert.deepEqual(Object.keys(api.FIELD_TYPE_LABELS).sort(), ['email', 'files', 'number', 'password', 'search', 'tel', 'text']);
  assert.equal(api.formatFieldTypes(['password']), '1 alan: parola');
  assert.equal(api.formatFieldTypes(['text', 'text']), '2 alan: metin');
  assert.equal(api.formatFieldTypes([]), 'Alan yok');
  assert.equal(api.formatFieldTypes(['email', 'nope', 'other']), '3 alan: e-posta, diğer');
  assert.equal(api.formatKind('form_submit'), 'Form gönderimi');
  assert.equal(api.formatKind('xhr_submit'), 'Arka plan gönderimi (XHR)');
  assert.equal(api.formatKind('other'), 'Bilinmeyen');
  assert.equal(api.formatFiles(0), 'Dosya yok');
  assert.equal(api.formatFiles(3), '3 dosya');
  assert.equal(api.buildStatusMessage(null), 'Duyarga uygulamasına ulaşılamadı. Toplama kapalı.');
  assert.equal(api.buildStatusMessage(COLLECTING), 'Gönderim türleri toplanıyor.');
});

test('popup accessibility wiring after mount', async () => {
  const { document } = await createPopup(() => COLLECTING);
  const status = document.getElementById('status-message');
  assert.equal(status.getAttribute('role'), 'status');
  assert.equal(status.getAttribute('aria-live'), 'polite');
  const toggle = document.getElementById('toggle');
  assert.equal(toggle.tagName, 'BUTTON');
  assert.equal(toggle.disabled, false);
  assert.equal(toggle.getAttribute('aria-describedby'), 'status-message');
  assert.equal(document.documentElement.getAttribute('lang'), 'tr');
});
