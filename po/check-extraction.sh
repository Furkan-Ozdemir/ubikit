#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# xgettext reads our Rust sources with its C lexer (gettext 0.21 has no Rust
# parser), so a lexer desync could silently drop a msgid. Verify that every
# gettext("...") / n_("...") / ngettext("...") literal in the Rust files of
# po/POTFILES, and the _("...") / ngettext("...") literals in the Python
# files, made it into po/ubikit.pot.
set -euo pipefail

cd "$(dirname "$0")/.."

exec python3 - po/POTFILES po/ubikit.pot <<'PY'
import re
import sys

ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", '"': '"', "'": "'", "\\": "\\"}


def unescape(text):
    def sub(m):
        esc = m.group(1)
        if esc.startswith("u{"):
            return chr(int(esc[2:-1], 16))
        return ESCAPES.get(esc, "\\" + esc)

    return re.sub(r"\\(u\{[0-9a-fA-F]+\}|.)", sub, text)


potfiles, pot = sys.argv[1:3]
lines = [line.strip() for line in open(potfiles, encoding="utf-8") if line.strip()]
rust_sources = [p for p in lines if p.endswith(".rs")]
python_sources = [p for p in lines if p.endswith(".py")]

msgids = set()
current = None
for line in open(pot, encoding="utf-8"):
    line = line.rstrip("\n")
    if line.startswith("msgid "):
        current = [line[6:]]
    elif current is not None and line.startswith('"'):
        current.append(line)
    elif current is not None:
        msgids.add("".join(unescape(part.strip()[1:-1]) for part in current))
        current = None
if current is not None:
    msgids.add("".join(unescape(part.strip()[1:-1]) for part in current))

rust_literal = re.compile(r'\b(?:gettext|n_|ngettext)\(\s*"((?:[^"\\]|\\.)*)"')
python_literal = re.compile(r'(?<![A-Za-z0-9_.])(?:_|ngettext)\(\s*"((?:[^"\\]|\\.)*)"')
missing = []
count = 0
for sources, literal in ((rust_sources, rust_literal), (python_sources, python_literal)):
    for path in sources:
        text = open(path, encoding="utf-8").read()
        for match in literal.finditer(text):
            count += 1
            value = unescape(match.group(1))
            if value not in msgids:
                line_no = text.count("\n", 0, match.start()) + 1
                missing.append(f"{path}:{line_no}: {value!r}")

if missing:
    print("check-extraction: strings missing from po/ubikit.pot:", file=sys.stderr)
    for entry in missing:
        print("  " + entry, file=sys.stderr)
    sys.exit(1)
print(f"check-extraction: {count} Rust and Python strings all present in po/ubikit.pot")
PY
