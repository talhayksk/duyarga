#!/usr/bin/env node
// Builds the unpacked extension folders for both browser families:
//   dist/chrome/   (Chrome/Edge, manifest v3, fixed "key")
//   dist/firefox/  (Firefox, manifest v2, browser_specific_settings.gecko.id)
// Each folder gets manifest.json plus content.js, background.js, popup.html,
// popup.js. No zip is produced here (see README for loading/packaging notes).

import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { deriveChromeExtensionId, isValidPublicKeyBase64, PACKAGE_ROOT } from './dev-key.mjs';

const SRC_DIR = path.join(PACKAGE_ROOT, 'src');
const KEYS_PATH = path.join(PACKAGE_ROOT, 'keys', 'chrome-key.json');
const PACKAGE_JSON = path.join(PACKAGE_ROOT, 'package.json');
const FIREFOX_ID = 'duyarga@duyarga.app';
const HOST_NAME = 'com.duyarga.bridge';
const SHARED_FILES = ['content.js', 'background.js', 'popup.html', 'popup.js'];

function readJson(filePath) {
  return JSON.parse(readFileSync(filePath, 'utf8'));
}

function fail(message) {
  console.error(`build: ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  let out = path.join(PACKAGE_ROOT, 'dist');
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--out') {
      const value = argv[++i];
      if (!value) fail('--out requires a directory');
      out = path.resolve(value);
    } else if (arg === '--help' || arg === '-h') {
      console.log('Usage: node scripts/build.mjs [--out <dir>]');
      process.exit(0);
    } else {
      fail(`unknown argument: ${arg}`);
    }
  }
  return { out };
}

function validateSources() {
  const pkg = readJson(PACKAGE_JSON);
  const keys = readJson(KEYS_PATH);
  const chrome = readJson(path.join(SRC_DIR, 'manifest.chrome.json'));
  const firefox = readJson(path.join(SRC_DIR, 'manifest.firefox.json'));
  const errors = [];

  if (!pkg.version || typeof pkg.version !== 'string') errors.push('package.json has no version');
  if (chrome.version !== pkg.version) errors.push(`manifest.chrome.json version ${chrome.version} != package.json ${pkg.version}`);
  if (firefox.version !== pkg.version) errors.push(`manifest.firefox.json version ${firefox.version} != package.json ${pkg.version}`);

  if (!isValidPublicKeyBase64(keys.key)) errors.push('keys/chrome-key.json "key" is not a valid base64 DER SPKI key');
  else {
    const id = deriveChromeExtensionId(keys.key);
    if (keys.id !== id) errors.push(`keys/chrome-key.json id ${keys.id} != derived ${id}`);
    if (keys.allowed_origin !== `chrome-extension://${id}/`) errors.push('keys/chrome-key.json allowed_origin does not match the derived id');
    if (chrome.key !== keys.key) errors.push('manifest.chrome.json "key" differs from keys/chrome-key.json');
  }
  if (keys.native_messaging_host !== HOST_NAME) errors.push(`keys/chrome-key.json native_messaging_host must be ${HOST_NAME}`);

  if (chrome.manifest_version !== 3) errors.push('manifest.chrome.json must be manifest v3');
  if (chrome.background?.service_worker !== 'background.js') errors.push('manifest.chrome.json background.service_worker must be background.js');
  if (firefox.manifest_version !== 2) errors.push('manifest.firefox.json must be manifest v2');
  const geckoId = firefox.browser_specific_settings?.gecko?.id;
  if (geckoId !== FIREFOX_ID) errors.push(`manifest.firefox.json gecko.id must be ${FIREFOX_ID}`);
  if (JSON.stringify(firefox.background?.scripts) !== JSON.stringify(['background.js'])) errors.push('manifest.firefox.json background.scripts must be ["background.js"]');
  if (Object.prototype.hasOwnProperty.call(firefox, 'key')) errors.push('manifest.firefox.json must not carry a Chromium "key"');

  for (const file of SHARED_FILES) {
    if (!existsSync(path.join(SRC_DIR, file))) errors.push(`missing source file src/${file}`);
  }
  if (errors.length > 0) {
    for (const error of errors) console.error(`build: ${error}`);
    process.exit(1);
  }
  return { pkg, keys, chrome, firefox };
}

function writeManifest(filePath, manifest) {
  writeFileSync(filePath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');
}

function buildTarget(targetDir, manifest, manifestName) {
  rmSync(targetDir, { recursive: true, force: true });
  mkdirSync(targetDir, { recursive: true });
  writeManifest(path.join(targetDir, 'manifest.json'), manifest);
  for (const file of SHARED_FILES) {
    copyFileSync(path.join(SRC_DIR, file), path.join(targetDir, file));
  }
  const produced = ['manifest.json', ...SHARED_FILES].map((name) => {
    const full = path.join(targetDir, name);
    return { name, bytes: statSync(full).size };
  });
  console.log(`${manifestName} -> ${targetDir}`);
  for (const item of produced) {
    console.log(`  ${item.name.padEnd(16)} ${String(item.bytes).padStart(7)} B`);
  }
  return produced;
}

function main(argv) {
  const { out } = parseArgs(argv);
  const { keys, chrome, firefox } = validateSources();
  const id = deriveChromeExtensionId(keys.key);
  console.log(`chromium extension id: ${id}`);
  console.log(`firefox extension id:  ${FIREFOX_ID}`);
  const chromeFiles = buildTarget(path.join(out, 'chrome'), chrome, 'chrome (manifest v3)');
  const firefoxFiles = buildTarget(path.join(out, 'firefox'), firefox, 'firefox (manifest v2)');
  const totalBytes = [...chromeFiles, ...firefoxFiles].reduce((sum, item) => sum + item.bytes, 0);
  console.log(`built ${chromeFiles.length + firefoxFiles.length} files, ${totalBytes} B total`);
}

main(process.argv.slice(2));
