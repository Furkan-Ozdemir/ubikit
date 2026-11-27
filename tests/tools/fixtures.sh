# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 6 acceptance run (spec §23). Source it:
#   . tests/tools/fixtures.sh
# It brings in the Phase 5 helpers (and through them ubk_invoke and
# ubk_state). Every acceptance session starts with ubk_dconf_snapshot and
# ubk_notes_backup and ends with ubk_dconf_restore and ubk_notes_restore.
#
# The acceptance run logs out and back in, and without lingering
# $XDG_RUNTIME_DIR is wiped at logout, so the snapshots live in a persistent
# private directory instead. Set UBK_SNAP before sourcing to use another one
# (on the home file system: ubk_trash_seed makes its files there).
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

# A running scratchpad window saves its last text on SIGTERM and may take up
# to 3 s for it (TERM_GRACE_MS). Wait until it is gone; never touch the notes
# while it runs.
# The kernel cuts process names to 15 characters ("ubikit-scratchp"), so
# -x never matches; the command's first word is matched instead.
UBK_SCRATCHPAD_RE='^([^ ]*/)?ubikit-scratchpad( |$)'
_ubk_scratchpad_close() {
    local i
    pgrep -u "$(id -u)" -f "$UBK_SCRATCHPAD_RE" >/dev/null || return 0
    echo "closing the scratchpad window so it saves its notes"
    pkill -u "$(id -u)" -f "$UBK_SCRATCHPAD_RE"
    for i in $(seq 50); do
        pgrep -u "$(id -u)" -f "$UBK_SCRATCHPAD_RE" >/dev/null || return 0
        sleep 0.2
    done
    echo "ubikit-scratchpad is still running after 10 s; the notes were not touched" >&2
    return 1
}

# ubikitd's reload writes what is pending and reads the file again. It is
# asked only when the scratchpad feature runs (a call would start ubikitd,
# and a stopped feature holds no notes).
_ubk_notes_reload() {
    pgrep -x -u "$(id -u)" ubikitd >/dev/null || return 0
    [[ "$(ubk_state scratchpad 2>/dev/null | jq -r '.status // empty' 2>/dev/null)" == running ]] || return 0
    if ! ubk_invoke scratchpad reload >/dev/null; then
        echo "ubikitd could not reload the scratchpad notes; restart it: systemctl --user restart ubikitd.service" >&2
        return 1
    fi
}

# The backup (or the no-notes marker), whichever exists.
_ubk_notes_backup_path() {
    if [[ -e "$UBK_NOTES_BACKUP" ]]; then
        echo "$UBK_NOTES_BACKUP"
    elif [[ -e "$UBK_NOTES_NONE" ]]; then
        echo "$UBK_NOTES_NONE"
    fi
}

# _ubk_notes_backup_retire SUFFIX → moves the backup aside under a dated
# name (SUFFIX-<unix time>.<ns>); backups are never deleted.
_ubk_notes_backup_retire() {
    local old new
    old="$(_ubk_notes_backup_path)"
    [[ -n "$old" ]] || return 0
    new="$old.$1-$(date +%s.%N)"
    mv -T "$old" "$new" && echo "the backup is kept as $new"
}

# ubk_notes_backup [--force] → copies the scratchpad notes (with their
# permissions) to $UBK_SNAP. With no notes it records that, so the restore
# removes them. An earlier backup that was not restored yet is kept unless
# --force is given (then it is moved aside, not deleted), so a second run
# cannot replace the user's notes with acceptance data.
ubk_notes_backup() {
    local old
    old="$(_ubk_notes_backup_path)"
    if [[ -n "$old" && "${1:-}" != --force ]]; then
        echo "an earlier backup from $(date -d "@$(stat -c %Y "$old")" '+%F %T') exists; pass --force to replace it" >&2
        return 1
    fi
    mkdir -p "$UBK_SNAP" && chmod 0700 "$UBK_SNAP" || return 1
    _ubk_scratchpad_close || return 1
    _ubk_notes_reload || return 1
    _ubk_notes_backup_retire replaced || return 1
    if [[ -e "$UBK_NOTES" ]]; then
        cp -a "$UBK_NOTES" "$UBK_NOTES_BACKUP" || return 1
        echo "scratchpad notes saved in $UBK_NOTES_BACKUP"
    else
        : > "$UBK_NOTES_NONE"
        echo "there were no scratchpad notes; the restore will remove any"
    fi
}

# ubk_notes_restore → puts the notes back as they were at ubk_notes_backup
# (removes them if there were none), moves the backup aside so the next
# ubk_notes_backup starts fresh, and lets ubikitd read the notes again.
ubk_notes_restore() {
    if [[ -z "$(_ubk_notes_backup_path)" ]]; then
        echo "no notes backup; run ubk_notes_backup first" >&2
        return 1
    fi
    _ubk_scratchpad_close || return 1
    _ubk_notes_reload || return 1
    rm -rf "$UBK_NOTES" || return 1
    if [[ -e "$UBK_NOTES_BACKUP" ]]; then
        cp -a "$UBK_NOTES_BACKUP" "$UBK_NOTES" || return 1
    fi
    echo "scratchpad notes restored"
    _ubk_notes_backup_retire restored || return 1
    _ubk_notes_reload
}
