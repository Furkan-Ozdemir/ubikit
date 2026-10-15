// SPDX-License-Identifier: GPL-3.0-or-later
// Owns the Shell side of the clipboard features (spec §6): the watcher runs
// while clipboard_history or url_cleaner runs; auto-clear requests arrive
// as a higher clear_seq. Nothing is connected while no feature runs.
/* global global */
import Shell from 'gi://Shell';

import {clearSelections, releaseSelection, useSelection} from './source.js';
import {ClipboardWatcher, focusAppId} from './watcher.js';

export class ClipboardCore {
    constructor(client) {
        this._client = client;
        this._states = new Map();
        this._watcher = null;
        this._paster = null;
        this._clearSeq = null;
        this._selection = global.display.get_selection();
        useSelection(this._selection);
    }

    /** The Paster (Task 9) while clipboard_history or paste_plain runs. */
    get paster() {
        return this._paster;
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
        this._watcher?.disable();
        this._watcher = null;
        this._paster?.destroy();
        this._paster = null;
        releaseSelection();
    }
}
