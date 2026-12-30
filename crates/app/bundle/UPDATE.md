# Duyarga — release packaging, update signing and publishing

Owner: `devops` (P1). This file lives next to the platform bundle assets under
`crates/app/bundle/` because every path in `crates/app/tauri.conf.json` is
resolved relative to `crates/app/`. It covers:

- the Windows NSIS package (`scripts/package-windows.ps1`, `bundle/windows/**`),
- the updater signing key (minisign, `plugins.updater` in `tauri.conf.json`) and
  the `latest.json` manifest that `appUpdate.check` reads,
- Authenticode signing prerequisites,
- publishing (`release.yml`), rollback and uninstall notes.

The in-app flow (#32) is owned by the core (`appUpdate.check` →
`appUpdate.prepareInstall` → `appUpdate.install`); the Tauri shell only supplies
the `UpdateTransport` implementation (`crates/app/src/updater_bridge.rs`).
Nothing is downloaded or installed without the user's confirmation token.

---

## 1. Versioning

Single source of truth: `Cargo.toml` `[workspace.package] version` (currently
`0.1.0`). `scripts/package-windows.ps1` refuses to build unless all of these
match it:

- `crates/app/tauri.conf.json` → `version`
- `packages/ui/package.json` → `version`
- `packages/runner/package.json` → `version`

All crates inherit `version.workspace = true`, so a release bump is one edit
in each file plus a `CHANGELOG.md` entry (Keep a Changelog) and the git tag
`v<version>`. Bump once, when the feature set for the release is complete; do
not bump in feature branches.

## 2. Build prerequisites (Windows)

| Tool | Needed for | Notes |
| --- | --- | --- |
| Visual Studio C++ build tools (`Microsoft.VisualStudio.Component.VC.Tools.x86.x64`) | Rust MSVC link + `vcvars64.bat` | Located with `vswhere -requires ...` by both `scripts/cargo-msvc.cmd` and `scripts/package-windows.ps1` |
| Rust toolchain `stable-x86_64-pc-windows-msvc` | Builds | The packaging script selects it via `RUSTUP_TOOLCHAIN` |
| Node.js 22 + npm | UI build, runner stage, Playwright vendor | At **runtime** Node 22+ must be on `PATH` for Angular unit/e2e test runs (`NODE_NOT_FOUND` otherwise); Node is not embedded in v1 |
| `npx -y @tauri-apps/cli@2.13.1` | Tauri release build | Downloaded by npx; the CLI fetches NSIS to `%LOCALAPPDATA%\tauri` on first use (network required) |
| WebView2 runtime | Installed app | `downloadBootstrapper` mode installs it if missing (Win10 22H2+/Win11 normally already have it) |
| (optional) Authenticode certificate | Signed installer | See §5 |

Build (unsigned local trial, no Playwright vendor, reuses existing UI dist).
`-DryRun` is required for any local build without the Authenticode certificate,
the updater signing key and a real updater public key; its output is never
publishable:

```powershell
.\scripts\package-windows.ps1 -DryRun -WithPlaywright:$false -SkipUiBuild
```

Full release build (CI does the same; runs `npm ci` + `npm run build` in
`packages/ui`, `cargo test --workspace`, stages `packages/runner` to
`crates/app/bundle/runner`, vendors Playwright, then `tauri build --bundles nsis`):

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content -Raw .\duyarga.key   # or the key content; never commit
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = '<password>'
.\scripts\package-windows.ps1
```

Outputs: `target/release/bundle/nsis/Duyarga_<version>_x64-setup.exe`
(+ `.sig` when a signing key is set) and `dist-release/` with the installer,
`.sig`, `duyarga-d-service.exe`, `duyarga-nm-host.exe`,
`runner-SHA256SUMS.txt` (SHA-256 of every staged runner/vendor file) and
`SHA256SUMS.txt` (installer, `.sig`, both helper executables, runner manifest).

Signing preflight (security S3-06): before the tests and the build, the script
checks that `WINDOWS_CERTIFICATE` + `WINDOWS_CERTIFICATE_PASSWORD`,
`TAURI_SIGNING_PRIVATE_KEY` and a real (non-placeholder) base64 minisign
`plugins.updater.pubkey` in `crates/app/tauri.conf.json` are present and
**stops** if any is missing. Only `-DryRun` relaxes this (locally building an
unsigned installer without `.sig`); the release workflow passes `-DryRun` only
for a manual dry run, which never publishes.

Package shape (Windows): NSIS only, `installMode: "currentUser"` (per-user
install under `%LOCALAPPDATA%\Duyarga`, **no UAC**), Turkish/English installer
languages, LZMA compression, start menu folder `Duyarga`. Resources bundled via
`bundle.resources`: `./bundle/runner/` → `runner/` and the two helper
executables `./bundle/bin/duyarga-d-service.exe` → `duyarga-d-service.exe`,
`./bundle/bin/duyarga-nm-host.exe` → `duyarga-nm-host.exe` (the core resolves
both next to its own executable). The helper executables are built by
`scripts/package-windows.ps1` (`cargo build --release -p duyarga-d-service
-p duyarga-nm-host`), staged into `crates/app/bundle/bin/` (gitignored except
`.keep`), shipped inside the installer and also copied to `dist-release/` with
their hashes in `SHA256SUMS.txt`. The installed layout is:

```
%LOCALAPPDATA%\Duyarga\
  duyarga.exe
  duyarga-d-service.exe             (D service binary, copied to %ProgramFiles%\Duyarga on D activation)
  duyarga-nm-host.exe               (browser extension native messaging host)
  runner\runner.js, package.json, src\...
  runner\vendor\playwright\...      (only with -WithPlaywright)
  runner\vendor\ms-playwright\...   (only with -WithPlaywright)
  runner\SHA256SUMS.txt             (SHA-256 of every staged runner file)
  uninstall.exe
```

Runner vendor staging (security S3-11): `-WithPlaywright` installs
`@playwright/test` from the committed lock file
`crates/app/bundle/runner-vendor.lock.json` (`npm ci` with npm's integrity
check against the sha512 hashes in the lock) instead of an unlocked
`npm install @playwright/test@<version>`. The script refuses to build when
`-PlaywrightVersion` differs from the version locked in that file. The Chromium
headless shell is downloaded by Playwright's own installer (`cli.js install
--only-shell chromium`); the npm package pins the browser revision/build in
`playwright-core`'s `browsers.json`, but Playwright does not publish a per-file
checksum we could verify here, so the staged tree is recorded file-by-file in
`runner\SHA256SUMS.txt` (bundled into the installer and copied to `dist-release`
as `runner-SHA256SUMS.txt`, included in `SHA256SUMS.txt`).

Uninstall hooks: `bundle/windows/installer-hooks.nsh`:

- stops `duyarga.exe` with `"$SYSDIR\taskkill.exe" /IM duyarga.exe /F` (best
  effort),
- removes the D data-egress Windows service registration (#24) with the Windows
  system `sc.exe` only, by absolute path and fixed arguments:
  `"$SYSDIR\sc.exe" query duyarga-d-service` (skip when not registered),
  `"$SYSDIR\sc.exe" stop duyarga-d-service`,
  `"$SYSDIR\sc.exe" delete duyarga-d-service`, and — only in an interactive
  uninstall when the non-elevated `delete` failed — `ExecShellWait "runas"
  "$SYSDIR\sc.exe" "delete duyarga-d-service"`. **Nothing from the
  user-writable `$INSTDIR` is executed or elevated during removal** (security
  S3-01; the NSIS hook never runs `$INSTDIR\duyarga-d-service.exe` or any
  other binary from the per-user install directory; the service binary's
  location is owned by the D service installer, see S3-01 in `d_client`).
  `sc delete` of a LocalSystem service needs an elevated token, so an
  interactive uninstall shows a UAC prompt when the service is registered;
  silent uninstalls and updater runs never prompt and leave the registration
  in place when it could not be deleted, never blocking the uninstall. The
  service never deletes user data,
- the installer **does not register or start the D service**. The service is
  installed only when the user activates module D in the app: the elevated D
  installer copies `%LOCALAPPDATA%\Duyarga\duyarga-d-service.exe` to
  `%ProgramFiles%\Duyarga\duyarga-d-service.exe` (admin-only ACL verified) and
  runs `sc create`. Deactivating D (and the D `uninstall` verb) removes the
  protected copy; if the app is uninstalled while D is still registered, the
  NSIS hook only removes the `sc` registration and the
  `%ProgramFiles%\Duyarga\duyarga-d-service.exe` file may remain and can be
  deleted manually by an administrator,
- local-data choice is Tauri's built-in uninstaller confirmation page: a
  localized "Delete the application data" checkbox (Turkish "Uygulama
  verilerini sil"), **unchecked by default (keep)**, which deletes
  `%APPDATA%\app.duyarga.desktop` and `%LOCALAPPDATA%\app.duyarga.desktop`
  only when ticked. Silent uninstalls and updater runs (`/UPDATE`) never delete
  data; `/DELETEAPPDATA` is only honoured if explicitly passed (the updater
  does not pass it). No custom second prompt is added,
- never touches user project folders,
- does **not** clear Windows Credential Manager entries (AI keys, GitHub
  tokens): remove them manually in "Windows Credentials" if needed.
- `installer-hooks.nsh` is ASCII-only (NSIS ANSI include encoding, avoids
  mojibake); upgrade to Turkish diacritics only with a verified UTF-8/BOM build.

## 3. Updater signing key (minisign)

`tauri-plugin-updater` verifies every downloaded package against the minisign
public key embedded in `crates/app/tauri.conf.json` →
`plugins.updater.pubkey`. The repository currently contains the placeholder
string **`APP_UPDATE_PUBKEY`**; a build with the placeholder can check for
updates (read-only GET of `latest.json`) but every download fails signature
verification (`APP_UPDATE_SIGNATURE`). Replace it before the first signed
release:

```powershell
# 1) Generate a key pair (developer machine or an offline release workstation).
npx -y @tauri-apps/cli@2.13.1 signer generate -w .\duyarga-updater.key
#    -> writes the private key file and prints the public key (base64 line,
#       starts with "dW50cnVzdGVkIGNvbW1lbnQ6..."). A password is prompted.

# 2) Put the PUBLIC key into crates/app/tauri.conf.json:
#      "plugins": { "updater": { "pubkey": "<public key string>" } }

# 3) Store the PRIVATE key as the repository secret TAURI_SIGNING_PRIVATE_KEY
#    (the file content, or its path on the runner) and its password as
#    TAURI_SIGNING_PRIVATE_KEY_PASSWORD. Never commit either.
```

Key rules:

- The public key is compiled into the binary. Rotating it means older builds
  reject packages signed with the new key; a key change needs a transition
  release signed with the old key that embeds the new key.
- Keep at least one offline backup of the private key and its password; losing
  it means shipped clients can no longer accept updates.
- `tauri build` with `TAURI_SIGNING_PRIVATE_KEY` set produces
  `Duyarga_<version>_x64-setup.exe.sig` (`bundle.createUpdaterArtifacts: true`).
  Without the key the packaging script disables updater artifacts via
  `--config` for local builds (no `.sig`, cannot be published as an update).
- The signature binds the package to the announced version:
  `plugins.updater.requireSignedVersion` is `true` in `tauri.conf.json`. The
  plugin reads the `version:` field from the signature's trusted comment (which
  is covered by the minisign signature) and rejects the download with
  `SignedVersionMismatch` (`APP_UPDATE_SIGNATURE`) when it differs from the
  `version` announced in `latest.json`; signatures without a signed version are
  rejected with `MissingSignedVersion`. Every publishable build must therefore
  be signed with Tauri CLI >= 2.13.1 (it records the version in the trusted
  comment) and the `signature` in `latest.json` must be the content of the
  `.sig` file generated for that exact version. Verify the signed version on the
  first release: the `.sig` content is base64; after decoding, its trusted
  comment contains `version:<x.y.z>`.

Updater endpoint (in `tauri.conf.json`):

```
https://github.com/talhayksk/duyarga/releases/latest/download/latest.json
```

Only the `stable` channel exists in v1. A beta channel would need a second
endpoint (`latest-beta.json`) and a core decision on channel selection.

## 4. `latest.json` manifest

Served from the GitHub Release marked "latest" (so `releases/latest/download/`
resolves to it). Schema (see also `latest.example.json`):

```json
{
  "version": "0.1.0",
  "notes": "Duyarga 0.1.0 - see CHANGELOG.md",
  "pub_date": "2026-12-29T12:00:00Z",
  "platforms": {
    "windows-x86_64": {
      "signature": "<contents of Duyarga_0.1.0_x64-setup.exe.sig>",
      "url": "https://github.com/talhayksk/duyarga/releases/download/v0.1.0/Duyarga_0.1.0_x64-setup.exe"
    },
    "darwin-aarch64": { "signature": "<...>", "url": "https://.../Duyarga_0.1.0_aarch64.app.tar.gz" },
    "darwin-x86_64": { "signature": "<...>", "url": "https://.../Duyarga_0.1.0_x64.app.tar.gz" },
    "linux-x86_64-deb": { "signature": "<...>", "url": "https://.../Duyarga_0.1.0_amd64.deb" },
    "linux-x86_64-rpm": { "signature": "<...>", "url": "https://.../Duyarga_0.1.0_x86_64.rpm" }
  }
}
```

Rules:

- `version`: semver, must be **strictly greater** than the installed version.
  The bridge's plugin version comparator is a strict semver gate
  (`is_newer_release` in `updater_bridge.rs`, unit-tested for upgrade /
  downgrade / equal / invalid): a downgrade, an equal version or an
  unparseable version is rejected as an update, and the bridge then reports the
  running version as latest so the core records `up_to_date`. The core state
  machine repeats the same comparison (`version_not_newer` in
  `appUpdate.prepareInstall`; invalid semver is an error). Build metadata is
  ignored for precedence; pre-releases sort before their release.
- `notes`: release notes text (also passed to the UI via `AppUpdateCheckResult`
  / event metadata; keep it short, plain text).
- `pub_date`: RFC 3339 UTC timestamp.
- `platforms`: keys are Tauri updater targets (plugin 2.14.1). **Only include
  platforms that actually have an asset and a `.sig`.** v1 automation publishes
  `windows-x86_64` only; macOS/Linux keys are added when those packages exist
  (P2: macOS update asset is the `.app.tar.gz` bundle, not the `.dmg`; Linux
  uses the separate keys `linux-x86_64-deb` and `linux-x86_64-rpm`; the plugin
  resolves `{os}-{arch}-{bundle}` then `{os}-{arch}`).
- `signature`: the `.sig` file content (minisign signature string, not a path).
- `url`: direct HTTPS URL to the installer asset in the same release. The
  signature is what authenticates the download; the URL is not trusted by
  itself.
- Do not publish `latest.json` for a release whose installer is unsigned or
  whose `.sig` is missing: the core will surface `APP_UPDATE_SIGNATURE` for
  every client.

Trust boundary of `latest.json` (accepted limit, security S3-05): the manifest
itself is **not signed**. `appUpdate.check` trusts it for the *announcement*
(version, notes, `pub_date`), transported over HTTPS from the GitHub Release
marked "latest" (TLS, OS trust store via the `native-tls` updater build). What
is actually trusted to install a package is the minisign signature: the
downloaded installer must verify against the embedded `plugins.updater.pubkey`
and — with `requireSignedVersion: true` — the signed version inside the
signature's trusted comment must equal the announced `version`. Consequences:

- a tampered `latest.json` cannot make a client install an arbitrary or
  unsigned package (signature fails -> `APP_UPDATE_SIGNATURE`),
- it cannot force a downgrade to an older, validly signed package by pairing an
  inflated version number with that older package (signed version mismatch ->
  `APP_UPDATE_SIGNATURE`),
- it cannot offer a version that is not strictly newer (semver gate -> ignored,
  reported `up_to_date`),
- it *can* suppress an update (serve an equal/older version, or none), which
  only delays updates; the install itself always needs the user's confirmation
  token in `appUpdate.prepareInstall`.
  Accepted boundary: availability/anti-rollback denial by whoever controls the
  release channel or the TLS path to it; no client-side manifest signature.

## 5. Authenticode signing (Windows installer and exe)

`#29` requires a signed installer that passes signature verification. This is
a user prerequisite (certificate purchase / custody); nothing in this repo
contains a certificate.

Environment/secrets used by `release.yml` and `package-windows.ps1` (names
only):

| Secret / variable | Meaning |
| --- | --- |
| `WINDOWS_CERTIFICATE` | Base64 of the OV/EV code-signing PFX (EV recommended for SmartScreen) |
| `WINDOWS_CERTIFICATE_PASSWORD` | PFX password |
| `TAURI_SIGNING_PRIVATE_KEY` | Updater minisign private key (content or path) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Updater key password |

When `WINDOWS_CERTIFICATE` + `WINDOWS_CERTIFICATE_PASSWORD` are set,
`package-windows.ps1` imports the PFX into `Cert:\CurrentUser\My` (temporary),
passes `bundle.windows.certificateThumbprint` / `digestAlgorithm: sha256` /
`timestampUrl: http://timestamp.digicert.com` to Tauri through `--config`,
verifies the installer with `Get-AuthenticodeSignature` and removes the
certificate from the store afterwards.

Manual verification on any machine:

```powershell
Get-AuthenticodeSignature .\Duyarga_0.1.0_x64-setup.exe | Format-List Status, SignerCertificate
signtool verify /pa /v .\Duyarga_0.1.0_x64-setup.exe
```

⚠ Not verified in this repository yet: no certificate was available, so the
signing path above (certificate store import + Tauri thumbprint signing +
verification) is written but has not been executed. The unsigned build was
verified only as a local test build.

## 6. Publishing a release (`release.yml`)

`.github/workflows/release.yml` is the active workflow:

- Trigger: push tag `v*` (or manual `workflow_dispatch`; manual runs default to
  `dry_run: true`, which builds and uploads workflow artifacts without touching
  GitHub Releases).
- Permissions: the workflow default is `permissions: contents: read`; the
  `windows` job inherits read-only, only the `release` job has
  `contents: write`.
- `windows` job (`windows-latest`, `environment: release`):
  `cargo audit` → `scripts/package-windows.ps1` (UI build, `cargo test
  --workspace`, runner + locked Playwright vendor staging, NSIS build,
  SHA256SUMS + runner manifest) → uploads `dist-release/` as an artifact.
  A tag push runs the script **without** `-DryRun`, so it fails when the
  Authenticode certificate, updater signing key or real updater public key is
  missing. A manual `workflow_dispatch` with `dry_run: true` passes `-DryRun`.
- `release` job (`ubuntu-latest`, `needs: windows`, `environment: release`,
  `contents: write`): runs only for a tag push or `dry_run: false`. It refuses
  to publish while `plugins.updater.pubkey` is empty/placeholder/not a
  minisign key, downloads the artifact, validates the tag against
  `^v<major>.<minor>.<patch>[-prerelease]$` (tag/version reach bash only
  through `env:`, never interpolated into the script), reads the version from
  the tag (or workspace `Cargo.toml` for a manual run), verifies
  `dist-release/SHA256SUMS.txt` with `sha256sum -c`, generates `latest.json`
  from the `.sig` present (fails if the installer has no `.sig`), appends the
  `latest.json` hash to `SHA256SUMS.txt`, creates/updates the GitHub Release
  for the tag with the installer, `.sig`, `runner-SHA256SUMS.txt`,
  `SHA256SUMS.txt`, `latest.json` and the `CHANGELOG.md` section, then
  re-uploads `latest.json` with `--clobber`.
- The `release` environment should be configured with required reviewers so a
  tag push cannot publish without human approval (repository setting, outside
  this file; the `windows` job also uses the `release` environment for its
  secrets, so reviewers apply to both jobs when configured).
- Supply chain (S3-06): every `uses:` action is pinned to a full 40-hex commit
  SHA with the tag/branch in a trailing comment (see the workflow header for
  the resolved tag → SHA table and how to re-resolve them with `git ls-remote`
  / `gh api`). Bumps are manual: re-resolve the SHA, never paste an unverified
  one.
- macOS/Linux jobs are intentionally not active yet (P2 packaging is
  file-only; builds/notarization are unverified). `packages/extension`
  publishing (AMO unlisted) is also out of scope for v1.0; it is noted in the
  workflow as a comment.

Manual equivalent (without GitHub Actions):

```powershell
.\scripts\package-windows.ps1 -OutDir dist-release
gh release create v0.1.0 dist-release\* --title "Duyarga 0.1.0" --notes-file CHANGELOG-section.md
# then build latest.json (see §4) and upload it to the same release, marking the
# release as "latest" (not a draft / not a prerelease).
```

## 7. Release checklist

1. Version synced across `Cargo.toml`, `tauri.conf.json`, UI and runner
   `package.json`; `CHANGELOG.md` updated.
2. `plugins.updater.pubkey` is the real public key (not `APP_UPDATE_PUBKEY`);
   `package-windows.ps1` (non-dry-run) and the `release` job both refuse to
   continue while it is a placeholder. `requireSignedVersion` is `true`.
3. Secrets present in the `release` environment (table in §5); a non-dry-run
   build stops without Authenticode + updater signing key.
4. `release.yml` is green; `SHA256SUMS.txt` verifies the installer, `.sig` and
   `runner-SHA256SUMS.txt`, and includes the `latest.json` hash added by the
   release job.
5. `Get-AuthenticodeSignature` reports `Valid` on the installer.
   (On the first release also check the `.sig` trusted comment carries
   `version:<x.y.z>` matching `latest.json`.)
6. `latest.json` contains only platforms with a valid `.sig` and matches the
   uploaded asset names/URLs.
7. Clean Windows VM (no dev tools): install per-user without UAC → first run
   onboarding → version/channel visible (`0.x.y`, `stable`) → uninstall leaves
   no `duyarga*.exe` processes, asks about local data, keeps project folders.
8. Update path: install N-1, publish N with `latest.json`, `appUpdate.check`
   reports `available`, `prepareInstall` → UI confirm → `install` → app
   restarts into N, `current_version` updated; tampered package is rejected
   with `APP_UPDATE_SIGNATURE`.

## 8. Rollback

- **Stop offering an update:** delete `latest.json` from the latest release (or
  mark that release as a prerelease and publish a corrected release with a
  clean `latest.json`). Clients that already updated keep running the installed
  version; clients that have not updated will see `APP_UPDATE_NETWORK`/
  `APP_UPDATE_NOT_AVAILABLE` from `check`.
- **Installed version is bad:** clients only accept a *newer* semver, so you
  cannot roll back by re-publishing the old version in `latest.json`. Publish a
  fixed build with a higher version (e.g. `0.2.1`). For a manual rollback,
  users reinstall the previous installer from the GitHub Releases page; SQLite
  migrations are forward-only, so a downgrade across a schema bump requires
  restoring a data backup or deleting `%APPDATA%\app.duyarga.desktop`
  (data loss warning).
- **Compromised signing key:** remove `latest.json` immediately, generate a new
  key pair, ship a transition release signed with the old key that embeds the
  new public key (or instruct manual reinstall if the old key is unusable).
- **Corrupt/partial release assets:** GitHub release assets can be replaced
  with `gh release upload <tag> <file> --clobber`; update `SHA256SUMS.txt` and
  `latest.json` in the same operation.

## 9. Known gaps (as of P1, 2026-12-29)

- Signed builds (Authenticode + minisign `.sig`) and the real `latest.json`
  publication were not executed here: they need the user's certificate/key and
  the `release` environment secrets.
- macOS/Linux packaging is file-only (P2: `bundle/macos/scripts/package-macos.sh`,
  `bundle/linux/scripts/package-linux.sh`; the Linux eBPF object is not built)
  and unverified; `release.yml` has no active macOS/Linux jobs.
- The NSIS hook no longer runs `$INSTDIR\duyarga-d-service.exe uninstall`
  (S3-01): removal uses only `$SYSDIR\sc.exe` (`query`/`stop`/`delete`) and
  `$SYSDIR\taskkill.exe`. If the service registration lives elsewhere than the
  default name `duyarga-d-service`, the hook must be updated together with the
  D service installer (`d_client`/`d_service`, S3-01 follow-up). When the user
  declines the UAC prompt, the service registration is left in place (the
  uninstall still completes).
- `latest.json` is not signed (TLS + artifact signature + signed-version binding
  only; see §4 trust boundary).
- Playwright's Chromium headless shell download has no per-file checksum we can
  verify against; only the npm package tree is integrity-checked via the lock
  file, and the staged runner tree is recorded in `runner\SHA256SUMS.txt`.
- `release.yml` has not been executed on GitHub Actions yet (actions are now
  SHA-pinned, see §6; the workflow has only been validated offline).
- The release/job hardening (permissions, tag validation, pubkey refusal,
  checksum verification) is validated offline by YAML/PowerShell parsing only;
  it has not run on GitHub Actions.
- Real clean-machine install → run → uninstall and the update end-to-end flow
  are QA/manual steps (they modify the machine).
- Playwright vendor works offline only after the BE runner change passes
  `PLAYWRIGHT_BROWSERS_PATH` when `vendor/ms-playwright` exists (the runner
  currently inherits the environment and otherwise uses Playwright's default
  browser directory).
- The installed `duyarga.exe` is expected at the NSIS install root with
  `runner\` next to it (`resolve_runner_path` looks at `<exe_dir>/runner/runner.js`;
  it does not consult the Tauri resource directory variable, which differs on
  macOS/Linux — tracked as a BE follow-up for those platforms).
- The NSIS hook file is ASCII-only (see §2).
