// SPDX-License-Identifier: GPL-3.0-or-later
// The pure rules of the quick panel (spec §7.2–7.7, §19.4).
// Run: gjs -m tests/extension/launcher-model.test.js
import {available, dismissesOnOutside, dotOn, emptyState, escapeStep, gridIndex, hasOptions, hiddenChips, hideItem, keyAction,
    launchDelay, moveItem, moveTo, restoreItem, RUN, tiles}
    from '../../extension/ubikit@furkan.github.io/launcher/launcher-model.js';
import {done, eq, ok, readJson, test} from './harness.js';

const running = {status: 'running'};

function feature(id, extra = {}) {
    return {id, name: `Name ${id}`, installed: true, implemented: true, state: running, ...extra};
}

const ALL = Object.keys(RUN);

test('grid moves match the shared vector', () => {
    const rows = readJson('tests/vectors/launcher-grid.json');
    ok(rows.length > 0, 'empty vector');
    for (const {count, index, key, expected} of rows) {
        const got = gridIndex(index, key, count);
        if (got !== expected)
            throw new Error(`${key} from ${index} of ${count}: expected ${expected}, got ${got}`);
    }
});

test('a tile needs its feature installed, implemented, running or failed, and a RUN entry', () => {
    const states = new Map();
    ok(available('keep_awake', [feature('keep_awake')], states));
    ok(!available('keep_awake', [feature('keep_awake', {installed: false})], states));
    ok(!available('keep_awake', [feature('keep_awake', {implemented: false})], states));
    ok(!available('keep_awake', [feature('keep_awake')], new Map([['keep_awake', {status: 'stopped'}]])));
    ok(available('keep_awake', [feature('keep_awake')], new Map([['keep_awake', {status: 'error'}]])));
    ok(!available('screen_ocr', [feature('screen_ocr')], states));
    ok(!available('keep_awake', [], states));

    const layout = {order: ['keep_awake', 'screen_ocr', 'mic_mute', 'ghost', 'shelf'], hidden: []};
    const features = [feature('keep_awake'), feature('screen_ocr'), feature('mic_mute', {installed: false}),
        feature('shelf', {state: {status: 'error'}})];
    eq(tiles(layout, features, states), [
        {id: 'keep_awake', name: 'Name keep_awake', badge: 1, dot: false, error: false},
        {id: 'shelf', name: 'Name shelf', badge: 2, dot: false, error: true},
    ]);
    // A live state wins over the catalog's snapshot.
    eq(tiles(layout, features, new Map([['shelf', running]])).map(t => t.error), [false, false]);
});

test('badges are 1 to 9 over visible tiles; hidden tiles keep their saved place', () => {
    // Two future rows join the table the way later phases will (spec §7.2).
    RUN.screenshot = {kind: 'launch', delay: 100};
    RUN.screen_recorder = {kind: 'launch', delay: 100};
    try {
        const order = ['keep_awake', 'quick_toggles', 'mic_mute', 'clipboard_history', 'cleaning_mode', 'url_cleaner',
            'screenshot', 'screen_recorder', 'scratchpad', 'shelf'];
        const features = order.map(id => feature(id));
        const states = new Map();
        const layout = {order, hidden: ['mic_mute', 'screenshot']};
        const shown = tiles(layout, features, states);
        eq(shown.length, 8);
        eq(shown.map(t => t.badge), [1, 2, 3, 4, 5, 6, 7, 8]);
        eq(shown.map(t => t.id), order.filter(id => !layout.hidden.includes(id)));
        eq(hiddenChips(layout, features, states), [
            {id: 'mic_mute', name: 'Name mic_mute'}, {id: 'screenshot', name: 'Name screenshot'}]);

        const back = restoreItem(layout, 'mic_mute');
        eq(back, {order, hidden: ['screenshot']});
        eq(tiles(back, features, states).map(t => t.id).indexOf('mic_mute'), 2);
        eq(layout.hidden, ['mic_mute', 'screenshot']);

        const all = tiles(restoreItem(back, 'screenshot'), features, states);
        eq(all.map(t => t.badge), [1, 2, 3, 4, 5, 6, 7, 8, 9, null]);

        eq(hideItem({order, hidden: []}, 'shelf'), {order, hidden: ['shelf']});
        eq(hideItem({order, hidden: ['shelf']}, 'shelf'), {order, hidden: ['shelf']});
        // An unavailable hidden item is no chip (no dead button, spec §7.2).
        eq(hiddenChips({order, hidden: ['shelf']}, features.filter(f => f.id !== 'shelf'), states), []);
    } finally {
        delete RUN.screenshot;
        delete RUN.screen_recorder;
    }
    eq(Object.keys(RUN), ALL);
});

test('green dot', () => {
    ok(dotOn('keep_awake', {active: true}));
    ok(!dotOn('keep_awake', {active: false}));
    ok(dotOn('mic_mute', {muted: true}));
    ok(!dotOn('mic_mute', {muted: false}));
    ok(!dotOn('keep_awake', undefined));
    ok(!dotOn('shelf', {active: true, muted: true}));
    const features = [feature('keep_awake'), feature('mic_mute')];
    const states = new Map([['keep_awake', {status: 'running', active: true}], ['mic_mute', {status: 'running', muted: false}]]);
    eq(tiles({order: ['keep_awake', 'mic_mute'], hidden: []}, features, states).map(t => t.dot), [true, false]);
});

test('the §7.4 key table', () => {
    const key = (k, extra = {}) => keyAction({key: k, ctrl: false, alt: false, super: false, preedit: false,
        editing: false, isShortcut: false, ...extra});
    for (const k of ['Left', 'Right', 'Up', 'Down'])
        eq(key(k), {type: 'move', key: k});
    eq(key('Return'), {type: 'run-selected'});
    eq(key('KP_Enter'), {type: 'run-selected'});
    eq(key('1'), {type: 'run-nth', n: 1});
    eq(key('9'), {type: 'run-nth', n: 9});
    eq(key('KP_1'), {type: 'run-nth', n: 1});
    eq(key('KP_9'), {type: 'run-nth', n: 9});
    eq(key('0'), null);
    eq(key('Escape'), {type: 'escape'});
    eq(key('Escape', {editing: true}), {type: 'escape'});
    eq(key('v', {ctrl: true, super: true, isShortcut: true}), {type: 'close'});
    eq(key('Left', {ctrl: true}), null);
    eq(key('Right', {alt: true}), null);
    eq(key('Down', {super: true}), null);
    eq(key('Return', {ctrl: true}), null);
    eq(key('3', {alt: true}), null);
    eq(key('Right', {alt: true, editing: true}), {type: 'move-tile', delta: 1});
    eq(key('Left', {alt: true, editing: true}), {type: 'move-tile', delta: -1});
    eq(key('Up', {alt: true, editing: true}), null);
    eq(key('Left', {ctrl: true, alt: true, editing: true}), null);
    eq(key('Left', {editing: true}), {type: 'move', key: 'Left'});
    eq(key('Delete', {editing: true}), {type: 'hide-selected'});
    eq(key('BackSpace', {editing: true}), {type: 'hide-selected'});
    eq(key('Delete'), null);
    eq(key('Delete', {editing: true, ctrl: true}), null);
    eq(key('Escape', {preedit: true}), null);
    eq(key('Return', {preedit: true}), null);
    eq(key('v', {preedit: true, isShortcut: true}), null);
    eq(key('2', {editing: true}), null);
    eq(key('Return', {editing: true}), null);
    eq(key('KP_Enter', {editing: true}), null);
    eq(key('a'), null);
});

test('escape order', () => {
    eq(escapeStep({hosted: true, options: true, editing: true}), 'close-hosted');
    eq(escapeStep({options: true, editing: true}), 'close-options');
    eq(escapeStep({editing: true}), 'leave-edit');
    eq(escapeStep({}), 'hide');
});

test('moving keeps hidden and unavailable items in place', () => {
    const layout = {order: ['a', 'h', 'b', 'u', 'c'], hidden: ['h']};
    eq(moveItem(layout, 'c', -1, ['a', 'b', 'c']), {order: ['a', 'h', 'c', 'u', 'b'], hidden: ['h']});
    eq(moveItem(layout, 'a', 1, ['a', 'b', 'c']), {order: ['b', 'h', 'a', 'u', 'c'], hidden: ['h']});
    // The ends do not wrap.
    eq(moveItem(layout, 'a', -1, ['a', 'b', 'c']), layout);
    eq(moveItem(layout, 'c', 1, ['a', 'b', 'c']), layout);
    eq(layout.order, ['a', 'h', 'b', 'u', 'c']);
    // Dropping at a visible index fills only the visible slots.
    eq(moveTo(layout, 'c', 0, ['a', 'b', 'c']), {order: ['c', 'h', 'a', 'u', 'b'], hidden: ['h']});
    eq(moveTo(layout, 'a', 2, ['a', 'b', 'c']), {order: ['b', 'h', 'c', 'u', 'a'], hidden: ['h']});
    eq(moveTo(layout, 'a', 99, ['a', 'b', 'c']), {order: ['b', 'h', 'c', 'u', 'a'], hidden: ['h']});
    eq(moveTo(layout, 'b', 1, ['a', 'b', 'c']), layout);
});

test('the empty state offers the hub only when no tool is installed', () => {
    const layout = {order: ['keep_awake', 'mic_mute', 'screen_ocr'], hidden: []};
    const states = new Map([['keep_awake', {status: 'stopped'}]]);
    eq(emptyState(layout, [feature('keep_awake', {state: {status: 'stopped'}})], states), 'all-hidden',
        'installed but stopped → all-hidden');
    eq(emptyState({...layout, hidden: ['keep_awake']}, [feature('keep_awake')], new Map()), 'all-hidden');
    eq(emptyState(layout, [feature('keep_awake')], new Map()), null);
    eq(emptyState(layout, [feature('keep_awake', {installed: false}), feature('mic_mute', {implemented: false}),
        feature('screen_ocr')], new Map()), 'none-installed');
    eq(emptyState(layout, [feature('keep_awake', {planned: false})], new Map()), 'none-installed');
    eq(emptyState(layout, [], new Map()), 'none-installed');
});

test('launch delays and outside clicks', () => {
    eq(launchDelay('clipboard_history'), 120);
    eq(launchDelay('cleaning_mode'), 150);
    eq(launchDelay('scratchpad'), 100);
    eq(launchDelay('shelf'), 100);
    eq(launchDelay('keep_awake'), null);
    eq(launchDelay('screen_ocr'), null);
    ok(!dismissesOnOutside({hosted: true}));
    ok(!dismissesOnOutside({editing: true}));
    ok(dismissesOnOutside({}));
    ok(hasOptions('keep_awake'));
    ok(hasOptions('clipboard_history'));
    ok(!hasOptions('mic_mute'));
});

done();
