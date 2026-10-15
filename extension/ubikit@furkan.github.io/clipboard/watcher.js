// SPDX-License-Identifier: GPL-3.0-or-later
// Follows CLIPBOARD ownership and feeds the URL cleaner and the history
// (spec §6.2). Every read is bounded and times out; own sources are ignored.
/* global global, TextDecoder */
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';

import {classifyMimes} from './classify.js';
import {parseCopiedFiles, parseUriList} from './files.js';
import {currentOwner, isOwnSource, writeClipboard} from './source.js';
import {spoolTransfer} from './spool.js';

export const MAX_TEXT_BYTES = 4 * 1024 * 1024;
export const MAX_HTML_BYTES = 64 * 1024;
export const MAX_FILE_LIST_BYTES = 1024 * 1024;
export const MAX_FILES = 100;
export const MAX_RAW_IMAGE = 64 * 1024 * 1024;

const CLIPBOARD = Meta.SelectionType.SELECTION_CLIPBOARD;

/** The focused app as an app key ("org.gnome.texteditor", "firefox"), or null. */
export function focusAppId(tracker = null, display = global.display) {
    const normalize = id => {
        const key = id.trim().replace(/\.desktop$/i, '').toLowerCase();
        return key.length > 0 ? key : null;
    };
    const app = tracker?.focus_app;
    if (app?.get_id())
        return normalize(app.get_id());
    const wmClass = display?.focus_window?.get_wm_class();
    return wmClass ? normalize(wmClass) : null;
}

function withTimeout(timeoutMs, run) {
    const cancellable = new Gio.Cancellable();
    let timedOut = false;
    const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, timeoutMs, () => {
        timedOut = true;
        cancellable.cancel();
        return GLib.SOURCE_REMOVE;
    });
    return run(cancellable).then(result => {
        if (!timedOut)
            GLib.source_remove(id);
        return result;
    }, error => {
        if (timedOut)
            return {timeout: true};
        GLib.source_remove(id);
        throw error;
    });
}

/** Reads at most `maxBytes` of CLIPBOARD's `mime`. */
export function readMime(selection, mime, maxBytes, timeoutMs = 5000) {
    return withTimeout(timeoutMs, cancellable => new Promise((resolve, reject) => {
        const stream = Gio.MemoryOutputStream.new_resizable();
        selection.transfer_async(CLIPBOARD, mime, maxBytes + 1, stream, cancellable, (sel, res) => {
            try {
                sel.transfer_finish(res);
                stream.close(null);
                const data = stream.steal_as_bytes().toArray();
                resolve(data.length > maxBytes ? {tooLarge: true} : data);
            } catch (e) {
                reject(e);
            }
        });
    }));
}

function decodeText(mime, data) {
    const latin1 = mime === 'STRING' || mime === 'TEXT';
    return new TextDecoder(latin1 ? 'iso-8859-1' : 'utf-8').decode(data);
}

export class ClipboardWatcher {
    constructor({client, getStates, selection = global.display.get_selection(), appIdForFocus = () => focusAppId(),
        readTimeoutMs = 5000}) {
        this._client = client;
        this._getStates = getStates;
        this._selection = selection;
        this._appIdForFocus = appIdForFocus;
        this._timeoutMs = readTimeoutMs;
        this._id = 0;
        this._busy = false;
        this._pending = null;
        this._lastSource = null;
        this._idleWaiters = [];
        this._enabled = false;
    }

    enable() {
        this._enabled = true;
        this._id = this._selection.connect('owner-changed', (_sel, type, source) => this._onOwnerChanged(type, source));
    }

    disable() {
        this._enabled = false;
        if (this._id)
            this._selection.disconnect(this._id);
        this._id = 0;
        this._pending = null;
        this._wakeIdle();
    }

    /** Resolves once no event is being handled or queued (tests). */
    whenIdle() {
        if (!this._busy && !this._pending)
            return Promise.resolve();
        return new Promise(resolve => this._idleWaiters.push(resolve));
    }

    _wakeIdle() {
        if (this._busy && this._enabled)
            return;
        const waiters = this._idleWaiters;
        this._idleWaiters = [];
        waiters.forEach(w => w());
    }

    _onOwnerChanged(type, source) {
        if (type !== CLIPBOARD)
            return;
        const previous = this._lastSource;
        this._lastSource = source;
        if (source && isOwnSource(source))
            return;
        if (!source && previous && isOwnSource(previous))
            return;
        const event = {source, appId: this._appIdForFocus()};
        if (this._busy) {
            this._pending = event;
            return;
        }
        this._run(event);
    }

    async _run(event) {
        this._busy = true;
        try {
            await this._handle(event);
        } catch (e) {
            console.warn(`Ubikit: clipboard event failed: ${e.message}`);
        }
        const next = this._pending;
        this._pending = null;
        if (next && this._enabled) {
            this._run(next);
            return;
        }
        this._busy = false;
        this._wakeIdle();
    }

    _read(mime, maxBytes) {
        return readMime(this._selection, mime, maxBytes, this._timeoutMs);
    }

    async _handle(event) {
        const states = this._getStates();
        const history = states.get('clipboard_history');
        const cleaner = states.get('url_cleaner');
        const historyOn = history?.status === 'running';
        const cleanerOn = cleaner?.status === 'running';
        if (!historyOn && !cleanerOn)
            return;
        const record = args => historyOn
            ? this._client.invoke('clipboard_history', 'record', args, {quiet: true})
            : null;
        const skip = reason => record({kind: 'skip', reason});
        if (!event.source) {
            await skip('empty');
            return;
        }
        const c = classifyMimes(this._selection.get_mimetypes(CLIPBOARD));
        if (c.concealed) {
            await skip('concealed');
            return;
        }
        const appId = event.appId;

        // URL cleaning comes first, so a dirty link never reaches the history.
        let text = null;
        if (c.rewritable && cleanerOn) {
            text = await this._readText(c.text);
            if (typeof text === 'string')
                text = await this._clean(text, c.html, event.source);
        }

        if (!historyOn)
            return;
        if (appId !== null && (history.ignored_apps ?? []).includes(appId)) {
            await skip('ignored_app');
            return;
        }
        if (history.recording === false) {
            await skip('paused');
            return;
        }
        const media = history.include_images_files !== false;
        if (media && c.files) {
            const files = await this._readFiles(c.files);
            if (files.reason) {
                await skip(files.reason);
                return;
            }
            if (files.paths) {
                await record({kind: 'files', paths: files.paths, app_id: appId});
                return;
            }
        }
        if (media && c.image) {
            const image = await withTimeout(this._timeoutMs, cancellable =>
                spoolTransfer(c.image, MAX_RAW_IMAGE, cancellable, this._selection)).catch(() => ({failed: true}));
            if (image.uuid)
                await record({kind: 'image', spool: image.uuid, mime: c.image, app_id: appId});
            else
                await skip(image.tooLarge ? 'too_large' : image.timeout ? 'timeout' : 'unsupported');
            return;
        }
        if (!c.text) {
            await skip('unsupported');
            return;
        }
        if (text === null)
            text = await this._readText(c.text);
        if (typeof text === 'string')
            await record(text.trim().length > 0 ? {kind: 'text', text, app_id: appId} : {kind: 'skip', reason: 'empty'});
        else
            await skip(text.reason);
    }

    /** The text as a string, or {reason}. */
    async _readText(mime) {
        try {
            const data = await this._read(mime, MAX_TEXT_BYTES);
            if (data.tooLarge)
                return {reason: 'too_large'};
            if (data.timeout)
                return {reason: 'timeout'};
            return decodeText(mime, data);
        } catch {
            return {reason: 'unsupported'};
        }
    }

    /** §9.3: clean, and write the clean link if the offer is still the owner. */
    async _clean(text, hasHtml, source) {
        let html = null;
        if (hasHtml) {
            const data = await this._read('text/html', MAX_HTML_BYTES).catch(() => ({failed: true}));
            if (!(data instanceof Uint8Array))
                return text;
            html = new TextDecoder('utf-8').decode(data);
        }
        const args = html === null ? {text, auto: true} : {text, html, auto: true};
        const result = await this._client.invoke('url_cleaner', 'clean', args, {quiet: true});
        if (!result?.changed || typeof result.text !== 'string' || currentOwner() !== source)
            return text;
        await writeClipboard({kind: 'text', text: result.text});
        return result.text;
    }

    /** {paths} for local file lists, {reason} to skip, {} when it is not a file list. */
    async _readFiles(mime) {
        let data;
        try {
            data = await this._read(mime, MAX_FILE_LIST_BYTES);
        } catch {
            return {};
        }
        if (data.tooLarge)
            return {reason: 'too_large'};
        if (data.timeout)
            return {reason: 'timeout'};
        const text = new TextDecoder('utf-8').decode(data);
        const paths = mime === 'x-special/gnome-copied-files' ? parseCopiedFiles(text)?.paths : parseUriList(text);
        if (!paths)
            return {};
        return paths.length > MAX_FILES ? {reason: 'too_large'} : {paths};
    }
}
