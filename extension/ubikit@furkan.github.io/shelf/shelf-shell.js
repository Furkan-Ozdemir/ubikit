// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// Places the ubikit-shelf window and opens it while dragging (spec §10.5).
// GNOME 46 has no layer-shell: the shelf is an ordinary window we move,
// keep above and stick to every workspace.
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {appKey} from '../clipboard/paste-model.js';
import {focusAppId} from '../clipboard/watcher.js';
import {clampToWorkArea, dragKind, shakeAnchor, ShakeDetector} from './drag-model.js';

export const SHELF_APP_ID = 'io.github.furkan.Ubikit.Shelf';

let active = null;

/** The enabled ShelfShell, for the Tools card and the top bar button. */
export function activeShelfShell() {
    return active;
}
// 60 Hz pointer sampling, only while a content drag is in progress.
const SAMPLE_MS = 16;
const PILL_WIDTH = 160;
const NAUTILUS_KEY = 'org.gnome.nautilus';
// A request whose window never mapped (the shelf was already open) must not
// place a later, unrelated one.
const PENDING_MS = 3000;

function monitorAt(x, y) {
    const monitors = Main.layoutManager.monitors;
    const i = monitors.findIndex(m => x >= m.x && x < m.x + m.width && y >= m.y && y < m.y + m.height);
    return i >= 0 ? i : Main.layoutManager.primaryIndex;
}

function nowMs() {
    return GLib.get_monotonic_time() / 1000;
}

export class ShelfShell {
    constructor({client, getStates, indicatorAnchor}) {
        this._client = client;
        this._getStates = getStates;
        this._indicatorAnchor = indicatorAnchor;
        // MetaWindow → {ids, placed}
        this._windows = new Map();
        // MetaWindow → disconnect function, until it has an app id or WM class.
        this._unnamed = new Map();
        this._pending = null;
        this._createdId = 0;
        this._beginId = 0;
        this._endId = 0;
        this._sampleId = 0;
        this._detector = null;
        this._unknownDrag = false;
        this._zoneOpen = false;
    }

    enable() {
        this._createdId = global.display.connect('window-created', (_display, win) => this._onWindowCreated(win));
        // A shelf that is already open (extension re-enabled after unlock) stays where it is.
        for (const actor of global.get_window_actors())
            this._maybeTrack(actor.meta_window, false);
        this._beginId = Main.xdndHandler.connect('drag-begin', () => this._onDragBegin());
        this._endId = Main.xdndHandler.connect('drag-end', () => this._onDragEnd());
        active = this;
    }

    disable() {
        if (active === this)
            active = null;
        this._stopSampling();
        if (this._createdId)
            global.display.disconnect(this._createdId);
        if (this._beginId)
            Main.xdndHandler.disconnect(this._beginId);
        if (this._endId)
            Main.xdndHandler.disconnect(this._endId);
        this._createdId = this._beginId = this._endId = 0;
        for (const drop of [...this._unnamed.values()])
            drop();
        this._unnamed.clear();
        for (const [win, {ids}] of this._windows) {
            for (const id of ids)
                win.disconnect(id);
        }
        this._windows.clear();
        this._zoneOpen = false;
        this._pending = null;
        this._client = null;
    }

    /** Opens the shelf and remembers why, so the window lands in the right place. */
    open(reason, x = null, y = null) {
        this._pending = {reason, x, y, at: nowMs()};
        const args = x === null ? {reason} : {reason, x: Math.round(x), y: Math.round(y)};
        this._client?.invoke('shelf', 'open', args);
        // A shake while the drop zone is already showing moves it under the pointer.
        if (reason === 'shake') {
            for (const win of this._windows.keys()) {
                if (this._showing(win))
                    this._place(win);
            }
        }
    }

    toggle(reason) {
        this._pending = {reason, x: null, y: null, at: nowMs()};
        this._client?.invoke('shelf', 'toggle', {reason});
    }

    _state() {
        return this._getStates()?.get('shelf') ?? null;
    }

    _isShelf(win) {
        if (!win)
            return false;
        const id = win.get_gtk_application_id?.() ?? null;
        return id === SHELF_APP_ID || win.get_wm_class() === SHELF_APP_ID;
    }

    _showing(win) {
        return !win.minimized && win.get_compositor_private()?.visible === true;
    }

    // A Wayland window has no app id or WM class yet at window-created
    // (G2 measurement); they follow right after, before the window shows.
    _onWindowCreated(win) {
        if (this._isShelf(win)) {
            this._maybeTrack(win, true);
            return;
        }
        if (win.get_gtk_application_id?.() || win.get_wm_class() || this._unnamed.has(win))
            return;
        const ids = [];
        const drop = () => {
            this._unnamed.delete(win);
            for (const id of ids.splice(0))
                win.disconnect(id);
        };
        const named = () => {
            if (!win.get_gtk_application_id?.() && !win.get_wm_class())
                return;
            drop();
            this._maybeTrack(win, true);
        };
        ids.push(win.connect('notify::gtk-application-id', named));
        ids.push(win.connect('notify::wm-class', named));
        ids.push(win.connect('unmanaged', () => drop()));
        this._unnamed.set(win, drop);
    }

    _maybeTrack(win, place) {
        if (!this._isShelf(win) || this._windows.has(win))
            return;
        const entry = {ids: [], placed: !place};
        entry.ids = [
            // Placed once when it maps; later shows only for a new request.
            win.connect('shown', () => {
                if (!entry.placed || this._freshPending())
                    this._place(win);
            }),
            win.connect('size-changed', () => this._clamp(win)),
            win.connect('unmanaged', () => this._untrack(win)),
        ];
        this._windows.set(win, entry);
        if (place && this._showing(win))
            this._place(win);
    }

    _untrack(win) {
        const entry = this._windows.get(win);
        for (const id of entry?.ids ?? [])
            win.disconnect(id);
        this._windows.delete(win);
    }

    _freshPending() {
        return this._pending !== null && nowMs() - this._pending.at <= PENDING_MS;
    }

    _anchorFor(pending, width) {
        const state = this._state();
        switch (pending?.reason) {
        case 'shake':
            return shakeAnchor(pending.x, pending.y);
        case 'drop_zone':
            if (state?.drop_zone_placement === 'top-center') {
                const area = Main.layoutManager.getWorkAreaForMonitor(Main.layoutManager.primaryIndex);
                return {x: area.x + Math.round((area.width - width) / 2), y: area.y + 8};
            }
            return this._indicatorAnchor();
        case 'panel':
        case 'files':
            return this._indicatorAnchor();
        default: {
            // The keyboard shortcut (Task 9) and Files' "Add to Shelf" invoke
            // the daemon directly; Files is focused only in the second case.
            const app = focusAppId();
            if (app && appKey(app) === NAUTILUS_KEY)
                return this._indicatorAnchor();
            const [x, y] = global.get_pointer();
            return shakeAnchor(x, y);
        }
        }
    }

    _place(win) {
        const pending = this._freshPending() ? this._pending : null;
        this._pending = null;
        const entry = this._windows.get(win);
        if (entry)
            entry.placed = true;
        const rect = win.get_frame_rect();
        const anchor = this._anchorFor(pending, rect.width || PILL_WIDTH);
        const area = Main.layoutManager.getWorkAreaForMonitor(monitorAt(anchor.x, anchor.y));
        const {x, y} = clampToWorkArea({x: anchor.x, y: anchor.y, width: rect.width, height: rect.height}, area);
        win.move_frame(true, x, y);
        win.make_above();
        win.stick();
    }

    _clamp(win) {
        const rect = win.get_frame_rect();
        const area = Main.layoutManager.getWorkAreaForMonitor(win.get_monitor());
        const {x, y} = clampToWorkArea(rect, area);
        if (x !== rect.x || y !== rect.y)
            win.move_frame(true, x, y);
    }

    _dndMimes() {
        return global.display.get_selection().get_mimetypes(Meta.SelectionType.SELECTION_DND);
    }

    _onDragBegin() {
        // A drag-begin without a drag-end before it: start over.
        this._stopSampling();
        const s = this._state();
        if (s?.status !== 'running' || s.dnd !== 'supported' || !(s.shake_to_open || s.drop_zone))
            return;
        const kind = dragKind(this._dndMimes());
        if (kind === 'other')
            return;
        const app = focusAppId();
        if (app && (s.excluded_apps ?? []).includes(appKey(app)))
            return;
        this._unknownDrag = kind === 'unknown';
        if (s.drop_zone) {
            this._zoneOpen = true;
            this.open('drop_zone');
        }
        if (!s.shake_to_open && !this._unknownDrag)
            return;
        if (s.shake_to_open) {
            const scale = global.display.get_monitor_scale(global.display.get_current_monitor());
            this._detector = new ShakeDetector({scale});
        }
        this._sampleId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, SAMPLE_MS, () => this._sample());
    }

    _sample() {
        if (this._unknownDrag) {
            const kind = dragKind(this._dndMimes());
            if (kind === 'other') {
                // Not content after all (the types arrived late): undo.
                this._sampleId = 0;
                this._onDragEnd();
                return GLib.SOURCE_REMOVE;
            }
            if (kind === 'content')
                this._unknownDrag = false;
        }
        if (this._detector) {
            const [x, y] = global.get_pointer();
            if (this._detector.push(x, y, nowMs()))
                this.open('shake', x, y);
        } else if (!this._unknownDrag) {
            this._sampleId = 0;
            return GLib.SOURCE_REMOVE;
        }
        return GLib.SOURCE_CONTINUE;
    }

    _stopSampling() {
        if (this._sampleId) {
            GLib.source_remove(this._sampleId);
            this._sampleId = 0;
        }
        this._detector = null;
        this._unknownDrag = false;
    }

    _onDragEnd() {
        this._stopSampling();
        if (this._zoneOpen) {
            this._zoneOpen = false;
            this._client?.invoke('shelf', 'drag_ended', {}, {quiet: true});
        }
    }
}
