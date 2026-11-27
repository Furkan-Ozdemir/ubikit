// SPDX-License-Identifier: GPL-3.0-or-later
// Places the ubikit-scratchpad window, keeps it above and on every workspace,
// and reports its frame to the daemon (spec §10.2, D30, D36, D41).
// GNOME 46 has no layer-shell: the scratchpad is an ordinary window we move.
// Every Shell call comes from `env` (scratchpad/shell-env.js; the gjs test
// fakes it), so this file imports no gi:// or resource:/// module.
import {GEOMETRY_SETTLE_MS, isScratchpadWindow, windowFrame} from './scratchpad-model.js';

export class ScratchpadShell {
    /**
     * @param {{client: object, getStates: () => Map<string, object>, env: object}} p
     */
    constructor({client, getStates, env}) {
        this._client = client;
        this._getStates = getStates;
        this._env = env;
        this._offCreated = null;
        // window → disconnect function, until it is first shown.
        this._waiting = new Map();
        // window → {offs: [], timer, frame}
        this._tracked = new Map();
    }

    enable() {
        this._offCreated = this._env.onWindowCreated(win => this._onCreated(win));
        // A window that is already open (the extension came back after an
        // unlock) keeps its place; only above and stick are applied again.
        for (const win of this._env.listWindows()) {
            if (this._tracked.has(win))
                continue;
            // Not named yet: placed when it shows, like a new window.
            if (!this._isNamed(win)) {
                this._onCreated(win);
                continue;
            }
            if (!this._isScratchpad(win))
                continue;
            this._env.makeAbove(win);
            this._env.stick(win);
            this._track(win);
        }
    }

    /** Only drops the signals and timers: the window stays as it is (§10.2). */
    disable() {
        this._offCreated?.();
        this._offCreated = null;
        for (const off of [...this._waiting.values()])
            off();
        this._waiting.clear();
        for (const entry of this._tracked.values())
            this._drop(entry);
        this._tracked.clear();
    }

    _isNamed(win) {
        return Boolean(this._env.appIdOf(win) || this._env.wmClassOf(win));
    }

    _hasScratchpadName(win) {
        return isScratchpadWindow(this._env.appIdOf(win), this._env.wmClassOf(win));
    }

    // Only the main window: the app's own dialogs (an in-process file
    // chooser) share its app id but are transient or not NORMAL.
    _isScratchpad(win) {
        return this._hasScratchpadName(win) && this._env.isMainWindow(win);
    }

    // A Wayland window may have no app id (nor its parent) yet at
    // window-created; both are set by the time it is first shown, which is
    // also where it is placed.
    _onCreated(win) {
        if (this._waiting.has(win) || this._tracked.has(win))
            return;
        if (this._isNamed(win) && !this._hasScratchpadName(win))
            return;
        const offs = [];
        const off = () => {
            this._waiting.delete(win);
            for (const fn of offs.splice(0))
                fn();
        };
        offs.push(this._env.onShown(win, () => {
            off();
            this._onShown(win);
        }));
        offs.push(this._env.onUnmanaged(win, () => off()));
        this._waiting.set(win, off);
    }

    _onShown(win) {
        if (!this._isScratchpad(win))
            return;
        this._env.makeAbove(win);
        this._env.stick(win);
        this._env.activate(win);
        const geometry = this._getStates()?.get('scratchpad')?.geometry ?? null;
        this._env.moveResize(win, windowFrame({
            geometry,
            workAreas: this._env.workAreas(),
            pointerMonitor: this._env.pointerMonitor(),
            scale: this._env.scale(),
        }));
        this._track(win);
    }

    _track(win) {
        const entry = {offs: [], timer: 0, frame: this._env.frameOf(win)};
        entry.offs.push(this._env.onFrameChanged(win, () => {
            entry.frame = this._env.frameOf(win);
            this._clearTimer(entry);
            entry.timer = this._env.timeout(GEOMETRY_SETTLE_MS, () => {
                entry.timer = 0;
                this._send(entry.frame);
            });
        }));
        entry.offs.push(this._env.onUnmanaged(win, () => {
            this._drop(entry);
            this._tracked.delete(win);
            this._send(entry.frame);
        }));
        this._tracked.set(win, entry);
    }

    _clearTimer(entry) {
        if (entry.timer) {
            this._env.clearTimeout(entry.timer);
            entry.timer = 0;
        }
    }

    _drop(entry) {
        this._clearTimer(entry);
        for (const off of entry.offs.splice(0))
            off();
    }

    _send(frame) {
        if (!frame)
            return;
        this._client?.invoke('scratchpad', 'set_geometry', {
            x: Math.round(frame.x),
            y: Math.round(frame.y),
            width: Math.round(frame.width),
            height: Math.round(frame.height),
            monitor: Math.max(0, frame.monitor ?? 0),
        }, {quiet: true});
    }
}
