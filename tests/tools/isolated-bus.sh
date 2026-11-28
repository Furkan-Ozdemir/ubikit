#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs a command on a private D-Bus session bus that cannot reach the
# user's installed Ubikit:
#   tests/tools/isolated-bus.sh <command> [argument...]
# HOME and every XDG folder point at a throwaway /tmp/ubk-bus.* folder
# BEFORE dbus-run-session starts, and the bus runs on a private config whose
# only service folder is the empty $T/services: it reads neither the user's
# service files (~/.local/share/dbus-1/services) nor the system's
# (/usr/share/dbus-1/services, where the .deb installs ubikitd), so it can
# activate nothing. (Phase 6 incident: a bare dbus-run-session activated the
# real ubikitd and a real note was lost.) The command gets UBIKIT_TEST_BUS
# set to the bus address; when it exits, or the runner is interrupted, every
# process started under this runner is stopped and the folder is removed.
set -euo pipefail

if [ "$#" -eq 0 ]; then
    echo "usage: $0 <command> [argument...]" >&2
    exit 64
fi

T=$(mktemp -d /tmp/ubk-bus.XXXXXX)

# Every process started below inherits UBIKIT_ISOLATED_BUS_DIR=$T; that
# exact entry in /proc/<pid>/environ is how cleanup finds the runner's own
# bus daemon and command (and nothing else) after a signal.
own_pids() {
    local environ pid
    for environ in /proc/[0-9]*/environ; do
        pid=${environ#/proc/}
        pid=${pid%/environ}
        [ "$pid" = "$$" ] && continue
        if tr '\0' '\n' 2>/dev/null <"$environ" | grep -qxF "UBIKIT_ISOLATED_BUS_DIR=$T"; then
            echo "$pid"
        fi
    done
}

cleanup() {
    local pids tries=0
    pids=$(own_pids)
    if [ -n "$pids" ]; then
        # shellcheck disable=SC2086
        kill -TERM $pids 2>/dev/null || true
        while [ -n "$(own_pids)" ] && [ "$tries" -lt 20 ]; do
            sleep 0.1
            tries=$((tries + 1))
        done
        pids=$(own_pids)
        # shellcheck disable=SC2086
        [ -z "$pids" ] || kill -KILL $pids 2>/dev/null || true
    fi
    rm -rf "$T"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

mkdir -p "$T/home" "$T/data" "$T/config" "$T/cache" "$T/state" "$T/runtime" "$T/services"
chmod 0700 "$T/runtime"
cat >"$T/session.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <keep_umask/>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <servicedir>$T/services</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF

# Resolved from the real HOME before it is replaced.
CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
extra=()
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    extra+=("CARGO_TARGET_DIR=$CARGO_TARGET_DIR")
fi

# Second line of defence: refuse if the bus can activate any Ubikit name.
inner='
set -euo pipefail
names=$(dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListActivatableNames)
case "$names" in
    *io.github.furkan.Ubikit*)
        echo "a Ubikit D-Bus service is activatable on the test bus; refusing" >&2
        exit 3
        ;;
esac
case "$HOME" in
    /tmp/ubk-bus.*) ;;
    *)
        echo "HOME is not a throwaway /tmp/ubk-bus.* folder; refusing" >&2
        exit 2
        ;;
esac
export UBIKIT_TEST_BUS="$DBUS_SESSION_BUS_ADDRESS"
exec "$@"
'

# In the background so the traps above run as soon as a signal arrives;
# stdin is passed on explicitly (a background job would get /dev/null).
env -i \
    PATH="$PATH" \
    CARGO_HOME="$CARGO_HOME" \
    RUSTUP_HOME="$RUSTUP_HOME" \
    ${extra[@]+"${extra[@]}"} \
    LANG=C.UTF-8 \
    HOME="$T/home" \
    XDG_DATA_HOME="$T/data" \
    XDG_CONFIG_HOME="$T/config" \
    XDG_CACHE_HOME="$T/cache" \
    XDG_STATE_HOME="$T/state" \
    XDG_RUNTIME_DIR="$T/runtime" \
    XDG_DATA_DIRS=/usr/share \
    GSETTINGS_BACKEND=memory \
    GIO_USE_VFS=local \
    UBIKIT_ISOLATED_BUS_DIR="$T" \
    dbus-run-session --config-file="$T/session.conf" -- bash -c "$inner" _ "$@" <&0 &
wait "$!"
