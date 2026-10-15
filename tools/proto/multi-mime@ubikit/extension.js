// SPDX-License-Identifier: GPL-3.0-or-later
// G1 prototype (Task 1, spec §4.1). Not installed by `make install`.
// Drive it with:
//   gdbus call --session -d io.github.furkan.UbikitProto1 -o /io/github/furkan/UbikitProto \
//     -m io.github.furkan.UbikitProto1.<Method> ...
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import System from 'system';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const BUS_NAME = 'io.github.furkan.UbikitProto1';
const PATH = '/io/github/furkan/UbikitProto';
const TEXT = 'text/plain;charset=utf-8';

const IFACE = `<node><interface name="io.github.furkan.UbikitProto1">
  <method name="Register"><arg type="s" direction="out"/></method>
  <method name="Own"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
  <method name="Clear"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
  <method name="Cycle"><arg type="u" direction="in"/><arg type="s" direction="out"/></method>
  <method name="Mimes"><arg type="s" direction="out"/></method>
  <method name="Env"><arg type="s" direction="out"/></method>
</interface></node>`;

const enc = s => new GLib.Bytes(new TextEncoder().encode(s));

let MultiSource = null;
let registerError = null;
try {
    MultiSource = GObject.registerClass(class ProtoMultiSource extends Meta.SelectionSource {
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
            if (!entry) {
                task.return_error(new GLib.Error(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND, `no ${mime}`));
                return;
            }
            task.return_value(Gio.MemoryInputStream.new_from_bytes(entry.bytes));
        }

        vfunc_read_finish(result) {
            return result.propagate_value()[1];
        }
    });
} catch (e) {
    registerError = e.message;
}

function filesEntries(paths, mimes) {
    const uris = paths.map(p => Gio.File.new_for_path(p).get_uri());
    const all = {
        'x-special/gnome-copied-files': `copy\n${uris.join('\n')}`,
        'text/uri-list': `${uris.join('\r\n')}\r\n`,
        [TEXT]: paths.join('\n'),
    };
    return mimes.map(mime => ({mime, bytes: enc(all[mime])}));
}

class Probe {
    constructor() {
        this._selection = global.display.get_selection();
        this._own = [];
        this._weak = [];
        this._deactivated = 0;
    }

    _set(type, source) {
        source.connect('deactivated', () => this._deactivated++);
        this._weak.push(new WeakRef(source));
        this._own.push(source);
        if (this._own.length > 4)
            this._own.shift();
        this._selection.set_owner(type, source);
        return source;
    }

    _mimes(type) {
        return this._selection.get_mimetypes(type);
    }

    Register() {
        return JSON.stringify({registered: MultiSource !== null, error: registerError});
    }

    // kind: multi-text-html | multi-files | single-gnome-files | single-uri-list | single-text
    // payload JSON: {text, html, paths}
    Own(kind, payload) {
        const p = JSON.parse(payload || '{}');
        const type = Meta.SelectionType.SELECTION_CLIPBOARD;
        try {
            switch (kind) {
            case 'multi-text-html':
                if (!MultiSource)
                    return JSON.stringify({ok: false, error: registerError});
                this._set(type, new MultiSource([
                    {mime: TEXT, bytes: enc(p.text ?? 'bold')},
                    {mime: 'text/html', bytes: enc(p.html ?? '<b>bold</b>')},
                ]));
                break;
            case 'multi-files':
                if (!MultiSource)
                    return JSON.stringify({ok: false, error: registerError});
                this._set(type, new MultiSource(filesEntries(p.paths,
                    ['x-special/gnome-copied-files', 'text/uri-list', TEXT])));
                break;
            case 'single-gnome-files': {
                const [e] = filesEntries(p.paths, ['x-special/gnome-copied-files']);
                this._set(type, Meta.SelectionSourceMemory.new(e.mime, e.bytes));
                break;
            }
            case 'single-uri-list': {
                const [e] = filesEntries(p.paths, ['text/uri-list']);
                this._set(type, Meta.SelectionSourceMemory.new(e.mime, e.bytes));
                break;
            }
            case 'single-text':
                this._set(type, Meta.SelectionSourceMemory.new(TEXT, enc(p.text ?? 'plain')));
                break;
            default:
                return JSON.stringify({ok: false, error: `unknown kind ${kind}`});
            }
        } catch (e) {
            return JSON.stringify({ok: false, error: e.message});
        }
        return JSON.stringify({ok: true, mimes: this._mimes(type)});
    }

    // method: set-null | own-unset | empty-text; applied to CLIPBOARD and PRIMARY.
    Clear(method) {
        const out = {};
        for (const [name, type] of [['clipboard', Meta.SelectionType.SELECTION_CLIPBOARD],
            ['primary', Meta.SelectionType.SELECTION_PRIMARY]]) {
            let error = null;
            try {
                if (method === 'set-null') {
                    this._selection.set_owner(type, null);
                } else if (method === 'own-unset') {
                    const src = this._set(type, Meta.SelectionSourceMemory.new(TEXT, enc('')));
                    this._selection.unset_owner(type, src);
                } else if (method === 'empty-text') {
                    this._set(type, Meta.SelectionSourceMemory.new(TEXT, enc('')));
                } else {
                    error = `unknown method ${method}`;
                }
            } catch (e) {
                error = e.message;
            }
            out[name] = {mimes: this._mimes(type), error};
        }
        return JSON.stringify(out);
    }

    Cycle(n) {
        const before = this._deactivated;
        const created = this._weak.length;
        for (let i = 0; i < n; i++) {
            const kind = MultiSource ? 'multi-text-html' : 'single-text';
            this.Own(kind, JSON.stringify({text: `cycle ${i}`, html: `<i>cycle ${i}</i>`}));
        }
        System.gc();
        const alive = this._weak.filter(w => w.deref() !== undefined).length;
        return JSON.stringify({created: this._weak.length - created, deactivated: this._deactivated - before, alive});
    }

    Mimes() {
        return JSON.stringify({
            clipboard: this._mimes(Meta.SelectionType.SELECTION_CLIPBOARD),
            primary: this._mimes(Meta.SelectionType.SELECTION_PRIMARY),
        });
    }

    Env() {
        return JSON.stringify({DISPLAY: GLib.getenv('DISPLAY'), WAYLAND_DISPLAY: GLib.getenv('WAYLAND_DISPLAY')});
    }
}

export default class MultiMimeProto extends Extension {
    enable() {
        this._probe = new Probe();
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this._probe);
        this._dbus.export(Gio.DBus.session, PATH);
        this._nameId = Gio.bus_own_name(Gio.BusType.SESSION, BUS_NAME, Gio.BusNameOwnerFlags.NONE,
            null, null, null);
        console.log(`Ubikit G1 prototype: registered=${MultiSource !== null} error=${registerError}`);
    }

    disable() {
        if (this._nameId)
            Gio.bus_unown_name(this._nameId);
        this._nameId = 0;
        this._dbus?.unexport();
        this._dbus = null;
        this._probe = null;
    }
}
