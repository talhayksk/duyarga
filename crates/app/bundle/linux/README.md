# Duyarga Linux packaging (#31) — build, sign, install, remove

> **Status: ⚠ file-only, NOT verified on this machine.** Everything here was
> written on a Windows host. `bash -n`/`sh -n` were run on the shell scripts,
> the JSON files parse and the scripts were reviewed against the Tauri 2
> config schema and bundler source, but **no `.deb`/`.rpm` was built, installed
> or removed, no systemd unit/scoped test ran and no GPG signature was
> produced**. Expect to iterate on the first real Linux/CI run.

Related files:

| File | Purpose |
| --- | --- |
| `crates/app/tauri.linux.conf.json` | Tauri 2 Linux platform merge: `targets: ["deb","rpm"]`, `deb`/`rpm` `depends`, `recommends`, `files`, maintainer scripts. Shared fields (`identifier`, `bundle.resources` -> `runner/`, `plugins.updater`) remain in `crates/app/tauri.conf.json` (P1 owner). |
| `crates/app/bundle/linux/scripts/package-linux.sh` | UI build -> runner stage -> D/nm-host release build -> `tauri build --bundles deb,rpm` -> collect -> optional GPG sign -> `SHA256SUMS.txt`. |
| `crates/app/bundle/linux/deb/postinst` | `systemctl daemon-reload` only; **never** installs/starts D. |
| `crates/app/bundle/linux/deb/prerm` | On `remove` only (not upgrade): `duyarga-d-service uninstall --data-dir <abs>` best effort + unit fallback. **Never deletes data.** |
| `crates/app/bundle/linux/deb/postrm` | On `purge`: deletes per-user data **only** if `DUYARGA_PURGE_DATA=1`; otherwise prints where data is. |
| `crates/app/bundle/linux/rpm/preun.sh` | `%preun` (`$1 -eq 0`): D service uninstall best effort; keeps data. |
| `crates/app/bundle/linux/rpm/postun.sh` | `%postun` (`$1 -eq 0`): `systemctl daemon-reload`; keeps data. |
| `crates/app/bundle/linux/duyarga-d-service.service.template` | Reference copy of the unit rendered by `crates/d_client/src/install/linux.rs`. **Not installed by the package.** |

## 1. Package contents and layout

Tauri installs the app binary as `/usr/bin/duyarga` and shared resources under
`/usr/lib/Duyarga/` (bundler default). `tauri.linux.conf.json` adds:

| Package path | Source | Why |
| --- | --- | --- |
| `/usr/bin/duyarga-d-service` | `target/release/duyarga-d-service` | D daemon; resolved as sibling of the app binary / PATH (`install/linux.rs`, `platform_linux.rs`). Only registered by the user enabling D. |
| `/usr/bin/duyarga-nm-host` | `target/release/duyarga-nm-host` | Browser native-messaging host; `nm_install.rs` expects it beside the app executable. |
| `/usr/bin/runner` | `crates/app/bundle/runner/` (staged) | Core resolves `<exe_dir>/runner/runner.js` = `/usr/bin/runner/runner.js`. |

**Runner duplication (known cost):** `bundle.resources` (shared config) also
places `runner/` at `/usr/lib/Duyarga/runner/`, which the core does not search.
The `files` map above duplicates it at `/usr/bin/runner`. This doubles the
runner size (~130–170 MB with Chromium headless shell). Clean fix (BE, separate
change): make `resolve_runner_path` check Tauri's resource dir or an env set by
the package; then drop `/usr/bin/runner` and rely on `bundle.resources` alone.

**Not shipped / not installed by design:**

- **systemd unit:** `duyarga-d-service.service` is rendered by the Rust D
  installer into `/etc/systemd/system/duyarga-d-service.service` (`User=root`,
  embeds the executable and `--data-dir`) only when the user enables module D
  (elevated via `pkexec`/`sudo`). Shipping/enabling it in the package would
  violate "D default OFF". `duyarga-d-service.service.template` is reference
  only and is not in `files`.
- **`duyarga-ebpf.o`:** `crates/d_capture_linux` has no compiled eBPF object
  yet (`duyarga_ebpf.c` pending in S2). The expected install location is
  `/usr/lib/duyarga/duyarga-ebpf.o` (`INSTALLED_OBJECT_PATH` in
  `crates/d_capture_linux/src/logic.rs`), also found beside the service binary.
  The script only warns; it does not invent the file. Once S2 produces the
  object, add `"/usr/lib/duyarga/duyarga-ebpf.o": "<path>"` to both
  `bundle.linux.deb.files` and `bundle.linux.rpm.files` (and ship it mode
  0644). Until then Linux D capture cannot open its object.
- **Native-messaging manifests:** `~/.config/{google-chrome,microsoft-edge}/NativeMessagingHosts/com.duyarga.bridge.json`
  and `~/.mozilla/native-messaging-hosts/com.duyarga.bridge.json` are written
  per user by Rust `nm_install::ensure_host_manifest` when D is enabled — a
  package task does not and must not write them.
- **udev rules:** none needed. eBPF uses kernel BTF at `/sys/kernel/btf/vmlinux`
  and requires root or `CAP_BPF + CAP_PERFMON`; the bundled daemon runs as root
  via the Rust-rendered unit. No `/dev` device or udev rule is required.

File permissions: binaries are shipped `0755` by the bundlers; runner JS files
and `package.json` are non-executable data; user data stays under
`~/.local/share/app.duyarga.desktop` (mode controlled by the app; not created
by the package). Project folders are never touched.

## 2. Prerequisites (user / maintainer)

- Build host: Linux x86_64, Node 22+, Rust stable, Tauri 2 Linux deps
  (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `build-essential`,
  `pkg-config`; Tauri CLI is fetched with `npx @tauri-apps/cli@2.13.1`).
- `.deb`: `dpkg-deb` (inspect), `dpkg-sig` **or** `debsigs` + `gpg` (signing).
- `.rpm`: built by Tauri's pure-Rust bundler (no `rpmbuild` needed). For
  post-build signing with `rpm --addsign`, install `rpm`/`rpm-sign` and have the
  GPG key in the keyring; or use native Tauri RPM signing with
  `TAURI_SIGNING_RPM_KEY` (+ `TAURI_SIGNING_RPM_KEY_PASSPHRASE`).
- GPG key pair owned by the release owner (not in the repo): `LINUX_GPG_KEY_ID`
  (CI secret `LINUX_GPG_PRIVATE_KEY` + `LINUX_GPG_PASSPHRASE`).
- Distribution matrix (Q11 still open; suggested): Ubuntu 22.04/24.04,
  Debian 12+, RHEL/Rocky 9+; kernel >= 5.8 with BTF for module D.
- Node is not bundled: Angular test runs use `node` from `PATH` (v1 decision,
  same as Windows). `nodejs` is only a `Recommends`, not a hard dependency.

## 3. Build and sign

```bash
# once
npm ci --prefix packages/ui

# build (unsiged test build first)
bash crates/app/bundle/linux/scripts/package-linux.sh --without-playwright

# signed release build (the script imports nothing; use a clean keyring/agent)
export LINUX_GPG_KEY_ID="<key id or email>"
export TAURI_SIGNING_RPM_KEY="$(cat /path/to/rpm-signing-key.asc)"   # or sign rpm afterwards
export TAURI_SIGNING_PRIVATE_KEY=... TAURI_SIGNING_PRIVATE_KEY_PASSWORD=...  # updater .sig
bash crates/app/bundle/linux/scripts/package-linux.sh
```

The script calls `tauri build --bundles deb,rpm` from `crates/app`, so Tauri
merges `tauri.linux.conf.json` over `tauri.conf.json`. Source paths in `files`
are relative to `crates/app` (the config dir), e.g.
`../../target/release/duyarga-d-service`; `bundle/runner` is staged in-repo
before the build. Outputs land in `target/release/bundle/{deb,rpm}/` and are
copied to `dist-release/` with `SHA256SUMS.txt`.

### GPG signing (manual steps, not run)

```bash
# Import the signing key (CI: from secret, never committed)
printf '%s' "$LINUX_GPG_PRIVATE_KEY" | gpg --batch --import
gpg --list-secret-keys --keyid-format LONG

# .deb (choose one)
dpkg-sig --sign builder -k "$LINUX_GPG_KEY_ID" dist-release/Duyarga_<ver>_amd64.deb
dpkg-sig --verify dist-release/Duyarga_<ver>_amd64.deb          # -> GOODSIG
# or: debsigs --sign=origin -k "$LINUX_GPG_KEY_ID" dist-release/Duyarga_<ver>_amd64.deb
#     debsigs --verify dist-release/Duyarga_<ver>_amd64.deb

# .rpm (after build; requires rpm + %_gpg_name)
rpm --define "_gpg_name $LINUX_GPG_KEY_ID" --addsign dist-release/Duyarga-<ver>-1.x86_64.rpm
rpm --checksig dist-release/Duyarga-<ver>-1.x86_64.rpm           # -> digests signatures OK

# Public key distribution (users verify before installing)
gpg --armor --export "$LINUX_GPG_KEY_ID" > duyarga-signing-key.asc
# user: gpg --import duyarga-signing-key.asc && gpg --verify ...
```

Tauri's native RPM signing (`TAURI_SIGNING_RPM_KEY`) is an alternative to
`rpm --addsign`; both produce an RPM-embedded PGP signature. `.deb` has no
Tauri-native signing hook, so `dpkg-sig`/`debsigs` is always post-build.

### Updater / `latest.json` (Linux keys)

`tauri-plugin-updater 2.14.1` (in `Cargo.lock`) picks the manifest key from
`{os}-{arch}-{bundle_type}` first, then `{os}-{arch}`. For deb/rpm builds use
separate keys so each installer receives its own format:

```json
"platforms": {
  "linux-x86_64-deb": { "signature": "<...amd64.deb.sig>", "url": "https://.../Duyarga_<ver>_amd64.deb" },
  "linux-x86_64-rpm": { "signature": "<...x86_64.rpm.sig>", "url": "https://.../Duyarga-<ver>-1.x86_64.rpm" }
}
```

A single `linux-x86_64` key cannot point both deb and rpm users at the right
artifact (the updater validates the bundle type against the running install).
`latest.json` generation is P1's `release.yml`/`UPDATE.md` job; this is the
Linux-specific key note. No `plugins.updater` platform field exists beyond
`windows`, so none is added to `tauri.linux.conf.json`.

## 4. Install, use, upgrade

```bash
# Debian/Ubuntu (verify the signature first, then install; apt resolves deps)
sudo apt install ./dist-release/Duyarga_<ver>_amd64.deb
# or: sudo dpkg -i Duyarga_<ver>_amd64.deb && sudo apt-get -f install

# RHEL/Rocky/Fedora
sudo dnf install ./dist-release/Duyarga-<ver>-1.x86_64.rpm
```

- Standard user runs A/B/C; module D needs root (elevation prompt in the app
  via `pkexec`/`sudo`, kernel >= 5.8 + BTF).
- Module D stays OFF after install: no unit, no service, no native-messaging
  manifest until the user enables it. Enabling writes
  `/etc/systemd/system/duyarga-d-service.service` and starts it.
- First launch shows version and update channel (P3 UI).
- User data: `$XDG_DATA_HOME/app.duyarga.desktop` or
  `~/.local/share/app.duyarga.desktop`.
- Upgrade: install the newer package over the old one. `prerm` is called with
  `upgrade` (not `remove`) and does **not** tear down D; `duyarga-d-service` and
  `duyarga-nm-host` binaries are replaced in place. Active D capture may need a
  service restart after app upgrade; not verified.

## 5. Remove and the data decision

```bash
# Debian/Ubuntu
sudo apt remove duyarga          # keeps ~/.local/share/app.duyarga.desktop
sudo env DUYARGA_PURGE_DATA=1 apt purge duyarga   # opt-in data deletion on purge
# RHEL/Rocky/Fedora
sudo dnf remove Duyarga          # keeps ~/.local/share/app.duyarga.desktop
```

- `prerm`/`%preun` (remove/final erase only) best-effort calls
  `duyarga-d-service uninstall --data-dir <abs>` and falls back to
  `systemctl disable --now duyarga-d-service.service`, removing
  `/etc/systemd/system/duyarga-d-service.service` and reloading systemd. Errors
  are swallowed; package removal never fails because of D.
- **Data is kept by default.** `apt remove` / `dnf remove` / `rpm -e` never
  delete `~/.local/share/app.duyarga.desktop`. Deleting it is explicit:
  `rm -rf ~/.local/share/app.duyarga.desktop`, or on Debian/Ubuntu
  `sudo env DUYARGA_PURGE_DATA=1 apt purge duyarga` (the postrm only removes
  `~/.local/share/app.duyarga.desktop` under `/root` and `/home/*` when the
  opt-in variable is set, because wiping every home directory as root by
  default is unsafe). Project folders are never touched.
- Architecture §13.6 names a `--keep-data` flag on `duyarga-d-service uninstall`;
  the current S0 CLI accepts only `uninstall --data-dir <abs>` (unknown flags
  exit 2) and never deletes data. The keep/delete decision is implemented in
  the package scripts as above.
- **Rollback:** install the previous version's `.deb`/`.rpm`
  (`sudo apt install ./Duyarga_<prev>_amd64.deb` / `sudo dnf downgrade ./...`)
  or reinstall from the previous release asset; data remains compatible unless
  a newer schema migration ran (SQLite migrations are forward-only — restore a
  backup of the data dir taken before the upgrade). Keychain entries (AI keys,
  GitHub tokens under service `app.duyarga.desktop`) are not removed.

## 6. Notes for P1 `release.yml`

- Linux job (`ubuntu-22.04`): install Tauri 2 Linux build deps + Node 22 +
  Rust, `npm ci --prefix packages/ui`, then
  `bash crates/app/bundle/linux/scripts/package-linux.sh` (add
  `--without-playwright` only for a fast job; release default vendors it).
  Upload `dist-release/*.deb`, `*.rpm`, `*.sig` (updater), `SHA256SUMS.txt`.
- GPG: import `LINUX_GPG_PRIVATE_KEY` into a temporary `GNUPGHOME`, export
  `LINUX_GPG_KEY_ID`, pass `LINUX_GPG_PASSPHRASE` (use `gpg --batch --pinentry-mode loopback --passphrase-file`) and/or `TAURI_SIGNING_RPM_KEY`.
- `latest.json`: add `linux-x86_64-deb` and `linux-x86_64-rpm` entries from the
  `.sig` files (section 3 above).

## 7. ⚠ Not verified on the Windows authoring machine

- `tauri build --bundles deb,rpm` on Linux and Tauri merging
  `tauri.linux.conf.json` (including whether relative `files` sources resolve
  as expected and whether `files` map source/destination direction is as read
  from the bundler source).
- `.deb`/`.rpm` content (`dpkg-deb -c`, `rpm -qpl`), dependency resolution on
  Ubuntu/Debian/RHEL, `/usr/bin/runner` placement, `duyarga-d-service` /
  `duyarga-nm-host` execution bits.
- Maintainer scripts in real `apt`/`dpkg`/`dnf`/`rpm` runs (install, upgrade,
  remove, purge, `%preun` `$1` semantics, `DUYARGA_PURGE_DATA=1` propagation
  through sudo/apt).
- systemd unit rendering/start/stop via the Rust installer, D eBPF capture
  (no eBPF object yet, kernel/BTF/root untested), native-messaging manifests.
- GPG signing/verification (`dpkg-sig`/`debsigs`/`rpm --addsign`/Tauri RPM
  signing), updater deb/rpm install path and `linux-x86_64-deb`/`-rpm` keys.
- Clean Linux machine install -> run -> remove; standard non-admin user;
  file permissions (S-05 `0700/0600` for data) under the packaged app.
- The shell scripts were only syntax-checked (`bash -n`/`sh -n`) on Windows.
