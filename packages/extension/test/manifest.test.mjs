// Manifest and static source tests (architecture §5.8, §13.4, §13.5 S4a):
// Chrome/Edge MV3 vs Firefox MV2 differences, fixed key/id, no remote code.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { deriveChromeExtensionId, isValidPublicKeyBase64 } from '../scripts/dev-key.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const readText = (rel) => readFileSync(path.join(ROOT, rel), 'utf8');
const readJson = (rel) => JSON.parse(readText(rel));

const chrome = readJson('src/manifest.chrome.json');
const firefox = readJson('src/manifest.firefox.json');
const keys = readJson('keys/chrome-key.json');
const pkg = readJson('package.json');
const popupHtml = readText('src/popup.html');

test('Chrome/Edge manifest (MV3): fixed key, minimal permissions, content script on all URLs at document_start', () => {
  assert.equal(chrome.manifest_version, 3);
  assert.equal(typeof chrome.name, 'string');
  assert.ok(chrome.name.length > 0);
  assert.equal(chrome.version, pkg.version);
  assert.equal(typeof chrome.description, 'string');
  assert.ok(chrome.description.length > 0);
  assert.equal(chrome.key, keys.key);
  assert.deepEqual([...chrome.permissions].sort(), ['nativeMessaging', 'storage']);
  for (const forbidden of [
    'host_permissions',
    'web_accessible_resources',
    'externally_connectable',
    'content_security_policy',
    'update_url',
    'optional_permissions',
    'tabs',
    'cookies',
    'history',
    'downloads',
  ]) {
    assert.equal(Object.prototype.hasOwnProperty.call(chrome, forbidden), false, `chrome manifest must not declare ${forbidden}`);
  }
  assert.deepEqual(chrome.background, { service_worker: 'background.js' });
  assert.equal(chrome.action.default_popup, 'popup.html');
  assert.equal(typeof chrome.action.default_title, 'string');
  assert.equal(chrome.content_scripts.length, 1);
  const script = chrome.content_scripts[0];
  assert.deepEqual(script.matches, ['<all_urls>']);
  assert.deepEqual(script.js, ['content.js']);
  assert.equal(script.run_at, 'document_start');
  assert.notEqual(script.all_frames, true);
  for (const file of [chrome.background.service_worker, chrome.action.default_popup, ...script.js]) {
    assert.equal(existsSync(path.join(ROOT, 'src', file)), true, `src/${file} exists`);
  }
});

test('Firefox manifest (MV2): gecko id, background.scripts, <all_urls> in permissions, no Chromium key', () => {
  assert.equal(firefox.manifest_version, 2);
  assert.equal(firefox.browser_specific_settings.gecko.id, 'duyarga@duyarga.app');
  assert.equal(typeof firefox.browser_specific_settings.gecko.strict_min_version, 'string');
  assert.deepEqual([...firefox.permissions].sort(), ['<all_urls>', 'nativeMessaging', 'storage']);
  assert.deepEqual(firefox.background, { scripts: ['background.js'], persistent: false });
  assert.equal(firefox.browser_action.default_popup, 'popup.html');
  assert.equal(Object.prototype.hasOwnProperty.call(firefox, 'key'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(firefox, 'action'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(firefox, 'host_permissions'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(firefox, 'browser_specific_settings'), true);
  assert.equal(firefox.content_scripts.length, 1);
  assert.deepEqual(firefox.content_scripts[0].matches, ['<all_urls>']);
  assert.deepEqual(firefox.content_scripts[0].js, ['content.js']);
  assert.equal(firefox.content_scripts[0].run_at, 'document_start');
  assert.equal(firefox.version, pkg.version);
  assert.equal(firefox.version, chrome.version);
  assert.equal(firefox.name, chrome.name);
  for (const file of [...firefox.background.scripts, firefox.browser_action.default_popup, ...firefox.content_scripts[0].js]) {
    assert.equal(existsSync(path.join(ROOT, 'src', file)), true, `src/${file} exists`);
  }
});

test('fixed Chrome/Edge extension id derives from the manifest key (SHA-256(DER) first 16 bytes, a-p)', () => {
  assert.equal(isValidPublicKeyBase64(chrome.key), true);
  const derived = deriveChromeExtensionId(chrome.key);
  assert.match(derived, /^[a-p]{32}$/);
  assert.equal(keys.id, derived);
  assert.equal(keys.allowed_origin, `chrome-extension://${derived}/`);
  assert.equal(keys.native_messaging_host, 'com.duyarga.bridge');
  assert.equal(keys.algorithm, 'RSA-2048 SPKI DER (base64)');
  assert.equal(chrome.key, keys.key);
});

test('keys/chrome-key.json contains public material only', () => {
  assert.deepEqual(Object.keys(keys).sort(), [
    'algorithm',
    'allowed_origin',
    'id',
    'key',
    'native_messaging_host',
    'version',
  ]);
  const raw = readText('keys/chrome-key.json');
  for (const forbidden of ['PRIVATE KEY', 'private', 'private_key', 'privateKey', '"d"', '"p"', '"q"', '"dp"', '"dq"', '"qi"']) {
    assert.equal(raw.includes(forbidden), false, `key file must not contain ${forbidden}`);
  }
  assert.equal(keys.version, 1);
});

test('popup.html: Turkish semantic markup, external script only, no inline handlers or remote resources', () => {
  assert.match(popupHtml, /^<!doctype html>/i);
  assert.match(popupHtml, /<html lang="tr">/);
  assert.match(popupHtml, /<meta charset="utf-8">/);
  const scriptTags = [...popupHtml.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  assert.equal(scriptTags.length, 1);
  assert.match(scriptTags[0][1], /src="popup\.js"/);
  assert.equal(scriptTags[0][2].trim(), '', 'no inline script body');
  assert.equal(/\son[a-z]+\s*=/i.test(popupHtml), false, 'no inline event handlers');
  assert.equal(/https?:\/\//i.test(popupHtml), false, 'no remote resources');
  assert.equal(/<iframe|<object|<embed|<base\b/i.test(popupHtml), false);
  assert.match(popupHtml, /id="status-message"[^>]*role="status"[^>]*aria-live="polite"/);
  assert.match(popupHtml, /<button id="toggle" type="button"/);
  assert.match(popupHtml, /<dl id="last" hidden>/);
  assert.equal(/id="last-files"[^>]*/.test(popupHtml), true);
  assert.equal(/gizli|file-name|filename/i.test(popupHtml), false);
});

test('source scripts: no remote code, no dynamic code, no network APIs', () => {
  for (const rel of ['src/content.js', 'src/background.js', 'src/popup.js']) {
    const raw = readText(rel);
    const code = raw.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/[^\n]*/g, '');
    for (const pattern of [
      /https?:\/\//i,
      /\beval\(/,
      /new Function/,
      /importScripts/,
      /<script/i,
      /document\.write/,
      /\.innerHTML\b/,
      /\bfetch\(/,
      /XMLHttpRequest/,
      /WebSocket/,
    ]) {
      assert.equal(pattern.test(code), false, `${rel} must not match ${pattern}`);
    }
  }
  for (const rel of ['src/manifest.chrome.json', 'src/manifest.firefox.json']) {
    const raw = readText(rel);
    assert.equal(/https?:\/\//i.test(raw), false, `${rel} must not reference remote URLs`);
  }
});

test('package metadata: independent package with test/build/key scripts', () => {
  assert.equal(pkg.name, 'duyarga-extension');
  assert.equal(pkg.private, true);
  assert.equal(pkg.type, 'module');
  assert.equal(pkg.version, chrome.version);
  assert.equal(pkg.scripts.test, 'node --test');
  assert.equal(pkg.scripts.build, 'node scripts/build.mjs');
  assert.equal(typeof pkg.devDependencies.jsdom, 'string');
  assert.equal(readText('.gitignore').includes('node_modules/'), true);
  assert.equal(readText('.gitignore').includes('dist/'), true);
});
