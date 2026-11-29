#!/usr/bin/python3 -I
# SPDX-License-Identifier: GPL-3.0-or-later
"""Gate G3 (Phase 8 spec §4.3): does snapd's interactive authorization work?

  snapd-auth.py snapshot FILE           no-change evidence written to FILE
  snapd-auth.py compare A B             exit 0 iff the two snapshots match
  snapd-auth.py step1                   the probe POST without the header
  snapd-auth.py step2 --i-am-the-user   the probe POST with X-Allow-Interaction;
                                        a polkit prompt opens: press Cancel
  snapd-auth.py step3 --i-am-the-user   the same; authenticate this time
  snapd-auth.py read                    read-only formats (counts, no names)

The only write request this script can send is POST /v2/snaps/<PROBE> with
the body {"action":"remove"}, PROBE being a fixed snap name that is not
installed; every step checks that first (GET answers 404 snap-not-found,
otherwise exit 2). exchange() refuses any other method, path or body with
exit 2 before a socket is opened, and the interaction header only goes on
that POST. step2 and step3 open a polkit prompt, so they run only with
--i-am-the-user from a terminal: they are the user's steps, never an
agent's. snapshot, step1 and read never open a prompt.
"""

import hashlib
import json
import os
import socket
import sys
import time

SNAPD_SOCKET = "/run/snapd.socket"
PROBE = "ubikit-nonexistent-probe"
PROBE_PATH = "/v2/snaps/" + PROBE
REMOVE_BODY = b'{"action":"remove"}'
SNAPS_ALL = "/v2/snaps?select=all"
CHANGES_ALL = "/v2/changes?select=all"
FIND_REFRESH = "/v2/find?select=refresh"
GET_ALLOWED = frozenset({SNAPS_ALL, CHANGES_ALL, PROBE_PATH, FIND_REFRESH})
USER_FLAG = "--i-am-the-user"

BODY_CAP = 16 * 1024 * 1024
HEAD_CAP = 64 * 1024
TIMEOUT_S = 10
STORE_TIMEOUT_S = 8
# A polkit prompt waits for the user; snapd answers when the dialog closes.
PROMPT_TIMEOUT_S = 180


def log(msg):
    print(f"snapd-auth: {msg}", file=sys.stderr)


def refuse(msg):
    log(f"refused: {msg}")
    raise SystemExit(2)


# --- HTTP/1.1 over the unix socket --------------------------------------------

def guard(method, path, body, interactive):
    """The offline guard: the whole set of requests this script may send."""
    if method == "GET":
        if path not in GET_ALLOWED or body is not None or interactive:
            refuse(f"GET {path}")
    elif method == "POST":
        if path != PROBE_PATH or body != REMOVE_BODY:
            refuse(f"POST {path} {body!r}")
    else:
        refuse(f"{method} {path}")


def build_request(method, path, body=None, interactive=False):
    guard(method, path, body, interactive)
    lines = [f"{method} {path} HTTP/1.1", "Host: localhost", "Connection: close"]
    if body is not None:
        lines += ["Content-Type: application/json", f"Content-Length: {len(body)}"]
    if interactive:
        lines.append("X-Allow-Interaction: true")
    return ("\r\n".join(lines) + "\r\n\r\n").encode("ascii") + (body or b"")


def decode_chunked(data):
    out = bytearray()
    rest = data
    while True:
        size_line, sep, rest = rest.partition(b"\r\n")
        if not sep:
            raise ValueError("truncated chunk size")
        size = int(size_line.split(b";")[0].strip(), 16)
        if size < 0:
            raise ValueError("negative chunk size")
        if size == 0:
            return bytes(out)
        if len(rest) < size + 2 or rest[size:size + 2] != b"\r\n":
            raise ValueError("truncated chunk")
        out += rest[:size]
        if len(out) > BODY_CAP:
            raise ValueError("body over 16 MiB")
        rest = rest[size + 2:]


def parse_response(data):
    """(status, headers, body) of one whole response; ValueError if malformed."""
    head, sep, body = data.partition(b"\r\n\r\n")
    if not sep:
        raise ValueError("no end of headers")
    if len(head) > HEAD_CAP:
        raise ValueError("headers over 64 KiB")
    lines = head.decode("latin-1").split("\r\n")
    parts = lines[0].split(" ", 2)
    if len(parts) < 2 or not parts[0].startswith("HTTP/1.") or not parts[1].isdigit():
        raise ValueError(f"bad status line {lines[0]!r}")
    status = int(parts[1])
    headers = {}
    for line in lines[1:]:
        name, colon, value = line.partition(":")
        if not colon:
            raise ValueError(f"bad header line {line!r}")
        headers[name.strip().lower()] = value.strip()
    if "chunked" in headers.get("transfer-encoding", "").lower():
        body = decode_chunked(body)
    elif "content-length" in headers:
        length = int(headers["content-length"])
        if length > BODY_CAP:
            raise ValueError("body over 16 MiB")
        if len(body) < length:
            raise ValueError("truncated body")
        body = body[:length]
    if len(body) > BODY_CAP:
        raise ValueError("body over 16 MiB")
    return status, headers, body


def exchange(method, path, body=None, interactive=False, timeout=TIMEOUT_S):
    """One request on its own connection: (status, parsed JSON reply)."""
    request = build_request(method, path, body, interactive)
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(timeout)
    try:
        sock.connect(SNAPD_SOCKET)
        sock.sendall(request)
        data = bytearray()
        while True:
            chunk = sock.recv(65536)
            if not chunk:
                break
            data += chunk
            if len(data) > BODY_CAP + HEAD_CAP:
                raise ValueError("response over 16 MiB")
    finally:
        sock.close()
    status, _headers, raw = parse_response(bytes(data))
    return status, json.loads(raw), raw


def kind_of(reply):
    result = reply.get("result")
    return result.get("kind") if isinstance(result, dict) else None


def message_of(reply):
    result = reply.get("result")
    return result.get("message") if isinstance(result, dict) else None


# --- steps ------------------------------------------------------------------------

def require_probe_absent():
    status, reply, _ = exchange("GET", PROBE_PATH)
    kind = kind_of(reply)
    if status != 404 or kind != "snap-not-found":
        log(f"GET {PROBE_PATH} answered {status} {kind}: the probe snap must not exist")
        raise SystemExit(2)
    log(f"GET {PROBE_PATH}: 404 snap-not-found (not installed)")


def probe_post(step, interactive, expect):
    require_probe_absent()
    started = time.monotonic()
    status, reply, _ = exchange("POST", PROBE_PATH, REMOVE_BODY, interactive=interactive,
                                timeout=PROMPT_TIMEOUT_S if interactive else TIMEOUT_S)
    out = {
        "step": step,
        "interaction_header": interactive,
        "status": status,
        "type": reply.get("type"),
        "kind": kind_of(reply),
        "message": message_of(reply),
        "elapsed_s": round(time.monotonic() - started, 2),
    }
    print(json.dumps(out, sort_keys=True))
    return 0 if status in expect else 1


def user_step(step, argv, what):
    if argv[2:] != [USER_FLAG]:
        refuse(f"{step} opens a polkit prompt; only the user runs it, as "
               f"'tools/proto/snapd-auth.py {step} {USER_FLAG}' in their own terminal")
    if not os.isatty(0):
        refuse(f"{step} needs a terminal (stdin is not a tty)")
    log(f"a polkit prompt will open: {what}")
    if step == "step2":
        return probe_post(step, True, (401, 403))
    return probe_post(step, True, (404,))


def snapshot(path):
    snaps_status, _snaps, snaps_raw = exchange("GET", SNAPS_ALL)
    changes_status, changes, _ = exchange("GET", CHANGES_ALL)
    result = changes.get("result")
    evidence = {
        "snaps_status": snaps_status,
        "snaps_body_sha256": hashlib.sha256(snaps_raw).hexdigest(),
        "changes_status": changes_status,
        "changes_count": len(result) if isinstance(result, list) else None,
    }
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump({"evidence": evidence}, f, indent=2, sort_keys=True)
        f.write("\n")
    log(f"snapshot {path}: {json.dumps(evidence, sort_keys=True)}")
    return 0


def compare(a, b):
    with open(a) as fa, open(b) as fb:
        ea, eb = json.load(fa)["evidence"], json.load(fb)["evidence"]
    same = True
    for key in sorted(set(ea) | set(eb)):
        if ea.get(key) != eb.get(key):
            same = False
            print(f"changed: {key}: {ea.get(key)} -> {eb.get(key)}")
    print("unchanged" if same else "CHANGED")
    return 0 if same else 1


def field_names(items):
    names = set()
    for item in items:
        if isinstance(item, dict):
            names.update(item)
    return sorted(names)


def read():
    """§4.3/4: formats only; numbers and field names instead of snap names."""
    status, reply, _ = exchange("GET", SNAPS_ALL)
    snaps = reply.get("result")
    snaps = snaps if isinstance(snaps, list) else []
    disabled = [s for s in snaps if isinstance(s, dict) and s.get("status") != "active"]
    find_status, find, _ = exchange("GET", FIND_REFRESH, timeout=STORE_TIMEOUT_S)
    found = find.get("result")
    out = {
        "snaps": {
            "status": status,
            "count": len(snaps),
            "fields": field_names(snaps),
            "statuses": sorted({str(s.get("status")) for s in snaps if isinstance(s, dict)}),
            "disabled": [{"status": s.get("status"), "revision": s.get("revision"),
                          "installed-size": s.get("installed-size")} for s in disabled],
        },
        "find_refresh": {
            "status": find_status,
            "type": find.get("type"),
            "result_type": type(found).__name__,
            "count": len(found) if isinstance(found, list) else None,
            "fields": field_names(found) if isinstance(found, list) else None,
            "kind": kind_of(find),
        },
    }
    print(json.dumps(out, indent=2, sort_keys=True))
    return 0


def main(argv):
    cmd = argv[1] if len(argv) > 1 else None
    if cmd in ("step1", "read") and len(argv) != 2:
        refuse(f"{cmd} takes no arguments (the snap name is fixed: {PROBE})")
    if cmd == "snapshot" and len(argv) == 3:
        return snapshot(argv[2])
    if cmd == "compare" and len(argv) == 4:
        return compare(argv[2], argv[3])
    if cmd == "step1" and len(argv) == 2:
        return probe_post("step1", False, (401, 403))
    if cmd == "step2":
        return user_step("step2", argv, "press Cancel")
    if cmd == "step3":
        return user_step("step3", argv, "authenticate")
    if cmd == "read" and len(argv) == 2:
        return read()
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv))
