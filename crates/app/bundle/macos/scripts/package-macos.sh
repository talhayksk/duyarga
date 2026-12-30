#!/bin/bash
# Duyarga macOS package builder (#30).
#
# Builds the frontend and the Tauri app unsigned, embeds the Network Extension
# system extension + the D/nm-host helpers + the runner sidecar, signs
# inside-out with Developer ID Application, notarizes and staples the .app,
# then produces a signed + notarized .dmg (and an optional .pkg) in
# dist-release/. An updater .app.tar.gz (+ minisign .sig when a Tauri signing
# key is provided) is also written for latest.json.
#
# WARNING: this script has NOT been executed on the Windows authoring machine.
# It requires macOS 14+, Xcode 15+, an Apple Developer Program account and
# the Apple-granted Network Extension (content filter) capability. See
# bundle/macos/README.md.
#
# Usage:
#   bash crates/app/bundle/macos/scripts/package-macos.sh [options]
#
# Options:
#   --target <triple>     universal-apple-darwin (default), aarch64-apple-darwin
#                         or x86_64-apple-darwin
#   --bundles <list>      dmg (default) and/or pkg, comma separated: dmg,pkg
#   --no-sign             Unsigned local build (skips codesign and notarization)
#   --no-notarize         Sign but skip notarization/stapling
#   --no-ne               Do not build/embed the Network Extension (D disabled)
#   --without-playwright  Do not vendor @playwright/test + Chromium headless shell
#   --out-dir <dir>       Output directory (default: <repo>/dist-release)
#   -h, --help
#
# Environment (signing, required unless --no-sign):
#   APPLE_SIGNING_IDENTITY     e.g. "Developer ID Application: Team Name (TEAMID)"
#   APPLE_INSTALLER_IDENTITY   e.g. "Developer ID Installer: Team Name (TEAMID)"
#                              (required for --bundles pkg)
#   NOTARY_PROFILE             notarytool keychain profile, OR
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_SPECIFIC_PASSWORD (or APPLE_PASSWORD)
#   TAURI_SIGNING_PRIVATE_KEY (+ TAURI_SIGNING_PRIVATE_KEY_PASSWORD) optional:
#                              signs the updater .app.tar.gz with Tauri signer
# Environment (Network Extension):
#   DUYARGA_NE_SYSTEMEXTENSION path to a prebuilt app.duyarga.desktop.ne.systemextension
#   DUYARGA_NE_XCODEPROJ       path to a checked-out Xcode project; the script
#                              runs xcodebuild -scheme "${DUYARGA_NE_SCHEME:-duyarga-ne}"
#                              and locates the built .systemextension

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
MACOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
APP_DIR="$(cd "${MACOS_DIR}/../.." && pwd)"
REPO_ROOT="$(cd "${APP_DIR}/../.." && pwd)"

TARGET="universal-apple-darwin"
BUNDLES="dmg"
SIGN=1
NOTARIZE=1
WITH_NE=1
WITH_PLAYWRIGHT=1
OUT_DIR="${REPO_ROOT}/dist-release"
TAURI_CLI_VERSION="2.13.1"
PLAYWRIGHT_VERSION="1.66.1"

log() { printf '[package-macos] %s\n' "$*"; }
die() { printf '[package-macos] ERROR: %s\n' "$*" >&2; exit 1; }

usage() { sed -n '2,45p' "$0"; }

while [ $# -gt 0 ]; do
  case "$1" in
    --target) TARGET="${2:-}"; shift 2 ;;
    --bundles) BUNDLES="${2:-}"; shift 2 ;;
    --no-sign) SIGN=0; NOTARIZE=0; shift ;;
    --no-notarize) NOTARIZE=0; shift ;;
    --no-ne) WITH_NE=0; shift ;;
    --without-playwright) WITH_PLAYWRIGHT=0; shift ;;
    --out-dir) OUT_DIR="${2:-}"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) die "Unknown option: $1" ;;
  esac
done

case "$BUNDLES" in
  ""|*[!a-z,]*) die "Invalid --bundles value: ${BUNDLES}" ;;
esac
case ",${BUNDLES}," in
  *,dmg,*|*,pkg,*) ;;
  *) die "--bundles must contain dmg and/or pkg (got: ${BUNDLES})" ;;
esac

[ "$(uname -s)" = "Darwin" ] || die "package-macos.sh can only run on macOS."
for tool in node npm cargo npx ditto codesign hdiutil shasum; do
  command -v "$tool" >/dev/null 2>&1 || die "Required tool not found: ${tool}"
done
command -v lipo >/dev/null 2>&1 || die "Required tool not found: lipo"
command -v xcrun >/dev/null 2>&1 || die "Required tool not found: xcrun (Xcode 15+ command line tools)"

# --- Version consistency (Cargo workspace, tauri.conf.json, UI, runner) -----

read_version() { node -e "$1" "$2"; }
CARGO_VERSION="$(node -e '
  const fs = require("fs");
  const text = fs.readFileSync(process.argv[1], "utf8");
  const m = text.match(/\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m);
  if (!m) process.exit(2);
  process.stdout.write(m[1]);
' "${REPO_ROOT}/Cargo.toml")"
TAURI_VERSION="$(read_version 'process.stdout.write(require(process.argv[1]).version)' "${APP_DIR}/tauri.conf.json")"
UI_VERSION="$(read_version 'process.stdout.write(require(process.argv[1]).version)' "${REPO_ROOT}/packages/ui/package.json")"
RUNNER_VERSION="$(read_version 'process.stdout.write(require(process.argv[1]).version)' "${REPO_ROOT}/packages/runner/package.json")"
for pair in "tauri.conf.json:${TAURI_VERSION}" "packages/ui:${UI_VERSION}" "packages/runner:${RUNNER_VERSION}"; do
  name="${pair%%:*}"
  value="${pair#*:}"
  [ "${value}" = "${CARGO_VERSION}" ] || die "Version mismatch: Cargo.toml=${CARGO_VERSION}, ${name}=${value}"
done
VERSION="${CARGO_VERSION}"
log "Version ${VERSION}"

# --- Signing / notarization preconditions -----------------------------------

if [ "$SIGN" -eq 1 ]; then
  [ -n "${APPLE_SIGNING_IDENTITY:-}" ] || die "APPLE_SIGNING_IDENTITY is required (or pass --no-sign)."
  case ",${BUNDLES}," in
    *,pkg,*) [ -n "${APPLE_INSTALLER_IDENTITY:-}" ] || die "APPLE_INSTALLER_IDENTITY is required for --bundles pkg." ;;
  esac
fi
if [ "$NOTARIZE" -eq 1 ]; then
  if [ -z "${NOTARY_PROFILE:-}" ]; then
    [ -n "${APPLE_ID:-}" ] || die "Set NOTARY_PROFILE or APPLE_ID for notarization (or pass --no-notarize)."
    [ -n "${APPLE_TEAM_ID:-}" ] || die "APPLE_TEAM_ID is required for notarization."
    [ -n "${APPLE_APP_SPECIFIC_PASSWORD:-${APPLE_PASSWORD:-}}" ] || die "APPLE_APP_SPECIFIC_PASSWORD (or APPLE_PASSWORD) is required for notarization."
  fi
fi

case "$TARGET" in
  universal-apple-darwin)
    ARCH_LABEL="universal"
    if command -v rustup >/dev/null 2>&1; then
      INSTALLED="$(rustup target list --installed)"
      printf '%s\n' "$INSTALLED" | grep -qx "aarch64-apple-darwin" || die "rustup target aarch64-apple-darwin is not installed."
      printf '%s\n' "$INSTALLED" | grep -qx "x86_64-apple-darwin" || die "rustup target x86_64-apple-darwin is not installed."
    fi
    ;;
  aarch64-apple-darwin) ARCH_LABEL="aarch64" ;;
  x86_64-apple-darwin) ARCH_LABEL="x64" ;;
  *) die "Unsupported --target ${TARGET} (use universal-apple-darwin, aarch64-apple-darwin or x86_64-apple-darwin)." ;;
esac

mkdir -p "$OUT_DIR"

# --- 1) Frontend build -------------------------------------------------------
# There is no root package.json workspace, so build the UI package directly.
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

# --- 3) Build helper binaries (D service + native messaging host) -----------

log "Building duyarga-d-service and duyarga-nm-host..."
if [ "$TARGET" = "universal-apple-darwin" ]; then
  for triple in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --manifest-path "${REPO_ROOT}/Cargo.toml" --target "$triple" -p duyarga-d-service -p duyarga-nm-host
  done
  HELPER_DIR="${REPO_ROOT}/target/universal-apple-darwin/release"
  mkdir -p "$HELPER_DIR"
  for bin in duyarga-d-service duyarga-nm-host; do
    lipo -create \
      "${REPO_ROOT}/target/aarch64-apple-darwin/release/${bin}" \
      "${REPO_ROOT}/target/x86_64-apple-darwin/release/${bin}" \
      -output "${HELPER_DIR}/${bin}"
  done
  APP_BUNDLE="${REPO_ROOT}/target/universal-apple-darwin/release/bundle/macos/Duyarga.app"
else
  cargo build --release --manifest-path "${REPO_ROOT}/Cargo.toml" --target "$TARGET" -p duyarga-d-service -p duyarga-nm-host
  HELPER_DIR="${REPO_ROOT}/target/${TARGET}/release"
  APP_BUNDLE="${REPO_ROOT}/target/${TARGET}/release/bundle/macos/Duyarga.app"
fi

# --- 4) Optional Network Extension build ------------------------------------

NE_BUNDLE=""
NE_ENTITLEMENTS="${REPO_ROOT}/platform/macos/duyarga-ne/duyarga-ne.entitlements"
if [ "$WITH_NE" -eq 1 ]; then
  if [ -n "${DUYARGA_NE_SYSTEMEXTENSION:-}" ]; then
    NE_BUNDLE="${DUYARGA_NE_SYSTEMEXTENSION}"
  elif [ -n "${DUYARGA_NE_XCODEPROJ:-}" ]; then
    NE_SCHEME="${DUYARGA_NE_SCHEME:-duyarga-ne}"
    NE_DERIVED="${OUT_DIR}/ne-derived-data"
    log "Building Network Extension ${NE_SCHEME} with xcodebuild..."
    xcodebuild -project "${DUYARGA_NE_XCODEPROJ}" -scheme "${NE_SCHEME}" \
      -configuration Release -destination 'generic/platform=macOS' \
      -derivedDataPath "${NE_DERIVED}" build
    NE_BUNDLE="$(find "${NE_DERIVED}/Build/Products" -maxdepth 3 -type d -name 'app.duyarga.desktop.ne.systemextension' | head -n 1)"
  else
    die "Network Extension build not configured: set DUYARGA_NE_SYSTEMEXTENSION or DUYARGA_NE_XCODEPROJ (or pass --no-ne)."
  fi
  [ -d "$NE_BUNDLE" ] || die "Network Extension bundle not found: ${NE_BUNDLE}"
  [ -f "$NE_ENTITLEMENTS" ] || die "NE entitlements missing: ${NE_ENTITLEMENTS}"
  log "Using Network Extension bundle: ${NE_BUNDLE}"
fi

# --- 5) Tauri build (unsigned .app) -----------------------------------------

log "Building Tauri app (${TARGET}, unsigned .app)..."
# createUpdaterArtifacts is disabled here: Tauri would tar/sign the .app BEFORE
# the NE and helper injection below. The updater archive is produced after
# signing/notarizing instead.
CONFIG_OVERRIDE='{"bundle":{"createUpdaterArtifacts":false}}'
(cd "$APP_DIR" && npx -y "@tauri-apps/cli@${TAURI_CLI_VERSION}" build \
  --target "$TARGET" --bundles app --no-sign --config "$CONFIG_OVERRIDE")

[ -d "$APP_BUNDLE" ] || die "Expected app bundle not found: ${APP_BUNDLE}"
log "App bundle: ${APP_BUNDLE}"

# --- 6) Inject runner, D helpers, Network Extension -------------------------

# Core resolves the runner at <exe_dir>/runner/runner.js (crates/testkit/src/sidecar.rs).
# Tauri's bundle.resources put it under Contents/Resources/runner; move it next
# to the executable and drop the duplicate copy.
rm -rf "${APP_BUNDLE}/Contents/MacOS/runner"
ditto "$RUNNER_STAGE" "${APP_BUNDLE}/Contents/MacOS/runner"
rm -rf "${APP_BUNDLE}/Contents/Resources/runner"

install -m 0755 "${HELPER_DIR}/duyarga-d-service" "${APP_BUNDLE}/Contents/MacOS/duyarga-d-service"
install -m 0755 "${HELPER_DIR}/duyarga-nm-host" "${APP_BUNDLE}/Contents/MacOS/duyarga-nm-host"

if [ "$WITH_NE" -eq 1 ]; then
  SE_DIR="${APP_BUNDLE}/Contents/Library/SystemExtensions"
  mkdir -p "$SE_DIR"
  rm -rf "${SE_DIR}/app.duyarga.desktop.ne.systemextension"
  ditto "$NE_BUNDLE" "${SE_DIR}/app.duyarga.desktop.ne.systemextension"
fi

# --- 7) Sign inside-out (NE -> helpers -> nested Mach-O -> app) -------------

if [ "$SIGN" -eq 1 ]; then
  IDENTITY="$APPLE_SIGNING_IDENTITY"
  log "Signing with identity: ${IDENTITY}"

  if [ "$WITH_NE" -eq 1 ]; then
    # The embedded extension must be signed BEFORE the host app (S3 README).
    codesign --force --options runtime --timestamp \
      --entitlements "$NE_ENTITLEMENTS" \
      --sign "$IDENTITY" \
      "${APP_BUNDLE}/Contents/Library/SystemExtensions/app.duyarga.desktop.ne.systemextension"
  fi

  # Helper binaries: hardened runtime, no app-specific entitlements.
  for helper in "${APP_BUNDLE}/Contents/MacOS/duyarga-d-service" "${APP_BUNDLE}/Contents/MacOS/duyarga-nm-host"; do
    codesign --force --options runtime --timestamp --sign "$IDENTITY" "$helper"
  done

  # Any Mach-O shipped in the runner (embedded Chromium headless shell,
  # Playwright native modules) must be signed with hardened runtime or
  # notarization will reject the bundle.
  log "Signing Mach-O files under Contents/MacOS/runner (if any)..."
  IDENTITY="$IDENTITY" find "${APP_BUNDLE}/Contents/MacOS/runner" -type f -exec sh -c '
    for candidate do
      if file -b "$candidate" | grep -q "Mach-O"; then
        codesign --force --options runtime --timestamp --sign "$IDENTITY" "$candidate"
      fi
    done
  ' sh {} +

  # Host app last, with the app entitlements (bundle/macos/entitlements.plist).
  xattr -cr "$APP_BUNDLE" || true
  codesign --force --options runtime --timestamp \
    --entitlements "${MACOS_DIR}/entitlements.plist" \
    --sign "$IDENTITY" "$APP_BUNDLE"

  log "Verifying code signature..."
  codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"
  codesign -d --entitlements :- "$APP_BUNDLE" >/dev/null
  if [ "$WITH_NE" -eq 1 ]; then
    codesign -d --entitlements :- \
      "${APP_BUNDLE}/Contents/Library/SystemExtensions/app.duyarga.desktop.ne.systemextension" >/dev/null
  fi
else
  log "Skipping code signing (--no-sign)."
fi

# --- 8) Notarize + staple the .app (via zip) --------------------------------

notarize_submit() {
  local payload="$1"
  if [ -n "${NOTARY_PROFILE:-}" ]; then
    xcrun notarytool submit "$payload" --keychain-profile "$NOTARY_PROFILE" --wait
  else
    local password="${APPLE_APP_SPECIFIC_PASSWORD:-${APPLE_PASSWORD:-}}"
    xcrun notarytool submit "$payload" \
      --apple-id "${APPLE_ID}" --password "$password" --team-id "${APPLE_TEAM_ID}" --wait
  fi
}

APP_ZIP="${OUT_DIR}/Duyarga_${VERSION}_${ARCH_LABEL}.app.zip"
if [ "$NOTARIZE" -eq 1 ]; then
  log "Notarizing Duyarga.app..."
  rm -f "$APP_ZIP"
  ditto -c -k --keepParent "$APP_BUNDLE" "$APP_ZIP"
  notarize_submit "$APP_ZIP"
  xcrun stapler staple "$APP_BUNDLE"
  xcrun stapler validate "$APP_BUNDLE"
  spctl --assess --type execute --verbose=4 "$APP_BUNDLE" || true
  rm -f "$APP_ZIP"
else
  log "Skipping notarization (--no-notarize/--no-sign)."
fi

# --- 9) Updater archive (.app.tar.gz + minisign .sig) -----------------------

UPDATER_TAR="${OUT_DIR}/Duyarga_${VERSION}_${ARCH_LABEL}.app.tar.gz"
log "Creating updater archive ${UPDATER_TAR}..."
rm -f "$UPDATER_TAR" "${UPDATER_TAR}.sig"
ditto -c -k --keepParent "$APP_BUNDLE" "$UPDATER_TAR"
if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  log "Signing updater archive with Tauri signer..."
  (cd "$APP_DIR" && npx -y "@tauri-apps/cli@${TAURI_CLI_VERSION}" signer sign "$UPDATER_TAR")
else
  log "TAURI_SIGNING_PRIVATE_KEY not set: updater .sig not produced (local test build)."
fi

# --- 10) DMG (and optional pkg) ---------------------------------------------

if [ "${BUNDLES#*dmg}" != "$BUNDLES" ]; then
  DMG="${OUT_DIR}/Duyarga_${VERSION}_${ARCH_LABEL}.dmg"
  STAGE="${OUT_DIR}/dmg-stage-${VERSION}"
  log "Creating DMG ${DMG}..."
  rm -rf "$STAGE" "$DMG"
  mkdir -p "$STAGE"
  ditto "$APP_BUNDLE" "${STAGE}/Duyarga.app"
  ln -s /Applications "${STAGE}/Applications"
  hdiutil create -volname "Duyarga" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
  rm -rf "$STAGE"
  if [ "$SIGN" -eq 1 ]; then
    codesign --force --sign "$APPLE_SIGNING_IDENTITY" --timestamp "$DMG"
    codesign --verify --verbose=2 "$DMG"
  fi
  if [ "$NOTARIZE" -eq 1 ]; then
    log "Notarizing DMG..."
    notarize_submit "$DMG"
    xcrun stapler staple "$DMG"
    xcrun stapler validate "$DMG"
  fi
fi

if [ "${BUNDLES#*pkg}" != "$BUNDLES" ]; then
  PKG="${OUT_DIR}/Duyarga_${VERSION}_${ARCH_LABEL}.pkg"
  TMP_PKG="${OUT_DIR}/Duyarga_${VERSION}_${ARCH_LABEL}-unsigned.pkg"
  log "Creating pkg ${PKG}..."
  rm -f "$TMP_PKG" "$PKG"
  # pkgbuild runs bundle/macos/pkg/preinstall + postinstall as root.
  pkgbuild --component "$APP_BUNDLE" --install-location /Applications \
    --scripts "${MACOS_DIR}/pkg" \
    --identifier "app.duyarga.desktop" --version "$VERSION" "$TMP_PKG"
  if [ "$SIGN" -eq 1 ]; then
    [ -n "${APPLE_INSTALLER_IDENTITY:-}" ] || die "APPLE_INSTALLER_IDENTITY is required to sign the pkg."
    productsign --sign "$APPLE_INSTALLER_IDENTITY" --timestamp "$TMP_PKG" "$PKG"
    rm -f "$TMP_PKG"
    pkgutil --check-signature "$PKG"
  else
    mv "$TMP_PKG" "$PKG"
  fi
  if [ "$NOTARIZE" -eq 1 ]; then
    log "Notarizing pkg..."
    notarize_submit "$PKG"
    xcrun stapler staple "$PKG"
    xcrun stapler validate "$PKG"
  fi
fi

# --- 11) Checksums ----------------------------------------------------------

(cd "$OUT_DIR" && shasum -a 256 Duyarga_"${VERSION}"_* 2>/dev/null | grep -v 'SHA256SUMS.txt' > SHA256SUMS.txt || true)

log "Done. Artifacts in ${OUT_DIR}:"
ls -l "$OUT_DIR"
