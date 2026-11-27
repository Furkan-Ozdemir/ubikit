# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 6 acceptance run (spec §23). Source it:
#   . tests/tools/fixtures.sh
# It brings in the Phase 5 helpers (and through them ubk_invoke and
# ubk_state). Every acceptance session starts with ubk_dconf_snapshot and
# ubk_notes_backup and ends with ubk_dconf_restore and ubk_notes_restore.
#
# The acceptance run logs out and back in, and without lingering
# $XDG_RUNTIME_DIR is wiped at logout, so the snapshots live in a persistent
# private directory instead. Set UBK_SNAP before sourcing to use another one.
_ubk_snap_choice="${UBK_SNAP:-}"
# Left over from sourcing the Phase 5 helpers alone: not a choice.
[[ "$_ubk_snap_choice" == "${XDG_RUNTIME_DIR:-/tmp}" ]] && _ubk_snap_choice=""
. "$(dirname "${BASH_SOURCE[0]}")/../clipboard/fixtures.sh"
UBK_SNAP="${_ubk_snap_choice:-$HOME/.cache/ubikit-acceptance}"
unset _ubk_snap_choice
mkdir -p "$UBK_SNAP" && chmod 0700 "$UBK_SNAP"

UBK_NOTES="${XDG_DATA_HOME:-$HOME/.local/share}/ubikit/scratchpad"
UBK_NOTES_BACKUP="$UBK_SNAP/ubk-notes-backup"
# Written instead of a backup when there were no notes to back up.
UBK_NOTES_NONE="$UBK_SNAP/ubk-notes-backup.none"

# Keep the Phase 5 versions under other names; the ones below extend them.
eval "$(declare -f ubk_dconf_snapshot | sed '1s/^ubk_dconf_snapshot/_ubk_p5_dconf_snapshot/')"
eval "$(declare -f ubk_dconf_restore | sed '1s/^ubk_dconf_restore/_ubk_p5_dconf_restore/')"

# ubk_dconf_snapshot → the Phase 5 snapshot plus both file chooser settings
# directories (Quick Toggles' hidden files action writes them).
ubk_dconf_snapshot() {
    mkdir -p "$UBK_SNAP" && chmod 0700 "$UBK_SNAP" || return 1
    _ubk_p5_dconf_snapshot \
        && dconf dump /org/gtk/gtk4/settings/file-chooser/ > "$UBK_SNAP/ubk-dconf-fc4.ini" \
        && dconf dump /org/gtk/settings/file-chooser/ > "$UBK_SNAP/ubk-dconf-fc3.ini" \
        && echo "file chooser settings saved in $UBK_SNAP"
}

# ubk_dconf_restore → puts the whole snapshot back, then compares Ubikit's,
# GNOME Shell's and both file chooser directories with it (cmp prints any
# difference). Returns 1 if anything still differs.
ubk_dconf_restore() {
    local f status=0
    for f in ubk-dconf-fc4.ini ubk-dconf-fc3.ini; do
        if [[ ! -f "$UBK_SNAP/$f" ]]; then
            echo "no snapshot ($f); run ubk_dconf_snapshot first" >&2
            return 1
        fi
    done
    _ubk_p5_dconf_restore || status=1
    _ubk_dconf_sync /org/gtk/gtk4/settings/file-chooser/ "$UBK_SNAP/ubk-dconf-fc4.ini" || status=1
    _ubk_dconf_sync /org/gtk/settings/file-chooser/ "$UBK_SNAP/ubk-dconf-fc3.ini" || status=1
    dconf dump /io/github/furkan/Ubikit/ | cmp - "$UBK_SNAP/ubk-dconf-ubikit.ini" || status=1
    dconf dump /org/gnome/shell/ | cmp - "$UBK_SNAP/ubk-dconf-shell.ini" || status=1
    dconf dump /org/gtk/gtk4/settings/file-chooser/ | cmp - "$UBK_SNAP/ubk-dconf-fc4.ini" || status=1
    dconf dump /org/gtk/settings/file-chooser/ | cmp - "$UBK_SNAP/ubk-dconf-fc3.ini" || status=1
    if (( status )); then
        echo "dconf still differs from the snapshot" >&2
        return 1
    fi
    echo "file chooser settings restored"
}

# ubk_trash_count → the number of items in the Trash
ubk_trash_count() {
    gio info -a trash::item-count trash:/// | awk '$1 == "trash::item-count:" { print $2 }'
}

# ubk_trash_seed N → moves N small files to the Trash. It refuses, and
# touches nothing, unless the Trash is empty: the user empties their own
# Trash first. The files are made on the home file system, so they go to the
# home Trash (~/.local/share/Trash) and not to a tmpfs one.
ubk_trash_seed() {
    local n="${1:-}" count dir i
    if [[ ! "$n" =~ ^[1-9][0-9]*$ ]]; then
        echo "usage: ubk_trash_seed N (N >= 1)" >&2
        return 1
    fi
    count="$(ubk_trash_count)"
    if [[ -z "$count" ]]; then
        echo "Could not read the Trash item count" >&2
        return 1
    fi
    if [[ "$count" != 0 ]]; then
        echo "Trash is not empty; empty it yourself first" >&2
        return 1
    fi
    dir="$UBK_SNAP/ubk-trash-seed"
    mkdir -p "$dir" || return 1
    for i in $(seq "$n"); do
        printf 'Ubikit acceptance file %d\n' "$i" > "$dir/ubk-trash-seed-$i.txt" || return 1
        gio trash "$dir/ubk-trash-seed-$i.txt" || return 1
    done
    rmdir "$dir" 2>/dev/null
    echo "$n files moved to the Trash"
}

# The scratchpad window flushes on SIGTERM; ubikitd's reload writes what is
# pending and then reads the file again. Nothing is asked if ubikitd is not
# running (the call would start it) or the feature is not installed.
_ubk_notes_settle() {
    pkill -x ubikit-scratchpad 2>/dev/null && sleep 1
    if pgrep -x ubikitd >/dev/null; then
        ubk_invoke scratchpad reload >/dev/null 2>&1 || true
    fi
}

# ubk_notes_backup → copies the scratchpad notes (with their permissions) to
# $UBK_SNAP. With no notes it records that, so the restore removes them.
ubk_notes_backup() {
    mkdir -p "$UBK_SNAP" && chmod 0700 "$UBK_SNAP" || return 1
    _ubk_notes_settle
    rm -rf "$UBK_NOTES_BACKUP" "$UBK_NOTES_NONE"
    if [[ -e "$UBK_NOTES" ]]; then
        cp -a "$UBK_NOTES" "$UBK_NOTES_BACKUP" || return 1
        echo "scratchpad notes saved in $UBK_NOTES_BACKUP"
    else
        : > "$UBK_NOTES_NONE"
        echo "there were no scratchpad notes; the restore will remove any"
    fi
}

# ubk_notes_restore → puts the notes back as they were at ubk_notes_backup
# (removes them if there were none) and lets ubikitd read them again.
ubk_notes_restore() {
    if [[ ! -e "$UBK_NOTES_BACKUP" && ! -e "$UBK_NOTES_NONE" ]]; then
        echo "no notes backup; run ubk_notes_backup first" >&2
        return 1
    fi
    _ubk_notes_settle
    rm -rf "$UBK_NOTES" || return 1
    if [[ -e "$UBK_NOTES_BACKUP" ]]; then
        cp -a "$UBK_NOTES_BACKUP" "$UBK_NOTES" || return 1
    fi
    if pgrep -x ubikitd >/dev/null; then
        ubk_invoke scratchpad reload >/dev/null 2>&1 || true
    fi
    echo "scratchpad notes restored"
}
