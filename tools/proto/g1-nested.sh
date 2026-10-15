#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Starts an isolated nested GNOME Shell (Wayland, 1280x800) with one
# prototype extension enabled. Nothing touches the real dconf, ~/.config or
# the desktop session bus: temporary HOME/XDG dirs, a private session bus
# (dbus-run-session) and GSETTINGS_BACKEND=keyfile (gnome-shell must read
# enabled-extensions at start, which the memory backend cannot preload).
#   tools/proto/g1-nested.sh tools/proto/multi-mime@ubikit [WORKDIR]
# Writes WORKDIR/env.sh (source it to talk to the nested session) and
# blocks until the nested shell exits.
set -eu
EXT_DIR=$(cd "$1" && pwd)
UUID=$(basename "$EXT_DIR")
WORK=${2:-$(mktemp -d /tmp/ubk-proto.XXXXXX)}
mkdir -p "$WORK/home" "$WORK/config/glib-2.0/settings" "$WORK/data/gnome-shell/extensions" \
    "$WORK/state" "$WORK/cache" "$WORK/runtime"
chmod 700 "$WORK/runtime"
rm -rf "$WORK/data/gnome-shell/extensions/$UUID"
cp -r "$EXT_DIR" "$WORK/data/gnome-shell/extensions/$UUID"
cat > "$WORK/config/glib-2.0/settings/keyfile" <<EOF
[org/gnome/shell]
enabled-extensions=['$UUID']
disable-user-extensions=false
welcome-dialog-last-shown-version='999'
EOF
rm -f "$WORK/env.sh"
echo "work dir: $WORK"
env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
    HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" \
    XDG_STATE_HOME="$WORK/state" XDG_CACHE_HOME="$WORK/cache" XDG_RUNTIME_DIR="$WORK/runtime" \
    GSETTINGS_BACKEND=keyfile MUTTER_DEBUG_DUMMY_MODE_SPECS=1280x800 WORK="$WORK" \
    dbus-run-session -- sh -c '
        gnome-shell --nested --wayland >"$WORK/shell.log" 2>&1 &
        SHELL_PID=$!
        i=0
        while [ $i -lt 100 ]; do
            SOCK=$(cd "$XDG_RUNTIME_DIR" && ls wayland-[0-9] 2>/dev/null | head -n1 || true)
            [ -n "$SOCK" ] && break
            sleep 0.2; i=$((i + 1))
        done
        {
            echo "export HOME=\"$HOME\" XDG_CONFIG_HOME=\"$XDG_CONFIG_HOME\" XDG_DATA_HOME=\"$XDG_DATA_HOME\""
            echo "export XDG_STATE_HOME=\"$XDG_STATE_HOME\" XDG_CACHE_HOME=\"$XDG_CACHE_HOME\" XDG_RUNTIME_DIR=\"$XDG_RUNTIME_DIR\""
            echo "export DBUS_SESSION_BUS_ADDRESS=\"$DBUS_SESSION_BUS_ADDRESS\" GSETTINGS_BACKEND=keyfile"
            echo "export WAYLAND_DISPLAY=\"$SOCK\" GDK_BACKEND=wayland"
            echo "export UBK_SHELL_PID=$SHELL_PID"
        } >"$WORK/env.sh"
        wait $SHELL_PID
    '
