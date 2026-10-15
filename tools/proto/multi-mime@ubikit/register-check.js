// SPDX-License-Identifier: GPL-3.0-or-later
// G1 pre-check (Task 1): can GJS register a Meta.SelectionSource subclass
// with async read vfuncs at all? Runs outside GNOME Shell:
//   gjs -m tools/proto/multi-mime@ubikit/register-check.js
// Prints one JSON line {"registered": bool, "mimes": [..]|null, "read": s|null, "error": s|null}.
import GIRepository from 'gi://GIRepository';
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';

const MUTTER_DIRS = [
    '/usr/lib/x86_64-linux-gnu/mutter-14',
    '/usr/lib/aarch64-linux-gnu/mutter-14',
    '/usr/lib64/mutter-14',
    '/usr/lib/mutter-14',
];
for (const dir of MUTTER_DIRS) {
    if (GLib.file_test(dir, GLib.FileTest.IS_DIR)) {
        GIRepository.Repository.prepend_search_path(dir);
        GIRepository.Repository.prepend_library_path(dir);
    }
}
const Meta = (await import('gi://Meta?version=14')).default;

const result = {registered: false, mimes: null, read: null, error: null};
let Source = null;
try {
    Source = GObject.registerClass(class ProbeSource extends Meta.SelectionSource {
        _init(entries) {
            super._init();
            this._entries = entries;
        }

        vfunc_get_mimetypes() {
            return this._entries.map(e => e.mime);
        }

        vfunc_read_async(mime, cancellable, callback) {
            const task = Gio.Task.new(this, cancellable, callback);
            const entry = this._entries.find(e => e.mime === mime);
            task.return_value(Gio.MemoryInputStream.new_from_bytes(entry.bytes));
        }

        vfunc_read_finish(result) {
            return result.propagate_value()[1];
        }
    });
    result.registered = true;
} catch (e) {
    result.error = e.message;
}

if (Source) {
    const enc = s => new GLib.Bytes(new TextEncoder().encode(s));
    const source = new Source([
        {mime: 'text/plain;charset=utf-8', bytes: enc('bold')},
        {mime: 'text/html', bytes: enc('<b>bold</b>')},
    ]);
    result.mimes = source.get_mimetypes();
    const loop = new GLib.MainLoop(null, false);
    source.read_async('text/html', null, (src, res) => {
        try {
            const stream = src.read_finish(res);
            result.read = new TextDecoder().decode(stream.read_bytes(1024, null).toArray());
        } catch (e) {
            result.error = e.message;
        }
        loop.quit();
    });
    GLib.timeout_add(GLib.PRIORITY_DEFAULT, 2000, () => {
        loop.quit();
        return GLib.SOURCE_REMOVE;
    });
    loop.run();
}
print(JSON.stringify(result));
