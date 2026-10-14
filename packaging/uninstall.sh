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

# Take the extension out of the enabled list, symmetric to install.sh.
enabled="$(gsettings get org.gnome.shell enabled-extensions 2>/dev/null || true)"
if [[ "$enabled" == *"'$UUID'"* ]]; then
    remaining="$(printf '%s' "$enabled" | python3 -c "
import ast, sys
text = sys.stdin.read().strip()
if text.startswith('@as '):
    text = text[4:]
print([e for e in ast.literal_eval(text) if e != '$UUID'])
" 2>/dev/null)" || remaining=""
    if [[ "$remaining" == "[]" ]]; then
        remaining="@as []"
    fi
    if [[ -n "$remaining" ]]; then
        gsettings set org.gnome.shell enabled-extensions "$remaining" || true
    fi
fi

HELPER=/usr/local/libexec/ubikit/ubikit-privileged-helper
if [[ -x "$HELPER" ]]; then
    echo "Removing Ubikit's administrator helper from /usr/local (this asks for your password)…"
    pkexec "$HELPER" --self-uninstall \
        || echo "The administrator helper was not removed; run 'make uninstall-helper' later." >&2
fi
rm -rf "$PREFIX/libexec/ubikit"

# Remove the activation files first so nothing restarts the service while
# it is being stopped.
rm -f "$DATADIR/dbus-1/services/io.github.furkan.Ubikit1.service" \
      "$UNITDIR/ubikitd.service"
systemctl --user daemon-reload
systemctl --user stop ubikitd.service 2>/dev/null || true
# A settings window runs in its own scope and outlives the service.
pkill -x ubikit-settings 2>/dev/null || true

rm -f "$BINDIR/ubikitd" "$BINDIR/ubikit-settings"
rm -rf "$DATADIR/gnome-shell/extensions/$UUID"
rm -f "$DATADIR/glib-2.0/schemas/$APP_ID.gschema.xml"
glib-compile-schemas "$DATADIR/glib-2.0/schemas" 2>/dev/null || true
rm -f "$DATADIR/applications/$APP_ID.desktop" \
      "$DATADIR/icons/hicolor/scalable/apps/$APP_ID.svg" \
      "$DATADIR/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
rm -f "$DATADIR"/locale/*/LC_MESSAGES/ubikit.mo

if (( PURGE )); then
    rm -rf "$DATADIR/ubikit"
    rm -rf "${XDG_STATE_HOME:-$HOME/.local/state}/ubikit"
    if command -v dconf >/dev/null 2>&1; then
        dconf reset -f /io/github/furkan/Ubikit/ || true
    else
        echo "dconf not found: settings were not reset." >&2
    fi
fi
echo "Ubikit is removed."
