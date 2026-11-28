#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs a command on a private D-Bus session bus that cannot reach the
# user's installed Ubikit:
#   tests/tools/isolated-bus.sh <command> [argument...]
# HOME and every XDG folder point at a throwaway /tmp/ubk-bus.* folder
# BEFORE dbus-run-session starts, so the bus never reads the real service
# files (~/.local/share/dbus-1/services) and cannot activate the real
# ubikitd. (Phase 6 incident: a bare dbus-run-session did exactly that and a
# real note was lost.) The command gets UBIKIT_TEST_BUS set to the bus
# address; the folder is removed when it exits.
set -euo pipefail

if [ "$#" -eq 0 ]; then
    echo "usage: $0 <command> [argument...]" >&2
    exit 64
fi

T=$(mktemp -d /tmp/ubk-bus.XXXXXX)
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/home" "$T/data" "$T/config" "$T/cache" "$T/state" "$T/runtime"
chmod 0700 "$T/runtime"

# Resolved from the real HOME before it is replaced.
CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
extra=()
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    extra+=("CARGO_TARGET_DIR=$CARGO_TARGET_DIR")
fi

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
    dbus-run-session -- bash -c "$inner" _ "$@"
