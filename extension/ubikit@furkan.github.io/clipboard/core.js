// SPDX-License-Identifier: GPL-3.0-or-later
// Owns the Shell side of the clipboard features (spec §6): the watcher runs
// while clipboard_history or url_cleaner runs; auto-clear requests arrive
// as a higher clear_seq. Only source.js's owner tracker (for currentOwner())
// stays connected while no feature runs.
/* global global */
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {QuickWindow} from '../history/quick-window.js';
import {setClipboardCore, suspendShortcut} from '../shortcuts.js';
import {Paster} from './paster.js';
import {clearSelections, currentOwner, MULTI_MIME, releaseSelection, useSelection, writeClipboard}
    from './source.js';
import {ClipboardWatcher, focusAppId, readMime} from './watcher.js';

// The real `seat`, `clock` and `shell` of a Paster (see paster.js).
function shellSeat() {
    return {
        createKeyboard() {
            const device = Clutter.get_default_backend().get_default_seat()
                .create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
            const send = (keyval, state) => device.notify_keyval(GLib.get_monotonic_time(), keyval, state);
            return {
                press: keyval => send(keyval, Clutter.KeyState.PRESSED),
                release: keyval => send(keyval, Clutter.KeyState.RELEASED),
            };
        },
    };
}

/**
 * Sleeps are GLib timeouts kept in `timeouts` (id → resolve), so dropping
 * the Paster can remove them and wake their callers.
 */
function shellClock(timeouts) {
    return {
        now: () => GLib.get_monotonic_time() / 1000,
        sleep: ms => new Promise(resolve => {
            const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
                timeouts.delete(id);
                resolve();
                return GLib.SOURCE_REMOVE;
            });
            timeouts.set(id, resolve);
        }),
    };
}

/** `reads` holds the abort handles of clipboard reads in flight (see readMime()). */
function shellPasterEnv(getStates, reads) {
    const selection = () => global.display.get_selection();
    return {
        multiMime: MULTI_MIME,
        pointerMask: () => global.get_pointer()[2],
        activate: win => Main.activateWindow(win),
        // An unmanaged window has no compositor actor any more.
        isAlive: win => win.get_compositor_private() !== null,
        bell: () => global.display.get_sound_player().play_from_theme('bell', _('Cannot paste here'), null),
        terminalPurpose: () => Main.inputMethod?.content_purpose === Clutter.InputContentPurpose.TERMINAL,
        appIdOf: win => {
            // Apps without a .desktop file are window-backed ("window:N").
            const id = Shell.WindowTracker.get_default().get_window_app(win)?.get_id();
            return id && !id.startsWith('window:') ? id : win.get_wm_class();
        },
        write: payload => writeClipboard(payload),
        owner: () => currentOwner(),
        mimes: () => selection().get_mimetypes(Meta.SelectionType.SELECTION_CLIPBOARD),
        read: (mime, max) => readMime(selection(), mime, max, 5000, reads),
        suspend: (key, ms) => suspendShortcut(key, ms),
        pastePlainShortcut: () => {
            const s = getStates().get('paste_plain')?.shortcut;
            return Array.isArray(s) ? s[0] ?? null : s ?? null;
        },
    };
}

export class ClipboardCore {
    constructor(client) {
        this._client = client;
        this._states = new Map();
        this._watcher = null;
        this._paster = null;
        this._clearSeq = null;
        this._selection = global.display.get_selection();
        useSelection(this._selection);
        this._pasterTimeouts = new Map();
        this._pasterReads = new Set();
        setClipboardCore(this);
        this._quickWindow = null;
    }

    get paster() {
        return this._paster ?? null;
    }

    get quickWindow() {
        return this._quickWindow ?? null;
    }

    // The quick window object lives while the history feature is installed;
    // its actors exist only while it is open.
    _syncQuickWindow() {
        const status = this._states.get('clipboard_history')?.status;
        const want = status === 'running' || status === 'error';
        if (want && !this._quickWindow) {
            const core = this;
            this._quickWindow = new QuickWindow({
                client: this._client,
                paster: {
                    rememberTarget: () => core._paster?.rememberTarget() ?? global.display.focus_window,
                    pasteFromHistory: (target, payload) => core._paster
                        ? core._paster.pasteFromHistory(target, payload)
                        : writeClipboard(payload).then(() => false),
                },
                getState: () => core._states.get('clipboard_history') ?? null,
            });
        } else if (!want && this._quickWindow) {
            this._quickWindow.destroy();
            this._quickWindow = null;
        }
    }

    // A Paster (and its virtual keyboard) exists only while a feature that
    // pastes is running (spec §6).
    _syncPaster() {
        const want = ['clipboard_history', 'paste_plain'].some(id => this._states.get(id)?.status === 'running');
        if (want && !this._paster) {
            this._paster = new Paster({
                seat: shellSeat(),
                clock: shellClock(this._pasterTimeouts),
                focusWindow: () => global.display.focus_window,
                shell: shellPasterEnv(() => this._states, this._pasterReads),
            });
        } else if (!want && this._paster) {
            this._dropPaster();
        }
    }

    // No GLib source outlives the Paster. Its sleeps are woken rather than
    // dropped, so an awaiting caller finishes; the destroyed Paster types nothing.
    _dropPaster() {
        this._paster?.destroy();
        this._paster = null;
        for (const handle of [...this._pasterReads])
            handle.abort();
        this._pasterReads.clear();
        const sleeps = [...this._pasterTimeouts];
        this._pasterTimeouts.clear();
        for (const [id, resolve] of sleeps) {
            GLib.source_remove(id);
            resolve();
        }
    }

    onStatesChanged(states) {
        this._states = states;
        const running = id => states.get(id)?.status === 'running';
        const wantWatcher = running('clipboard_history') || running('url_cleaner');
        if (wantWatcher && !this._watcher) {
            this._watcher = new ClipboardWatcher({
                client: this._client,
                getStates: () => this._states,
                selection: this._selection,
                appIdForFocus: () => focusAppId(Shell.WindowTracker.get_default()),
            });
            this._watcher.enable();
        } else if (!wantWatcher && this._watcher) {
            this._watcher.disable();
            this._watcher = null;
        }
        this._followClearSeq(states.get('clipboard_history'));
        this._syncPaster();
        this._syncQuickWindow();
        this._quickWindow?.onState(this._states.get('clipboard_history'));
    }

    // §7.7: the daemon decides, the Shell clears CLIPBOARD and PRIMARY.
    _followClearSeq(history) {
        if (history?.status !== 'running' || !Number.isInteger(history.clear_seq))
            return;
        const seq = history.clear_seq;
        // First sight, or a restarted service counting from zero again.
        if (this._clearSeq === null || seq < this._clearSeq) {
            this._clearSeq = seq;
            return;
        }
        if (seq === this._clearSeq)
            return;
        this._clearSeq = seq;
        clearSelections();
        this._client.invoke('clipboard_history', 'cleared', {seq}, {quiet: true});
    }

    destroy() {
        this._quickWindow?.destroy();
        this._quickWindow = null;
        this._dropPaster();
        setClipboardCore(null);
        this._watcher?.disable();
        this._watcher = null;
        releaseSelection();
    }
}
