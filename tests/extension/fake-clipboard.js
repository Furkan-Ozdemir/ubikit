// SPDX-License-Identifier: GPL-3.0-or-later
// Test doubles for the clipboard layer (spec §22.4): a Meta.Selection-like
// FakeSelection, a recording FakeClient, an async test runner and an import
// helper that makes the Meta typelib loadable outside GNOME Shell.
/* global TextEncoder */
import GIRepository from 'gi://GIRepository';
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import System from 'system';

export const CLIPBOARD = 1;
export const PRIMARY = 0;
export const DND = 2;

const MUTTER_DIRS = [
    '/usr/lib/x86_64-linux-gnu/mutter-14',
    '/usr/lib/aarch64-linux-gnu/mutter-14',
    '/usr/lib64/mutter-14',
    '/usr/lib/mutter-14',
];
let metaPath = false;

/** Imports a Shell-side module (one that imports gi://Meta) from a test. */
export async function importWithMeta(url) {
    if (!metaPath) {
        for (const dir of MUTTER_DIRS) {
            if (GLib.file_test(dir, GLib.FileTest.IS_DIR)) {
                GIRepository.Repository.prepend_search_path(dir);
                GIRepository.Repository.prepend_library_path(dir);
            }
        }
        metaPath = true;
    }
    return import(url);
}

export function bytes(text) {
    return new TextEncoder().encode(text);
}

export function sleep(ms) {
    return new Promise(resolve => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
        resolve();
        return GLib.SOURCE_REMOVE;
    }));
}

const RUN_DEADLINE_MS = 30000;

/**
 * Runs async cases in order inside a GLib main loop; exits 1 on failure or
 * when the whole run takes longer than 30 s (a case that never settles).
 * runAsync(), not run(): after a top-level await, gjs 1.80 does not drain
 * promise jobs inside a blocking run().
 */
export function runTests(cases) {
    const loop = new GLib.MainLoop(null, false);
    let failures = 0;
    GLib.timeout_add(GLib.PRIORITY_DEFAULT, RUN_DEADLINE_MS, () => {
        printerr(`FAIL - the run did not finish in ${RUN_DEADLINE_MS} ms`);
        System.exit(1);
        return GLib.SOURCE_REMOVE;
    });
    (async () => {
        for (const [name, fn] of cases) {
            try {
                await fn();
                print(`ok - ${name}`);
            } catch (e) {
                failures++;
                printerr(`FAIL - ${name}: ${e.message}\n${e.stack}`);
            }
        }
        // Quit from the loop itself: runAsync() may not be running yet.
        GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            loop.quit();
            return GLib.SOURCE_REMOVE;
        });
    })();
    loop.runAsync().then(() => {
        if (failures > 0) {
            printerr(`${failures} test(s) failed`);
            System.exit(1);
        }
    });
}

/**
 * Stands in for Meta.Selection. Apps "copy" with offer(); Ubikit's own
 * sources arrive through set_owner()/unset_owner() like in the Shell.
 */
export class FakeSelection {
    constructor() {
        this._handlers = new Map();
        this._nextId = 1;
        this._owners = new Map();
        this.transfers = [];
        this.cancelled = 0;
        this.setOwnerCalls = [];
        this.unsetCalls = [];
    }

    connect(signal, fn) {
        const id = this._nextId++;
        this._handlers.set(id, {signal, fn});
        return id;
    }

    disconnect(id) {
        this._handlers.delete(id);
    }

    get handlerCount() {
        return this._handlers.size;
    }

    _emit(signal, ...args) {
        for (const {signal: s, fn} of [...this._handlers.values()]) {
            if (s === signal)
                fn(this, ...args);
        }
    }

    /**
     * An app takes `type`: `data` maps MIME → string or Uint8Array. With
     * `ignoreCancel` its transfers go on after their cancellable fires, like
     * a stuck X11 client. `source` replaces the made-up source object, e.g.
     * with a real Meta.SelectionSourceMemory like Mutter's clipboard manager
     * offers when the owning app exits.
     */
    offer(type, mimes, data = {}, {delayMs = 0, hang = false, ignoreCancel = false, source = null} = {}) {
        source ??= {fake: true, mimes, get_mimetypes: () => mimes};
        const encoded = new Map(Object.entries(data)
            .map(([mime, v]) => [mime, typeof v === 'string' ? bytes(v) : v]));
        this._owners.set(type, {source, mimes, data: encoded, delayMs, hang, ignoreCancel});
        this._emit('owner-changed', type, source);
        return source;
    }

    /** The owning app went away. */
    drop(type) {
        this._owners.delete(type);
        this._emit('owner-changed', type, null);
    }

    owner(type) {
        return this._owners.get(type)?.source ?? null;
    }

    get_mimetypes(type) {
        return this._owners.get(type)?.mimes ?? [];
    }

    set_owner(type, source) {
        this.setOwnerCalls.push({type, source});
        this._owners.set(type, {source, mimes: source.get_mimetypes(), data: new Map(), delayMs: 0, hang: false});
        this._emit('owner-changed', type, source);
    }

    unset_owner(type, source) {
        this.unsetCalls.push({type, source});
        if (this._owners.get(type)?.source !== source)
            return;
        this._owners.delete(type);
        this._emit('owner-changed', type, null);
    }

    transfer_async(type, mime, size, stream, cancellable, callback) {
        this.transfers.push({type, mime, size});
        const owner = this._owners.get(type);
        const task = {error: null};
        let finished = false;
        const finish = error => {
            if (finished)
                return;
            finished = true;
            task.error = error;
            callback(this, task);
        };
        const cancelled = () => {
            this.cancelled++;
            if (!owner?.ignoreCancel)
                finish(new GLib.Error(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED, 'cancelled'));
        };
        if (cancellable?.is_cancelled()) {
            cancelled();
            return;
        }
        // Gio.Cancellable.connect() is g_cancellable_connect(), not GObject's.
        cancellable?.connect(cancelled);
        if (!owner || !owner.data.has(mime)) {
            finish(new GLib.Error(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND, `no ${mime}`));
            return;
        }
        if (owner.hang)
            return;
        const write = () => {
            if (finished)
                return;
            const data = owner.data.get(mime);
            const part = size >= 0 ? data.subarray(0, size) : data;
            try {
                if (part.length > 0)
                    stream.write_bytes(new GLib.Bytes(part), null);
                finish(null);
            } catch (e) {
                finish(e);
            }
        };
        if (owner.delayMs > 0) {
            GLib.timeout_add(GLib.PRIORITY_DEFAULT, owner.delayMs, () => {
                write();
                return GLib.SOURCE_REMOVE;
            });
        } else {
            GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
                write();
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    transfer_finish(task) {
        if (task.error)
            throw task.error;
        return true;
    }
}

/** Records invoke() calls; `responses` maps "feature.action" to a value or fn(args). */
export class FakeClient {
    constructor(responses = {}) {
        this.calls = [];
        this.responses = responses;
    }

    invoke(feature, action, args = {}, _options = {}) {
        this.calls.push({feature, action, args});
        const r = this.responses[`${feature}.${action}`];
        return Promise.resolve(typeof r === 'function' ? r(args) : r ?? {});
    }

    take() {
        const calls = this.calls;
        this.calls = [];
        return calls;
    }
}

/** Fake monotonic clock: sleep() resolves at once and records the delay. */
export class FakeClock {
    constructor() {
        this.t = 0;
        this.sleeps = [];
    }

    now() {
        return this.t;
    }

    sleep(ms) {
        this.sleeps.push(ms);
        this.t += ms;
        return Promise.resolve();
    }
}

/** Records virtual key presses as ['press'|'release', keyval]. */
export class FakeKeyboard {
    constructor() {
        this.events = [];
    }

    press(keyval) {
        this.events.push(['press', keyval]);
    }

    release(keyval) {
        this.events.push(['release', keyval]);
    }
}

export function fakeSeat(keyboard) {
    return {
        created: 0,
        createKeyboard() {
            this.created++;
            return keyboard;
        },
    };
}

/**
 * The `shell` side of a Paster. `masks` are returned by pointerMask() in
 * turn (the last one repeats); windows are plain {id} objects.
 */
export function fakeShell({masks = [0], focused = null, alive = () => true, terminal = false, appIds = {},
    writeOk = true, mimes = [], reads = {}, multiMime = true, shortcut = '<Control><Shift>v'} = {}) {
    const calls = [];
    let maskIndex = 0;
    let owner = {id: 'foreign'};
    const shell = {
        calls,
        focused,
        multiMime,
        pointerMask() {
            const m = masks[Math.min(maskIndex, masks.length - 1)];
            maskIndex++;
            return m;
        },
        activate(win) {
            calls.push(['activate', win.id]);
            shell.focused = win;
        },
        isAlive: win => alive(win),
        bell() {
            calls.push(['bell']);
        },
        terminalPurpose: () => terminal,
        appIdOf: win => appIds[win.id] ?? null,
        write(payload) {
            calls.push(['write', payload]);
            if (writeOk)
                owner = {id: `own-${calls.length}`};
            return Promise.resolve(writeOk);
        },
        owner: () => owner,
        setOwner(o) {
            owner = o;
        },
        mimes: () => mimes,
        read(mime, max) {
            calls.push(['read', mime, max]);
            const r = reads[mime];
            return Promise.resolve(r === undefined ? {timeout: true} : r);
        },
        suspend(key, ms) {
            calls.push(['suspend', key, ms]);
        },
        pastePlainShortcut: () => shortcut,
    };
    return shell;
}
