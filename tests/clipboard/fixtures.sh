# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 5 acceptance run (spec §25). Source it:
#   . tests/clipboard/fixtures.sh
# ubk_invoke and ubk_state come from the Phase 1 helpers. Every acceptance
# session starts with ubk_dconf_snapshot and ends with ubk_dconf_restore.
. "$(dirname "${BASH_SOURCE[0]}")/../audio/pw-fixtures.sh"

UBK_CLIP="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/clip.py"
UBK_SNAP="${XDG_RUNTIME_DIR:-/tmp}"

# ubk_dconf_snapshot → saves Ubikit's settings, GNOME Shell's settings (with
# its keybindings) and the toggle-message-tray value.
ubk_dconf_snapshot() {
    dconf dump /io/github/furkan/Ubikit/ > "$UBK_SNAP/ubk-dconf-ubikit.ini" \
        && dconf dump /org/gnome/shell/ > "$UBK_SNAP/ubk-dconf-shell.ini" \
        && dconf dump /org/gnome/shell/keybindings/ > "$UBK_SNAP/ubk-dconf-keybindings.ini" \
        && gsettings get org.gnome.shell.keybindings toggle-message-tray > "$UBK_SNAP/ubk-toggle-message-tray.txt" \
        && echo "dconf snapshot saved in $UBK_SNAP"
}

# Full key paths (relative to the dumped directory) of a `dconf dump` on stdin.
_ubk_dconf_keys() {
    awk '/^\[/ { s = substr($0, 2, length($0) - 2); s = (s == "/") ? "" : s "/"; next }
         /=/   { print s substr($0, 1, index($0, "=") - 1) }'
}

# _ubk_dconf_sync DIR FILE → makes DIR match the dump in FILE. It writes only
# when they differ and never resets the whole directory first, so a running
# session never sees, say, an empty enabled-extensions list in between.
_ubk_dconf_sync() {
    local dir="$1" file="$2" key
    dconf dump "$dir" | diff -q - "$file" >/dev/null && return 0
    dconf load "$dir" < "$file" || return 1
    comm -23 <(dconf dump "$dir" | _ubk_dconf_keys | sort) <(_ubk_dconf_keys < "$file" | sort) \
        | while read -r key; do dconf reset "$dir$key" || return 1; done
}

# ubk_dconf_restore → puts the snapshot back and checks it took.
ubk_dconf_restore() {
    local f
    for f in ubk-dconf-ubikit.ini ubk-dconf-shell.ini ubk-dconf-keybindings.ini ubk-toggle-message-tray.txt; do
        if [[ ! -f "$UBK_SNAP/$f" ]]; then
            echo "no snapshot ($f); run ubk_dconf_snapshot first" >&2
            return 1
        fi
    done
    _ubk_dconf_sync /io/github/furkan/Ubikit/ "$UBK_SNAP/ubk-dconf-ubikit.ini" || return 1
    # Features the snapshot did not have stop now and may give Super+V back;
    # let the service finish before GNOME's keys are restored over it.
    sleep 2
    _ubk_dconf_sync /org/gnome/shell/ "$UBK_SNAP/ubk-dconf-shell.ini" || return 1
    if dconf dump /org/gnome/shell/ | diff -q - "$UBK_SNAP/ubk-dconf-shell.ini" >/dev/null \
        && dconf dump /org/gnome/shell/keybindings/ | diff -q - "$UBK_SNAP/ubk-dconf-keybindings.ini" >/dev/null \
        && dconf dump /io/github/furkan/Ubikit/ | diff -q - "$UBK_SNAP/ubk-dconf-ubikit.ini" >/dev/null \
        && [[ "$(gsettings get org.gnome.shell.keybindings toggle-message-tray)" == "$(cat "$UBK_SNAP/ubk-toggle-message-tray.txt")" ]]; then
        echo "dconf restored"
    else
        echo "dconf still differs from the snapshot" >&2
        return 1
    fi
}

# clip.py owns the clipboard until another app copies or 30 s pass, so the
# copy helpers leave it running in the background. A writer still serving
# keeps its window focused and GNOME does not focus the next one, so the
# previous writer is ended first.
_ubk_clip_bg() {
    pkill -f "^python3 $UBK_CLIP --(text|html|png|files|secret) " 2>/dev/null
    python3 "$UBK_CLIP" "$@" >/dev/null 2>&1 &
    disown
    sleep 1
}

ubk_copy_text() { _ubk_clip_bg --text "$1"; }
ubk_copy_html() { _ubk_clip_bg --html "$1" "$2"; }
ubk_copy_png() { _ubk_clip_bg --png "$1"; }
ubk_copy_files() { _ubk_clip_bg --files "$@"; }
ubk_copy_secret() { _ubk_clip_bg --secret "$1"; }

# ubk_clip_read → {"mimes": [...], "text": ..., "html": ...}
ubk_clip_read() { python3 "$UBK_CLIP" --read; }

# ubk_hist [QUERY] → the history list, one compact line per item
ubk_hist() {
    ubk_invoke clipboard_history list "$(jq -cn --arg q "${1:-}" '{query: $q, limit: 50}')" \
        | jq -c '.items[] | {kind, pinned, text: ([.preview[]?.t] | join("")), files: .files.names, image: .image}'
}
