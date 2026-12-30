# Duyarga RPM %postun scriptlet (Tauri bundle.linux.rpm.postRemoveScript).
# Executed by rpm with /bin/sh; $1 = number of package instances remaining
# (0 = final erase, >=1 = upgrade). Only refreshes systemd's unit cache;
# local user data is kept (rpm -e never deletes ~/.local/share/app.duyarga.desktop;
# deletion is an explicit user action, see README.md).

if [ "$1" -eq 0 ]; then
  if command -v systemctl >/dev/null 2>&1; then
    systemctl daemon-reload >/dev/null 2>&1 || true
  fi
fi

exit 0
