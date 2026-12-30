# Duyarga browser extension (`packages/extension`)

Companion browser extension for the Duyarga **D** module (architecture §5.8, §13.2, §13.4). When a web form is submitted, it reports **only** the target site host, the ordered list of field types and file metadata (name + MIME type) to the local native-messaging host `com.duyarga.bridge`. Field values, file contents and page content are never read. Nothing leaves the machine; the extension talks to no network endpoint.

Supported browsers: **Chrome, Edge** (Chromium, manifest v3) and **Firefox** (manifest v2). Safari is out of scope for v1.0.

## Layout

| Path | Purpose |
| --- | --- |
| `src/manifest.chrome.json` | Chrome/Edge MV3 manifest, contains the fixed `key` |
| `src/manifest.firefox.json` | Firefox MV2 manifest (`browser_specific_settings.gecko.id`) |
| `src/content.js` | Capture-phase `submit` listener; attributes and file metadata only |
| `src/background.js` | Native messaging connection (`hello`/`config`/`page_submit`/`ack`), `collect` gate, 8 KiB limit, enabled flag |
| `src/popup.html`, `src/popup.js` | Turkish status popup, one-click disable/enable, last submission summary |
| `scripts/build.mjs` | Builds `dist/chrome` and `dist/firefox` (no zip) |
| `scripts/dev-key.mjs` | Generates/validates `keys/chrome-key.json` (public key only) |
| `keys/chrome-key.json` | Fixed Chromium public key, extension id and allowed origin (no private key) |
| `test/*.test.mjs` | `node --test` suites (jsdom for DOM tests, `vm` for background) |

## Fixed extension identity

- Host name: `com.duyarga.bridge`
- Chrome/Edge extension id: `ocjmidhlcjendanhhifhfbfebmoldoin`
- Chrome/Edge allowed origin (native host manifest): `chrome-extension://ocjmidhlcjendanhhifhfbfebmoldoin/`
- Firefox extension id: `duyarga@duyarga.app`

The Chromium id is derived from the manifest `key` (base64 DER SubjectPublicKeyInfo, RSA-2048): take the first 16 bytes of `SHA-256(DER)` and map each hex nibble `0..f` to `a..p` (§13.4). `manifest.chrome.json`, `keys/chrome-key.json` and the id are checked by `scripts/build.mjs` and the tests.

The **private key is not in this repository**. `dev-key.mjs` generated it once and wrote it to a path outside the repo (reported in the build report); keep that file safe if a Chrome Web Store upload is planned later.

```powershell
# Idempotent: keeps the existing key and prints the id
node scripts/dev-key.mjs

# Only to rotate (writes the public record; private key must stay outside the repo)
node scripts/dev-key.mjs --force --private-out "$env:USERPROFILE\.duyarga\extension-chrome-key.pem"
```

`--private-out` inside the repository is rejected (exit 2).

## What is collected (and what is never read)

On a `submit` event (capture phase, `document_start` content script), after the background script confirms `collect === true`:

- `site_host`: form `action` host when it resolves to a valid host, otherwise the page host (`location.hostname`); lowercase, `[a-z0-9.-]`, max 253, no `..`.
- `field_types`: one entry per form control, mapped to the closed list (§5.8):

  | Control | Field type |
  | --- | --- |
  | `input[type=password]` | `password` |
  | `input[type=email]` or `autocomplete` token `email` | `email` |
  | `input[type=tel]` | `tel` |
  | `input[type=number]` | `number` |
  | `input[type=search]` | `search` |
  | `input[type=file]` | `files` |
  | every other `input`, `textarea`, `select` | `text` |
  | `input` of type `submit`, `button`, `reset`, `image` | skipped (not data fields) |

- `files`: for each file input, the `name` and MIME type (`file.type`, defaulting to `application/octet-stream`) of at most 20 files; `name` truncated to 255 and `mime` to 100 characters.
- `kind`: always `form_submit` in v1 (see limits).
- `observed_at`: `new Date().toISOString()` at event time (UTC).

**Never read or sent:** `input.value`, `textarea.value`, `select.value`/options, checkbox/radio state, `document.cookie`, `localStorage`/`sessionStorage`, file contents (`text()`, `arrayBuffer()`, `stream()`, `slice()`), `size`/`lastModified`, page HTML or URLs beyond the host.

`test/content-privacy.test.mjs` proves this with getter traps on `.value`, `form.elements` and file content methods, and by scanning for secret strings in the captured messages. `collect=false` (D off, extension disabled in the app, user toggled the popup switch, or no connection) means the form is not even touched: the content script only asks the background gate and stops.

## Messages (native messaging, ≤ 8 KiB)

Browser ↔ host framing is standard native messaging (4-byte little-endian length + UTF-8 JSON); the browser handles framing, the extension only posts JSON objects. Wire shapes are frozen in `crates/contract/src/d_ipc.rs` (`NmHello`, `NmConfig`, `NmPageSubmit`, `NmAck`) and asserted against the Rust source in `test/protocol.test.mjs`.

| Direction | Message | Keys |
| --- | --- | --- |
| ext → host | `hello` | `v`, `type`, `browser` (`chrome`\|`edge`\|`firefox`), `ext_version`, `ext_id` |
| host → ext | `config` | `v`, `type`, `d_enabled`, `collect` |
| ext → host | `page_submit` | `v`, `type`, `observed_at`, `browser`, `site_host`, `kind`, `field_types`, `files[{name,mime}]` |
| host → ext | `ack` | `v`, `type`, `ok`, `error_code?` |

Notes:

- `hello` is sent on every connection (including automatic reconnects); `ext_id` is the fixed Chromium id (derived at runtime from `manifest.key` via WebCrypto) or `duyarga@duyarga.app` in Firefox. `browser` is derived from the user agent (`Edg/` → `edge`, `Firefox/` → `firefox`, else `chrome`).
- `page_submit` is the `NmPageSubmit` wire shape: it carries neither `id`, `period_id`, `ts_utc` nor `extension_version` (core stores those; `extension_version` comes from `hello.ext_version`, `observed_at` maps to `ts_utc`, per §13.2/§13.4). The background script validates the content payload and rebuilds the message from this whitelist; any unknown key or out-of-domain value is rejected with `INVALID_PARAMS` and never forwarded.
- Size limit: the serialized `page_submit` is measured in UTF-8 bytes; more than **8192 bytes** is not posted to the host and is answered locally with `{ ok: false, error_code: "MESSAGE_TOO_LARGE" }`. Exactly 8192 bytes is accepted.
- `collect` gating is fail-closed: collection requires the user's enabled flag (`storage.local.enabled`, default `true`) **and** a received `config` with `collect: true`. `config` pushes (D stopped, extension disabled in the app, browser entry disabled) apply immediately. When the port disconnects, the cached config is discarded.
- Local error codes (background → content/popup): `INVALID_PARAMS`, `MESSAGE_TOO_LARGE`, `NOT_COLLECTING`, `EXTENSION_DISABLED`, `HOST_UNAVAILABLE`, `HOST_TIMEOUT` (3 s ack timeout), `HOST_DISCONNECTED`, `HOST_REJECTED` (host `ack` without `error_code`), `INTERNAL`. Host `ack` error codes are relayed unchanged.

## Popup

- Shows connection state, D state, whether collection is active, and a small summary of the last submission: site host, kind, local time, field type labels and **file count**. File names and field values are never shown or stored in the summary (`last_submission` holds `observed_at`, `site_host`, `kind`, `field_types`, `file_count`, `ok`, `error_code?`).
- One click on the toggle disables/enables the extension (`duyarga.set_enabled` → `storage.local.enabled`); disabling disconnects the native port immediately so no further content is collected. Enabling reconnects and re-runs `hello`/`config`.
- Turkish copy, `role="status"` live region, keyboard-focusable toggle, 320 px wide layout.

## Build

```powershell
node scripts/build.mjs          # writes dist/chrome and dist/firefox
```

Output (byte sizes from the verified run; 10 files, 82,799 B total):

```
dist/chrome/   manifest.json (1097 B), content.js (8277 B), background.js (20380 B), popup.html (3570 B), popup.js (8184 B)
dist/firefox/  manifest.json (880 B),  content.js (8277 B), background.js (20380 B), popup.html (3570 B), popup.js (8184 B)
```

The build validates version equality (package/manifests), key/id/origin consistency, the manifest differences and the presence of sources, cleans stale files, and copies `manifest.json` + the four shared files into each target. It does **not** zip anything; zip/packaging and store uploads are release work. The key record is not copied into `dist`.

Loading unpacked (for manual smoke testing, requires the native host `com.duyarga.bridge` to be registered by the app):

- Chrome: `chrome://extensions` → Developer mode → "Load unpacked" → `dist/chrome`
- Edge: `edge://extensions` → Developer mode → "Load unpacked" → `dist/chrome`
- Firefox: `about:debugging#/runtime/this-firefox` → "Load Temporary Add-on…" → `dist/firefox/manifest.json`

The native host manifests must allow `chrome-extension://ocjmidhlcjendanhhifhfbfebmoldoin/` (Chromium) and `duyarga@duyarga.app` (Firefox).

## Tests

```powershell
npm --prefix packages/extension test     # or: cd packages/extension; node --test
node --test "packages/extension/test/*.test.mjs"   # from the repo root
```

On Node 22.24 a bare directory argument (`node --test packages/extension/test`) is treated as a module path and fails; use the forms above. `jsdom` is the only devDependency (`package-lock.json` pins it).

Suites (55 tests):

| File | Tests | Covers |
| --- | --- | --- |
| `test/content-privacy.test.mjs` | 8 | attribute-only reads, `.value`/file-content traps, `collect=false` leaves the form untouched, no gate response, `site_host` fallbacks, file caps/truncation, mapping helpers, static scan |
| `test/background-flow.test.mjs` | 15 | `hello` for chrome/edge/firefox, config gating and live pushes, exact `page_submit` shape, ack relay, invalid payload rejection, 8 KiB boundary (8192 ok / 8193 rejected), host unavailable/disconnect/timeout, gate wait, enabled flag, sender checks, auto-init listener |
| `test/manifest.test.mjs` | 7 | MV3 vs MV2 differences, minimal permissions, fixed key/id, public-only key record, popup markup/a11y hooks, no remote/dynamic code, package metadata |
| `test/extension-key.test.mjs` | 8 | a..p mapping, known vectors, committed key/id consistency, RSA-2048 SPKI check, `dev-key.mjs` idempotence/generation/repo guard |
| `test/popup.test.mjs` | 8 | Turkish state copy, last-summary whitelist (no file names/values), safe text rendering, toggle round-trip, background-unavailable fallback, helpers, a11y wiring |
| `test/build.test.mjs` | 3 | dist layout, byte copies, manifest output, determinism and stale cleanup, argument validation |
| `test/protocol.test.mjs` | 6 | cross-layer equality with `crates/contract` (`NmHello`/`NmPageSubmit`/`NmConfig`/`NmAck` fields, `DBrowser`/`DExtensionKind`/`DFieldType` enums, `DExtensionFile`), host/id constants, 8 KiB/protocol version |

All tests are deterministic (fixed clock via a `Date` subclass in jsdom; no randomness in assertions; `dev-key` generation tests only property-check the generated key). 0 skipped.

## Deliberate limits (v1)

- `kind` is always `form_submit`; **`xhr_submit` is not emitted**. Detecting fetch/XHR form submissions would need a main-world hook plus access to request bodies, which are page content; both contradict the privacy contract of §5.8. `xhr_submit` remains valid in the contract enum for later versions.
- Only events fired on the document are observed: `HTMLFormElement.submit()` (which fires no event) is not captured, and `content_scripts` does not set `all_frames`, so forms inside iframes are not reported.
- `input` types `submit`/`button`/`reset`/`image` are skipped rather than counted as `text`; `hidden` and other non-listed input types map to `text` per §5.8 ("other inputs → text").
- After a Chromium service-worker restart the first gate query can wait up to 750 ms for `hello`/`config`; if the handshake does not complete in time the submission is skipped (fail-closed).
- No extension icons are declared in v1; the manifests ship without `icons`.
- The popup does not offer a file-by-file view, by design.

## Not verified here

- Real Chrome/Edge/Firefox loading, `connectNative` against a registered `com.duyarga.bridge` host, real submit capture on live sites, Firefox AMO signing and Chrome Web Store packaging/upload. These require a browser and the installed native host (S4b) and are listed as unverified in the build report.
