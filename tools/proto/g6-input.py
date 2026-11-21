#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthetic input for the isolated g6-headless.sh shell only (Phase 6 §4.1/§4.2).

Uses a Mutter org.gnome.Mutter.RemoteDesktop session (virtual keyboard and
pointer) plus an org.gnome.Mutter.ScreenCast RecordMonitor stream for
absolute pointer motion.

Guard: exits with status 2 without sending anything unless UBK_PROTO_WORK is
set and DBUS_SESSION_BUS_ADDRESS equals the value in $UBK_PROTO_WORK/env.sh,
so synthetic input can never reach the real session.

  g6-input.py key <keysym>[+<keysym>...]   chord: press in order, release reversed
  g6-input.py hold <keysym> <ms>
  g6-input.py type <text>
  g6-input.py move <x> <y>
  g6-input.py click <x> <y> [left|right]
  g6-input.py dclick <x> <y>
  g6-input.py drag <x1> <y1> <x2> <y2>
  g6-input.py scroll <x> <y> <steps>      positive steps scroll down
  g6-input.py keepalive <seconds>         hold one session's keyboard and pointer
      open (run it in the background, before any lock: it taps Shift once).
      The headless seat has no real devices, so without it every command adds
      and removes the seat's keyboard/pointer capability: Wayland clients drop
      the first key and never get pointer events, Xwayland's devices float
"""
import ctypes
import os
import re
import shlex
import sys
import time

BTN = {"left": 0x110, "right": 0x111}
STEP_S = 0.02


def die(code, msg):
    print("g6-input: " + msg, file=sys.stderr)
    sys.exit(code)


def guard():
    work = os.environ.get("UBK_PROTO_WORK")
    addr = os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    if not work or not addr:
        die(2, "refusing: UBK_PROTO_WORK or DBUS_SESSION_BUS_ADDRESS is not set")
    try:
        with open(os.path.join(work, "env.sh"), encoding="utf-8") as f:
            text = f.read()
    except OSError as e:
        die(2, "refusing: cannot read $UBK_PROTO_WORK/env.sh (%s)" % e.strerror)
    expected = None
    for line in text.splitlines():
        for word in shlex.split(line):
            if word.startswith("DBUS_SESSION_BUS_ADDRESS="):
                expected = word.split("=", 1)[1]
    if not expected or expected != addr:
        die(2, "refusing: DBUS_SESSION_BUS_ADDRESS does not match $UBK_PROTO_WORK/env.sh")


def keysym(name):
    xkb = ctypes.CDLL("libxkbcommon.so.0")
    xkb.xkb_keysym_from_name.restype = ctypes.c_uint32
    xkb.xkb_keysym_from_name.argtypes = [ctypes.c_char_p, ctypes.c_int]
    sym = xkb.xkb_keysym_from_name(name.encode(), 0)
    if sym == 0:
        die(64, "unknown keysym: " + name)
    return sym


def char_keysym(ch):
    xkb = ctypes.CDLL("libxkbcommon.so.0")
    xkb.xkb_utf32_to_keysym.restype = ctypes.c_uint32
    xkb.xkb_utf32_to_keysym.argtypes = [ctypes.c_uint32]
    sym = xkb.xkb_utf32_to_keysym(ord(ch))
    if sym == 0:
        die(64, "no keysym for character U+%04X" % ord(ch))
    return sym


class Session:
    def __init__(self, pointer):
        from gi.repository import Gio, GLib

        self.GLib = GLib
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        rd_path = self._call("org.gnome.Mutter.RemoteDesktop", "/org/gnome/Mutter/RemoteDesktop",
                             "org.gnome.Mutter.RemoteDesktop", "CreateSession", None)[0]
        self.rd = rd_path
        self.stream = None
        if pointer:
            sid = self._call("org.gnome.Mutter.RemoteDesktop", rd_path,
                             "org.freedesktop.DBus.Properties", "Get",
                             GLib.Variant("(ss)", ("org.gnome.Mutter.RemoteDesktop.Session",
                                                   "SessionId")))[0]
            sc_path = self._call("org.gnome.Mutter.ScreenCast", "/org/gnome/Mutter/ScreenCast",
                                 "org.gnome.Mutter.ScreenCast", "CreateSession",
                                 GLib.Variant("(a{sv})", ({"remote-desktop-session-id":
                                                           GLib.Variant("s", sid)},)))[0]
            self.stream = self._call("org.gnome.Mutter.ScreenCast", sc_path,
                                     "org.gnome.Mutter.ScreenCast.Session", "RecordMonitor",
                                     GLib.Variant("(sa{sv})", ("", {})))[0]
        self._rd("Start")
        time.sleep(0.5)

    def _call(self, dest, path, iface, method, params):
        reply = self.bus.call_sync(dest, path, iface, method, params, None, 0, 5000, None)
        return reply.unpack() if reply is not None else ()

    def _rd(self, method, fmt=None, *args):
        params = self.GLib.Variant(fmt, args) if fmt else None
        self._call("org.gnome.Mutter.RemoteDesktop", self.rd,
                   "org.gnome.Mutter.RemoteDesktop.Session", method, params)

    def sym(self, sym, pressed):
        self._rd("NotifyKeyboardKeysym", "(ub)", sym, pressed)
        time.sleep(STEP_S)

    def move(self, x, y):
        self._rd("NotifyPointerMotionAbsolute", "(sdd)", self.stream, float(x), float(y))
        time.sleep(STEP_S)

    def rel(self, dx, dy):
        self._rd("NotifyPointerMotionRelative", "(dd)", float(dx), float(dy))
        time.sleep(STEP_S)

    def button(self, name, pressed):
        self._rd("NotifyPointerButton", "(ib)", BTN[name], pressed)
        time.sleep(STEP_S)

    def scroll(self, steps):
        self._rd("NotifyPointerAxisDiscrete", "(ui)", 0, steps)
        time.sleep(STEP_S)

    def stop(self):
        time.sleep(0.1)
        try:
            self._rd("Stop")
        except Exception:  # the session may already be gone
            pass


def run(argv):
    if not argv:
        die(64, __doc__.strip())
    cmd, args = argv[0], argv[1:]
    nums = lambda n: [int(a) for a in args[:n]]  # noqa: E731
    spec = {"key": 1, "hold": 2, "type": 1, "move": 2, "click": 2, "dclick": 2,
            "drag": 4, "scroll": 3, "keepalive": 1}
    if cmd not in spec or len(args) < spec[cmd]:
        die(64, "bad command; see --help")
    if cmd in ("move", "click", "dclick", "drag", "scroll", "keepalive") and \
            not all(re.fullmatch(r"-?\d+", a) for a in args[:spec[cmd]]):
        die(64, "coordinates and steps must be integers")
    if cmd == "click" and len(args) > 2 and args[2] not in BTN:
        die(64, "button must be left or right")

    guard()
    s = Session(pointer=cmd not in ("key", "hold", "type"))
    try:
        if cmd == "key":
            syms = [keysym(k) for k in args[0].split("+")]
            for k in syms:
                s.sym(k, True)
            for k in reversed(syms):
                s.sym(k, False)
        elif cmd == "hold":
            k = keysym(args[0])
            s.sym(k, True)
            time.sleep(int(args[1]) / 1000)
            s.sym(k, False)
        elif cmd == "type":
            for ch in args[0]:
                k = char_keysym(ch)
                s.sym(k, True)
                s.sym(k, False)
        elif cmd == "move":
            s.move(*nums(2))
        elif cmd in ("click", "dclick"):
            x, y = nums(2)
            name = args[2] if cmd == "click" and len(args) > 2 else "left"
            s.move(x, y)
            for _ in range(2 if cmd == "dclick" else 1):
                s.button(name, True)
                s.button(name, False)
        elif cmd == "drag":
            x1, y1, x2, y2 = nums(4)
            s.move(x1, y1)
            s.button("left", True)
            for i in range(1, 11):
                s.move(x1 + (x2 - x1) * i / 10, y1 + (y2 - y1) * i / 10)
            s.button("left", False)
        elif cmd == "keepalive":
            # Mutter creates a session's virtual devices on first use: a Shift
            # tap and a zero relative motion make the keyboard and pointer exist.
            s.sym(keysym("Shift_L"), True)
            s.sym(keysym("Shift_L"), False)
            s.rel(0, 0)
            end = time.monotonic() + min(int(args[0]), 3600)
            while time.monotonic() < end and not s.bus.is_closed():
                s.GLib.MainContext.default().iteration(False)
                time.sleep(0.5)
        elif cmd == "scroll":
            x, y, steps = nums(3)
            s.move(x, y)
            step = 1 if steps > 0 else -1
            for _ in range(abs(steps)):
                s.scroll(step)
    finally:
        s.stop()


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] in ("-h", "--help"):
        print(__doc__.strip())
        sys.exit(0)
    run(sys.argv[1:])
