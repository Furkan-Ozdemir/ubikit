// SPDX-License-Identifier: GPL-3.0-or-later
/* global global, TextEncoder */
// Writing to the clipboard with Ubikit's own sources (spec §6.3).
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';

import {buildCopiedFiles, buildUriList} from './files.js';
import {TEXT_MIMES} from './classify.js';

// --- G1 result (Task 1, spec §4.1 / §26); do not edit after the gate ---
// GJS 1.80 cannot register a Meta.SelectionSource subclass with async read
// vfuncs ("VFunc read_async accepts another callback as a parameter"), so
// every source carries one MIME type (the F column of §4.1).
export const MULTI_MIME = false;
// Owning an empty source and unset_owner()-ing it leaves the selection
// without an owner (criterion 6); set_owner(type, null) does not.
export const CLEAR_BY_UNSET = true;
// The file list format Nautilus pasted from a single-MIME source
// (criterion 7); with both accepted, x-special/gnome-copied-files.
export const FILES_MIMES = ['x-special/gnome-copied-files'];
// --- end of G1 result ---

const TEXT = 'text/plain;charset=utf-8';
const OWN_KEEP = 4;

/** The Meta.Selection in use; the Shell's unless a test supplies one. */
let selection = null;
let ownerChangedId = 0;
let clipboardOwner = null;
const own = [];
let warnedMulti = false;

/**
 * A source offering several MIME types (S path of §4.1). `null` on the F
 * path or when GJS cannot register the subclass (gjs 1.80: "VFunc read_async
 * accepts another callback as a parameter").
 */
export let MultiSource = null;
if (MULTI_MIME) {
    try {
        MultiSource = GObject.registerClass(class UbikitMultiSource extends Meta.SelectionSource {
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
                    task.return_error(new GLib.Error(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND, mime));
                    return;
                }
                task.return_value(Gio.MemoryInputStream.new_from_bytes(entry.bytes));
            }

            vfunc_read_finish(result) {
                return result.propagate_value()[1];
            }
        });
    } catch (e) {
        console.warn(`Ubikit: multi-MIME clipboard sources are unavailable: ${e.message}`);
        warnedMulti = true;
    }
}

export function getSelection() {
    return selection ?? global.display.get_selection();
}

/** Starts tracking the CLIPBOARD owner of `sel` (Meta.Selection has no getter). */
export function useSelection(sel) {
    releaseSelection();
    selection = sel;
    ownerChangedId = sel.connect('owner-changed', (_sel, type, source) => {
        if (type === Meta.SelectionType.SELECTION_CLIPBOARD)
            clipboardOwner = source;
    });
}

export function releaseSelection() {
    if (selection && ownerChangedId)
        selection.disconnect(ownerChangedId);
    selection = null;
    ownerChangedId = 0;
    clipboardOwner = null;
    own.length = 0;
}

export function currentOwner() {
    return clipboardOwner;
}

/** One of the last four sources Ubikit wrote (D17). */
export function isOwnSource(source) {
    return source !== null && own.includes(source);
}

function remember(source) {
    own.push(source);
    while (own.length > OWN_KEEP)
        own.shift();
}

function encode(text) {
    return new GLib.Bytes(new TextEncoder().encode(text));
}

function loadBytes(path) {
    return new Promise(resolve => {
        Gio.File.new_for_path(path).load_contents_async(null, (file, res) => {
            try {
                const [, contents] = file.load_contents_finish(res);
                resolve(new GLib.Bytes(contents));
            } catch {
                resolve(null);
            }
        });
    });
}

function fileEntry(mime, paths) {
    if (mime === 'x-special/gnome-copied-files')
        return {mime, bytes: encode(buildCopiedFiles(paths))};
    if (mime === 'text/uri-list')
        return {mime, bytes: encode(buildUriList(paths))};
    return {mime, bytes: encode(paths.join('\n'))};
}

/** The `[{mime, bytes}]` a payload offers, preferred first; null when it cannot be written. */
async function entriesFor(payload) {
    switch (payload.kind) {
    case 'text':
        return [{mime: TEXT, bytes: encode(payload.text)}];
    case 'image': {
        const data = await loadBytes(payload.path);
        return data ? [{mime: 'image/png', bytes: data}] : null;
    }
    case 'files':
        return FILES_MIMES.map(mime => fileEntry(mime, payload.paths));
    case 'batch': {
        const entries = [{mime: TEXT, bytes: encode(payload.text)}];
        if (MULTI_MIME && payload.html)
            entries.push({mime: 'text/html', bytes: encode(payload.html)});
        return entries;
    }
    case 'snapshot': {
        if (MULTI_MIME)
            return payload.entries.length > 0 ? payload.entries : null;
        const textEntry = TEXT_MIMES.map(m => payload.entries.find(e => e.mime === m)).find(e => e);
        return textEntry ? [{mime: TEXT, bytes: textEntry.bytes}] : null;
    }
    default:
        return null;
    }
}

/** Writes `payload` to CLIPBOARD with a new own source; false if nothing was written. */
export async function writeClipboard(payload) {
    const entries = await entriesFor(payload);
    if (!entries || entries.length === 0)
        return false;
    let source = null;
    if (MultiSource && entries.length > 1) {
        try {
            source = new MultiSource(entries);
        } catch (e) {
            if (!warnedMulti) {
                warnedMulti = true;
                console.warn(`Ubikit: falling back to single-MIME clipboard sources: ${e.message}`);
            }
        }
    }
    if (!source)
        source = Meta.SelectionSourceMemory.new(entries[0].mime, entries[0].bytes);
    remember(source);
    getSelection().set_owner(Meta.SelectionType.SELECTION_CLIPBOARD, source);
    return true;
}

/** Empties CLIPBOARD and PRIMARY (D9) the way G1 criterion 6 measured. */
export function clearSelections() {
    const sel = getSelection();
    for (const type of [Meta.SelectionType.SELECTION_CLIPBOARD, Meta.SelectionType.SELECTION_PRIMARY]) {
        const source = Meta.SelectionSourceMemory.new(TEXT, new GLib.Bytes(new Uint8Array(0)));
        remember(source);
        sel.set_owner(type, source);
        if (CLEAR_BY_UNSET)
            sel.unset_owner(type, source);
    }
}
