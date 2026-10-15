# SPDX-License-Identifier: GPL-3.0-or-later
"""Ubikit's Files (Nautilus 4) extension: "Paste image from clipboard here",
"Add to Shelf" and "Install with Ubikit" (spec §11).

It runs inside Nautilus: no synchronous D-Bus call is ever made, every
callback catches its errors, and only new files are written.
"""
import gettext
import json
import os
import sys
import time

import gi

for _namespace, _version in (("Nautilus", "4.0"), ("Gtk", "4.0"), ("Gdk", "4.0")):
    try:
        gi.require_version(_namespace, _version)
    except ValueError:
        pass

from gi.repository import Gdk, Gio, GLib, GObject, Nautilus  # noqa: E402

EXTENSION_VERSION = 1
BUS_NAME = "io.github.furkan.Ubikit1"
OBJECT_PATH = "/io/github/furkan/Ubikit"
INTERFACE = "io.github.furkan.Ubikit1"
FEATURES = ("nautilus_cut_paste", "shelf", "package_installer")
MAX_PNG_BYTES = 64 << 20
IMAGE_MIMES = ("image/png", "image/jpeg", "image/webp", "image/bmp", "image/tiff", "image/gif")
FILE_MIMES = ("x-special/gnome-copied-files", "text/uri-list")


def _translation():
    for localedir in (os.path.expanduser("~/.local/share/locale"), "/usr/share/locale"):
        found = gettext.translation("ubikit", localedir, fallback=True)
        if type(found) is not gettext.NullTranslations:
            return found
    return gettext.NullTranslations()


_t = _translation()
_ = _t.gettext
ngettext = _t.ngettext


def _log(message):
    print(f"ubikit-nautilus: {message}", file=sys.stderr)


def unique_name(existing, name):
    """"name.png", then "name 2.png", "name 3.png"… (shared with Rust)."""
    taken = set(existing)
    if name not in taken:
        return name
    dot = name.rfind(".")
    stem, ext = (name[:dot], name[dot:]) if dot > 0 else (name, "")
    n = 2
    while f"{stem} {n}{ext}" in taken:
        n += 1
    return f"{stem} {n}{ext}"


def pasted_image_name(now, existing):
    return unique_name(existing, time.strftime(_("Pasted Image %Y-%m-%d %H-%M-%S"), now) + ".png")


def is_installable(name):
    lower = name.lower()
    return (lower.endswith(".deb") and len(lower) > 4) or (
        lower.endswith(".appimage") and len(lower) > 9)


def pastable_image(formats):
    """An image is on the clipboard and no file list (§11.2)."""
    image = any(f in IMAGE_MIMES for f in formats) or "GdkTexture" in formats
    files = any(f in FILE_MIMES for f in formats) or "GdkFileList" in formats
    return image and not files


def _running(state, feature):
    return state.get(feature, {}).get("status") == "running"


def menu_items_for(state, kind, *, folder_local_writable=False, clipboard_formats=(), files=()):
    items = []
    if kind == "background":
        if (_running(state, "nautilus_cut_paste") and folder_local_writable
                and pastable_image(list(clipboard_formats))):
            items.append("paste-image")
        return items
    files = list(files)
    local = bool(files) and all(f.get("path") for f in files)
    if local and _running(state, "nautilus_cut_paste") and _running(state, "shelf"):
        items.append("add-to-shelf")
    if (local and len(files) == 1 and _running(state, "package_installer")
            and is_installable(files[0].get("name", ""))):
        items.append("install")
    return items


class UbikitMenuProvider(GObject.GObject, Nautilus.MenuProvider):
    def __init__(self):
        super().__init__()
        self._states = {}
        self._proxy = None
        self._hello_sent = False
        try:
            Gio.DBusProxy.new_for_bus(
                Gio.BusType.SESSION,
                Gio.DBusProxyFlags.DO_NOT_AUTO_START | Gio.DBusProxyFlags.DO_NOT_LOAD_PROPERTIES,
                None, BUS_NAME, OBJECT_PATH, INTERFACE, None, self._on_proxy)
        except Exception as e:  # noqa: BLE001 - never break Nautilus
            _log(f"cannot reach the Ubikit service: {e}")

    # ---- service ------------------------------------------------------

    def _on_proxy(self, _source, result):
        try:
            self._proxy = Gio.DBusProxy.new_for_bus_finish(result)
            self._proxy.connect("g-signal", self._on_signal)
            self._proxy.connect("notify::g-name-owner", self._on_owner)
            self._fetch_all()
        except Exception as e:  # noqa: BLE001
            _log(f"cannot reach the Ubikit service: {e}")

    def _on_owner(self, proxy, _pspec):
        try:
            self._states = {}
            self._hello_sent = False
            if proxy.get_name_owner():
                self._fetch_all()
        except Exception as e:  # noqa: BLE001
            _log(e)

    def _fetch_all(self):
        for feature in FEATURES:
            self._proxy.call("GetState", GLib.Variant("(s)", (feature,)), Gio.DBusCallFlags.NONE,
                             -1, None, self._on_state_reply, feature)

    def _on_state_reply(self, proxy, result, feature):
        try:
            (text,) = proxy.call_finish(result).unpack()
            self._set_state(feature, text)
        except Exception as e:  # noqa: BLE001
            _log(f"GetState {feature}: {e}")

    def _on_signal(self, _proxy, _sender, signal, params):
        try:
            if signal == "FeatureStateChanged":
                feature, text = params.unpack()
                if feature in FEATURES:
                    self._set_state(feature, text)
        except Exception as e:  # noqa: BLE001
            _log(e)

    def _set_state(self, feature, text):
        self._states[feature] = json.loads(text)
        if feature == "nautilus_cut_paste" and _running(self._states, feature) and not self._hello_sent:
            self._hello_sent = True
            self._invoke("nautilus_cut_paste", "hello", {"version": EXTENSION_VERSION})

    def _invoke(self, feature, action, args, then=None):
        if self._proxy is None:
            return

        def done(proxy, result, _data):
            try:
                proxy.call_finish(result)
                if then is not None:
                    then()
            except Exception as e:  # noqa: BLE001
                _log(f"{feature}.{action}: {e}")

        self._proxy.call("Invoke", GLib.Variant("(sss)", (feature, action, json.dumps(args))),
                         Gio.DBusCallFlags.NONE, -1, None, done, None)

    # ---- menus ----------------------------------------------------------

    def get_background_items(self, current_folder):
        try:
            path = current_folder.get_location().get_path()
            writable = bool(path) and os.access(path, os.W_OK)
            formats = []
            display = Gdk.Display.get_default()
            if display is not None and writable:
                content = display.get_clipboard().get_formats()
                formats = list(content.get_mime_types() or []) + [t.name for t in content.get_gtypes() or []]
            ids = menu_items_for(self._states, "background", folder_local_writable=writable,
                                 clipboard_formats=formats)
            if "paste-image" not in ids:
                return []
            item = Nautilus.MenuItem(name="Ubikit::paste-image",
                                     label=_("Paste image from clipboard here"))
            item.connect("activate", self._paste_image, path)
            return [item]
        except Exception as e:  # noqa: BLE001
            _log(e)
            return []

    def get_file_items(self, files):
        try:
            entries = []
            for f in files:
                location = f.get_location()
                entries.append({"path": location.get_path() if location else None, "name": f.get_name()})
            ids = menu_items_for(self._states, "files", files=entries)
            items = []
            if "add-to-shelf" in ids:
                item = Nautilus.MenuItem(name="Ubikit::add-to-shelf", label=_("Add to Shelf"))
                item.connect("activate", self._add_to_shelf, [e["path"] for e in entries])
                items.append(item)
            if "install" in ids:
                item = Nautilus.MenuItem(name="Ubikit::install", label=_("Install with Ubikit"))
                item.connect("activate", self._install, entries[0]["path"])
                items.append(item)
            return items
        except Exception as e:  # noqa: BLE001
            _log(e)
            return []

    # ---- actions ----------------------------------------------------------

    def _add_to_shelf(self, _item, paths):
        try:
            items = [{"kind": "file", "path": p} for p in paths]
            self._invoke("shelf", "add", {"items": items},
                         then=lambda: self._invoke("shelf", "open", {"reason": "files"}))
        except Exception as e:  # noqa: BLE001
            _log(e)

    def _install(self, _item, path):
        try:
            self._invoke("package_installer", "request_install", {"path": path})
        except Exception as e:  # noqa: BLE001
            _log(e)

    def _paste_image(self, _item, folder):
        try:
            clipboard = Gdk.Display.get_default().get_clipboard()
            clipboard.read_texture_async(None, self._on_texture, folder)
        except Exception as e:  # noqa: BLE001
            self._fail(e)

    def _on_texture(self, clipboard, result, folder):
        try:
            texture = clipboard.read_texture_finish(result)
            if texture is None:
                raise RuntimeError(_("The clipboard has no image."))
            data = texture.save_to_png_bytes()
            if data.get_size() > MAX_PNG_BYTES:
                raise RuntimeError(_("The image is too large."))
            self._create(folder, data, os.listdir(folder), 0)
        except Exception as e:  # noqa: BLE001
            self._fail(e)

    def _create(self, folder, data, existing, attempt):
        name = pasted_image_name(time.localtime(), existing)
        target = Gio.File.new_for_path(os.path.join(folder, name))

        def created(file, result, _data):
            try:
                stream = file.create_finish(result)
            except GLib.Error as e:
                if e.matches(Gio.io_error_quark(), Gio.IOErrorEnum.EXISTS) and attempt < 20:
                    self._create(folder, data, existing + [name], attempt + 1)
                else:
                    self._fail(e)
                return
            except Exception as e:  # noqa: BLE001
                self._fail(e)
                return
            stream.write_all_async(data.get_data(), GLib.PRIORITY_DEFAULT, None, written, None)

        def written(stream, result, _data):
            try:
                stream.write_all_finish(result)
            except Exception as e:  # noqa: BLE001
                self._fail(e)
            stream.close_async(GLib.PRIORITY_DEFAULT, None, closed, None)

        def closed(stream, result, _data):
            try:
                stream.close_finish(result)
            except Exception as e:  # noqa: BLE001
                self._fail(e)

        try:
            target.create_async(Gio.FileCreateFlags.NONE, GLib.PRIORITY_DEFAULT, None, created, None)
        except Exception as e:  # noqa: BLE001
            self._fail(e)

    def _fail(self, error):
        _log(f"paste image: {error}")
        try:
            app = Gio.Application.get_default()
            if app is not None:
                note = Gio.Notification.new(_("Could not paste the image"))
                note.set_body(str(error))
                app.send_notification("ubikit-paste-image", note)
        except Exception as e:  # noqa: BLE001
            _log(e)
