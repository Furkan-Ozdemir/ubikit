#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the tests' tiny package: ubikit-test-pkg 1.0 (all), one README.
# Usage: make-test-deb.sh OUTDIR  → prints OUTDIR/ubikit-test-pkg_1.0_all.deb
# It only writes files; installing it is a manual acceptance step (spec §25).
set -euo pipefail

out="${1:?usage: make-test-deb.sh OUTDIR}"
if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "dpkg-deb not found; skipping" >&2
    exit 77
fi
mkdir -p "$out"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
umask 022
mkdir -p "$root/DEBIAN" "$root/usr/share/doc/ubikit-test-pkg"
printf 'Ubikit test package. Remove it with: sudo apt remove ubikit-test-pkg\n' \
    > "$root/usr/share/doc/ubikit-test-pkg/README"
cat > "$root/DEBIAN/control" <<'EOF'
Package: ubikit-test-pkg
Version: 1.0
Architecture: all
Maintainer: Ubikit Tests <tests@ubikit.invalid>
Installed-Size: 4
Section: misc
Priority: optional
Description: Ubikit test package
 A tiny package used by the Ubikit tests. It installs one README file.
EOF
dpkg-deb --root-owner-group --build "$root" "$out/ubikit-test-pkg_1.0_all.deb" >/dev/null
echo "$out/ubikit-test-pkg_1.0_all.deb"
