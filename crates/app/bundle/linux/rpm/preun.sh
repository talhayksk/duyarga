# Duyarga RPM %preun scriptlet (Tauri bundle.linux.rpm.preRemoveScript).
# Executed by rpm with /bin/sh; $1 = number of package instances remaining
# after this removal (0 = final erase, >=1 = upgrade).
#
# On final erase stop/unregister an activated module D service, best effort
# (errors are swallowed; removal must never fail). Local user data is NEVER
# deleted here: ~/.local/share/app.duyarga.desktop is kept (keep-data default,
# architecture 13.6). Project folders are never touched.
#
# The package does NOT install or enable duyarga-d-service.service; the Rust
# installer writes the unit only when the user enables module D.

if [ "$1" -eq 0 ]; then
  DATA_DIR="/root/.local/share/app.duyarga.desktop"
  user="${SUDO_USER:-${DOAS_USER:-}}"
  if [ -n "$user" ] && [ "$user" != "root" ] && command -v getent >/dev/null 2>&1; then
    home="$(getent passwd "$user" 2>/dev/null | cut -d: -f6)"
    if [ -n "$home" ]; then
      DATA_DIR="${home}/.local/share/app.duyarga.desktop"
    fi
  fi

  D_BIN="/usr/bin/duyarga-d-service"
  if [ -x "$D_BIN" ]; then
    "$D_BIN" uninstall --data-dir "$DATA_DIR" >/dev/null 2>&1 || true
  fi

  if [ -f /etc/systemd/system/duyarga-d-service.service ]; then
    if command -v systemctl >/dev/null 2>&1; then
      systemctl disable --now duyarga-d-service.service >/dev/null 2>&1 || true
    fi
    rm -f /etc/systemd/system/duyarga-d-service.service >/dev/null 2>&1 || true
    if command -v systemctl >/dev/null 2>&1; then
      systemctl daemon-reload >/dev/null 2>&1 || true
    fi
  fi
fi

exit 0
