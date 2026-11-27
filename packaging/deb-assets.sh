#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Prepares system-wide (/usr) files under target/deb for cargo-deb.
set -euo pipefail
shopt -s nullglob

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/deb"
UUID="ubikit@furkan.github.io"
APP_ID="io.github.furkan.Ubikit"

render() { sed "s|@BINDIR@|/usr/bin|g" "$1" > "$2"; }

rm -rf "$OUT"
mkdir -p "$OUT/extension/icons"
render "$ROOT/data/io.github.furkan.Ubikit1.service.in" "$OUT/io.github.furkan.Ubikit1.service"
render "$ROOT/data/io.github.furkan.Ubikit.Shelf.service.in" "$OUT/io.github.furkan.Ubikit.Shelf.service"
render "$ROOT/data/io.github.furkan.Ubikit.Scratchpad.service.in" "$OUT/io.github.furkan.Ubikit.Scratchpad.service"
render "$ROOT/data/ubikitd.service.in" "$OUT/ubikitd.service"
desktop_in="$ROOT/data/$APP_ID.desktop.in"
if [[ -f "$ROOT/target/locale/$APP_ID.desktop.in" ]]; then
    desktop_in="$ROOT/target/locale/$APP_ID.desktop.in"
fi
render "$desktop_in" "$OUT/$APP_ID.desktop"
cp -r "$ROOT/extension/$UUID/." "$OUT/extension/"
cp "$ROOT/data/icons/ubikit-symbolic.svg" "$OUT/extension/icons/"
for mo in "$ROOT"/target/locale/*/LC_MESSAGES/ubikit.mo; do
    lang="$(basename "$(dirname "$(dirname "$mo")")")"
    install -Dm644 "$mo" "$OUT/extension/locale/$lang/LC_MESSAGES/ubikit.mo"
    install -Dm644 "$mo" "$OUT/locale/$lang/LC_MESSAGES/ubikit.mo"
done
mkdir -p "$OUT/helper"
for f in io.github.furkan.UbikitHelper1.service ubikit-helper.service; do
    sed "s|@LIBEXECDIR@|/usr/libexec/ubikit|g" "$ROOT/data/helper/$f.in" > "$OUT/helper/$f"
done
