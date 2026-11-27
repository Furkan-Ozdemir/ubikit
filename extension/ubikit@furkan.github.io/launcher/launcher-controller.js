// SPDX-License-Identifier: GPL-3.0-or-later
// The quick panel's decisions (spec §7.3–7.7), apart from its St view: what
// a tile does, the key table, the Esc chain, edit mode and the layout sent to
// the daemon. Every Shell call goes through the injected view, openers and
// timers, so this file imports only pure modules.
import {available, dismissesOnOutside, escapeStep, gridIndex, hasOptions, hiddenChips, hideItem, keyAction,
    launchDelay, moveItem, moveTo, restoreItem, RUN, tiles} from './launcher-model.js';
import {followSeq} from '../ui/surface-model.js';

const FEATURE = 'quick_launcher';

/** {order, hidden} of a state or a set_layout reply, or null when it has none. */
function layoutOf(value) {
    if (!Array.isArray(value?.order) || !Array.isArray(value?.hidden))
        return null;
    return {order: [...value.order], hidden: [...value.hidden]};
}

function sameLayout(a, b) {
    return JSON.stringify(a) === JSON.stringify(b);
}

export class LauncherController {
    /**
     * @param {object} p
     * @param {object} p.client dbus/client.js (invoke, openSettings)
     * @param {object} p.view {render(model), showHosted(card), hideHosted(), close(), bell()}
     * @param {() => Map<string, object>} p.getStates live feature states
     * @param {() => object[]} p.getFeatures the visible catalog entries
     * @param {{quickWindow: () => void, cleaning: (source: string) => void}} p.openers
     * @param {{timeout: (ms: number, fn: () => void) => *, clearTimeout: (id: *) => void}} p.timers
     */
    constructor({client, view, getStates, getFeatures, openers, timers}) {
        this._client = client;
        this._view = view;
        this._getStates = getStates;
        this._getFeatures = getFeatures;
        this._openers = openers;
        this._timers = timers;
        this._open = false;
        this._destroyed = false;
        this._selected = 0;
        this._editing = false;
        this._hosted = null;     // {id, card} of the hosted tool on show
        this._options = null;    // id whose options card is open
        this._layout = null;     // local layout; null follows the daemon's state
        this._stateLayout = undefined;
        this._layoutSeq = 0;
        this._pendingLayouts = 0;
        this._lastOpenSeq = null;
        this._launches = new Set();
    }

    get isOpen() {
        return this._open;
    }

    open() {
        if (this._destroyed || this._open)
            return;
        this._open = true;
        this._selected = 0;
        this._editing = false;
        this._hosted = null;
        this._options = null;
        this._render();
    }

    /** @param {string} reason why it closed ('escape', 'launch', 'outside', …) */
    close(reason) {
        if (!this._open)
            return;
        this._open = false;
        this._editing = false;
        this._hosted = null;
        this._options = null;
        this._view.close(reason);
    }

    toggle() {
        if (this._open)
            this.close('toggle');
        else
            this.open();
    }

    /**
     * A key press the view did not take: env.describeKey() plus `isShortcut`
     * (the quick panel accelerator) and, if known, `preedit`.
     *
     * @returns {boolean} whether the key was handled
     */
    onKey(e) {
        if (!this._open)
            return false;
        const action = keyAction({...e, editing: this._editing});
        if (action === null)
            return false;
        switch (action.type) {
        case 'close':
            this.close('shortcut');
            return true;
        case 'escape':
            this._escape();
            return true;
        }
        // With a hosted tool on show the grid is hidden: its keys belong to the tool.
        if (this._hosted)
            return false;
        const shown = this._tiles();
        switch (action.type) {
        case 'move':
            if (shown.length > 0)
                this._selected = gridIndex(this._selected, action.key, shown.length);
            this._render();
            return true;
        case 'run-selected':
            this._run(shown[this._selected]);
            return true;
        case 'run-nth':
            this._run(shown[action.n - 1]);
            return true;
        case 'move-tile':
            if (shown[this._selected])
                this.move(shown[this._selected].id, action.delta);
            return true;
        case 'hide-selected':
            if (shown[this._selected])
                this.hide(shown[this._selected].id);
            return true;
        }
        return false;
    }

    /** A tile was clicked (or run from the keyboard). */
    activate(id) {
        if (!this._open)
            return;
        // Hidden and unavailable items have no tile to run.
        const tile = this._tiles().find(t => t.id === id);
        if (!tile) {
            this._view.bell();
            return;
        }
        if (tile.error) {
            this._client.openSettings(id);
            this.close('settings');
            return;
        }
        if (this._editing) {
            if (hasOptions(id)) {
                this._options = this._options === id ? null : id;
                this._render();
            }
            return;
        }
        const run = RUN[id];
        switch (run.kind) {
        case 'toggle':
            this._invoke(id, run.action);
            break;
        case 'hosted':
            this._hosted = {id, card: run.card};
            this._options = null;
            this._view.showHosted(run.card);
            this._render();
            break;
        case 'launch':
            this.close('launch');
            this._launchLater(id);
            break;
        }
    }

    toggleEdit() {
        if (!this._open)
            return;
        this._editing = !this._editing;
        this._options = null;
        this._render();
    }

    hide(id) {
        if (this._open && this._tiles().some(t => t.id === id))
            this._setLayout(hideItem(this._currentLayout(), id));
    }

    restore(id) {
        if (this._open && this._chips().some(c => c.id === id))
            this._setLayout(restoreItem(this._currentLayout(), id));
    }

    move(id, delta) {
        if (this._open)
            this._reorder(id, ids => moveItem(this._currentLayout(), id, delta, ids));
    }

    dropAt(id, visibleIndex) {
        if (this._open)
            this._reorder(id, ids => moveTo(this._currentLayout(), id, visibleIndex, ids));
    }

    /** @returns {boolean} whether the panel closed */
    onOutsideClick() {
        if (!this._open)
            return false;
        if (!dismissesOnOutside({hosted: this._hosted !== null, editing: this._editing}))
            return false;
        this.close('outside');
        return true;
    }

    /** Feature states changed: tiles update in place; a grown quick_launcher.open_seq opens the panel. */
    onStates(states) {
        if (this._destroyed)
            return;
        const own = states?.get?.(FEATURE);
        const stateLayout = layoutOf(own);
        if (!sameLayout(stateLayout, this._stateLayout)) {
            this._stateLayout = stateLayout;
            // A request in flight is answered by its reply, which wins.
            if (this._pendingLayouts === 0)
                this._layout = null;
        }
        const {seq, fire} = followSeq(this._lastOpenSeq, own, 'open_seq');
        this._lastOpenSeq = seq;
        if (fire && !this._open) {
            this.open();
            return;
        }
        if (this._hosted && !available(this._hosted.id, this._features(), this._states())) {
            this._hosted = null;
            this._view.hideHosted();
        }
        this._render();
    }

    /** Cancels everything, pending launches included. */
    destroy() {
        if (this._destroyed)
            return;
        this.close('destroy');
        this._destroyed = true;
        for (const id of this._launches)
            this._timers.clearTimeout(id);
        this._launches.clear();
    }

    // ---- internals --------------------------------------------------------

    _states() {
        return this._getStates?.() ?? new Map();
    }

    _features() {
        return this._getFeatures?.() ?? [];
    }

    _currentLayout() {
        return this._layout ?? layoutOf(this._states().get(FEATURE)) ?? {order: [], hidden: []};
    }

    _tiles() {
        return tiles(this._currentLayout(), this._features(), this._states());
    }

    _chips() {
        return hiddenChips(this._currentLayout(), this._features(), this._states());
    }

    _render() {
        if (!this._open)
            return;
        const shown = this._tiles();
        const chips = this._chips();
        this._selected = Math.max(0, Math.min(this._selected, shown.length - 1));
        if (this._options !== null && !shown.some(t => t.id === this._options))
            this._options = null;
        let empty = null;
        if (shown.length === 0)
            empty = chips.length > 0 ? 'all-hidden' : 'none-installed';
        this._view.render({
            tiles: shown,
            chips,
            selected: this._selected,
            editing: this._editing,
            hosted: this._hosted?.card ?? null,
            options: this._options,
            empty,
        });
    }

    _escape() {
        switch (escapeStep({hosted: this._hosted !== null, options: this._options !== null, editing: this._editing})) {
        case 'close-hosted':
            this._hosted = null;
            this._view.hideHosted();
            this._render();
            break;
        case 'close-options':
            this._options = null;
            this._render();
            break;
        case 'leave-edit':
            this._editing = false;
            this._options = null;
            this._render();
            break;
        default:
            this.close('escape');
        }
    }

    _run(tile) {
        if (tile)
            this.activate(tile.id);
        else
            this._view.bell();
    }

    _launchLater(id) {
        const timer = this._timers.timeout(launchDelay(id), () => {
            this._launches.delete(timer);
            this._launch(id);
        });
        this._launches.add(timer);
    }

    _launch(id) {
        try {
            switch (id) {
            case 'clipboard_history':
                this._openers.quickWindow();
                break;
            case 'cleaning_mode':
                this._openers.cleaning('launcher');
                break;
            case 'scratchpad':
                this._invoke('scratchpad', 'open');
                break;
            case 'shelf':
                this._invoke('shelf', 'open', {reason: 'panel'});
                break;
            }
        } catch (e) {
            console.warn(`Ubikit: quick panel could not open ${id}: ${e.message}`);
        }
    }

    /** The client reports its own errors; this only keeps a rejection from going unhandled. */
    _invoke(feature, action, args) {
        const call = args === undefined
            ? this._client.invoke(feature, action)
            : this._client.invoke(feature, action, args);
        return Promise.resolve(call).catch(e => {
            console.warn(`Ubikit: ${feature}.${action}: ${e?.message ?? e}`);
            return null;
        });
    }

    _reorder(id, next) {
        const shown = this._tiles();
        const wasSelected = shown[this._selected]?.id === id;
        this._setLayout(next(shown.map(t => t.id)));
        if (wasSelected) {
            const at = this._tiles().findIndex(t => t.id === id);
            if (at >= 0 && at !== this._selected) {
                this._selected = at;
                this._render();
            }
        }
    }

    /** Draws `layout` now and sends it; the reply's order and hidden win. */
    _setLayout(layout) {
        if (sameLayout(layout, this._currentLayout()))
            return;
        this._layout = layout;
        this._render();
        const seq = ++this._layoutSeq;
        this._pendingLayouts++;
        this._invoke(FEATURE, 'set_layout', {order: layout.order, hidden: layout.hidden}).then(reply => {
            this._pendingLayouts--;
            if (this._destroyed || seq !== this._layoutSeq)
                return;
            // A failed request (null) falls back to the daemon's state.
            this._layout = layoutOf(reply);
            this._render();
        });
    }
}
