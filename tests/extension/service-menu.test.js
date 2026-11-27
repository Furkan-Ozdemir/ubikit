// SPDX-License-Identifier: GPL-3.0-or-later
// The top bar icon's right-click menu (spec §28): which item it shows, and
// which presses open it instead of the panel.
// Run: gjs -m tests/extension/service-menu.test.js
import {LONG_PRESS_MS, PressRouter, serviceMenuItem}
    from '../../extension/ubikit@furkan.github.io/panel/service-menu.js';
import {done, eq, ok, test} from './harness.js';

const running = {loading: false, serviceDown: false, versionMismatch: false, stopped: false};

test('Quit while the service runs, Start while it does not', () => {
    eq(serviceMenuItem(running), {action: 'quit', label: 'Quit Ubikit'});
    eq(serviceMenuItem({...running, versionMismatch: true}).action, 'quit');
    eq(serviceMenuItem({...running, serviceDown: true}), {action: 'start', label: 'Start Ubikit'});
    eq(serviceMenuItem({...running, serviceDown: true, stopped: true}).action, 'start');
    eq(serviceMenuItem({...running, loading: true}).action, 'start');
});

/** Fake timers and the two menus. */
function setup() {
    const timers = new Map();
    let next = 1;
    const opened = [];
    const router = new PressRouter({
        timeout: (ms, fn) => {
            const id = next++;
            timers.set(id, {ms, fn});
            return id;
        },
        clearTimeout: id => timers.delete(id),
        openPanel: () => opened.push('panel'),
        openContext: () => opened.push('context'),
    });
    const fire = () => {
        for (const [id, {fn}] of [...timers]) {
            timers.delete(id);
            fn();
        }
    };
    return {router, opened, timers, fire};
}

test('a right click opens the menu; a left click is left to the panel button', () => {
    const {router, opened} = setup();
    eq(router.handle({type: 'button-press', button: 3}), true);
    eq(opened, ['context']);
    eq(router.handle({type: 'button-press', button: 1}), false);
    eq(router.handle({type: 'button-press', button: 2}), false);
    eq(router.handle({type: 'button-release', button: 3}), false);
    eq(router.handle({type: 'other'}), false);
    eq(opened, ['context']);
});

test('a tap opens the panel when the finger lifts', () => {
    const {router, opened, timers} = setup();
    eq(router.handle({type: 'touch-begin'}), true);
    eq(opened, []);
    eq([...timers.values()].map(t => t.ms), [LONG_PRESS_MS]);
    eq(router.handle({type: 'touch-end'}), true);
    eq(opened, ['panel']);
    eq(timers.size, 0);
});

test('a long press opens the menu, and lifting the finger does nothing more', () => {
    const {router, opened, fire} = setup();
    router.handle({type: 'touch-begin'});
    fire();
    eq(opened, ['context']);
    eq(router.handle({type: 'touch-end'}), true);
    eq(opened, ['context']);
    // The next tap is a tap again.
    router.handle({type: 'touch-begin'});
    router.handle({type: 'touch-end'});
    eq(opened, ['context', 'panel']);
});

test('a cancelled touch opens nothing', () => {
    const {router, opened, timers} = setup();
    router.handle({type: 'touch-begin'});
    eq(router.handle({type: 'touch-cancel'}), true);
    eq(timers.size, 0);
    eq(router.handle({type: 'touch-end'}), false);
    eq(opened, []);
});

test('destroy drops a pending long press', () => {
    const {router, timers} = setup();
    router.handle({type: 'touch-begin'});
    router.destroy();
    ok(timers.size === 0);
});

done();
