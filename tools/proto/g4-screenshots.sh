#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Gate G4 (Phase 8 spec §4.4): where gnome-shell saves a screenshot and what
# it names it. Read-only: it extracts screenshot.js from the shell library,
# reads four variables of the user's own gnome-shell environ, checks which
# gnome-shell.mo files exist, asks gettext(1) for the two msgids and counts
# (never names) the files at the top level of the screenshots folder. It never
# takes a screenshot, sends input or writes settings. A no-change fingerprint
# of the folder and the two dconf trees is taken at the start and the end.
set -u

LIB=/usr/lib/gnome-shell/libshell-14.so
JS=/org/gnome/shell/ui/screenshot.js

fail() {
    echo "g4: $*" >&2
    exit 1
}

# No-change evidence: the folder's top-level entries and the two dconf trees.
# A failing or empty dump stops the gate instead of hashing as "unchanged".
fingerprint() {
    shell_dump=$(dconf dump /org/gnome/shell/) || fail "dconf dump /org/gnome/shell/ failed"
    [ -n "$shell_dump" ] || fail "dconf dump /org/gnome/shell/ is empty; no-change cannot be shown"
    ubikit_dump=$(dconf dump /io/github/furkan/Ubikit/) || fail "dconf dump /io/github/furkan/Ubikit/ failed"
    [ -n "$ubikit_dump" ] || fail "dconf dump /io/github/furkan/Ubikit/ is empty; no-change cannot be shown"
    listing=
    if [ -d "$folder" ]; then
        listing=$(find "$folder" -mindepth 1 -maxdepth 1 -printf '%f/%s/%T@/%A@\n') || fail "cannot list the folder"
    fi
    printf '%s\n' "$listing" "$shell_dump" "$ubikit_dump" | sha256sum | cut -d' ' -f1
}

# The shell's message locale and folder name are resolved first (silently) so
# the "before" fingerprint is taken at the start of the gate.
pid=$(pgrep -o -u "$(id -u)" -x gnome-shell)
[ -n "$pid" ] || fail "gnome-shell: no process of uid $(id -u)"
env_of() {
    tr '\0' '\n' < "/proc/$pid/environ" | sed -n "s/^$1=//p" | head -n1
}
s_language=$(env_of LANGUAGE)
s_lc_all=$(env_of LC_ALL)
s_lc_messages=$(env_of LC_MESSAGES)
s_lang=$(env_of LANG)

# gettext(1) with the shell's own message locale: the same lookup the shell does.
lookup() {
    env -i PATH=/usr/bin:/bin LANGUAGE="$s_language" LC_ALL="$s_lc_all" \
        LC_MESSAGES="$s_lc_messages" LANG="$s_lang" TEXTDOMAIN=gnome-shell gettext "$1"
}
t_folder=$(lookup 'Screenshots')
t_name=$(lookup 'Screenshot from %s')
case $t_name in
*%s) prefix=${t_name%"%s"} ;;
*) prefix= ;;
esac
pictures=$(xdg-user-dir PICTURES 2>/dev/null)
[ -n "$pictures" ] || pictures=$HOME
folder="$pictures/$t_folder"

before=$(fingerprint) || exit 1
echo "fingerprint before: $before"

src=$(gresource extract "$LIB" "$JS" 2>/dev/null) || {
    echo "screenshot.js: cannot extract from $LIB"
    exit 1
}

echo "== criterion 1: screenshot.js"
missing=0
for item in "_('Screenshots')" "_('Screenshot from %s')" "'%Y-%m-%d %H-%M-%S'" "suffixes" ".png"; do
    if printf '%s\n' "$src" | grep -qF -- "$item"; then
        echo "present: $item"
    else
        echo "absent: $item"
        missing=$((missing + 1))
    fi
done
if printf '%s\n' "$src" | grep -qF -- 'yield `-${i}`'; then
    echo "present: suffix form -\${i}"
else
    echo "absent: suffix form -\${i}"
    missing=$((missing + 1))
fi

echo "== criterion 2: shell locale and gnome-shell.mo"
echo "LANGUAGE=$s_language"
echo "LC_ALL=$s_lc_all"
echo "LC_MESSAGES=$s_lc_messages"
echo "LANG=$s_lang"

locales=$(printf '%s\n' "$s_language" | tr ':' '\n'; printf '%s\n%s\n%s\n' "$s_lc_all" "$s_lc_messages" "$s_lang")
mo_found=0
for l in $(printf '%s\n' "$locales" | grep -v -e '^$' -e '^C$' -e '^C\.' -e '^POSIX$' | awk '!seen[$0]++'); do
    base=${l%%@*}
    base=${base%%.*}
    for c in $(printf '%s\n%s\n' "$base" "${base%%_*}" | awk '!seen[$0]++'); do
        for d in /usr/share/locale-langpack /usr/share/locale; do
            mo="$d/$c/LC_MESSAGES/gnome-shell.mo"
            if [ -e "$mo" ]; then
                echo "mo present: $mo"
                mo_found=$((mo_found + 1))
            else
                echo "mo absent: $mo"
            fi
        done
    done
done

echo "folder msgstr: $t_folder"
echo "name msgstr: $t_name"
echo "pattern: (\"$t_folder\", \"$prefix\")"

echo "== criterion 3: counts in the screenshots folder"
if [ ! -d "$folder" ]; then
    echo "folder: absent"
    matched=0
    other=0
elif [ -z "$prefix" ]; then
    echo "folder: present; name msgstr does not end in %s"
    matched=0
    other=$(find "$folder" -mindepth 1 -maxdepth 1 -type f -printf '.' | wc -c)
else
    echo "folder: present (XDG Pictures + translated folder)"
    re_prefix=$(printf '%s' "$prefix" | sed 's/[][\.*^$+?(){}|/]/\\&/g')
    re="^${re_prefix}[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}-[0-9]{2}-[0-9]{2}(-[1-9][0-9]*)?\\.png\$"
    total=$(find "$folder" -mindepth 1 -maxdepth 1 -type f -printf '.' | wc -c)
    matched=$(find "$folder" -mindepth 1 -maxdepth 1 -type f -printf '%f\0' | grep -zcE -- "$re")
    other=$((total - matched))
    subdirs=$(find "$folder" -mindepth 1 -maxdepth 1 ! -type f -printf '.' | wc -c)
    echo "non-files at top level: $subdirs"
fi
echo "matching: $matched"
echo "not matching: $other"
after=$(fingerprint) || exit 1
echo "fingerprint after: $after"
if [ "$before" = "$after" ]; then
    echo "unchanged: yes"
else
    echo "unchanged: no"
fi

echo "== summary"
echo "criterion 1: $([ "$missing" -eq 0 ] && echo pass || echo "fail ($missing absent)")"
echo "criterion 2: mo files present $mo_found; pattern (\"$t_folder\", \"$prefix\")"
echo "criterion 3: matching $matched, not matching $other"
echo "criterion 4: pending user (optional)"
