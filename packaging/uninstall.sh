#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Removes a user-level Ubikit install. --purge also deletes settings and data.
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
BINDIR="$PREFIX/bin"
DATADIR="$PREFIX/share"
UNITDIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UUID="ubikit@furkan.github.io"
APP_ID="io.github.furkan.Ubikit"
PURGE=0
if [[ "${1:-}" == "--purge" ]]; then
    PURGE=1
fi

gnome-extensions disable "$UUID" 2>/dev/null || true
systemctl --user stop ubikitd.service 2>/dev/null || true

if (( PURGE )); then
    dconf reset -f /io/github/furkan/Ubikit/
    rm -rf "$DATADIR/ubikit"
fi

rm -f "$BINDIR/ubikitd" "$BINDIR/ubikit-settings"
rm -rf "$DATADIR/gnome-shell/extensions/$UUID"
rm -f "$DATADIR/glib-2.0/schemas/$APP_ID.gschema.xml"
glib-compile-schemas "$DATADIR/glib-2.0/schemas" 2>/dev/null || true
rm -f "$DATADIR/dbus-1/services/io.github.furkan.Ubikit1.service" \
      "$UNITDIR/ubikitd.service" \
      "$DATADIR/applications/$APP_ID.desktop" \
      "$DATADIR/icons/hicolor/scalable/apps/$APP_ID.svg" \
      "$DATADIR/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
rm -f "$DATADIR"/locale/*/LC_MESSAGES/ubikit.mo
systemctl --user daemon-reload
echo "Ubikit is removed."
