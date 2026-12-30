// Fixed extension key tests (architecture §13.4): SHA-256(DER) -> a..p id,
// known test vectors, committed public key record, dev-key.mjs behaviour.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash, createPrivateKey, createPublicKey } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  chromeIdFromSha256Digest,
  deriveChromeExtensionId,
  isValidPublicKeyBase64,
  KEYS_PATH,
  PACKAGE_ROOT,
  validateKeyRecord,
} from '../scripts/dev-key.mjs';

const SCRIPT = path.join(PACKAGE_ROOT, 'scripts', 'dev-key.mjs');
const KEYS = JSON.parse(readFileSync(KEYS_PATH, 'utf8'));

function referenceId(keyBase64) {
  const digest = createHash('sha256').update(Buffer.from(keyBase64, 'base64')).digest();
  const hex = digest.subarray(0, 16).toString('hex');
  let id = '';
  for (const ch of hex) id += String.fromCharCode(97 + parseInt(ch, 16));
  return id;
}

test('id mapping: first 16 bytes of SHA-256(DER), each nibble 0..15 -> a..p', () => {
  assert.equal(chromeIdFromSha256Digest(new Uint8Array(32)), 'a'.repeat(32));
  assert.equal(chromeIdFromSha256Digest(new Uint8Array(32).fill(0xff)), 'p'.repeat(32));
  const mixed = new Uint8Array(32);
  mixed[0] = 0x0f;
  mixed[1] = 0xf0;
  mixed[15] = 0x5a;
  const id = chromeIdFromSha256Digest(mixed);
  assert.equal(id.length, 32);
  assert.match(id, /^[a-p]{32}$/);
  assert.equal(id.slice(0, 4), 'appa');
  assert.equal(id.slice(30, 32), 'fk');
  assert.throws(() => chromeIdFromSha256Digest(new Uint8Array(15)), /at least 16 bytes/);
});

test('known test vectors', () => {
  // Vector 1: raw DER prefix bytes (base64 "MIIBCgKCAQEA3q2+7w==").
  const vector1 = 'MIIBCgKCAQEA3q2+7w==';
  assert.equal(deriveChromeExtensionId(vector1), 'efkppklcojbfcalbbcplklcjcgnabbcj');
  assert.equal(deriveChromeExtensionId(vector1), referenceId(vector1));
  // Vector 2: ASCII bytes of "duyarga-extension-key-test-vector".
  const vector2 = Buffer.from('duyarga-extension-key-test-vector').toString('base64');
  assert.equal(deriveChromeExtensionId(vector2), 'ekhdhbpfiejpomejcjmdjpibkpkeehdl');
  assert.equal(deriveChromeExtensionId(vector2), referenceId(vector2));
  // The committed key derives the documented id with the same reference.
  assert.equal(deriveChromeExtensionId(KEYS.key), referenceId(KEYS.key));
});

test('committed keys/chrome-key.json: valid RSA-2048 SPKI public key, consistent id/origin, no private key', () => {
  assert.equal(KEYS.id, 'ocjmidhlcjendanhhifhfbfebmoldoin');
  assert.equal(KEYS.allowed_origin, 'chrome-extension://ocjmidhlcjendanhhifhfbfebmoldoin/');
  assert.equal(KEYS.native_messaging_host, 'com.duyarga.bridge');
  assert.equal(isValidPublicKeyBase64(KEYS.key), true);
  const publicKey = createPublicKey({ key: Buffer.from(KEYS.key, 'base64'), format: 'der', type: 'spki' });
  assert.equal(publicKey.asymmetricKeyType, 'rsa');
  assert.equal(publicKey.asymmetricKeyDetails.modulusLength, 2048);
  assert.equal(deriveChromeExtensionId(KEYS.key), KEYS.id);
  assert.deepEqual(validateKeyRecord(KEYS), { id: KEYS.id, allowedOrigin: KEYS.allowed_origin });
  const raw = readFileSync(KEYS_PATH, 'utf8');
  assert.equal(/PRIVATE KEY|BEGIN RSA|pkcs8|cipher/i.test(raw), false);
  assert.equal(raw.includes('"private'), false);
});

test('validateKeyRecord rejects a tampered id, a tampered origin and a non-key value', () => {
  assert.throws(() => validateKeyRecord({ ...KEYS, id: 'a'.repeat(32) }), /does not match/);
  assert.throws(() => validateKeyRecord({ ...KEYS, allowed_origin: 'chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/' }), /allowed_origin/);
  assert.throws(() => validateKeyRecord({ ...KEYS, key: Buffer.from('not a key').toString('base64') }), /not a base64 DER/);
  assert.throws(() => validateKeyRecord(null), /object/);
});

test('dev-key.mjs without arguments keeps the existing committed key', () => {
  const before = readFileSync(KEYS_PATH);
  const result = spawnSync(process.execPath, [SCRIPT], { cwd: PACKAGE_ROOT, encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /existing key kept/);
  assert.ok(result.stdout.includes(KEYS.id));
  const after = readFileSync(KEYS_PATH);
  assert.equal(Buffer.compare(before, after), 0, 'committed key file must not change');
});

test('dev-key.mjs generates a new record with --out/--force and writes the private key only outside the repo', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'duyarga-ext-key-'));
  try {
    const outPath = path.join(tmp, 'chrome-key.json');
    const privatePath = path.join(tmp, 'chrome-key.pem');
    const generated = spawnSync(process.execPath, [SCRIPT, '--out', outPath, '--force', '--private-out', privatePath], {
      cwd: PACKAGE_ROOT,
      encoding: 'utf8',
    });
    assert.equal(generated.status, 0, generated.stderr);
    const record = JSON.parse(readFileSync(outPath, 'utf8'));
    assert.equal(record.id, deriveChromeExtensionId(record.key));
    assert.equal(record.id, referenceId(record.key));
    assert.equal(record.allowed_origin, `chrome-extension://${record.id}/`);
    assert.equal(record.native_messaging_host, 'com.duyarga.bridge');
    assert.equal(isValidPublicKeyBase64(record.key), true);
    const publicKey = createPublicKey({ key: Buffer.from(record.key, 'base64'), format: 'der', type: 'spki' });
    assert.equal(publicKey.asymmetricKeyDetails.modulusLength, 2048);
    const recordText = readFileSync(outPath, 'utf8');
    assert.equal(recordText.includes('PRIVATE KEY'), false);
    assert.equal(recordText.includes(privatePath), false);
    const pem = readFileSync(privatePath, 'utf8');
    assert.match(pem, /^-----BEGIN PRIVATE KEY-----/);
    const derivedPublic = createPublicKey(createPrivateKey(pem)).export({ type: 'spki', format: 'der' });
    assert.equal(Buffer.from(derivedPublic).toString('base64'), record.key, 'private key matches the public key');

    // Running again without --force keeps the generated key.
    const kept = spawnSync(process.execPath, [SCRIPT, '--out', outPath], { cwd: PACKAGE_ROOT, encoding: 'utf8' });
    assert.equal(kept.status, 0, kept.stderr);
    assert.match(kept.stdout, /existing key kept/);
    assert.ok(kept.stdout.includes(record.id));
    assert.equal(readFileSync(outPath, 'utf8'), recordText);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('dev-key.mjs refuses --private-out inside the repository', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'duyarga-ext-key-'));
  const inside = path.join(PACKAGE_ROOT, 'keys', 'should-not-exist.pem');
  try {
    const result = spawnSync(
      process.execPath,
      [SCRIPT, '--out', path.join(tmp, 'chrome-key.json'), '--force', '--private-out', inside],
      { cwd: PACKAGE_ROOT, encoding: 'utf8' },
    );
    assert.equal(result.status, 2);
    assert.match(result.stderr, /outside the repository/);
    assert.equal(existsSync(inside), false);
    assert.equal(existsSync(path.join(tmp, 'chrome-key.json')), false, 'nothing is generated when the arguments are rejected');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('test file location sanity (scripts resolved from packages/extension)', () => {
  assert.equal(path.basename(fileURLToPath(new URL('../scripts/dev-key.mjs', import.meta.url))), 'dev-key.mjs');
  assert.equal(path.basename(PACKAGE_ROOT), 'extension');
});
