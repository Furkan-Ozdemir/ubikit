// SPDX-License-Identifier: GPL-3.0-or-later
// Shared harness for the standalone tests/extension/*.test.js files.
// Each file imports it, calls test() for each case and done() at the end.
/* global TextDecoder */
import GLib from 'gi://GLib';
import System from 'system';

let failures = 0;

export function test(name, fn) {
    try {
        fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

export function eq(actual, expected) {
    const a = JSON.stringify(actual);
    const b = JSON.stringify(expected);
    if (a !== b)
        throw new Error(`expected ${b}, got ${a}`);
}

export function ok(condition, message = 'expected true') {
    if (!condition)
        throw new Error(message);
}

/** Reads a JSON file relative to the repository root. */
export function readJson(relative) {
    const here = GLib.path_get_dirname(GLib.filename_from_uri(import.meta.url)[0]);
    const path = GLib.build_filenamev([here, '..', '..', relative]);
    const [, bytes] = GLib.file_get_contents(path);
    return JSON.parse(new TextDecoder().decode(bytes));
}

export function done() {
    if (failures > 0) {
        printerr(`${failures} test(s) failed`);
        System.exit(1);
    }
}

// ---- Shell fakes (Phase 6 §6) ----------------------------------------------
// FakeMain has the shape of ui/shell-env.js shellModalEnv(); the gjs tests of
// the Shell-side classes (ModalSurface and the ones built on it) pass it as
// their `env`.

/** A Clutter actor stand-in: signals and destruction. */
export class FakeActor {
    constructor(name = 'actor') {
        this.name = name;
        this.destroyed = false;
        this._handlers = new Map();
        this._nextId = 1;
    }

    connect(name, fn) {
        const id = this._nextId++;
        this._handlers.set(id, {name, fn});
        return id;
    }

    disconnect(id) {
        if (!this._handlers.delete(id))
            throw new Error(`${this.name}: no handler ${id}`);
    }

    /** Calls the handlers of `name` as (actor, ...args); a `true` return stops the rest. */
    emit(name, ...args) {
        let result;
        for (const {name: n, fn} of [...this._handlers.values()]) {
            if (n !== name)
                continue;
            result = fn(this, ...args);
            if (result === true)
                break;
        }
        return result;
    }

    destroy() {
        if (this.destroyed)
            return;
        this.emit('destroy');
        this.destroyed = true;
    }

    /** Handlers still connected (any signal). */
    get handlerCount() {
        return this._handlers.size;
    }
}

/** A Clutter grab stand-in: `keyboard` is whether the seat state has KEYBOARD. */
export class FakeGrab {
    constructor(keyboard = true) {
        this.keyboard = keyboard;
    }
}

/** The shellModalEnv() shape, recording what the code under test asks of the Shell. */
export class FakeMain {
    constructor() {
        this.actionModes = {SYSTEM_MODAL: 'SYSTEM_MODAL', NONE: 'NONE'};
        // Clutter.EVENT_PROPAGATE / Clutter.EVENT_STOP.
        this.propagate = false;
        this.stop = true;
        this.added = [];
        this.pushed = [];
        this.popped = [];
        this.bells = [];
        this.keyboard = true;
        this.boxes = new Map();
        this.scaleFactor = 1;
        this.workAreas = [{x: 0, y: 0, width: 1920, height: 1080}];
        this.monitor = 0;
        this._preedit = false;
        this._held = new Set();
        this._overview = new Set();
        this._locked = new Set();
    }

    addToUi(actor) {
        this.added.push(actor);
    }

    pushModal(actor, mode) {
        const grab = new FakeGrab(this.keyboard);
        this.pushed.push({actor, mode});
        this._held.add(grab);
        return grab;
    }

    /** Throws on a grab that is not held, as Main.popModal() does ("incorrect pop"). */
    popModal(grab) {
        if (!this._held.delete(grab))
            throw new Error('incorrect pop');
        this.popped.push(grab);
    }

    hasKeyboard(grab) {
        return grab.keyboard;
    }

    /** Grabs pushed and not popped yet. */
    get held() {
        return this._held.size;
    }

    onOverviewShowing(fn) {
        return this._listen(this._overview, fn);
    }

    onLocked(fn) {
        return this._listen(this._locked, fn);
    }

    _listen(set, fn) {
        const entry = {fn};
        set.add(entry);
        return () => set.delete(entry);
    }

    showOverview() {
        for (const {fn} of [...this._overview])
            fn();
    }

    lock() {
        for (const {fn} of [...this._locked])
            fn();
    }

    /** Listeners still subscribed to the overview and the lock. */
    get listeners() {
        return this._overview.size + this._locked.size;
    }

    setPreedit(on) {
        this._preedit = on;
    }

    preedit() {
        return this._preedit;
    }

    /** Fake key events are already described: {key, accel, ctrl, …}. */
    describeKey(event) {
        return event;
    }

    /** Fake pointer events are {x, y}. */
    eventCoords(event) {
        return [event.x, event.y];
    }

    boxOf(actor) {
        return this.boxes.get(actor) ?? null;
    }

    bell(text) {
        this.bells.push(text);
    }

    scale() {
        return this.scaleFactor;
    }

    workAreaAt(monitorIndex) {
        return this.workAreas[monitorIndex] ?? null;
    }

    pointerMonitor() {
        return this.monitor;
    }
}

/** One-shot timers on a fake millisecond clock. */
export class FakeTimers {
    constructor() {
        this._now = 0;
        this._nextId = 1;
        this._timers = new Map();
    }

    timeout(ms, fn) {
        const id = this._nextId++;
        this._timers.set(id, {due: this._now + ms, fn});
        return id;
    }

    clearTimeout(id) {
        this._timers.delete(id);
    }

    nowMs() {
        return this._now;
    }

    /**
     * Moves the clock by `ms`, running the timers due by then in due order
     * (ties in creation order), timers added meanwhile included.
     */
    advance(ms) {
        const end = this._now + ms;
        for (;;) {
            let next = null;
            for (const [id, t] of this._timers) {
                if (t.due <= end && (next === null || t.due < next[1].due))
                    next = [id, t];
            }
            if (next === null)
                break;
            this._timers.delete(next[0]);
            this._now = next[1].due;
            next[1].fn();
        }
        this._now = end;
    }

    sleep(ms) {
        return new Promise(resolve => this.timeout(ms, resolve));
    }

    pending() {
        return this._timers.size;
    }
}

/** Resolves once the pending promise jobs have run (one idle turn of the main loop). */
export function flush() {
    return new Promise(resolve => GLib.idle_add(GLib.PRIORITY_LOW, () => {
        resolve();
        return GLib.SOURCE_REMOVE;
    }));
}
