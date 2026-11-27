#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Installs Ubikit for the current user, without sudo. Run `make install`.
set -euo pipefail
shopt -s nullglob

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BINDIR="$PREFIX/bin"
DATADIR="$PREFIX/share"
UNITDIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UUID="ubikit@furkan.github.io"
EXTDIR="$DATADIR/gnome-shell/extensions/$UUID"
APP_ID="io.github.furkan.Ubikit"

render() { sed "s|@BINDIR@|$BINDIR|g" "$1" > "$2"; }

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

# The scratchpad's default build links GtkSourceView 5 (spec §4.3). What
# counts is the binary that was built: one built with --no-default-features
# installs without it.
scratchpad="$ROOT/target/release/ubikit-scratchpad"
if [[ ! -x "$scratchpad" ]]; then
    if grep -Eq '^default *= *\[.*"sourceview"' "$ROOT/crates/ubikit-scratchpad/Cargo.toml" \
        && ! pkg-config --exists gtksourceview-5; then
        echo "For the scratchpad: sudo apt install libgtksourceview-5-dev" >&2
        exit 1
    fi
elif ldd "$scratchpad" 2>/dev/null | grep -q 'libgtksourceview-5.* => not found'; then
    echo "For the scratchpad: sudo apt install libgtksourceview-5-0" >&2
    exit 1
fi

for bin in ubikitd ubikit-settings ubikit-shelf ubikit-scratchpad ubikit-privileged-helper; do
    if [[ ! -x "$ROOT/target/release/$bin" ]]; then
        echo "Missing target/release/$bin. Run 'make build' first." >&2
        exit 1
    fi
done
for bin in ubikitd ubikit-settings ubikit-shelf ubikit-scratchpad; do
    install -Dm755 "$ROOT/target/release/$bin" "$BINDIR/$bin"
done
# The administrator helper is copied, not installed: the settings app installs
# it system-wide with pkexec on the first "Grant access" (spec §9.6).
install -Dm755 "$ROOT/target/release/ubikit-privileged-helper" "$PREFIX/libexec/ubikit/ubikit-privileged-helper"

install -Dm644 "$ROOT/data/$APP_ID.gschema.xml" "$DATADIR/glib-2.0/schemas/$APP_ID.gschema.xml"
glib-compile-schemas "$DATADIR/glib-2.0/schemas"

rm -rf "$EXTDIR"
mkdir -p "$EXTDIR"
cp -r "$ROOT/extension/$UUID/." "$EXTDIR/"
install -Dm644 "$ROOT/data/icons/ubikit-symbolic.svg" "$EXTDIR/icons/ubikit-symbolic.svg"

for mo in "$ROOT"/target/locale/*/LC_MESSAGES/ubikit.mo; do
    lang="$(basename "$(dirname "$(dirname "$mo")")")"
    install -Dm644 "$mo" "$DATADIR/locale/$lang/LC_MESSAGES/ubikit.mo"
    install -Dm644 "$mo" "$EXTDIR/locale/$lang/LC_MESSAGES/ubikit.mo"
done

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
render "$ROOT/data/io.github.furkan.Ubikit1.service.in" "$tmp/dbus.service"
install -Dm644 "$tmp/dbus.service" "$DATADIR/dbus-1/services/io.github.furkan.Ubikit1.service"
render "$ROOT/data/io.github.furkan.Ubikit.Shelf.service.in" "$tmp/shelf.service"
install -Dm644 "$tmp/shelf.service" "$DATADIR/dbus-1/services/io.github.furkan.Ubikit.Shelf.service"
render "$ROOT/data/io.github.furkan.Ubikit.Scratchpad.service.in" "$tmp/scratchpad.service"
install -Dm644 "$tmp/scratchpad.service" "$DATADIR/dbus-1/services/io.github.furkan.Ubikit.Scratchpad.service"
render "$ROOT/data/ubikitd.service.in" "$tmp/ubikitd.service"
install -Dm644 "$tmp/ubikitd.service" "$UNITDIR/ubikitd.service"
desktop_in="$ROOT/data/$APP_ID.desktop.in"
if [[ -f "$ROOT/target/locale/$APP_ID.desktop.in" ]]; then
    desktop_in="$ROOT/target/locale/$APP_ID.desktop.in"
fi
render "$desktop_in" "$tmp/app.desktop"
install -Dm644 "$tmp/app.desktop" "$DATADIR/applications/$APP_ID.desktop"
install -Dm644 "$ROOT/data/icons/$APP_ID.svg" "$DATADIR/icons/hicolor/scalable/apps/$APP_ID.svg"
install -Dm644 "$ROOT/data/icons/ubikit-symbolic.svg" "$DATADIR/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
# The shelf window's pill icon is looked up in the icon theme by ubikit-shelf.
install -Dm644 "$ROOT/extension/$UUID/icons/ubikit-shelf-symbolic.svg" \
    "$DATADIR/icons/hicolor/symbolic/apps/ubikit-shelf-symbolic.svg"
# So is the scratchpad window's icon.
install -Dm644 "$ROOT/extension/$UUID/icons/ubikit-scratchpad-symbolic.svg" \
    "$DATADIR/icons/hicolor/symbolic/apps/ubikit-scratchpad-symbolic.svg"
gtk-update-icon-cache -qtf "$DATADIR/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$DATADIR/applications" 2>/dev/null || true

# Files Shortcuts (spec §11): one file, loaded by python3-nautilus if present.
install -Dm644 "$ROOT/data/nautilus/ubikit-nautilus.py" \
    "$DATADIR/nautilus-python/extensions/ubikit-nautilus.py"
if ! compgen -G "/usr/lib/*/nautilus/extensions-4/libnautilus-python.so" >/dev/null; then
    echo "For Files shortcuts: sudo apt install python3-nautilus, then nautilus -q"
fi

systemctl --user daemon-reload
# A running scratchpad keeps the old binary until it exits; let it go now,
# before ubikitd restarts, so its last text is saved by the running service.
if ! stop_scratchpad; then
    echo "ubikit-scratchpad did not exit within 10 s; close it to use the new version." >&2
fi
# Pick up a new binary if an older one is running.
systemctl --user try-restart ubikitd.service || true
# A running shelf keeps the old binary until it exits; let it go now.
pkill -x ubikit-shelf 2>/dev/null || true

# Make sure the extension is in the enabled list, for this and future sessions.
enabled="$(gsettings get org.gnome.shell enabled-extensions)"
if [[ "$enabled" != *"'$UUID'"* ]]; then
    if [[ "$enabled" == "@as []" || "$enabled" == "[]" ]]; then
        enabled="['$UUID']"
    else
        enabled="${enabled%]}, '$UUID']"
    fi
    gsettings set org.gnome.shell enabled-extensions "$enabled"
fi

if gnome-extensions info "$UUID" >/dev/null 2>&1; then
    gnome-extensions enable "$UUID" || true
    echo "Ubikit is installed."
else
    echo "Ubikit is installed. GNOME Shell on Wayland loads new extensions in a new session:"
    echo "log out and back in to see the Ubikit icon in the top bar."
fi
