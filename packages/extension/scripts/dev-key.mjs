#!/usr/bin/env node
// Generates/validates the fixed Chrome/Edge extension public key.
//
// Architecture §13.4: the Chromium manifest carries a base64 DER public key
// ("key"). The extension id is the first 16 bytes of SHA-256(DER), each hex
// nibble mapped to the letters a..p. The private key never goes into the
// repository: pass --private-out <path outside the repo> to keep it for a
// future Chrome Web Store upload, otherwise it is discarded.

import { createHash, createPublicKey, generateKeyPairSync } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const PACKAGE_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO_ROOT = path.resolve(PACKAGE_ROOT, '..', '..');
export const KEYS_PATH = path.join(PACKAGE_ROOT, 'keys', 'chrome-key.json');

/** Maps the first 16 bytes of a SHA-256 digest to the a..p extension id. */
export function chromeIdFromSha256Digest(digest) {
  const bytes = digest instanceof Uint8Array ? digest : new Uint8Array(digest);
  if (bytes.length < 16) throw new Error('digest must be at least 16 bytes');
  let id = '';
  for (let i = 0; i < 16; i += 1) {
    const b = bytes[i];
    id += String.fromCharCode(97 + (b >> 4));
    id += String.fromCharCode(97 + (b & 0x0f));
  }
  return id;
}

/** Chrome extension id for a base64 DER public key ("key" manifest field). */
export function deriveChromeExtensionId(keyBase64) {
  const der = Buffer.from(String(keyBase64), 'base64');
  if (der.length === 0) throw new Error('empty key');
  return chromeIdFromSha256Digest(createHash('sha256').update(der).digest());
}

/** True when the base64 value is a DER SubjectPublicKeyInfo public key. */
export function isValidPublicKeyBase64(keyBase64) {
  try {
    const der = Buffer.from(String(keyBase64), 'base64');
    createPublicKey({ key: der, format: 'der', type: 'spki' });
    return true;
  } catch {
    return false;
  }
}

/** Normalises and checks a candidate key file record. */
export function validateKeyRecord(record) {
  if (!record || typeof record !== 'object') throw new Error('key record must be an object');
  if (typeof record.key !== 'string' || record.key.length === 0) throw new Error('key record is missing "key"');
  if (!isValidPublicKeyBase64(record.key)) throw new Error('"key" is not a base64 DER (SPKI) public key');
  const id = deriveChromeExtensionId(record.key);
  if (record.id !== id) throw new Error(`"id" (${record.id}) does not match the key (${id})`);
  const allowedOrigin = `chrome-extension://${id}/`;
  if (record.allowed_origin !== allowedOrigin) {
    throw new Error(`"allowed_origin" must be ${allowedOrigin}`);
  }
  return { id, allowedOrigin };
}

function isInside(parent, candidate) {
  const rel = path.relative(parent, candidate);
  return rel !== '' && !rel.startsWith('..') && !path.isAbsolute(rel);
}

function parseArgs(argv) {
  const opts = { out: KEYS_PATH, force: false, privateOut: null, help: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--force') opts.force = true;
    else if (arg === '--out') opts.out = path.resolve(argv[++i] ?? '');
    else if (arg === '--private-out') opts.privateOut = path.resolve(argv[++i] ?? '');
    else throw new Error(`unknown argument: ${arg}`);
  }
  return opts;
}

function usage() {
  return [
    'Usage: node scripts/dev-key.mjs [--force] [--out <file>] [--private-out <file outside repo>]',
    '',
    '  --out          public key record path (default: keys/chrome-key.json)',
    '  --force        generate a new key even if the record already exists',
    '  --private-out  write the PKCS#8 private key PEM to a path outside the repository',
  ].join('\n');
}

function main(argv) {
  let opts;
  try {
    opts = parseArgs(argv);
  } catch (error) {
    console.error(`dev-key: ${error.message}`);
    console.error(usage());
    process.exitCode = 2;
    return;
  }
  if (opts.help) {
    console.log(usage());
    return;
  }
  if (opts.privateOut && (isInside(REPO_ROOT, opts.privateOut) || opts.privateOut === REPO_ROOT)) {
    console.error('dev-key: --private-out must point outside the repository; the private key never goes into the repo');
    process.exitCode = 2;
    return;
  }
  if (existsSync(opts.out) && !opts.force) {
    const existing = JSON.parse(readFileSync(opts.out, 'utf8'));
    const { id } = validateKeyRecord(existing);
    console.log(`existing key kept: ${opts.out}`);
    console.log(`extension id: ${id}`);
    console.log(`allowed origin: chrome-extension://${id}/`);
    return;
  }
  const { publicKey, privateKey } = generateKeyPairSync('rsa', {
    modulusLength: 2048,
    publicKeyEncoding: { type: 'spki', format: 'der' },
    privateKeyEncoding: { type: 'pkcs8', format: 'pem' },
  });
  const key = Buffer.from(publicKey).toString('base64');
  const id = deriveChromeExtensionId(key);
  const record = {
    version: 1,
    algorithm: 'RSA-2048 SPKI DER (base64)',
    key,
    id,
    allowed_origin: `chrome-extension://${id}/`,
    native_messaging_host: 'com.duyarga.bridge',
  };
  validateKeyRecord(record);
  mkdirSync(path.dirname(opts.out), { recursive: true });
  writeFileSync(opts.out, `${JSON.stringify(record, null, 2)}\n`, 'utf8');
  console.log(`wrote public key record: ${opts.out}`);
  console.log(`extension id: ${id}`);
  console.log(`allowed origin: chrome-extension://${id}/`);
  if (opts.privateOut) {
    mkdirSync(path.dirname(opts.privateOut), { recursive: true });
    writeFileSync(opts.privateOut, privateKey, { encoding: 'utf8', mode: 0o600 });
    console.log(`wrote private key (outside repo): ${opts.privateOut}`);
  } else {
    console.error('warning: private key discarded; pass --private-out <path outside repo> if it will be needed for a Chrome Web Store upload');
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2));
}
