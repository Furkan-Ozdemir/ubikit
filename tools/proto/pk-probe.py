#!/usr/bin/python3 -I
# SPDX-License-Identifier: GPL-3.0-or-later
"""Gate G1 (Phase 8 spec §4.1): a read-only PackageKit probe.

  pk-probe.py snapshot FILE   no-change evidence (§4 intro) written to FILE
  pk-probe.py compare A B     exit 0 iff the two snapshots show no change
  pk-probe.py g1              JSON report of criteria 1-4 on stdout

Every PackageKit call goes through call(), which refuses any method outside
ALLOWED with SystemExit(2) and sends SetHints(["interactive=false",
"locale=C"]) before each transaction, so no authorization prompt can open.
No transaction flags are ever passed and the cache is never refreshed.
snapd is asked only the two GET requests in SNAPD_ALLOWED.
"""

import ctypes
import hashlib
import json
import os
import re
import socket
import subprocess
import sys

from gi.repository import Gio, GLib

PK_NAME = "org.freedesktop.PackageKit"
PK_PATH = "/org/freedesktop/PackageKit"
PK_MANAGER = "org.freedesktop.PackageKit"
PK_TRANSACTION = "org.freedesktop.PackageKit.Transaction"

ALLOWED = {
    "GetPackages",
    "SearchNames",
    "Resolve",
    "GetDetails",
    "GetUpdates",
    "GetUpdateDetail",
    "GetTimeSinceAction",
}
MANAGER_PROPERTIES = ("BackendName", "Roles", "Filters")
HINTS = ["interactive=false", "locale=C"]
TRANSACTION_TIMEOUT_S = 180

SNAPD_SOCKET = "/run/snapd.socket"
SNAPD_ALLOWED = {"/v2/snaps?select=all", "/v2/changes?select=all"}
SNAPD_BODY_CAP = 16 * 1024 * 1024
SNAPD_TIMEOUT_S = 10

# pk-enum.h (PackageKit 1.2.8); g1 cross-checks them with the library.
FILTER_NONE = 1 << 1
FILTER_INSTALLED = 1 << 2
FILTER_NOT_INSTALLED = 1 << 3
FILTER_NOT_DEVEL = 1 << 5
FILTER_GUI = 1 << 6
FILTER_NEWEST = 1 << 16
FILTER_ARCH = 1 << 18
FILTER_APPLICATION = 1 << 24
INFO_INSTALLED = 1
INFO_AVAILABLE = 2
ROLE_REFRESH = 13
EXIT_SUCCESS = 1
ERROR_NOT_AUTHORIZED = 48  # pk_error_enum_from_string("not-authorized")

EXPECTED_ENUMS = {
    "filter": {"none": 1, "installed": 2, "~installed": 3, "~devel": 5, "gui": 6,
               "newest": 16, "arch": 18, "application": 24},
    "info": {"installed": 1, "available": 2, "low": 3, "enhancement": 4, "normal": 5,
             "bugfix": 6, "important": 7, "security": 8, "blocked": 9},
    "role": {"refresh-cache": 13},
}
PK_LIBRARY = "/usr/lib/x86_64-linux-gnu/libpackagekit-glib2.so.18"
G1_TERMS = ("gimp", "inkscape", "vlc")
NOISE = re.compile(r"^lib|-dev$|-common$|-data$")


def log(msg):
    print(f"pk-probe: {msg}", file=sys.stderr, flush=True)


_bus = None
TRANSACTIONS = []


def system_bus():
    global _bus
    if _bus is None:
        _bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
    return _bus


def manager_property(name):
    if name not in MANAGER_PROPERTIES:
        raise SystemExit(2)
    reply = system_bus().call_sync(
        PK_NAME, PK_PATH, "org.freedesktop.DBus.Properties", "Get",
        GLib.Variant("(ss)", (PK_MANAGER, name)), GLib.VariantType("(v)"),
        Gio.DBusCallFlags.NONE, 30_000, None)
    return reply.unpack()[0]


def call(method, *args):
    """The only way this probe talks to PackageKit."""
    if method not in ALLOWED:
        log(f"refused: {method} is not a read-only method")
        raise SystemExit(2)
    bus = system_bus()
    if method == "GetTimeSinceAction":
        reply = bus.call_sync(PK_NAME, PK_PATH, PK_MANAGER, method,
                              GLib.Variant("(u)", args), GLib.VariantType("(u)"),
                              Gio.DBusCallFlags.NONE, 30_000, None)
        return reply.unpack()[0]
    signatures = {
        "GetPackages": "(t)",
        "SearchNames": "(tas)",
        "Resolve": "(tas)",
        "GetDetails": "(as)",
        "GetUpdates": "(t)",
        "GetUpdateDetail": "(as)",
    }
    (tid,) = bus.call_sync(PK_NAME, PK_PATH, PK_MANAGER, "CreateTransaction", None,
                           GLib.VariantType("(o)"), Gio.DBusCallFlags.NONE, 30_000,
                           None).unpack()
    result = {"packages": [], "details": [], "update_details": [], "errors": [],
              "exit": None, "runtime_ms": None, "timed_out": False}
    loop = GLib.MainLoop()

    def on_signal(_conn, _sender, _path, _iface, name, params):
        values = params.unpack()
        if name == "Package":
            result["packages"].append(tuple(values))
        elif name == "Packages":
            result["packages"].extend(tuple(p) for p in values[0])
        elif name == "Details":
            result["details"].append(values[0])
        elif name == "UpdateDetail":
            result["update_details"].append(tuple(values))
        elif name == "UpdateDetails":
            result["update_details"].extend(tuple(d) for d in values[0])
        elif name == "ErrorCode":
            result["errors"].append({"code": values[0], "details": values[1]})
        elif name == "Finished":
            result["exit"], result["runtime_ms"] = values
            loop.quit()

    def on_timeout():
        result["timed_out"] = True
        loop.quit()
        return GLib.SOURCE_REMOVE

    sub = bus.signal_subscribe(PK_NAME, PK_TRANSACTION, None, tid, None,
                               Gio.DBusSignalFlags.NONE, on_signal)
    timer = GLib.timeout_add_seconds(TRANSACTION_TIMEOUT_S, on_timeout)
    try:
        bus.call_sync(PK_NAME, tid, PK_TRANSACTION, "SetHints",
                      GLib.Variant("(as)", (HINTS,)), None, Gio.DBusCallFlags.NONE,
                      30_000, None)
        try:
            bus.call_sync(PK_NAME, tid, PK_TRANSACTION, method,
                          GLib.Variant(signatures[method], args), None,
                          Gio.DBusCallFlags.NONE, 30_000, None)
        except GLib.Error as err:
            result["errors"].append({"code": None, "details": f"D-Bus: {err.message}"})
        else:
            loop.run()
    finally:
        if not result["timed_out"]:
            GLib.source_remove(timer)
        bus.signal_unsubscribe(sub)
    TRANSACTIONS.append({"method": method, "exit": result["exit"],
                         "timed_out": result["timed_out"], "errors": result["errors"],
                         "runtime_ms": result["runtime_ms"]})
    log(f"{method}: {len(result['packages'])} packages, exit {result['exit']}, "
        f"errors {[e['code'] for e in result['errors']]}")
    return result


# --- package id helpers ----------------------------------------------------

def split_id(package_id):
    parts = package_id.split(";")
    while len(parts) < 4:
        parts.append("")
    return {"name": parts[0], "version": parts[1], "arch": parts[2], "data": parts[3]}


def rows(result):
    return [{"info": info, **split_id(pid)} for info, pid, _summary in result["packages"]]


def outcome(result):
    return {"exit": result["exit"], "timed_out": result["timed_out"],
            "errors": result["errors"], "count": len(result["packages"])}


def histogram(values, top=40):
    counts = {}
    for v in values:
        counts[v] = counts.get(v, 0) + 1
    ordered = sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))
    return {"distinct": len(counts), "top": [{"value": v, "count": c} for v, c in ordered[:top]]}


def per_name(found):
    names = {}
    for r in found:
        names.setdefault(r["name"], []).append(r)
    return names


def jsonable(value):
    if isinstance(value, dict):
        return {k: jsonable(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [jsonable(v) for v in value]
    if isinstance(value, (str, int, float, bool)) or value is None:
        return value
    return str(value)


# --- criterion 1: enum values ------------------------------------------------

def enum_check():
    try:
        lib = ctypes.CDLL(PK_LIBRARY)
    except OSError as err:
        return {"error": str(err)}
    out = {}
    ok = True
    for kind, expected in EXPECTED_ENUMS.items():
        fn = getattr(lib, f"pk_{kind}_enum_from_string")
        fn.argtypes = [ctypes.c_char_p]
        fn.restype = ctypes.c_int
        got = {name: fn(name.encode()) for name in expected}
        out[kind] = got
        ok = ok and got == expected
    out["matches_pk_enum_h"] = ok
    return out


def criterion1():
    installed = call("SearchNames", FILTER_INSTALLED, ["bash"])
    available = call("SearchNames", FILTER_NOT_INSTALLED, ["bash"])
    newest = call("SearchNames", FILTER_NEWEST | FILTER_ARCH, ["bash"])
    ri, ra, rn = rows(installed), rows(available), rows(newest)
    multi = {n: len(v) for n, v in per_name(rn).items() if len(v) > 1}
    report = {
        "enum_check": enum_check(),
        "installed_bash": {**outcome(installed), "infos": sorted({r["info"] for r in ri}),
                           "rows": [f"{r['info']} {r['name']};{r['version']};{r['arch']};{r['data']}"
                                    for r in ri]},
        "not_installed_bash": {**outcome(available), "infos": sorted({r["info"] for r in ra}),
                               "names": sorted({r["name"] for r in ra})},
        "newest_arch_bash": {**outcome(newest), "names": len(per_name(rn)),
                             "names_with_several_rows": multi},
    }
    report["pass"] = (
        report["enum_check"].get("matches_pk_enum_h") is True
        and installed["exit"] == EXIT_SUCCESS and available["exit"] == EXIT_SUCCESS
        and newest["exit"] == EXIT_SUCCESS
        and bool(ri) and all(r["info"] == INFO_INSTALLED for r in ri)
        and all(r["info"] == INFO_AVAILABLE for r in ra)
        and bool(rn) and not multi)
    return report


# --- criterion 2: the application filter --------------------------------------

def criterion2(filters):
    report = {"filters": filters,
              "has_application": bool(filters & FILTER_APPLICATION),
              "has_gui": bool(filters & FILTER_GUI),
              "terms": {}}
    ok = report["has_application"]
    for term in G1_TERMS:
        apps = call("SearchNames", FILTER_APPLICATION | FILTER_NEWEST | FILTER_ARCH, [term])
        every = call("SearchNames", FILTER_NEWEST | FILTER_ARCH, [term])
        app_names = sorted({r["name"] for r in rows(apps)})
        all_names = sorted({r["name"] for r in rows(every)})
        app_noise = [n for n in app_names if NOISE.search(n)]
        all_noise = [n for n in all_names if NOISE.search(n)]
        report["terms"][term] = {
            "filtered": {**outcome(apps), "names": app_names, "noise": app_noise},
            "unfiltered": {**outcome(every), "names": len(all_names), "noise": len(all_noise)},
            "term_package_in_filtered": term in app_names,
        }
        ok = ok and apps["exit"] == EXIT_SUCCESS and bool(app_names) and not app_noise
    report["pass"] = ok
    return report


# --- criterion 3: the data field of package ids --------------------------------

def criterion3():
    installed = call("GetPackages", FILTER_INSTALLED)
    available = call("GetPackages", FILTER_NOT_INSTALLED | FILTER_NEWEST)
    resolve = call("Resolve", FILTER_NONE, ["bash", "hello"])
    updates = call("GetUpdates", FILTER_NONE)
    ri, ra, ru = rows(installed), rows(available), rows(updates)
    report = {
        "installed": {**outcome(installed), "data": histogram(r["data"] for r in ri)},
        "not_installed_newest": {**outcome(available), "data": histogram(r["data"] for r in ra)},
        "resolve_bash_hello": {**outcome(resolve),
                               "rows": [f"{r['info']} {r['name']};{r['version']};{r['arch']};{r['data']}"
                                        for r in rows(resolve)]},
        "updates": {**outcome(updates),
                    "infos": histogram(str(r["info"]) for r in ru),
                    "data": histogram(r["data"] for r in ru),
                    "sample": [f"{r['info']} {r['name']};{r['version']};{r['arch']};{r['data']}"
                               for r in ru[:10]]},
    }
    bash_ids = [pid for _i, pid, _s in resolve["packages"] if pid.startswith("bash;")]
    if bash_ids:
        details = call("GetDetails", bash_ids[:1])
        report["details_bash"] = {
            **outcome(details),
            "keys": sorted({k for d in details["details"] for k in d}),
            "sample": [{k: v for k, v in d.items() if k != "description"}
                       for d in details["details"][:1]],
        }
    if ru:
        ids = [pid for _i, pid, _s in updates["packages"][:5]]
        detail = call("GetUpdateDetail", ids)
        report["update_detail"] = {
            **outcome(detail),
            "rows": [{"package_id": d[0], "updates": d[1], "restart": d[6],
                      "update_text_len": len(d[7]), "changelog_len": len(d[8]),
                      "state": d[9], "issued": d[10], "updated": d[11]}
                     for d in detail["update_details"]],
        }
    return report


def criterion4(roles):
    seconds = call("GetTimeSinceAction", ROLE_REFRESH)
    return {"role_refresh_cache": ROLE_REFRESH,
            "roles_has_refresh_cache": bool(roles & (1 << ROLE_REFRESH)),
            "time_since_refresh_cache_s": seconds,
            "note": "4294967295 is -1 as u32"}


def g1():
    manager = {name: manager_property(name) for name in MANAGER_PROPERTIES}
    log(f"backend {manager['BackendName']}, filters {manager['Filters']:#x}")
    report = {"manager": manager,
              "hints": HINTS,
              "criterion1": criterion1(),
              "criterion2": criterion2(manager["Filters"]),
              "criterion3": criterion3(),
              "criterion4": criterion4(manager["Roles"])}
    report["transactions"] = TRANSACTIONS
    report["not_authorized_seen"] = any(
        e["code"] == ERROR_NOT_AUTHORIZED for t in TRANSACTIONS for e in t["errors"])
    json.dump(jsonable(report), sys.stdout, indent=2, sort_keys=True)
    print()


# --- no-change evidence (§4 intro) ----------------------------------------------

def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run_argv(argv):
    env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "LANGUAGE": ""}
    proc = subprocess.run(argv, env=env, capture_output=True, timeout=30, check=False)
    if len(proc.stdout) > 16 * 1024 * 1024:
        raise SystemExit("output over 16 MiB")
    return proc.returncode, proc.stdout


def snapd_get(path):
    if path not in SNAPD_ALLOWED:
        log(f"refused: GET {path}")
        raise SystemExit(2)
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(SNAPD_TIMEOUT_S)
    try:
        sock.connect(SNAPD_SOCKET)
        sock.sendall(f"GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
                     .encode())
        data = b""
        while True:
            chunk = sock.recv(65536)
            if not chunk:
                break
            data += chunk
            if len(data) > SNAPD_BODY_CAP + 65536:
                raise SystemExit("snapd body over 16 MiB")
    finally:
        sock.close()
    head, _, body = data.partition(b"\r\n\r\n")
    lines = head.decode("latin-1").split("\r\n")
    status = int(lines[0].split()[1])
    headers = {k.strip().lower(): v.strip() for k, _, v in
               (line.partition(":") for line in lines[1:])}
    if headers.get("transfer-encoding", "").lower() == "chunked":
        decoded = b""
        rest = body
        while rest:
            size_line, _, rest = rest.partition(b"\r\n")
            size = int(size_line.split(b";")[0], 16)
            if size == 0:
                break
            decoded += rest[:size]
            rest = rest[size + 2:]
        body = decoded
    elif "content-length" in headers:
        body = body[:int(headers["content-length"])]
    return status, body


def snapshot(path):
    code, ls_out = run_argv(["ls", "-l", "--time-style=full-iso",
                             "/var/lib/apt/lists", "/var/cache/apt/archives"])
    snaps_status, snaps_body = snapd_get("/v2/snaps?select=all")
    changes_status, changes_body = snapd_get("/v2/changes?select=all")
    snaps = json.loads(snaps_body).get("result", [])
    changes = json.loads(changes_body).get("result", [])
    data = {
        "evidence": {
            "dpkg_status_sha256": sha256_file("/var/lib/dpkg/status"),
            "apt_ls_sha256": hashlib.sha256(ls_out).hexdigest(),
            "apt_ls_exit": code,
            "snaps_status": snaps_status,
            "snaps_body_sha256": hashlib.sha256(snaps_body).hexdigest(),
            "changes_status": changes_status,
            "changes_count": len(changes),
        },
        "diagnostics": {
            "apt_ls": ls_out.decode("utf-8", "replace").splitlines(),
            "snaps": sorted(f"{s.get('name')} {s.get('revision')} {s.get('status')}"
                            for s in snaps),
        },
    }
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump(data, f, indent=2, sort_keys=True)
        f.write("\n")
    log(f"snapshot {path}: {json.dumps(data['evidence'], sort_keys=True)}")


def compare(a, b):
    with open(a) as fa, open(b) as fb:
        sa, sb = json.load(fa), json.load(fb)
    same = True
    for key in sorted(set(sa["evidence"]) | set(sb["evidence"])):
        va, vb = sa["evidence"].get(key), sb["evidence"].get(key)
        if va != vb:
            same = False
            print(f"changed: {key}: {va} -> {vb}")
    for key in ("apt_ls", "snaps"):
        la, lb = set(sa["diagnostics"][key]), set(sb["diagnostics"][key])
        for line in sorted(la - lb):
            print(f"{key} - {line}")
        for line in sorted(lb - la):
            print(f"{key} + {line}")
    print("unchanged" if same else "CHANGED")
    return 0 if same else 1


def main(argv):
    if len(argv) == 3 and argv[1] == "snapshot":
        snapshot(argv[2])
        return 0
    if len(argv) == 4 and argv[1] == "compare":
        return compare(argv[2], argv[3])
    if len(argv) == 2 and argv[1] == "g1":
        g1()
        return 0
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv))
