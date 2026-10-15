# SPDX-License-Identifier: GPL-3.0-or-later
"""Unit tests of the pure helpers in data/nautilus/ubikit-nautilus.py.

gi.repository is stubbed, so neither Nautilus nor python3-nautilus is needed.
Run: python3 -m unittest discover -s tests/nautilus
"""
import importlib.util
import json
import os
import sys
import time
import types
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def load_extension():
    gi = types.ModuleType("gi")
    gi.require_version = lambda *args: None
    repo = types.ModuleType("gi.repository")

    class StubGObject:
        def __init__(self, *args, **kwargs):
            pass

    repo.GObject = types.SimpleNamespace(GObject=StubGObject)
    repo.Nautilus = types.SimpleNamespace(MenuProvider=type("MenuProvider", (), {}), MenuItem=object)
    repo.Gio = types.SimpleNamespace()
    repo.GLib = types.SimpleNamespace()
    repo.Gdk = types.SimpleNamespace()
    gi.repository = repo
    saved = {name: sys.modules.get(name) for name in ("gi", "gi.repository")}
    sys.modules["gi"] = gi
    sys.modules["gi.repository"] = repo
    try:
        path = os.path.join(ROOT, "data", "nautilus", "ubikit-nautilus.py")
        spec = importlib.util.spec_from_file_location("ubikit_nautilus", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module
    finally:
        for name, old in saved.items():
            if old is None:
                sys.modules.pop(name, None)
            else:
                sys.modules[name] = old


EXT = load_extension()


def vectors(name):
    with open(os.path.join(ROOT, "tests", "vectors", name), encoding="utf-8") as f:
        return json.load(f)


RUNNING = {"status": "running"}
STOPPED = {"status": "stopped"}


class UniqueNames(unittest.TestCase):
    def test_shared_vectors(self):
        for case in vectors("unique-names.json"):
            with self.subTest(case=case):
                self.assertEqual(EXT.unique_name(case["existing"], case["name"]), case["expected"])


class PastedImageNames(unittest.TestCase):
    NOW = time.struct_time((2026, 10, 14, 15, 30, 12, 1, 287, 0))

    def test_english_without_a_translation(self):
        self.assertEqual(EXT.pasted_image_name(self.NOW, []), "Pasted Image 2026-10-14 15-30-12.png")

    def test_taken_names_get_a_number(self):
        taken = ["Pasted Image 2026-10-14 15-30-12.png", "Pasted Image 2026-10-14 15-30-12 2.png"]
        self.assertEqual(EXT.pasted_image_name(self.NOW, taken), "Pasted Image 2026-10-14 15-30-12 3.png")


class Installable(unittest.TestCase):
    def test_extensions_any_case(self):
        for name in ("x_1.0_amd64.deb", "X.DEB", "Tool.AppImage", "tool.appimage"):
            self.assertTrue(EXT.is_installable(name), name)
        for name in ("x.deb.part", ".deb", "x.zip", "deb", "AppImage"):
            self.assertFalse(EXT.is_installable(name), name)


class ClipboardRule(unittest.TestCase):
    def test_matches_the_shared_mime_vectors(self):
        for case in vectors("clipboard-mime.json"):
            expected = case["expected"]["image"] is not None and case["expected"]["files"] is None
            with self.subTest(mimes=case["mimes"]):
                self.assertEqual(EXT.pastable_image(case["mimes"]), expected)

    def test_gdk_types_count_too(self):
        self.assertTrue(EXT.pastable_image(["GdkTexture"]))
        self.assertFalse(EXT.pastable_image(["GdkTexture", "GdkFileList"]))
        self.assertFalse(EXT.pastable_image(["image/svg+xml"]))


class MenuItems(unittest.TestCase):
    STATES = {"nautilus_cut_paste": RUNNING, "shelf": RUNNING, "package_installer": RUNNING}
    LOCAL = [{"path": "/home/u/a.txt", "name": "a.txt"}, {"path": "/home/u/b.png", "name": "b.png"}]

    def test_background_needs_a_writable_folder_and_an_image(self):
        f = EXT.menu_items_for
        self.assertEqual(f(self.STATES, "background", folder_local_writable=True,
                           clipboard_formats=["image/png"]), ["paste-image"])
        self.assertEqual(f(self.STATES, "background", folder_local_writable=False,
                           clipboard_formats=["image/png"]), [])
        self.assertEqual(f(self.STATES, "background", folder_local_writable=True,
                           clipboard_formats=["image/png", "x-special/gnome-copied-files"]), [])
        self.assertEqual(f(self.STATES, "background", folder_local_writable=True,
                           clipboard_formats=["text/plain"]), [])
        off = dict(self.STATES, nautilus_cut_paste=STOPPED)
        self.assertEqual(f(off, "background", folder_local_writable=True, clipboard_formats=["image/png"]), [])

    def test_files_offer_the_shelf_and_install(self):
        f = EXT.menu_items_for
        self.assertEqual(f(self.STATES, "files", files=self.LOCAL), ["add-to-shelf"])
        deb = [{"path": "/home/u/x.deb", "name": "x.deb"}]
        self.assertEqual(f(self.STATES, "files", files=deb), ["add-to-shelf", "install"])
        remote = [{"path": None, "name": "x.deb"}]
        self.assertEqual(f(self.STATES, "files", files=remote), [])
        no_shelf = dict(self.STATES, shelf=STOPPED)
        self.assertEqual(f(no_shelf, "files", files=deb), ["install"])
        no_installer = dict(self.STATES, package_installer=STOPPED)
        self.assertEqual(f(no_installer, "files", files=deb), ["add-to-shelf"])
        two = deb + [{"path": "/home/u/y.deb", "name": "y.deb"}]
        self.assertEqual(f(self.STATES, "files", files=two), ["add-to-shelf"])
        self.assertEqual(f({}, "files", files=deb), [])
        self.assertEqual(f(self.STATES, "files", files=[]), [])

    def test_version(self):
        self.assertEqual(EXT.EXTENSION_VERSION, 1)


if __name__ == "__main__":
    unittest.main()
