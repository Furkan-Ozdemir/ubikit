#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Clipboard helper for prototypes and acceptance (spec §22.6); not part of `make check`.

Opens a small GTK4 window; once it has focus it writes the requested content
to CLIPBOARD (or reads it with --read). A writer stays up to serve the
content until another owner takes the clipboard or 30 s pass.

  clip.py --text TEXT
  clip.py --html HTML TEXT
  clip.py --png FILE
  clip.py --files PATH...
  clip.py --secret TEXT        x-kde-passwordManagerHint: secret + the text
  clip.py --read               prints {"mimes": [...], "text": s|null, "html": s|null}

Exit code 0 on success, 1 on failure (no focus, unreadable file, read error).
"""

import argparse
import json
import pathlib
import sys

import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

TEXT_MIME = "text/plain;charset=utf-8"
READ_LIMIT = 4 * 1024 * 1024
LIFETIME_S = 30


def bytes_provider(mime, data):
    return Gdk.ContentProvider.new_for_bytes(mime, GLib.Bytes.new(data))


def uri_of(path):
    return pathlib.Path(path).resolve().as_uri()


def providers_for(args):
    """The (mime, bytes) pairs to offer, in preference order."""
    if args.text is not None:
        data = args.text.encode("utf-8")
        return [(TEXT_MIME, data), ("text/plain", data)]
    if args.html is not None:
        html, text = args.html
        return [("text/html", html.encode("utf-8")), (TEXT_MIME, text.encode("utf-8"))]
    if args.png is not None:
        return [("image/png", pathlib.Path(args.png).read_bytes())]
    if args.files is not None:
        uris = [uri_of(p) for p in args.files]
        copied = ("copy\n" + "\n".join(uris)).encode("utf-8")
        uri_list = ("\r\n".join(uris) + "\r\n").encode("utf-8")
        plain = "\n".join(str(pathlib.Path(p).resolve()) for p in args.files).encode("utf-8")
        return [
            ("x-special/gnome-copied-files", copied),
            ("text/uri-list", uri_list),
            (TEXT_MIME, plain),
        ]
    if args.secret is not None:
        return [("x-kde-passwordManagerHint", b"secret"), (TEXT_MIME, args.secret.encode("utf-8"))]
    return []


class ClipApp(Gtk.Application):
    def __init__(self, args):
        super().__init__(application_id=None, flags=Gio.ApplicationFlags.NON_UNIQUE)
        self.args = args
        self.status = 1
        self.done_action = False
        self.window = None

    def do_activate(self):
        self.window = Gtk.ApplicationWindow(application=self, title="Ubikit clip.py")
        self.window.set_default_size(240, 60)
        self.window.set_child(Gtk.Label(label="clip.py"))
        self.window.connect("notify::is-active", self.on_active)
        self.window.present()
        GLib.timeout_add_seconds(LIFETIME_S, self.on_timeout)

    def on_timeout(self):
        self.quit()
        return GLib.SOURCE_REMOVE

    def on_active(self, window, _pspec):
        if self.done_action or not window.is_active():
            return
        self.done_action = True
        clipboard = window.get_display().get_clipboard()
        if self.args.read:
            self.read(clipboard)
        else:
            self.write(clipboard)

    def write(self, clipboard):
        try:
            pairs = providers_for(self.args)
        except OSError as e:
            print(f"clip.py: {e}", file=sys.stderr)
            self.quit()
            return
        provider = Gdk.ContentProvider.new_union([bytes_provider(m, d) for m, d in pairs])
        if not clipboard.set_content(provider):
            print("clip.py: the clipboard refused the content", file=sys.stderr)
            self.quit()
            return
        self.status = 0
        clipboard.connect("changed", self.on_changed)

    def on_changed(self, clipboard):
        if not clipboard.is_local():
            self.quit()

    def read(self, clipboard):
        formats = clipboard.get_formats()
        mimes = list(formats.get_mime_types() or [])
        result = {"mimes": mimes, "text": None, "html": None}
        pending = []

        def finish():
            if pending:
                return
            print(json.dumps(result, ensure_ascii=False))
            sys.stdout.flush()
            self.status = 0
            self.quit()

        def read_mime(mime, key):
            pending.append(key)

            def on_read(cb, res):
                try:
                    stream, _ = cb.read_finish(res)
                    data = bytearray()
                    while len(data) <= READ_LIMIT:
                        chunk = stream.read_bytes(65536, None).get_data()
                        if not chunk:
                            break
                        data.extend(chunk)
                    result[key] = bytes(data).decode("utf-8", errors="replace")
                except GLib.Error as e:
                    print(f"clip.py: cannot read {mime}: {e.message}", file=sys.stderr)
                pending.remove(key)
                finish()

            clipboard.read_async([mime], GLib.PRIORITY_DEFAULT, None, on_read)

        for mime in (TEXT_MIME, "UTF8_STRING", "text/plain"):
            if mime in mimes:
                read_mime(mime, "text")
                break
        if "text/html" in mimes:
            read_mime("text/html", "html")
        finish()


def parse_args(argv):
    p = argparse.ArgumentParser(description="Ubikit clipboard helper")
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument("--text", metavar="TEXT")
    g.add_argument("--html", nargs=2, metavar=("HTML", "TEXT"))
    g.add_argument("--png", metavar="FILE")
    g.add_argument("--files", nargs="+", metavar="PATH")
    g.add_argument("--secret", metavar="TEXT")
    g.add_argument("--read", action="store_true")
    return p.parse_args(argv)


def main(argv):
    args = parse_args(argv)
    app = ClipApp(args)
    app.run([sys.argv[0]])
    return app.status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
