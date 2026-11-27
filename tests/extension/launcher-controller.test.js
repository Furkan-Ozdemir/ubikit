// SPDX-License-Identifier: GPL-3.0-or-later
// The quick panel controller with a fake client, view and clock (spec §7, §19.4).
// Run: gjs -m tests/extension/launcher-controller.test.js
import System from 'system';

import {LauncherController} from '../../extension/ubikit@furkan.github.io/launcher/launcher-controller.js';
import {eq, FakeTimers, flush, ok} from './harness.js';

let failures = 0;

async function atest(name, fn) {
    try {
        await fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

// ubikit_core::quick_launcher::ITEMS (spec §7.2).
const ITEMS = ['keep_awake', 'cleaner', 'quick_toggles', 'mic_mute', 'screen_ocr', 'color_picker', 'clipboard_history',
    'cleaning_mode', 'package_manager', 'media_tools', 'url_cleaner', 'uninstaller', 'screenshot', 'screen_recorder',
    'camera_preview', 'scratchpad', 'shelf'];
const SHOWN = ['keep_awake', 'quick_toggles', 'mic_mute', 'clipboard_history', 'cleaning_mode', 'url_cleaner',
    'scratchpad', 'shelf'];

class FakeClient {
    constructor() {
        this.calls = [];
        this.settings = [];
        this.hold = false;
        this.held = [];
        this.layoutReply = null;
    }

    invoke(feature, action, args = {}) {
        this.calls.push([feature, action, args]);
        if (feature === 'quick_launcher' && action === 'set_layout') {
            if (this.hold)
                return new Promise(resolve => this.held.push(resolve));
            return Promise.resolve(this.layoutReply ?? {status: 'running', ...args});
        }
        return Promise.resolve({});
    }

    openSettings(page) {
        this.settings.push(page);
    }

    /** Calls other than set_layout. */
    get actions() {
        return this.calls.filter(([f, a]) => !(f === 'quick_launcher' && a === 'set_layout'));
    }

    get layouts() {
        return this.calls.filter(([f, a]) => f === 'quick_launcher' && a === 'set_layout').map(([, , args]) => args);
    }
}

class FakeView {
    constructor() {
        this.renders = [];
        this.hosted = [];
        this.hidHosted = 0;
        this.closed = 0;
        this.bells = 0;
    }

    render(model) {
        this.renders.push(model);
    }

    showHosted(card) {
        this.hosted.push(card);
    }

    hideHosted() {
        this.hidHosted++;
    }

    close() {
        this.closed++;
    }

    bell() {
        this.bells++;
    }

    get model() {
        return this.renders.at(-1) ?? null;
    }
}

function bench() {
    const features = SHOWN.map(id => ({id, name: id, installed: true, implemented: true, state: {status: 'running'}}));
    const states = new Map([['quick_launcher', {status: 'running', open_seq: 0, order: [...ITEMS], hidden: []}]]);
    for (const id of SHOWN)
        states.set(id, {status: 'running'});
    const client = new FakeClient();
    const view = new FakeView();
    const timers = new FakeTimers();
    const opened = [];
    const openers = {
        quickWindow: () => opened.push(['quickWindow']),
        cleaning: source => opened.push(['cleaning', source]),
    };
    let currentFeatures = features;
    const controller = new LauncherController({
        client, view, timers, openers,
        getStates: () => states,
        getFeatures: () => currentFeatures,
    });
    return {
        controller, client, view, timers, opened, states,
        get features() {
            return currentFeatures;
        },
        set features(v) {
            currentFeatures = v;
        },
    };
}

const ids = model => model.tiles.map(t => t.id);

await atest('tile actions call the right action or opener', () => {
    const b = bench();
    b.controller.open();
    eq(ids(b.view.model), SHOWN);
    eq(b.view.model.selected, 0);

    b.controller.activate('keep_awake');
    eq(b.client.actions, [['keep_awake', 'toggle', {}]]);
    ok(b.controller.isOpen, 'a toggle keeps the panel open');

    b.controller.activate('quick_toggles');
    eq(b.view.hosted, ['toggles']);
    eq(b.view.model.hosted, 'toggles');
    b.controller.onKey({key: 'Escape'});
    b.controller.activate('url_cleaner');
    eq(b.view.hosted, ['toggles', 'url']);
    b.controller.onKey({key: 'Escape'});

    b.controller.activate('clipboard_history');
    ok(!b.controller.isOpen, 'a launch closes the panel');
    eq(b.view.closed, 1);
    b.timers.advance(119);
    eq(b.opened, []);
    b.timers.advance(1);
    eq(b.opened, [['quickWindow']]);
    b.timers.advance(1000);
    eq(b.opened, [['quickWindow']]);

    b.controller.open();
    b.controller.activate('cleaning_mode');
    b.timers.advance(149);
    eq(b.opened, [['quickWindow']]);
    b.timers.advance(1);
    eq(b.opened, [['quickWindow'], ['cleaning', 'launcher']]);

    b.controller.open();
    b.controller.activate('scratchpad');
    b.timers.advance(99);
    eq(b.client.actions.length, 1);
    b.timers.advance(1);
    eq(b.client.actions.at(-1), ['scratchpad', 'open', {}]);

    b.controller.open();
    b.controller.activate('shelf');
    b.timers.advance(100);
    eq(b.client.actions.at(-1), ['shelf', 'open', {reason: 'panel'}]);
    eq(b.timers.pending(), 0);
});

await atest('a failed feature opens its settings', () => {
    const b = bench();
    b.states.set('mic_mute', {status: 'error'});
    b.controller.open();
    eq(b.view.model.tiles.find(t => t.id === 'mic_mute').error, true);
    b.controller.activate('mic_mute');
    eq(b.client.settings, ['mic_mute']);
    eq(b.client.actions, []);
    ok(!b.controller.isOpen);
});

await atest('an unavailable tile rings the bell', () => {
    const b = bench();
    b.controller.open();
    b.controller.activate('screen_ocr');
    eq(b.view.bells, 1);
    eq(b.client.actions, []);
    ok(b.controller.isOpen);
});

await atest('outside clicks close unless hosted or editing', () => {
    let b = bench();
    b.controller.open();
    b.controller.activate('quick_toggles');
    eq(b.controller.onOutsideClick(), false);
    ok(b.controller.isOpen);

    b = bench();
    b.controller.open();
    b.controller.toggleEdit();
    eq(b.view.model.editing, true);
    eq(b.controller.onOutsideClick(), false);
    ok(b.controller.isOpen);

    b = bench();
    b.controller.open();
    eq(b.controller.onOutsideClick(), true);
    ok(!b.controller.isOpen);
    eq(b.view.closed, 1);
});

await atest('layout changes are optimistic, the reply wins', async () => {
    const b = bench();
    b.client.hold = true;
    b.controller.open();
    b.controller.toggleEdit();
    b.controller.hide('mic_mute');
    ok(!ids(b.view.model).includes('mic_mute'), 'drawn before the reply');
    eq(b.view.model.chips, [{id: 'mic_mute', name: 'mic_mute'}]);
    eq(b.client.layouts, [{order: ITEMS, hidden: ['mic_mute']}]);

    // A state change while the request is out keeps the local layout.
    b.controller.onStates(b.states);
    ok(!ids(b.view.model).includes('mic_mute'));

    const order = [...ITEMS];
    [order[0], order[2]] = [order[2], order[0]];
    b.client.held.shift()({status: 'running', order, hidden: ['mic_mute']});
    await flush();
    eq(ids(b.view.model), ['quick_toggles', 'keep_awake', 'clipboard_history', 'cleaning_mode', 'url_cleaner',
        'scratchpad', 'shelf']);

    b.controller.restore('mic_mute');
    eq(b.client.layouts.at(-1), {order, hidden: []});
    eq(ids(b.view.model)[2], 'mic_mute');
    b.client.held.shift()(null);
    await flush();
    // A failed request falls back to the daemon's state.
    eq(ids(b.view.model), SHOWN);
});

await atest('alt arrows move the selected tile and the selection follows', async () => {
    const b = bench();
    b.controller.open();
    b.controller.toggleEdit();
    eq(b.controller.onKey({key: 'Right', alt: true}), true);
    eq(ids(b.view.model).slice(0, 2), ['quick_toggles', 'keep_awake']);
    eq(b.view.model.selected, 1);
    await flush();
    eq(ids(b.view.model).slice(0, 2), ['quick_toggles', 'keep_awake']);
    eq(b.controller.onKey({key: 'Delete'}), true);
    eq(b.client.layouts.at(-1).hidden, ['keep_awake']);
    b.controller.dropAt('shelf', 0);
    eq(ids(b.view.model)[0], 'shelf');
});

await atest('escape walks back one level at a time', () => {
    const b = bench();
    b.controller.open();
    b.controller.activate('quick_toggles');
    b.controller.toggleEdit();
    eq(b.controller.onKey({key: 'Escape'}), true);
    eq(b.view.hidHosted, 1);
    eq(b.view.model.hosted, null);
    eq(b.view.model.editing, true);

    b.controller.activate('keep_awake');
    eq(b.view.model.options, 'keep_awake');
    eq(b.client.actions, [], 'edit mode runs no tile');
    eq(b.controller.onKey({key: 'Escape'}), true);
    eq(b.view.model.options, null);
    eq(b.view.model.editing, true);

    eq(b.controller.onKey({key: 'Escape'}), true);
    eq(b.view.model.editing, false);
    ok(b.controller.isOpen);

    eq(b.controller.onKey({key: 'Escape'}), true);
    ok(!b.controller.isOpen);
    eq(b.controller.onKey({key: 'Escape'}), false, 'a closed panel takes no keys');
});

await atest('numbers run the nth tile', () => {
    const b = bench();
    b.controller.open();
    eq(b.controller.onKey({key: '2'}), true);
    eq(b.view.hosted, ['toggles']);
    // With a hosted tool open the grid keys belong to it.
    eq(b.controller.onKey({key: '1'}), false);
    eq(b.controller.onKey({key: 'Escape'}), true);
    eq(b.controller.onKey({key: 'KP_1'}), true);
    eq(b.client.actions, [['keep_awake', 'toggle', {}]]);
    eq(b.controller.onKey({key: 'Down'}), true);
    eq(b.view.model.selected, 3);
    eq(b.controller.onKey({key: 'Return'}), true);
    eq(b.timers.pending(), 1);
    ok(!b.controller.isOpen);
});

await atest('the shortcut closes the panel', () => {
    const b = bench();
    b.controller.open();
    eq(b.controller.onKey({key: 'v', ctrl: true, super: true, isShortcut: true}), true);
    ok(!b.controller.isOpen);
    b.controller.toggle();
    ok(b.controller.isOpen);
    b.controller.toggle();
    ok(!b.controller.isOpen);
});

await atest('open_seq opens the panel only on an increase', () => {
    const b = bench();
    b.states.set('quick_launcher', {...b.states.get('quick_launcher'), open_seq: 4});
    b.controller.onStates(b.states);
    ok(!b.controller.isOpen, 'the first value is only recorded');
    b.controller.onStates(b.states);
    ok(!b.controller.isOpen);
    b.states.set('quick_launcher', {...b.states.get('quick_launcher'), open_seq: 5});
    b.controller.onStates(b.states);
    ok(b.controller.isOpen);
});

await atest('close_during_launch_delay_launches_nothing_after_destroy', () => {
    const b = bench();
    b.controller.open();
    b.controller.activate('scratchpad');
    ok(!b.controller.isOpen);
    b.controller.destroy();
    b.timers.advance(200);
    eq(b.client.actions, []);
    eq(b.timers.pending(), 0);
    b.controller.open();
    ok(!b.controller.isOpen, 'a destroyed controller stays closed');
});

await atest('tile_removed_while_open_keeps_edit_mode_and_clamps_selection', () => {
    const b = bench();
    b.controller.open();
    b.controller.toggleEdit();
    for (const key of ['Down', 'Down', 'Right'])
        b.controller.onKey({key});
    eq(b.view.model.tiles.length, 8);
    eq(b.view.model.selected, 7);
    eq(b.view.model.editing, true);

    b.features = b.features.map(f => f.id === 'shelf' ? {...f, installed: false} : f);
    b.controller.onStates(b.states);
    eq(b.view.model.tiles.length, 7);
    eq(b.view.model.selected, 6);
    eq(b.view.model.editing, true);
    ok(!b.view.model.chips.some(c => c.id === 'shelf'));
    ok(!ids(b.view.model).includes('shelf'));
    eq(b.view.model.empty, null);
});

await atest('empty panels say why', () => {
    const b = bench();
    b.states.set('quick_launcher', {...b.states.get('quick_launcher'), hidden: [...SHOWN]});
    b.controller.open();
    eq(b.view.model.tiles, []);
    eq(b.view.model.empty, 'all-hidden');
    // Installed but stopped is not "nothing installed".
    b.states.set('quick_launcher', {...b.states.get('quick_launcher'), hidden: []});
    for (const id of SHOWN)
        b.states.set(id, {status: 'stopped'});
    b.controller.onStates(b.states);
    eq(b.view.model.tiles, []);
    eq(b.view.model.empty, 'all-hidden');
    b.features = [];
    b.controller.onStates(b.states);
    eq(b.view.model.empty, 'none-installed');
    eq(b.controller.onKey({key: 'Return'}), true);
    eq(b.view.bells, 1);
});

if (failures > 0) {
    printerr(`${failures} test(s) failed`);
    System.exit(1);
}
