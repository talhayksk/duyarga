#!/bin/bash
# Duyarga Linux package builder (#31): .deb + .rpm.
#
# WARNING: this script has NOT been executed on the Windows authoring machine.
# It requires a Linux build host (Ubuntu 22.04/24.04 or Debian 12+/RHEL-
# compatible with Tauri 2 prerequisites) and produces packages that must be
# installed/tested on a clean Linux machine (see README.md).
#
# What it does:
#   1. version consistency check (Cargo workspace, tauri.conf.json, UI, runner)
#   2. UI build (packages/ui)
#   3. runner stage into crates/app/bundle/runner (same layout as Windows)
#   4. builds duyarga-d-service + duyarga-nm-host (release) so the Tauri
#      bundle.linux.*.files mapping can pick them up from target/release/
#   5. tauri build --bundles deb,rpm (Tauri config: tauri.linux.conf.json is
#      merged automatically on Linux)
#   6. copies the packages to dist-release/, optionally signs them (GPG) and
#      writes SHA256SUMS.txt
#
# Usage:
#   bash crates/app/bundle/linux/scripts/package-linux.sh [options]
#
# Options:
#   --bundles <list>      deb,rpm (default) or deb or rpm
#   --without-playwright  Do not vendor @playwright/test + Chromium headless shell
#   --out-dir <dir>       Output directory (default: <repo>/dist-release)
#   -h, --help
#
# Signing (optional):
#   TAURI_SIGNING_RPM_KEY (+ TAURI_SIGNING_RPM_KEY_PASSPHRASE)
#       Tauri signs the .rpm natively during the build (rpm-rs PGP signing).
#   LINUX_GPG_KEY_ID
#       GPG key id/email. .deb is signed afterwards with `dpkg-sig --sign builder`
#       (or `debsigs --sign=origin`); an unsigned .rpm is signed afterwards with
#       `rpm --define "_gpg_name <id>" --addsign`.
#   TAURI_SIGNING_PRIVATE_KEY (+ TAURI_SIGNING_PRIVATE_KEY_PASSWORD)
#       Tauri updater minisign key: keeps createUpdaterArtifacts enabled so
#       .deb/.rpm.sig updater artifacts are produced. Without it, updater
#       artifacts are disabled (local unsigned test build).
#
# NOT bundled here (see README.md):
#   - duyarga-d-service.service systemd unit: rendered by the Rust D installer
#     (crates/d_client/src/install/linux.rs) when the user enables module D;
#     the package must not install it (D is default OFF).
#   - duyarga-ebpf.o: crates/d_capture_linux has no compiled eBPF object yet
#     (S2 expects the object at /usr/lib/duyarga/duyarga-ebpf.o). The script
#     only warns; it never invents the file. Set DUYARGA_EBPF_OBJ to a compiled
#     object to be told the exact mapping to add once S2 produces it.
#   - Native-messaging manifests: written per-user by Rust nm_install when D is
#     enabled, not by the package.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
LINUX_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
APP_DIR="$(cd "${LINUX_DIR}/../.." && pwd)"
REPO_ROOT="$(cd "${APP_DIR}/../.." && pwd)"

BUNDLES="deb,rpm"
WITH_PLAYWRIGHT=1
OUT_DIR="${REPO_ROOT}/dist-release"
TAURI_CLI_VERSION="2.13.1"
PLAYWRIGHT_VERSION="1.66.1"

log() { printf '[package-linux] %s\n' "$*"; }
die() { printf '[package-linux] ERROR: %s\n' "$*" >&2; exit 1; }
usage() { sed -n '2,55p' "$0"; }

while [ $# -gt 0 ]; do
  case "$1" in
    --bundles) BUNDLES="${2:-}"; shift 2 ;;
    --without-playwright) WITH_PLAYWRIGHT=0; shift ;;
    --out-dir) OUT_DIR="${2:-}"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) die "Unknown option: $1" ;;
  esac
done

case "$BUNDLES" in
  deb|rpm|deb,rpm|rpm,deb) ;;
  *) die "--bundles must be deb, rpm or deb,rpm (got: ${BUNDLES})" ;;
esac

[ "$(uname -s)" = "Linux" ] || die "package-linux.sh can only run on Linux."
for tool in node npm cargo npx sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || die "Required tool not found: ${tool}"
done

# --- Version consistency -----------------------------------------------------

CARGO_VERSION="$(node -e '
  const fs = require("fs");
  const text = fs.readFileSync(process.argv[1], "utf8");
  const m = text.match(/\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m);
  if (!m) process.exit(2);
  process.stdout.write(m[1]);
' "${REPO_ROOT}/Cargo.toml")"
TAURI_VERSION="$(node -e 'process.stdout.write(require(process.argv[1]).version)' "${APP_DIR}/tauri.conf.json")"
UI_VERSION="$(node -e 'process.stdout.write(require(process.argv[1]).version)' "${REPO_ROOT}/packages/ui/package.json")"
RUNNER_VERSION="$(node -e 'process.stdout.write(require(process.argv[1]).version)' "${REPO_ROOT}/packages/runner/package.json")"
for pair in "tauri.conf.json:${TAURI_VERSION}" "packages/ui:${UI_VERSION}" "packages/runner:${RUNNER_VERSION}"; do
  name="${pair%%:*}"
  value="${pair#*:}"
  [ "${value}" = "${CARGO_VERSION}" ] || die "Version mismatch: Cargo.toml=${CARGO_VERSION}, ${name}=${value}"
done
VERSION="${CARGO_VERSION}"
log "Version ${VERSION}"

mkdir -p "$OUT_DIR"
TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"

# --- 1) Frontend build -------------------------------------------------------
# No root package.json workspace: build the UI package directly.
if [ ! -d "${REPO_ROOT}/packages/ui/node_modules" ]; then
  log "UI dependencies missing; running npm ci in packages/ui..."
  (cd "${REPO_ROOT}/packages/ui" && npm ci)
fi
log "Building UI (packages/ui)..."
(cd "${REPO_ROOT}/packages/ui" && npm run build)

# --- 2) Runner stage (same layout as package-windows.ps1) -------------------

RUNNER_STAGE="${APP_DIR}/bundle/runner"
log "Staging runner into ${RUNNER_STAGE}..."
mkdir -p "$RUNNER_STAGE"
find "$RUNNER_STAGE" -mindepth 1 -maxdepth 1 ! -name '.keep' -exec rm -rf {} +
cp "${REPO_ROOT}/packages/runner/runner.js" "${RUNNER_STAGE}/runner.js"
cp "${REPO_ROOT}/packages/runner/package.json" "${RUNNER_STAGE}/package.json"
cp -R "${REPO_ROOT}/packages/runner/src" "${RUNNER_STAGE}/src"

if [ "$WITH_PLAYWRIGHT" -eq 1 ]; then
  log "Vendoring @playwright/test@${PLAYWRIGHT_VERSION} + Chromium headless shell..."
  mkdir -p "${RUNNER_STAGE}/vendor"
  npm install --prefix "${RUNNER_STAGE}/vendor/playwright" --no-save --omit=dev "@playwright/test@${PLAYWRIGHT_VERSION}"
  PLAYWRIGHT_BROWSERS_PATH="${RUNNER_STAGE}/vendor/ms-playwright" \
    node "${RUNNER_STAGE}/vendor/playwright/node_modules/@playwright/test/cli.js" install --only-shell chromium
else
  log "Skipping Playwright vendoring (--without-playwright)."
fi

# --- 3) Build D service + native messaging host -----------------------------

log "Building duyarga-d-service and duyarga-nm-host (release)..."
cargo build --release --manifest-path "${REPO_ROOT}/Cargo.toml" -p duyarga-d-service -p duyarga-nm-host
[ -x "${TARGET_DIR}/release/duyarga-d-service" ] || die "Missing ${TARGET_DIR}/release/duyarga-d-service"
[ -x "${TARGET_DIR}/release/duyarga-nm-host" ] || die "Missing ${TARGET_DIR}/release/duyarga-nm-host"

# eBPF object (S2): do not invent it. Warn and document the future mapping.
EBPF_OBJ="${DUYARGA_EBPF_OBJ:-}"
if [ -n "$EBPF_OBJ" ] && [ -f "$EBPF_OBJ" ]; then
  log "WARNING: eBPF object supplied (${EBPF_OBJ}) but the S2 object is not wired into tauri.linux.conf.json yet."
  log "         Add '/usr/lib/duyarga/duyarga-ebpf.o' to bundle.linux.{deb,rpm}.files after S2 lands."
else
  log "NOTE: duyarga-ebpf.o is not built yet (crates/d_capture_linux has no compiled object);"
  log "      the package will not contain /usr/lib/duyarga/duyarga-ebpf.o and module D on Linux"
  log "      cannot capture until S2 provides it and it is added to tauri.linux.conf.json."
fi

# --- 4) Tauri build (deb + rpm) ---------------------------------------------

if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  CONFIG_OVERRIDE='{"bundle":{"createUpdaterArtifacts":true}}'
else
  CONFIG_OVERRIDE='{"bundle":{"createUpdaterArtifacts":false}}'
fi
log "Building Tauri packages (${BUNDLES})..."
(cd "$APP_DIR" && npx -y "@tauri-apps/cli@${TAURI_CLI_VERSION}" build \
  --bundles "$BUNDLES" --config "$CONFIG_OVERRIDE")

BUNDLE_DIR="${TARGET_DIR}/release/bundle"
DEB_FILE="$(find "${BUNDLE_DIR}/deb" -maxdepth 1 -name '*.deb' 2>/dev/null | head -n 1 || true)"
RPM_FILE="$(find "${BUNDLE_DIR}/rpm" -maxdepth 1 -name '*.rpm' 2>/dev/null | head -n 1 || true)"

# --- 5) Collect + sign -------------------------------------------------------

SIGNED_FILES=()

if [ -n "$DEB_FILE" ] && [ -f "$DEB_FILE" ]; then
  OUT_DEB="${OUT_DIR}/$(basename "$DEB_FILE")"
  cp "$DEB_FILE" "$OUT_DEB"
  if [ -n "${LINUX_GPG_KEY_ID:-}" ]; then
    if command -v dpkg-sig >/dev/null 2>&1; then
      log "Signing $(basename "$OUT_DEB") with dpkg-sig (key ${LINUX_GPG_KEY_ID})..."
      dpkg-sig --sign builder -k "${LINUX_GPG_KEY_ID}" "$OUT_DEB"
    elif command -v debsigs >/dev/null 2>&1; then
      log "Signing $(basename "$OUT_DEB") with debsigs (key ${LINUX_GPG_KEY_ID})..."
      debsigs --sign=origin -k "${LINUX_GPG_KEY_ID}" "$OUT_DEB"
    else
      die "LINUX_GPG_KEY_ID is set but neither dpkg-sig nor debsigs is installed."
    fi
  else
    log "LINUX_GPG_KEY_ID not set: $(basename "$OUT_DEB") is unsigned."
  fi
  SIGNED_FILES+=("$OUT_DEB")
else
  case "$BUNDLES" in *deb*) die "Expected .deb not found under ${BUNDLE_DIR}/deb" ;; esac
fi

if [ -n "$RPM_FILE" ] && [ -f "$RPM_FILE" ]; then
  OUT_RPM="${OUT_DIR}/$(basename "$RPM_FILE")"
  cp "$RPM_FILE" "$OUT_RPM"
  if [ -z "${TAURI_SIGNING_RPM_KEY:-}" ] && [ -n "${LINUX_GPG_KEY_ID:-}" ]; then
    if command -v rpm >/dev/null 2>&1; then
      log "Signing $(basename "$OUT_RPM") with rpm --addsign (key ${LINUX_GPG_KEY_ID})..."
      rpm --define "_gpg_name ${LINUX_GPG_KEY_ID}" --addsign "$OUT_RPM"
    else
      die "LINUX_GPG_KEY_ID is set for rpm signing but the rpm tool is not installed."
    fi
  elif [ -n "${TAURI_SIGNING_RPM_KEY:-}" ]; then
    log "RPM was signed natively by Tauri (TAURI_SIGNING_RPM_KEY)."
  else
    log "No RPM signing configured (TAURI_SIGNING_RPM_KEY / LINUX_GPG_KEY_ID not set): $(basename "$OUT_RPM") is unsigned."
  fi
  SIGNED_FILES+=("$OUT_RPM")
else
  case "$BUNDLES" in *rpm*) die "Expected .rpm not found under ${BUNDLE_DIR}/rpm" ;; esac
fi

# Updater .sig files produced by Tauri (when updater artifacts are enabled).
while IFS= read -r sig; do
  [ -n "$sig" ] || continue
  cp "$sig" "${OUT_DIR}/$(basename "$sig")"
  SIGNED_FILES+=("${OUT_DIR}/$(basename "$sig")")
done < <(find "${BUNDLE_DIR}/deb" "${BUNDLE_DIR}/rpm" -maxdepth 1 -name '*.sig' 2>/dev/null || true)

# --- 6) Checksums ------------------------------------------------------------

if [ "${#SIGNED_FILES[@]}" -gt 0 ]; then
  (
    cd "$OUT_DIR"
    NAMES=()
    for f in "${SIGNED_FILES[@]}"; do
      NAMES+=("$(basename "$f")")
    done
    sha256sum "${NAMES[@]}" > SHA256SUMS.txt
  )
fi

log "Done. Artifacts in ${OUT_DIR}:"
ls -l "$OUT_DIR"
