#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Starts an isolated headless GNOME Shell (Wayland, virtual 1280x800 monitor)
# with prototype extensions enabled (Phase 6 spec §4.1/§4.2). Nothing touches
# the real dconf, ~/.config or the desktop session bus: temporary HOME/XDG
# dirs under WORKDIR, a private session bus (dbus-run-session), env -i and
# GSETTINGS_BACKEND=keyfile (gnome-shell must read enabled-extensions at start,
# which the memory backend cannot preload). Headless means no window and no
# input ever reach the host display.
#   tools/proto/g6-headless.sh WORKDIR EXT_DIR... [-- SYSTEM_UUID...]
# WORKDIR ending in XXXXXX is created with mktemp -d; keep it short
# (/tmp/ubk-g6.XXXXXX) because of the 108-byte AF_UNIX socket path limit.
# SYSTEM_UUIDs name already installed system extensions (e.g.
# ubuntu-dock@ubuntu.com) to enable as well. Writes WORKDIR/env.sh (source it
# to talk to the isolated session) and blocks until the shell exits.
# Two helpers run on the private bus only: a stub org.freedesktop.systemd1
# (gnome-shell starts its X11 services through systemd's StartUnit before
# Xwayland can come up) and, if available, a private PipeWire daemon (Mutter
# ScreenCast streams, needed by g6-input.py for absolute pointer motion).
# A background "g6-input.py keepalive" keeps one virtual keyboard and pointer
# on the seat for the whole run (see g6-input.py: without it Wayland clients
# never get pointer events and drop the first key of every command).
# Its command line does not contain WORKDIR: check for leftovers with
# grep -l "UBK_PROTO_WORK=$WORK" /proc/*/environ, not only pgrep -f "$WORK".
set -eu
TOOLS=$(cd "$(dirname "$0")" && pwd)
[ $# -ge 2 ] || { echo "usage: $0 WORKDIR EXT_DIR... [-- SYSTEM_UUID...]" >&2; exit 64; }
case "$1" in
    *XXXXXX) WORK=$(mktemp -d "$1") ;;
    *) WORK=$1; mkdir -p "$WORK" ;;
esac
WORK=$(cd "$WORK" && pwd)
shift

mkdir -p "$WORK/home" "$WORK/config/glib-2.0/settings" "$WORK/data/gnome-shell/extensions" \
    "$WORK/state" "$WORK/cache" "$WORK/runtime"
chmod 700 "$WORK/runtime"

UUIDS=""
while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    EXT_DIR=$(cd "$1" && pwd)
    UUID=$(basename "$EXT_DIR")
    rm -rf "$WORK/data/gnome-shell/extensions/$UUID"
    cp -r "$EXT_DIR" "$WORK/data/gnome-shell/extensions/$UUID"
    UUIDS="$UUIDS${UUIDS:+, }'$UUID'"
    shift
done
[ $# -gt 0 ] && shift
for UUID in "$@"; do
    UUIDS="$UUIDS${UUIDS:+, }'$UUID'"
done

cat > "$WORK/config/glib-2.0/settings/keyfile" <<EOF
[org/gnome/shell]
enabled-extensions=[$UUIDS]
disable-user-extensions=false
welcome-dialog-last-shown-version='999'

[org/gnome/desktop/interface]
cursor-blink=false
EOF

cat > "$WORK/fake-systemd.py" <<'PY'
# SPDX-License-Identifier: GPL-3.0-or-later
# Stub org.freedesktop.systemd1 for the private bus of g6-headless.sh only.
import os
import sys
from gi.repository import Gio, GLib

addr = os.environ.get("DBUS_SESSION_BUS_ADDRESS", "")
if not addr.startswith("unix:path=/tmp/dbus-") and "abstract=/tmp/dbus-" not in addr:
    sys.exit("fake-systemd: refusing, not a dbus-run-session bus: " + addr)
XML = """<node><interface name="org.freedesktop.systemd1.Manager">
<method name="StartUnit"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="o" direction="out"/></method>
<method name="StopUnit"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="o" direction="out"/></method>
<method name="Subscribe"/>
<signal name="JobRemoved"><arg type="u"/><arg type="o"/><arg type="s"/><arg type="s"/></signal>
</interface></node>"""
info = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
jobs = [0]

def call(conn, sender, path, iface, method, params, inv):
    if method == "Subscribe":
        inv.return_value(None)
        return
    jobs[0] += 1
    job = "/org/freedesktop/systemd1/job/%d" % jobs[0]
    print("fake-systemd: %s %s" % (method, params[0]), flush=True)
    inv.return_value(GLib.Variant("(o)", (job,)))
    conn.emit_signal(None, "/org/freedesktop/systemd1", info.name, "JobRemoved",
                     GLib.Variant("(uoss)", (jobs[0], job, params[0], "done")))

def acquired(conn, _name):
    conn.register_object("/org/freedesktop/systemd1", info, call, None, None)

Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.systemd1", 0, acquired, None,
                 lambda *_: sys.exit("fake-systemd: name lost"))
GLib.MainLoop().run()
PY

cat > "$WORK/pipewire.conf" <<'EOF'
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false }
context.spa-libs = { support.* = support/libspa-support }
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-spa-node-factory }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
]
EOF

rm -f "$WORK/env.sh"
echo "work dir: $WORK"
env -i PATH="$PATH" LANG="${LANG:-C.UTF-8}" USER="${USER:-}" LOGNAME="${LOGNAME:-}" \
    HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" \
    XDG_STATE_HOME="$WORK/state" XDG_CACHE_HOME="$WORK/cache" XDG_RUNTIME_DIR="$WORK/runtime" \
    XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland \
    GSETTINGS_BACKEND=keyfile UBK_PROTO_WORK="$WORK" WORK="$WORK" TOOLS="$TOOLS" \
    dbus-run-session -- sh -c '
        python3 -I "$WORK/fake-systemd.py" >"$WORK/fake-systemd.log" 2>&1 &
        FAKE_PID=$!
        PW_PID=
        if command -v pipewire >/dev/null 2>&1; then
            PIPEWIRE_CONFIG_DIR="$WORK" pipewire -c "$WORK/pipewire.conf" >"$WORK/pipewire.log" 2>&1 &
            PW_PID=$!
        fi
        gdbus wait --session --timeout 10 org.freedesktop.systemd1 || true
        gnome-shell --headless --wayland --virtual-monitor 1280x800 --mode=user >"$WORK/shell.log" 2>&1 &
        SHELL_PID=$!
        gdbus wait --session --timeout 60 io.github.furkan.UbikitProbe || \
            gdbus wait --session --timeout 30 org.gnome.Shell || true
        SOCK=$(cd "$XDG_RUNTIME_DIR" && ls wayland-[0-9] 2>/dev/null | head -n1 || true)
        DISP=$(sed -n "s/.*Using public X11 display \(:[0-9]*\).*/\1/p" "$WORK/shell.log" | head -n1)
        XAUTH=$(ls "$XDG_RUNTIME_DIR"/.mutter-Xwaylandauth.* 2>/dev/null | head -n1 || true)
        {
            echo "export HOME=\"$HOME\" XDG_CONFIG_HOME=\"$XDG_CONFIG_HOME\" XDG_DATA_HOME=\"$XDG_DATA_HOME\""
            echo "export XDG_STATE_HOME=\"$XDG_STATE_HOME\" XDG_CACHE_HOME=\"$XDG_CACHE_HOME\" XDG_RUNTIME_DIR=\"$XDG_RUNTIME_DIR\""
            echo "export DBUS_SESSION_BUS_ADDRESS=\"$DBUS_SESSION_BUS_ADDRESS\" GSETTINGS_BACKEND=keyfile"
            echo "export WAYLAND_DISPLAY=\"$SOCK\" DISPLAY=\"$DISP\" XAUTHORITY=\"$XAUTH\" GDK_BACKEND=wayland"
            echo "export UBK_PROTO_WORK=\"$WORK\" UBK_SHELL_PID=$SHELL_PID"
        } >"$WORK/env.sh"
        python3 -I "$TOOLS/g6-input.py" keepalive 3600 >"$WORK/keepalive.log" 2>&1 &
        KEEP_PID=$!
        wait $SHELL_PID || true
        kill $KEEP_PID $FAKE_PID ${PW_PID} 2>/dev/null || true
    '
