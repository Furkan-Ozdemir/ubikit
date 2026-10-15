#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds a synthetic type 2 AppImage that is never run: a 1 KiB ELF stub
# (AI\x02 marker, section header table ending at byte 1024) + a squashfs
# with test.desktop, test.png and .DirIcon. --electron adds chrome-sandbox.
# Usage: make-test-appimage.sh OUTDIR [--electron] → prints OUTDIR/Test.AppImage
set -euo pipefail

out="${1:?usage: make-test-appimage.sh OUTDIR [--electron]}"
electron=0
if [[ "${2:-}" == "--electron" ]]; then
    electron=1
fi
if ! command -v mksquashfs >/dev/null 2>&1; then
    echo "mksquashfs not found (squashfs-tools); skipping" >&2
    exit 77
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "python3 not found; skipping" >&2
    exit 77
fi
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
root="$work/root"
mkdir -p "$root"

cat > "$root/test.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Ubikit Test
Name[tr]=Ubikit Deneme
Comment=Ubikit test AppImage
Exec=AppRun %U
Icon=test
Categories=Utility;
Actions=second;
X-AppImage-Version=1.0

[Desktop Action second]
Name=Second Window
Exec=AppRun --second
EOF
printf '#!/bin/sh\necho "ubikit test AppImage"\n' > "$root/AppRun"
chmod 0755 "$root/AppRun"
# A 1×1 PNG.
base64 -d > "$root/test.png" <<'EOF'
iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==
EOF
ln -s test.png "$root/.DirIcon"
if (( electron )); then
    : > "$root/chrome-sandbox"
fi

mksquashfs "$root" "$work/fs.squashfs" -quiet -noappend -all-root -comp gzip >/dev/null

python3 - "$work/stub" <<'PY'
import struct, sys
header = bytearray(64)
header[0:4] = b"\x7fELF"
header[4] = 2          # ELFCLASS64
header[5] = 1          # little-endian
header[6] = 1          # EV_CURRENT
header[8:11] = b"AI\x02"
struct.pack_into("<HHI", header, 16, 2, 0x3E, 1)      # e_type, e_machine, e_version
struct.pack_into("<QQQ", header, 24, 0, 0, 64)        # e_entry, e_phoff, e_shoff
struct.pack_into("<IHHHHHH", header, 48, 0, 64, 56, 0, 64, 15, 0)
stub = bytes(header) + bytes(1024 - len(header))       # 64 + 15 × 64 = 1024
open(sys.argv[1], "wb").write(stub)
PY

cat "$work/stub" "$work/fs.squashfs" > "$out/Test.AppImage"
chmod 0644 "$out/Test.AppImage"
echo "$out/Test.AppImage"
