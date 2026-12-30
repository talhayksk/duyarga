// Build script tests: dist/chrome + dist/firefox output, copies, determinism.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SCRIPT = path.join(ROOT, 'scripts', 'build.mjs');
const SHARED = ['content.js', 'background.js', 'popup.html', 'popup.js'];

function runBuild(outDir) {
  return spawnSync(process.execPath, [SCRIPT, '--out', outDir], { cwd: ROOT, encoding: 'utf8' });
}

test('build.mjs emits dist/chrome and dist/firefox with manifests and shared sources', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'duyarga-ext-build-'));
  try {
    const out = path.join(tmp, 'dist');
    const result = runBuild(out);
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stderr, '');
    const chromeKey = JSON.parse(readFileSync(path.join(ROOT, 'keys', 'chrome-key.json'), 'utf8'));
    assert.ok(result.stdout.includes(chromeKey.id), 'build prints the fixed chromium id');
    assert.ok(result.stdout.includes('duyarga@duyarga.app'), 'build prints the firefox id');
    assert.match(result.stdout, /chrome \(manifest v3\)/);
    assert.match(result.stdout, /firefox \(manifest v2\)/);
    assert.match(result.stdout, /built 10 files/);

    for (const browser of ['chrome', 'firefox']) {
      const dir = path.join(out, browser);
      for (const file of ['manifest.json', ...SHARED]) {
        assert.equal(existsSync(path.join(dir, file)), true, `${browser}/${file} exists`);
      }
      for (const file of SHARED) {
        const built = readFileSync(path.join(dir, file));
        const src = readFileSync(path.join(ROOT, 'src', file));
        assert.equal(Buffer.compare(built, src), 0, `${browser}/${file} is a byte copy of src/${file}`);
      }
      assert.equal(existsSync(path.join(dir, 'keys')), false, 'key records are not shipped in dist');
      assert.equal(existsSync(path.join(dir, 'manifest.chrome.json')), false);
      assert.equal(existsSync(path.join(dir, 'manifest.firefox.json')), false);
    }

    const chromeManifest = JSON.parse(readFileSync(path.join(out, 'chrome', 'manifest.json'), 'utf8'));
    const firefoxManifest = JSON.parse(readFileSync(path.join(out, 'firefox', 'manifest.json'), 'utf8'));
    assert.deepEqual(chromeManifest, JSON.parse(readFileSync(path.join(ROOT, 'src', 'manifest.chrome.json'), 'utf8')));
    assert.deepEqual(firefoxManifest, JSON.parse(readFileSync(path.join(ROOT, 'src', 'manifest.firefox.json'), 'utf8')));
    assert.equal(chromeManifest.manifest_version, 3);
    assert.equal(chromeManifest.key, chromeKey.key);
    assert.equal(firefoxManifest.manifest_version, 2);
    assert.equal(firefoxManifest.browser_specific_settings.gecko.id, 'duyarga@duyarga.app');
    assert.equal(Object.prototype.hasOwnProperty.call(firefoxManifest, 'key'), false);

    // Output listing contains sizes for every produced file.
    for (const file of ['manifest.json', ...SHARED]) {
      const size = statSync(path.join(out, 'chrome', file)).size;
      assert.ok(result.stdout.includes(file), `stdout lists ${file}`);
      assert.ok(result.stdout.includes(`${String(size).padStart(7)} B`), `stdout lists the size of ${file}`);
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('build is deterministic and cleans the target directories first', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'duyarga-ext-build-'));
  try {
    const out = path.join(tmp, 'dist');
    const first = runBuild(out);
    assert.equal(first.status, 0, first.stderr);
    const snapshot = {};
    for (const browser of ['chrome', 'firefox']) {
      for (const file of ['manifest.json', ...SHARED]) {
        snapshot[`${browser}/${file}`] = readFileSync(path.join(out, browser, file), 'utf8');
      }
    }
    // A stale file from a previous build must disappear after rebuilding.
    const stale = path.join(out, 'chrome', 'stale.txt');
    writeFileSync(stale, 'old');
    const second = runBuild(out);
    assert.equal(second.status, 0, second.stderr);
    assert.equal(existsSync(stale), false, 'stale files are removed by the rebuild');
    for (const [rel, content] of Object.entries(snapshot)) {
      assert.equal(readFileSync(path.join(out, rel), 'utf8'), content, `${rel} is deterministic`);
    }
    assert.equal(first.stdout, second.stdout, 'build output is stable');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('build rejects unknown arguments', () => {
  const result = spawnSync(process.execPath, [SCRIPT, '--nope'], { cwd: ROOT, encoding: 'utf8' });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /unknown argument/);
});
