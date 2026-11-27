// SPDX-License-Identifier: GPL-3.0-or-later
// Cleaning mode against a fake Shell (spec §9.2, §13.5, §18, §19.4).
// Run: gjs -m tests/extension/cleaning-mode.test.js
import System from 'system';

import {GESTURES_BLOCKED, MEDIA_KEYS_BLOCKED, MEDIA_KEYS_VIA_INJECTION, VISIBLE_MODE}
    from '../../extension/ubikit@furkan.github.io/cleaning/capabilities.js';
import {activeCleaningMode, CleaningMode} from '../../extension/ubikit@furkan.github.io/cleaning/cleaning-mode.js';
import {eq, FakeActor, FakeMain, FakeTimers, flush, ok} from './harness.js';

let failures = 0;

// The harness test() never awaits; these cases do (preflight F3).
async function atest(name, fn) {
    try {
        await fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

/** buildOverlay()'s result: records what CleaningMode shows. */
class FakeOverlay {
    constructor(options) {
        this.options = options;
        this.root = new FakeActor('cleaning-root');
        this.content = this.root;
        this.progress = [];
        this.remaining = [];
        this.rebuilds = 0;
        this.destroyed = false;
    }

    setProgress(n) {
        this.progress.push(n);
    }

    setRemaining(minutes) {
        this.remaining.push(minutes);
    }

    rebuild() {
        this.rebuilds++;
    }

    destroy() {
        this.destroyed = true;
        this.root.destroy();
    }
}

/** shellCleaningEnv(): FakeMain plus the cleaning-only fields. */
class FakeCleaningEnv extends FakeMain {
    constructor(timers) {
        super();
        this.timers = timers;
        this.buttonsHeld = false;
        this.osds = [];
        this.overlays = [];
        this.closedSurfaces = 0;
        this.sessionFns = new Set();
        this.monitorFns = new Set();
        this.suppressCalls = 0;
        this.suppressRestores = 0;
        this.swipeCalls = 0;
        this.swipeRestores = 0;
    }

    pointerButtonsHeld() {
        return this.buttonsHeld;
    }

    timeout(ms, fn) {
        return this.timers.timeout(ms, fn);
    }

    clearTimeout(id) {
        this.timers.clearTimeout(id);
    }

    nowMs() {
        return this.timers.nowMs();
    }

    osd(iconName, text) {
        this.osds.push([iconName, text]);
    }

    closeUbikitSurfaces() {
        this.closedSurfaces++;
    }

    buildOverlay(options) {
        const overlay = new FakeOverlay(options);
        this.overlays.push(overlay);
        return overlay;
    }

    onSessionActive(fn) {
        this.sessionFns.add(fn);
        return () => this.sessionFns.delete(fn);
    }

    emitSessionActive(active) {
        for (const fn of [...this.sessionFns])
            fn(active);
    }

    onMonitorsChanged(fn) {
        this.monitorFns.add(fn);
        return () => this.monitorFns.delete(fn);
    }

    emitMonitorsChanged() {
        for (const fn of [...this.monitorFns])
            fn();
    }

    suppressAccelerators() {
        this.suppressCalls++;
        return () => this.suppressRestores++;
    }

    disableSwipes() {
        this.swipeCalls++;
        return () => this.swipeRestores++;
    }
}

function cleaningState(fields = {}) {
    return {status: 'running', keep_screen_visible: false, auto_unlock_minutes: 5, show_in_panel: true,
        lock_seq: 0, active: false, since: null, last_end: null, ...fields};
}

function statesOf(fields) {
    return new Map([['cleaning_mode', cleaningState(fields)]]);
}

function setup(fields = {}) {
    const timers = new FakeTimers();
    const env = new FakeCleaningEnv(timers);
    const reports = [];
    const calls = [];
    const client = {
        invoke(feature, action, args, options) {
            calls.push([feature, action, options]);
            reports.push(args);
            return Promise.resolve({});
        },
    };
    const mode = new CleaningMode({client, env});
    mode.onStates(statesOf(fields));
    return {timers, env, reports, calls, mode};
}

function key(name, timeMs, repeated = false) {
    return {key: name, accel: name, ctrl: false, alt: false, shift: false, super: false, repeated,
        isModifier: false, timeMs};
}

function press(env, name, timeMs, repeated = false) {
    return env.overlays.at(-1).root.emit('key-press-event', key(name, timeMs, repeated));
}

await atest('grab without keyboard: no lock, bell, OSD, grab_failed', async () => {
    const {env, reports, calls, mode} = setup();
    env.keyboard = false;
    eq(await mode.start('panel'), false);
    eq(env.closedSurfaces, 1);
    eq(env.bells.length, 1);
    eq(env.osds, [['dialog-warning-symbolic', 'Could not lock the keyboard']]);
    eq(reports, [{active: false, reason: 'grab_failed'}]);
    eq(calls, [['cleaning_mode', 'report_active', {quiet: true}]]);
    eq(env.overlays.length, 1);
    ok(env.overlays[0].destroyed, 'the overlay is destroyed');
    eq(mode.active, false);
    eq(env.held, 0);
    env.keyboard = true;
    eq(await mode.start('panel'), true, 'a later attempt locks');
});

await atest('an overlay that fails to build: no lock, idle again, grab_failed', async () => {
    const timers = new FakeTimers();
    const env = new FakeCleaningEnv(timers);
    const reports = [];
    let idle = 0;
    const client = {
        invoke(feature, action, args) {
            reports.push(args);
            return Promise.resolve({});
        },
    };
    const mode = new CleaningMode({client, env, onIdle: () => idle++});
    mode.onStates(statesOf({}));
    env.buildOverlay = () => {
        throw new Error('monitor 3 is gone');
    };
    eq(await mode.start('panel'), false);
    eq(mode.busy, false, 'not stuck in waiting');
    eq(mode.active, false);
    eq(env.pushed.length, 0);
    eq(env.held, 0);
    eq(timers.pending(), 0);
    eq(env.bells.length, 1);
    eq(env.osds, [['dialog-warning-symbolic', 'Could not lock the keyboard']]);
    eq(reports, [{active: false, reason: 'grab_failed'}]);
    eq(idle, 1);
    // A Shell call failing after the overlay exists destroys that overlay.
    const later = setup();
    later.env.buildOverlay = function (options) {
        const overlay = FakeCleaningEnv.prototype.buildOverlay.call(this, options);
        this.pushModal = () => {
            throw new Error('pushModal failed');
        };
        return overlay;
    };
    eq(await later.mode.start('panel'), false);
    eq(later.env.overlays.length, 1);
    ok(later.env.overlays[0].destroyed, 'the half-built overlay is destroyed');
    eq(later.mode.busy, false);
    eq(later.env.held, 0);
    eq(later.reports, [{active: false, reason: 'grab_failed'}]);
    delete later.env.pushModal;
    later.env.buildOverlay = FakeCleaningEnv.prototype.buildOverlay;
    eq(await later.mode.start('panel'), true, 'a later attempt locks');
});

await atest('waits for the mouse button, at most 5 s', async () => {
    const released = setup();
    released.env.buttonsHeld = true;
    const first = released.mode.start('panel');
    released.timers.advance(4985);
    eq(released.env.pushed.length, 0);
    eq(released.env.overlays.length, 0);
    released.env.buttonsHeld = false;
    released.timers.advance(15);
    eq(released.env.pushed.length, 1);
    eq(released.env.pushed[0].mode, 'NONE');
    eq(await first, true);
    eq(released.mode.active, true);

    const stuck = setup();
    stuck.env.buttonsHeld = true;
    const second = stuck.mode.start('panel');
    stuck.timers.advance(4999);
    eq(stuck.env.pushed.length, 0);
    stuck.timers.advance(1);
    eq(stuck.env.pushed.length, 1, 'locks anyway after 5 s');
    eq(await second, true);
    eq(stuck.timers.pending(), 2, 'only the safety and minute timers are left');
});

await atest('a second start while locked or waiting is refused', async () => {
    const {env, timers, mode} = setup();
    env.buttonsHeld = true;
    const first = mode.start('panel');
    eq(await mode.start('panel'), false);
    env.buttonsHeld = false;
    timers.advance(15);
    eq(await first, true);
    eq(await mode.start('launcher'), false);
    eq(env.pushed.length, 1);
});

await atest('five escapes unlock and report escape', async () => {
    const {env, timers, reports, mode} = setup();
    eq(await mode.start('panel'), true);
    eq(reports, [{active: true}]);
    const overlay = env.overlays[0];
    for (let i = 0; i < 5; i++)
        eq(press(env, 'Escape', 1000 + i * 100), true, 'every key stops at the root');
    eq(mode.active, false);
    eq(reports.at(-1), {active: false, reason: 'escape'});
    eq(env.popped.length, 1);
    eq(overlay.progress, [1, 2, 3, 4, 5]);
    ok(overlay.destroyed && overlay.root.destroyed, 'the overlay is gone');
    eq(timers.pending(), 0);
    eq(env.sessionFns.size + env.monitorFns.size + env.listeners, 0);
});

await atest('auto-repeat does not count, another key resets', async () => {
    const {env, mode} = setup();
    await mode.start('panel');
    press(env, 'Escape', 1000);
    for (let i = 1; i <= 3; i++)
        press(env, 'Escape', 1000 + i * 30, true);
    press(env, 'Escape', 1200);
    eq(env.overlays[0].progress, [1, 1, 1, 1, 2]);
    eq(press(env, 'a', 1300), true);
    eq(env.overlays[0].progress.at(-1), 0);
    eq(mode.active, true);
});

await atest('the Unlock button ends it as button once the mouse button is up', async () => {
    const {env, timers, reports, mode} = setup();
    await mode.start('panel');
    env.buttonsHeld = true;
    env.overlays[0].options.onUnlock();
    eq(mode.active, true, 'waits while the button is held');
    eq(env.popped.length, 0);
    timers.advance(30);
    env.buttonsHeld = false;
    timers.advance(15);
    eq(mode.active, false);
    eq(reports.at(-1), {active: false, reason: 'button'});
    eq(timers.pending(), 0);
});

await atest('the unlock wait ends after 5 s even with the button held', async () => {
    const {env, timers, reports, mode} = setup();
    await mode.start('panel');
    env.buttonsHeld = true;
    mode.stop('button');
    timers.advance(4999);
    eq(mode.active, true);
    timers.advance(1);
    eq(mode.active, false);
    eq(reports.at(-1), {active: false, reason: 'button'});
});

await atest('safety timer unlocks with an OSD', async () => {
    const one = setup({auto_unlock_minutes: 1});
    await one.mode.start('panel');
    eq(one.env.overlays[0].options.minutes, 1);
    one.timers.advance(59999);
    eq(one.mode.active, true);
    one.timers.advance(1);
    eq(one.mode.active, false);
    eq(one.reports.at(-1), {active: false, reason: 'timeout'});
    eq(one.env.osds.map(([, text]) => text), ['Cleaning mode ended on its own']);
    eq(one.timers.pending(), 0);

    const three = setup({auto_unlock_minutes: 3});
    await three.mode.start('panel');
    const overlay = three.env.overlays[0];
    eq(overlay.options.minutes, 3);
    three.timers.advance(59999);
    eq(overlay.remaining, []);
    three.timers.advance(1);
    eq(overlay.remaining, [2]);
    three.timers.advance(60000);
    eq(overlay.remaining, [2, 1]);
    three.timers.advance(60000);
    eq(overlay.remaining, [2, 1]);
    eq(three.reports.at(-1), {active: false, reason: 'timeout'});
    eq(three.timers.pending(), 0);
});

await atest('screen lock ends it as locked; session loss as session; the overview does not', async () => {
    const {env, reports, mode} = setup();
    await mode.start('panel');
    env.showOverview();
    eq(mode.active, true, 'the overview does not end it');
    env.lock();
    eq(mode.active, false);
    eq(reports.at(-1), {active: false, reason: 'locked'});
    eq(env.popped.length, 1);
    ok(env.overlays[0].destroyed);

    eq(await mode.start('panel'), true);
    env.emitSessionActive(true);
    eq(mode.active, true);
    env.emitSessionActive(false);
    eq(mode.active, false);
    eq(reports.at(-1), {active: false, reason: 'session'});
    eq(env.popped.length, 2);
    eq(env.held, 0);
    eq(env.sessionFns.size + env.monitorFns.size + env.listeners, 0);
});

await atest('monitors changing rebuilds the overlay, the lock stays', async () => {
    const {env, mode} = setup();
    await mode.start('panel');
    env.emitMonitorsChanged();
    eq(env.overlays[0].rebuilds, 1);
    eq(mode.active, true);
});

await atest('overlay options follow the state and the gates', async () => {
    const visible = setup({keep_screen_visible: true, auto_unlock_minutes: 12});
    await visible.mode.start('panel');
    const options = visible.env.overlays[0].options;
    eq([options.visible, options.mediaNote, options.minutes], [VISIBLE_MODE, !MEDIA_KEYS_BLOCKED, 12]);

    const black = setup({keep_screen_visible: false, auto_unlock_minutes: 600});
    await black.mode.start('panel');
    eq([black.env.overlays[0].options.visible, black.env.overlays[0].options.minutes], [false, 5]);
});

await atest('lock_seq: first value only recorded, an increase locks', async () => {
    const {env, reports, mode} = setup({lock_seq: 3});
    eq(env.pushed.length, 0);
    mode.onStates(statesOf({lock_seq: 3}));
    eq(env.pushed.length, 0);
    mode.onStates(statesOf({lock_seq: 4}));
    eq(env.pushed.length, 1);
    eq(mode.active, true);
    eq(reports, [{active: true}]);
});

await atest('restart_does_not_lock_and_the_next_request_does', async () => {
    const {env, mode} = setup({lock_seq: 3});
    mode.onStates(new Map());
    mode.onStates(statesOf({lock_seq: 0}));
    eq(env.pushed.length, 0, 'the restarted daemon only sets a new base');
    mode.onStates(statesOf({lock_seq: 1}));
    eq(env.pushed.length, 1);
    eq(mode.active, true);
});

await atest('a stale active:true is corrected once', async () => {
    const {env, reports, mode} = setup({active: true, lock_seq: 0});
    eq(reports, [{active: false, reason: 'disabled'}]);
    mode.onStates(statesOf({active: true, lock_seq: 0}));
    eq(reports.length, 1);
    eq(env.pushed.length, 0);
});

await atest('our own lock is not taken for a stale one', async () => {
    const {reports, mode} = setup();
    await mode.start('panel');
    mode.onStates(statesOf({active: true}));
    mode.stop('escape');
    // The active:true of our own report may come in after the unlock.
    mode.onStates(statesOf({active: true}));
    eq(reports, [{active: true}, {active: false, reason: 'escape'}]);
});

await atest('destroy ends the lock synchronously as disabled', async () => {
    const {env, timers, reports, mode} = setup();
    await mode.start('panel');
    ok(activeCleaningMode() === mode);
    env.buttonsHeld = true;
    mode.destroy();
    eq(env.popped.length, 1, 'no wait for the button');
    eq(reports.at(-1), {active: false, reason: 'disabled'});
    eq(timers.pending(), 0);
    eq(mode.active, false);
    ok(env.overlays[0].destroyed);
    ok(activeCleaningMode() === null);
    eq(env.sessionFns.size + env.monitorFns.size + env.listeners, 0);
    eq(await mode.start('panel'), false);
});

await atest('destroy_while_waiting_for_release_never_locks', async () => {
    const {env, timers, reports, mode} = setup();
    env.buttonsHeld = true;
    const started = mode.start('panel');
    timers.advance(30);
    mode.destroy();
    env.buttonsHeld = false;
    timers.advance(6000);
    await flush();
    eq(env.pushed.length, 0);
    eq(env.overlays.length, 0);
    eq(await started, false);
    eq(reports, []);
    eq(timers.pending(), 0);
});

await atest('media keys and gestures follow the gate constants', async () => {
    const {env, mode} = setup();
    await mode.start('panel');
    eq(env.suppressCalls, MEDIA_KEYS_VIA_INJECTION ? 1 : 0);
    eq(env.swipeCalls, GESTURES_BLOCKED ? 0 : 1);
    mode.stop('button');
    eq(mode.active, false);
    eq([env.suppressRestores, env.swipeRestores], [env.suppressCalls, env.swipeCalls]);
});

await atest('a failing report is ignored', async () => {
    const timers = new FakeTimers();
    const env = new FakeCleaningEnv(timers);
    const client = {invoke: () => Promise.reject(new Error('service down'))};
    const mode = new CleaningMode({client, env});
    mode.onStates(statesOf({}));
    eq(await mode.start('panel'), true);
    mode.stop('escape');
    await flush();
    eq(mode.active, false);
    mode.destroy();
});

await atest('busy from the start until idle again, then onIdle (spec §27)', async () => {
    const timers = new FakeTimers();
    const env = new FakeCleaningEnv(timers);
    const client = {invoke: () => Promise.resolve({})};
    const idles = [];
    const mode = new CleaningMode({client, env, onIdle: () => idles.push(mode.busy)});
    mode.onStates(statesOf({}));
    eq(mode.busy, false);
    env.buttonsHeld = true;
    const started = mode.start('panel');
    eq(mode.busy, true, 'waiting for the mouse counts as busy');
    env.buttonsHeld = false;
    timers.advance(15);
    eq(await started, true);
    eq(mode.busy, true);
    mode.stop('escape');
    eq(mode.busy, false);
    eq(idles, [false]);

    // A lock that cannot start is idle again too.
    env.keyboard = false;
    eq(await mode.start('panel'), false);
    eq(idles, [false, false]);

    // destroy (disable) is not an idle moment: nothing is rebuilt while the extension goes.
    env.keyboard = true;
    eq(await mode.start('panel'), true);
    mode.destroy();
    eq(idles, [false, false]);
});

await atest('only Quit or a disable ends the lock, a service stop keeps it (spec §18, §28)', async () => {
    for (const marker of ['quit', 'disabled']) {
        const {reports, mode} = setup();
        eq(await mode.start('panel'), true);
        // The service went away without a word, or stopped (restart, SIGTERM): the local lock stays.
        mode.onStates(new Map());
        mode.onStates(new Map([['cleaning_mode', {status: 'stopped'}]]));
        eq(mode.active, true, marker);
        mode.onStates(new Map([['cleaning_mode', {status: 'stopped', [marker]: true}]]));
        eq(mode.active, false, marker);
        eq(reports.at(-1), {active: false, reason: 'disabled'});
        // Idle again: nothing more happens.
        mode.onStates(new Map([['cleaning_mode', {status: 'stopped', [marker]: true}]]));
        eq(reports.filter(r => r.active === false).length, 1);
    }
});

if (failures > 0) {
    printerr(`${failures} test(s) failed`);
    System.exit(1);
}
