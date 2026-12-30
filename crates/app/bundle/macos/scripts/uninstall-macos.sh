#!/bin/bash
# Duyarga macOS uninstaller (app + D launchd daemon + NE system extension +
# user data choice).
#
# macOS Installer packages and drag-to-Trash .app bundles have no uninstall
# hook. Run this script before (or instead of) dragging Duyarga.app to Trash:
#   bash crates/app/bundle/macos/scripts/uninstall-macos.sh [options]
#
# Options:
#   --keep-data          Keep ~/Library/Application Support/app.duyarga.desktop
#                        (DEFAULT - same default as Windows silent uninstall
#                        and Linux remove; architecture 13.6 --keep-data).
#   --delete-data        Delete the app's own data directory. Never touches
#                        project folders. Without --yes an interactive
#                        confirmation is required.
#   --yes                Do not prompt for confirmation with --delete-data.
#   --app <path>         Duyarga.app path (default /Applications/Duyarga.app).
#   --team-id <TEAMID>   Apple Team ID used for `systemextensionsctl uninstall`
#                        (or env DUYARGA_TEAM_ID). Without it the system
#                        extension is left for the user to remove in
#                        System Settings > General > Login Items & Extensions.
#
# Windows Credential Manager equivalent: macOS Keychain items (AI keys,
# GitHub tokens under service app.duyarga.desktop) are NOT removed here;
# delete them manually in Keychain Access if desired.

set -u

APP_PATH="/Applications/Duyarga.app"
KEEP_DATA=1
ASSUME_YES=0
TEAM_ID="${DUYARGA_TEAM_ID:-}"
NE_BUNDLE_ID="app.duyarga.desktop.ne"
LAUNCHD_LABEL="app.duyarga.d-service"
LAUNCHD_PLIST="/Library/LaunchDaemons/${LAUNCHD_LABEL}.plist"

while [ $# -gt 0 ]; do
  case "$1" in
    --keep-data) KEEP_DATA=1; shift ;;
    --delete-data) KEEP_DATA=0; shift ;;
    --yes|-y) ASSUME_YES=1; shift ;;
    --app) APP_PATH="${2:-}"; shift 2 ;;
    --team-id) TEAM_ID="${2:-}"; shift 2 ;;
    -h|--help)
      sed -n '2,30p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

if [ "$(uname -s)" != "Darwin" ]; then
  echo "uninstall-macos.sh can only run on macOS." >&2
  exit 1
fi

# Resolve the real (non-root) login user's home even when invoked with sudo.
TARGET_USER="${SUDO_USER:-$(id -un)}"
TARGET_HOME="$(dscl . -read "/Users/${TARGET_USER}" NFSHomeDirectory 2>/dev/null | awk '{print $2}')"
if [ -z "${TARGET_HOME:-}" ]; then
  TARGET_HOME="$HOME"
fi
DATA_DIR="${TARGET_HOME}/Library/Application Support/app.duyarga.desktop"

run_root() {
  if [ "$(id -u)" -eq 0 ]; then
    "$@"
  else
    sudo "$@"
  fi
}

echo "== Duyarga uninstall =="
echo "App:       ${APP_PATH}"
echo "User:      ${TARGET_USER}"
echo "Data dir:  ${DATA_DIR}"

# 1) Quit the app and any runner/D children owned by the user.
osascript -e 'tell application "Duyarga" to quit' >/dev/null 2>&1 || true
sleep 1
pkill -x "duyarga" >/dev/null 2>&1 || true
pkill -x "duyarga-d-service" >/dev/null 2>&1 || true
pkill -x "duyarga-nm-host" >/dev/null 2>&1 || true

# 2) Remove the D launchd daemon (best effort; the binary ignores --data-dir
#    for uninstall but the CLI parser requires an absolute path).
D_BIN="${APP_PATH}/Contents/MacOS/duyarga-d-service"
if [ -x "$D_BIN" ]; then
  echo "Removing D launchd daemon (${LAUNCHD_LABEL})..."
  run_root "$D_BIN" uninstall --data-dir "$DATA_DIR" >/dev/null 2>&1 || true
fi
if [ -f "$LAUNCHD_PLIST" ]; then
  run_root /bin/launchctl bootout "system/${LAUNCHD_LABEL}" >/dev/null 2>&1 || true
  run_root /bin/rm -f "$LAUNCHD_PLIST" >/dev/null 2>&1 || true
fi

# 3) Remove the Network Extension system extension (needs the Apple Team ID).
if [ -n "$TEAM_ID" ] && command -v systemextensionsctl >/dev/null 2>&1; then
  echo "Removing system extension ${NE_BUNDLE_ID} (team ${TEAM_ID})..."
  run_root /usr/bin/systemextensionsctl uninstall "$TEAM_ID" "$NE_BUNDLE_ID" >/dev/null 2>&1 || true
else
  echo "NOTE: system extension ${NE_BUNDLE_ID} was not removed automatically"
  echo "      (pass --team-id <TEAMID> or remove Duyarga Network Filter in"
  echo "      System Settings > General > Login Items & Extensions)."
fi

# 4) Remove the app bundle itself (never user project folders).
if [ -d "$APP_PATH" ]; then
  echo "Removing ${APP_PATH}..."
  run_root /bin/rm -rf "$APP_PATH"
fi

# 5) Local data decision. Default: KEEP (--keep-data).
if [ "$KEEP_DATA" -eq 1 ]; then
  echo "Keeping local data: ${DATA_DIR}"
else
  if [ "$ASSUME_YES" -ne 1 ]; then
    printf 'Delete %s (findings, reports, test runs, D event store)? [y/N] ' "$DATA_DIR"
    read -r ANSWER || ANSWER=""
    case "$ANSWER" in
      y|Y|yes|YES) ;;
      *) echo "Keeping local data."; KEEP_DATA=1 ;;
    esac
  fi
  if [ "$KEEP_DATA" -eq 0 ]; then
    if [ -d "$DATA_DIR" ]; then
      echo "Deleting local data: ${DATA_DIR}"
      rm -rf "$DATA_DIR"
    else
      echo "Local data already absent: ${DATA_DIR}"
    fi
  fi
fi

echo "Keychain items (service app.duyarga.desktop: AI keys / GitHub tokens) are not removed."
echo "Done."
