// SPDX-License-Identifier: GPL-3.0-or-later
// Follows CLIPBOARD ownership and feeds the URL cleaner and the history
// (spec §6.2). Every read is bounded and times out; own sources are ignored.
// A handling run belongs to the offer that started it: it stops as soon as
// another offer owns CLIPBOARD or the watcher is disabled.
//
// Concealed offers (password managers) are never recorded. Mutter's
// clipboard manager keeps a copy of every text owner's content and, when
// that owner exits, offers it again as plain text without the hint. So the
// watcher remembers the last few concealed texts as keyed hashes (in memory
// only, never logged, forgotten on disable) and skips any later offer with
// the same text; a memory source that takes over right after a concealed
// owner is skipped as well, in case the secret could not be read.
/* global global, TextDecoder, TextEncoder */
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';

import {classifyMimes} from './classify.js';
import {parseCopiedFiles, parseUriList} from './files.js';
import {currentOwner, isOwnSource, writeClipboard} from './source.js';
import {spoolDir, spoolTransfer} from './spool.js';

export const MAX_TEXT_BYTES = 4 * 1024 * 1024;
export const MAX_HTML_BYTES = 64 * 1024;
export const MAX_FILE_LIST_BYTES = 1024 * 1024;
export const MAX_FILES = 100;
export const MAX_RAW_IMAGE = 64 * 1024 * 1024;

const CLIPBOARD = Meta.SelectionType.SELECTION_CLIPBOARD;
const CONCEALED_KEEP = 8;

/** The focused app as an app key ("org.gnome.texteditor", "firefox"), or null. */
export function focusAppId(tracker = null, display = global.display) {
    const normalize = id => {
        const key = id.trim().replace(/\.desktop$/i, '').toLowerCase();
        return key.length > 0 ? key : null;
    };
    // Apps without a .desktop file are window-backed ("window:N").
    const id = tracker?.focus_app?.get_id();
    if (id && !id.startsWith('window:'))
        return normalize(id);
    const wmClass = display?.focus_window?.get_wm_class();
    return wmClass ? normalize(wmClass) : null;
}

/**
 * Runs `run(cancellable)` against a deadline of its own: settles with the
 * work's result, or with {timeout: true} once `timeoutMs` has passed even if
 * the source ignores the cancellation. A result that arrives later goes to
 * `onLate` and is otherwise dropped. While pending, an `{abort()}` handle
 * sits in `inflight` (a Set), so its owner can abandon it on disable();
 * an abandoned run also settles as {timeout: true}.
 */
function withTimeout(timeoutMs, run, {inflight = null, onLate = null} = {}) {
    const cancellable = new Gio.Cancellable();
    return new Promise((resolve, reject) => {
        let id = 0;
        let settled = false;
        const handle = {};
        const settle = fn => {
            if (settled)
                return false;
            settled = true;
            if (id)
                GLib.source_remove(id);
            id = 0;
            inflight?.delete(handle);
            fn();
            return true;
        };
        const giveUp = () => {
            cancellable.cancel();
            settle(() => resolve({timeout: true}));
        };
        handle.abort = giveUp;
        id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, timeoutMs, () => {
            id = 0;
            giveUp();
            return GLib.SOURCE_REMOVE;
        });
        inflight?.add(handle);
        let work;
        try {
            work = Promise.resolve(run(cancellable));
        } catch (e) {
            work = Promise.reject(e);
        }
        work.then(result => {
            if (!settle(() => resolve(result)))
                onLate?.(result);
        }, error => settle(() => reject(error)));
    });
}

/** Deletes the spool file of a transfer nobody will hand to the daemon. */
function discardSpool(result) {
    if (!result?.uuid)
        return;
    try {
        Gio.File.new_for_path(GLib.build_filenamev([spoolDir(), result.uuid])).delete(null);
    } catch {
        // Already gone.
    }
}

/** Reads at most `maxBytes` of CLIPBOARD's `mime`; `inflight` as in withTimeout(). */
export function readMime(selection, mime, maxBytes, timeoutMs = 5000, inflight = null) {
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
    }), {inflight});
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
        this._gen = 0;               // bumped by disable(); older runs stop
        this._inflight = new Set();  // abort handles of pending reads
        this._concealed = [];        // keyed hashes of the last concealed texts
        this._hashKey = null;
        this._afterConcealed = false; // the last outside owner was concealed
    }

    enable() {
        this._enabled = true;
        this._hashKey = new TextEncoder().encode(`${GLib.uuid_string_random()}${GLib.uuid_string_random()}`);
        this._id = this._selection.connect('owner-changed', (_sel, type, source) => this._onOwnerChanged(type, source));
    }

    /** Disconnects and abandons the run in progress: its reads are cancelled, their timers removed. */
    disable() {
        this._enabled = false;
        this._gen++;
        if (this._id)
            this._selection.disconnect(this._id);
        this._id = 0;
        this._pending = null;
        this._busy = false;
        for (const handle of [...this._inflight])
            handle.abort();
        this._inflight.clear();
        this._concealed = [];
        this._hashKey = null;
        this._afterConcealed = false;
        this._wakeIdle();
    }

    _hash(text) {
        return GLib.compute_hmac_for_string(GLib.ChecksumType.SHA256, this._hashKey, text, -1);
    }

    _rememberConcealed(text) {
        if (!this._hashKey || typeof text !== 'string')
            return;
        const hash = this._hash(text);
        this._concealed = [...this._concealed.filter(h => h !== hash), hash].slice(-CONCEALED_KEEP);
    }

    _isConcealedText(text) {
        return this._hashKey !== null && typeof text === 'string' && this._concealed.includes(this._hash(text));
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
        // Decided per signal, from the source's own MIME list: the queue
        // keeps only the latest event, and Mutter may emit its takeover
        // before the old owner's removal (nested emission).
        let takeover = false;
        if (source) {
            const concealed = classifyMimes(source.get_mimetypes()).concealed;
            takeover = !concealed && this._afterConcealed && source instanceof Meta.SelectionSourceMemory;
            this._afterConcealed = concealed || takeover;
        }
        const event = {source, appId: this._appIdForFocus(), takeover};
        if (this._busy) {
            this._pending = event;
            return;
        }
        this._run(event);
    }

    async _run(event) {
        const gen = this._gen;
        this._busy = true;
        try {
            await this._handle(event, gen);
        } catch (e) {
            console.warn(`Ubikit: clipboard event failed: ${e.message}`);
        }
        if (gen !== this._gen)
            return;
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
        return readMime(this._selection, mime, maxBytes, this._timeoutMs, this._inflight);
    }

    async _handle(event, gen) {
        // Checked after every await: no D-Bus call or clipboard write once
        // disabled, and no read once another offer owns CLIPBOARD (a newer
        // app offer is queued in _pending; an own one is ignored, D17).
        const live = () => gen === this._gen && this._enabled;
        const current = () => live() && currentOwner() === event.source;
        if (!current())
            return;
        const states = this._getStates();
        const history = states.get('clipboard_history');
        const cleaner = states.get('url_cleaner');
        const historyOn = history?.status === 'running';
        const cleanerOn = cleaner?.status === 'running';
        if (!historyOn && !cleanerOn)
            return;
        const record = args => historyOn && live()
            ? this._client.invoke('clipboard_history', 'record', args, {quiet: true})
            : null;
        const skip = reason => record({kind: 'skip', reason});
        if (!event.source) {
            await skip('empty');
            return;
        }
        const c = classifyMimes(this._selection.get_mimetypes(CLIPBOARD));
        if (c.concealed) {
            // Start reading at once: the owner may exit any moment.
            const secret = c.text ? this._readText(c.text) : null;
            await skip('concealed');
            const text = await secret;
            if (live())
                this._rememberConcealed(text);
            return;
        }
        if (event.takeover) {
            await skip('concealed');
            return;
        }
        const appId = event.appId;

        // URL cleaning comes first, so a dirty link never reaches the history.
        let text = null;
        if (c.rewritable && cleanerOn) {
            text = await this._readText(c.text);
            if (!live())
                return;
            if (this._isConcealedText(text)) {
                await skip('concealed');
                return;
            }
            if (typeof text === 'string')
                text = await this._clean(text, c.html, current, live);
            if (text === null)
                return;
        }

        if (!historyOn || !live())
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
            if (!current())
                return;
            const files = await this._readFiles(c.files);
            if (!live())
                return;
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
            if (!current())
                return;
            const image = await withTimeout(this._timeoutMs, cancellable =>
                spoolTransfer(c.image, MAX_RAW_IMAGE, cancellable, this._selection),
            {inflight: this._inflight, onLate: discardSpool}).catch(() => ({failed: true}));
            if (!live()) {
                discardSpool(image);
                return;
            }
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
        if (text === null) {
            // The fallback reads only the offer classified above.
            if (!current() || classifyMimes(this._selection.get_mimetypes(CLIPBOARD)).concealed)
                return;
            text = await this._readText(c.text);
            if (!live())
                return;
            if (this._isConcealedText(text)) {
                await skip('concealed');
                return;
            }
        }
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

    /**
     * §9.3: clean, and write the clean link if the offer is still the owner.
     * The text to record, or null when the offer is gone or the watcher stopped.
     */
    async _clean(text, hasHtml, current, live) {
        let html = null;
        if (hasHtml) {
            if (!current())
                return null;
            const data = await this._read('text/html', MAX_HTML_BYTES).catch(() => ({failed: true}));
            if (!live())
                return null;
            if (!(data instanceof Uint8Array))
                return text;
            html = new TextDecoder('utf-8').decode(data);
        }
        const args = html === null ? {text, auto: true} : {text, html, auto: true};
        const result = await this._client.invoke('url_cleaner', 'clean', args, {quiet: true});
        if (!current())
            return null;
        if (!result?.changed || typeof result.text !== 'string')
            return text;
        await writeClipboard({kind: 'text', text: result.text});
        return live() ? result.text : null;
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
