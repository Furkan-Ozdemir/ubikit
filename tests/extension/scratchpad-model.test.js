// SPDX-License-Identifier: GPL-3.0-or-later
// The scratchpad window's placement model and its Shell side with a fake env
// (spec §10.2, D36). Run: gjs -m tests/extension/scratchpad-model.test.js
import {APP_ID, DEFAULT_SIZE, GEOMETRY_SETTLE_MS, isScratchpadWindow, MIN_SIZE, scratchpadCardModel, windowFrame}
    from '../../extension/ubikit@furkan.github.io/scratchpad/scratchpad-model.js';
import {ScratchpadShell} from '../../extension/ubikit@furkan.github.io/scratchpad/scratchpad-shell.js';
import {done, eq, FakeTimers, ok, test} from './harness.js';

const work = [{x: 0, y: 0, width: 1920, height: 1080}, {x: 1920, y: 0, width: 1280, height: 1024}];

test('the constants of spec §10.2', () => {
    eq(APP_ID, 'io.github.furkan.Ubikit.Scratchpad');
    eq(DEFAULT_SIZE, {width: 380, height: 300});
    eq(MIN_SIZE, {width: 280, height: 220});
    eq(GEOMETRY_SETTLE_MS, 500);
});

test('the window is recognised by its app id, else its WM class', () => {
    ok(isScratchpadWindow(APP_ID, null));
    ok(isScratchpadWindow(null, APP_ID));
    ok(!isScratchpadWindow('org.gnome.Nautilus', APP_ID));
    ok(!isScratchpadWindow(null, null));
});

test('a saved frame that is still on screen is kept', () => {
    eq(windowFrame({geometry: {x: 2000, y: 100, width: 500, height: 400, monitor: 1}, workAreas: work, pointerMonitor: 0,
        scale: 1}),
    {x: 2000, y: 100, width: 500, height: 400, monitor: 1});
});

test('a frame off every screen is centered again on the pointer monitor', () => {
    eq(windowFrame({geometry: {x: 5000, y: 100, width: 380, height: 300, monitor: 2}, workAreas: work, pointerMonitor: 1,
        scale: 1}),
    {x: 2370, y: 280, width: 380, height: 300, monitor: 1});
});

test('no saved frame: 380×300 at 58% from the bottom; tiny frames grow to the minimum', () => {
    eq(windowFrame({geometry: null, workAreas: work, pointerMonitor: 0, scale: 1}),
        {x: 770, y: 304, width: 380, height: 300, monitor: 0});
    eq(windowFrame({geometry: {x: 10, y: 10, width: 100, height: 100, monitor: 0}, workAreas: work, pointerMonitor: 0,
        scale: 1}).width, 280);
});

test('the default size follows the scale', () => {
    eq(windowFrame({geometry: null, workAreas: work, pointerMonitor: 0, scale: 2}),
        {x: 580, y: 154, width: 760, height: 600, monitor: 0});
});

test('card model: pad count and the shortcut hint only while it is on', () => {
    eq(scratchpadCardModel({status: 'running', pad_count: 3, shortcut_enabled: true,
        shortcut: '<Control><Alt><Super>n'}),
    {running: true, padCount: 3, shortcut: 'Ctrl+Alt+Super+N'});
    eq(scratchpadCardModel({status: 'running', pad_count: 1, shortcut_enabled: false,
        shortcut: '<Control><Alt><Super>n'}).shortcut, null);
    eq(scratchpadCardModel(null), {running: false, padCount: 0, shortcut: null});
});

// ---- ScratchpadShell -----------------------------------------------------

class FakeWindow {
    constructor({appId = null, wmClass = null, frame = {x: 0, y: 0, width: 380, height: 300, monitor: 0},
        type = 'NORMAL', transientFor = null} = {}) {
        this.appId = appId;
        this.wmClass = wmClass;
        this.frame = frame;
        this.type = type;
        this.transientFor = transientFor;
    }
}

class FakeScratchpadEnv extends FakeTimers {
    constructor() {
        super();
        this.windows = [];
        this.calls = [];
        this.workAreasList = work;
        this.pointer = 0;
        this.scaleFactor = 1;
        this._created = new Set();
        this._grabs = new Set();
        this._shown = new Map();
        this._frame = new Map();
        this._unmanaged = new Map();
    }

    _sub(map, win, fn) {
        const set = map.get(win) ?? new Set();
        map.set(win, set);
        const entry = {fn};
        set.add(entry);
        return () => set.delete(entry);
    }

    _fire(map, win) {
        for (const {fn} of [...map.get(win) ?? []])
            fn();
    }

    onWindowCreated(fn) {
        const entry = {fn};
        this._created.add(entry);
        return () => this._created.delete(entry);
    }

    listWindows() {
        return [...this.windows];
    }

    appIdOf(win) {
        return win.appId;
    }

    wmClassOf(win) {
        return win.wmClass;
    }

    isMainWindow(win) {
        return win.type === 'NORMAL' && win.transientFor === null;
    }

    onShown(win, fn) {
        return this._sub(this._shown, win, fn);
    }

    makeAbove(win) {
        this.calls.push(['makeAbove', win]);
    }

    stick(win) {
        this.calls.push(['stick', win]);
    }

    activate(win) {
        this.calls.push(['activate', win]);
    }

    // Mutter emits position-changed/size-changed from inside move_resize_frame.
    moveResize(win, frame) {
        this.calls.push(['moveResize', win, frame]);
        win.frame = frame;
        this._fire(this._frame, win);
    }

    onGrabOp(fn) {
        const entry = {fn};
        this._grabs.add(entry);
        return () => this._grabs.delete(entry);
    }

    frameOf(win) {
        return {...win.frame};
    }

    onFrameChanged(win, fn) {
        return this._sub(this._frame, win, fn);
    }

    onUnmanaged(win, fn) {
        return this._sub(this._unmanaged, win, fn);
    }

    workAreas() {
        return this.workAreasList;
    }

    pointerMonitor() {
        return this.pointer;
    }

    scale() {
        return this.scaleFactor;
    }

    // Test controls.
    create(win) {
        this.windows.push(win);
        for (const {fn} of [...this._created])
            fn(win);
    }

    show(win) {
        this._fire(this._shown, win);
    }

    changeFrame(win, frame) {
        win.frame = frame;
        this._fire(this._frame, win);
    }

    unmanage(win) {
        this._fire(this._unmanaged, win);
        this.windows = this.windows.filter(w => w !== win);
    }

    grab(win, began) {
        for (const {fn} of [...this._grabs])
            fn(win, began);
    }

    /** Signal subscriptions still connected. */
    get subscriptions() {
        let n = this._created.size + this._grabs.size;
        for (const map of [this._shown, this._frame, this._unmanaged]) {
            for (const set of map.values())
                n += set.size;
        }
        return n;
    }

    names(win) {
        return this.calls.filter(c => c[1] === win).map(c => c[0]);
    }
}

class FakeClient {
    constructor() {
        this.calls = [];
    }

    invoke(feature, action, args = {}, options = {}) {
        this.calls.push([feature, action, args, options]);
        return Promise.resolve({});
    }
}

function shellWith(state = {status: 'running', geometry: null}) {
    const env = new FakeScratchpadEnv();
    const client = new FakeClient();
    const states = new Map([['scratchpad', state]]);
    const shell = new ScratchpadShell({client, getStates: () => states, env});
    return {env, client, shell, states};
}

test('enable re-applies above and stick without moving', () => {
    const {env, client, shell} = shellWith();
    const pad = new FakeWindow({appId: APP_ID});
    const other = new FakeWindow({appId: 'org.gnome.Nautilus'});
    env.windows.push(other, pad);
    shell.enable();
    eq(env.names(pad), ['makeAbove', 'stick']);
    eq(env.names(other), []);
    eq(env.calls.filter(c => c[0] === 'moveResize').length, 0);
    eq(client.calls, []);
    shell.disable();
});

test('the first show pins, focuses and places the window from the saved frame', () => {
    const {env, shell} = shellWith({status: 'running',
        geometry: {x: 2000, y: 100, width: 500, height: 400, monitor: 1}});
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    env.create(pad);
    eq(env.names(pad), []);
    env.show(pad);
    eq(env.names(pad), ['makeAbove', 'stick', 'activate', 'moveResize']);
    eq(env.calls.at(-1)[2], {x: 2000, y: 100, width: 500, height: 400, monitor: 1});
    shell.disable();
});

test('a window named only when it shows is still found; others are not touched', () => {
    const {env, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow();
    const other = new FakeWindow();
    env.create(pad);
    env.create(other);
    pad.wmClass = APP_ID;
    other.appId = 'org.gnome.Nautilus';
    env.show(other);
    env.show(pad);
    eq(env.names(other), []);
    eq(env.names(pad), ['makeAbove', 'stick', 'activate', 'moveResize']);
    eq(env.calls.at(-1)[2], {x: 770, y: 304, width: 380, height: 300, monitor: 0});
    shell.disable();
});

test('the frame is sent 500 ms after the last change', () => {
    const {env, client, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    env.create(pad);
    env.show(pad);
    env.changeFrame(pad, {x: 100, y: 100, width: 400, height: 300, monitor: 0});
    env.advance(200);
    env.changeFrame(pad, {x: 120, y: 110, width: 420, height: 320, monitor: 0});
    env.advance(499);
    eq(client.calls, []);
    env.advance(1);
    eq(client.calls, [['scratchpad', 'set_geometry', {x: 120, y: 110, width: 420, height: 320, monitor: 0},
        {quiet: true}]]);
    eq(env.pending(), 0);
    shell.disable();
});

test('the first placement is sent 500 ms later', () => {
    const {env, client, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    env.create(pad);
    env.show(pad);
    env.advance(499);
    eq(client.calls, []);
    env.advance(1);
    eq(client.calls, [['scratchpad', 'set_geometry', {x: 770, y: 304, width: 380, height: 300, monitor: 0},
        {quiet: true}]]);
    shell.disable();
});

test('a move or resize grab on the window is reported while it lasts', () => {
    const {env, client, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    const other = new FakeWindow({appId: 'org.gnome.Nautilus'});
    env.create(pad);
    env.show(pad);
    env.advance(1000);
    client.calls.length = 0;
    env.grab(other, true);
    env.grab(other, false);
    eq(client.calls, []);
    env.grab(pad, true);
    eq(client.calls, [['scratchpad', 'set_grab', {active: true}, {quiet: true}]]);
    env.changeFrame(pad, {x: 100, y: 100, width: 380, height: 300, monitor: 0});
    env.grab(pad, false);
    eq(client.calls.at(-1), ['scratchpad', 'set_grab', {active: false}, {quiet: true}]);
    env.advance(500);
    eq(client.calls.at(-1), ['scratchpad', 'set_geometry', {x: 100, y: 100, width: 380, height: 300, monitor: 0},
        {quiet: true}]);
    eq(client.calls.length, 3);
    shell.disable();
    eq(client.calls.length, 3);
});

test('disable releases a grab it reported', () => {
    const {env, client, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    env.create(pad);
    env.show(pad);
    env.advance(1000);
    env.grab(pad, true);
    client.calls.length = 0;
    shell.disable();
    eq(client.calls, [['scratchpad', 'set_grab', {active: false}, {quiet: true}]]);
    eq(env.subscriptions, 0);
});

test('the last frame is sent when the window goes', () => {
    const {env, client, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    env.create(pad);
    env.show(pad);
    env.changeFrame(pad, {x: 300, y: 200, width: 400, height: 300, monitor: 0});
    env.unmanage(pad);
    eq(client.calls, [['scratchpad', 'set_geometry', {x: 300, y: 200, width: 400, height: 300, monitor: 0},
        {quiet: true}]]);
    eq(env.pending(), 0);
    env.advance(1000);
    eq(client.calls.length, 1);
    // Only window-created and the grab signals are left.
    eq(env.subscriptions, 2);
    shell.disable();
});

test('its own dialogs are not the scratchpad window', () => {
    const {env, client, shell} = shellWith({status: 'running',
        geometry: {x: 2000, y: 100, width: 500, height: 400, monitor: 1}});
    const pad = new FakeWindow({appId: APP_ID});
    const open = new FakeWindow({appId: APP_ID, type: 'DIALOG', transientFor: pad});
    env.windows.push(pad, open);
    shell.enable();
    eq(env.names(open), []);
    const chooser = new FakeWindow({appId: APP_ID, transientFor: pad});
    const modal = new FakeWindow({appId: APP_ID, type: 'MODAL_DIALOG'});
    for (const win of [chooser, modal]) {
        env.create(win);
        env.show(win);
        env.changeFrame(win, {x: 5, y: 5, width: 600, height: 500, monitor: 0});
    }
    env.advance(1000);
    env.unmanage(chooser);
    env.unmanage(modal);
    eq(env.names(chooser), []);
    eq(env.names(modal), []);
    eq(client.calls, []);
    eq(env.pending(), 0);
    shell.disable();
});

test('a window not named yet at enable is placed when it shows', () => {
    const {env, shell} = shellWith();
    const pad = new FakeWindow();
    env.windows.push(pad);
    shell.enable();
    pad.appId = APP_ID;
    env.show(pad);
    eq(env.names(pad), ['makeAbove', 'stick', 'activate', 'moveResize']);
    shell.disable();
    eq(env.subscriptions, 0);
});

test('disable leaves the window alone', () => {
    const {env, client, shell} = shellWith();
    shell.enable();
    const pad = new FakeWindow({appId: APP_ID});
    const waiting = new FakeWindow();
    env.create(pad);
    env.show(pad);
    env.create(waiting);
    env.changeFrame(pad, {x: 300, y: 200, width: 400, height: 300, monitor: 0});
    const before = env.calls.length;
    shell.disable();
    eq(env.calls.length, before);
    eq(env.pending(), 0);
    eq(env.subscriptions, 0);
    env.advance(1000);
    eq(client.calls, []);
});

done();
