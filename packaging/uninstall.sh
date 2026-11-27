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

# The scratchpad window sends its last unsaved text to ubikitd on SIGTERM
# (it waits up to 3 s for that), so it is stopped, and waited for, while
# ubikitd still runs.
# The kernel cuts process names to 15 characters ("ubikit-scratchp"), so
# -x never matches; the command's first word is matched instead.
SCRATCHPAD_RE='^([^ ]*/)?ubikit-scratchpad( |$)'
stop_scratchpad() {
    local i
    pkill -u "$(id -u)" -f "$SCRATCHPAD_RE" 2>/dev/null || return 0
    for i in $(seq 50); do
        pgrep -u "$(id -u)" -f "$SCRATCHPAD_RE" >/dev/null || return 0
        sleep 0.2
    done
    return 1
}

if ! stop_scratchpad; then
    echo "ubikit-scratchpad did not exit within 10 s. Close the Scratchpad and run this again." >&2
    exit 1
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

# Give Super+V back to GNOME if Clipboard History took it (spec §7.8).
# It must run before the binary goes; it does nothing without a snapshot.
if [[ -x "$BINDIR/ubikitd" ]]; then
    "$BINDIR/ubikitd" --restore-keybindings \
        || echo "Could not give Super+V back; run: gsettings reset org.gnome.shell.keybindings toggle-message-tray" >&2
fi
pkill -x ubikit-shelf 2>/dev/null || true

rm -f "$BINDIR/ubikitd" "$BINDIR/ubikit-settings" "$BINDIR/ubikit-shelf" "$BINDIR/ubikit-scratchpad"
rm -rf "$DATADIR/gnome-shell/extensions/$UUID"
rm -f "$DATADIR/glib-2.0/schemas/$APP_ID.gschema.xml"
glib-compile-schemas "$DATADIR/glib-2.0/schemas" 2>/dev/null || true
rm -f "$DATADIR/applications/$APP_ID.desktop" \
      "$DATADIR/icons/hicolor/scalable/apps/$APP_ID.svg" \
      "$DATADIR/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
rm -f "$DATADIR"/locale/*/LC_MESSAGES/ubikit.mo
rm -f "$DATADIR/dbus-1/services/io.github.furkan.Ubikit.Shelf.service" \
      "$DATADIR/icons/hicolor/symbolic/apps/ubikit-shelf-symbolic.svg"
rm -f "$DATADIR/dbus-1/services/io.github.furkan.Ubikit.Scratchpad.service" \
      "$DATADIR/icons/hicolor/symbolic/apps/ubikit-scratchpad-symbolic.svg"
if [[ -f "$DATADIR/nautilus-python/extensions/ubikit-nautilus.py" ]]; then
    rm -f "$DATADIR/nautilus-python/extensions/ubikit-nautilus.py"
    echo "Open Files windows keep the Ubikit menu items until Files restarts (nautilus -q)."
fi
# Apps installed with the Package Installer belong to the user and stay:
# ~/Applications, ubikit-appimage-*.desktop, ~/.local/share/icons/ubikit-appimage.
# The hidden-files setting Quick Toggles changed is the user's and stays too.

if (( PURGE )); then
    # Scratchpad notes live in the data root, wherever PREFIX points.
    NOTES="${XDG_DATA_HOME:-$HOME/.local/share}/ubikit/scratchpad"
    if [[ -e "$NOTES" ]]; then
        rm -rf "$NOTES"
        echo "Scratchpad notes were deleted."
    fi
    rm -rf "$DATADIR/ubikit"
    rm -rf "${XDG_STATE_HOME:-$HOME/.local/state}/ubikit"
    rm -rf "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/ubikit"
    if command -v dconf >/dev/null 2>&1; then
        dconf reset -f /io/github/furkan/Ubikit/ || true
    else
        echo "dconf not found: settings were not reset." >&2
    fi
fi
echo "Ubikit is removed."
