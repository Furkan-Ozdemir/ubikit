// SPDX-License-Identifier: GPL-3.0-or-later
// Unit tests for the panel view model. Run: gjs -m tests/extension/run.js
import System from 'system';

import {buildPanelModel, formatAccelerator, formatUntil, micRowModel, shouldReport, showOnAllMonitors, stateChangeNeedsRender, TABS,
    visibleFeatures, wantedKeybindings}
    from '../../extension/ubikit@furkan.github.io/panel/model.js';
import {appListSummary, appRow, inputPicker, isBoost, mixerModel, mixerSections, outputPicker, parsePercent,
    percentOf, showReset, structureKey} from '../../extension/ubikit@furkan.github.io/panel/mixer-model.js';

let failures = 0;

function test(name, fn) {
    try {
        fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

function eq(actual, expected) {
    const a = JSON.stringify(actual);
    const b = JSON.stringify(expected);
    if (a !== b)
        throw new Error(`expected ${b}, got ${a}`);
}

const catalog = {
    features: [
        {id: 'keep_awake', name: 'Keep Awake', panel_tab: 'controls', installed: true, implemented: true,
            state: {status: 'running', active: false, until: null}},
        {id: 'mixer', name: 'Volume Mixer', panel_tab: 'mixer', installed: false, implemented: false, state: {status: 'stopped'}},
        {id: 'auto_quit', name: 'Quit on Close', panel_tab: null, installed: true, implemented: true, state: {status: 'stopped'}},
    ],
};
const healthy = {serviceDown: false, versionMismatch: false};

test('tab order is fixed', () => eq(TABS, ['mixer', 'system', 'controls', 'tools']));

test('version mismatch wins', () => {
    eq(buildPanelModel(catalog, new Map(), 'controls', {serviceDown: true, versionMismatch: true}),
        {kind: 'version-mismatch'});
});

test('loading until the first catalog or error', () => {
    eq(buildPanelModel(null, new Map(), 'controls', {loading: true, serviceDown: false, versionMismatch: false}),
        {kind: 'loading'});
    eq(buildPanelModel(null, new Map(), 'controls', {loading: true, serviceDown: false, versionMismatch: true}),
        {kind: 'version-mismatch'});
    eq(buildPanelModel(null, new Map(), 'controls', {loading: false, serviceDown: true, versionMismatch: false}).kind,
        'service-down');
});

test('service down or no catalog', () => {
    eq(buildPanelModel(catalog, new Map(), 'controls', {serviceDown: true, versionMismatch: false}).kind,
        'service-down');
    eq(buildPanelModel(null, new Map(), 'controls', healthy).kind, 'service-down');
});

test('tabs count installed features that have a tab', () => {
    const m = buildPanelModel(catalog, new Map(), 'controls', healthy);
    eq(m.tab, 'controls');
    eq(m.tabs, [
        {id: 'mixer', count: 0, active: false},
        {id: 'system', count: 0, active: false},
        {id: 'controls', count: 1, active: true},
        {id: 'tools', count: 0, active: false},
    ]);
    eq(m.rows, [{id: 'keep_awake', name: 'Keep Awake', state: {status: 'running', active: false, until: null}}]);
    eq(m.empty, false);
});

test('visibleFeatures drops entries an older service still lists', () => {
    const old = {features: [
        {id: 'keep_awake', planned: true, support: 'full'},
        {id: 'scroll_inverter', planned: false, support: 'full'},
        {id: 'window_maximizer', planned: true, support: 'none'},
        {id: 'mixer', support: 'full'},
    ]};
    eq(visibleFeatures(old).map(f => f.id), ['keep_awake', 'mixer']);
    eq(visibleFeatures(null), []);
});

test('the panel never shows a hidden entry, even installed', () => {
    const old = {features: [
        {id: 'keep_awake', name: 'Keep Awake', panel_tab: 'controls', installed: true, implemented: true,
            planned: true, support: 'full', state: {status: 'running'}},
        {id: 'super_key', name: 'Super Key', panel_tab: 'controls', installed: true, implemented: true,
            planned: false, support: 'full', state: {status: 'running'}},
    ]};
    const m = buildPanelModel(old, new Map(), 'controls', healthy);
    eq(m.rows.map(r => r.id), ['keep_awake']);
    eq(m.tabs.find(t => t.id === 'controls').count, 1);
});

test('live states override catalog states', () => {
    const states = new Map([['keep_awake', {status: 'running', active: true, until: 10}]]);
    eq(buildPanelModel(catalog, states, 'controls', healthy).rows[0].state.active, true);
});

test('an empty tab says so', () => {
    const m = buildPanelModel(catalog, new Map(), 'mixer', healthy);
    eq(m.rows, []);
    eq(m.empty, true);
});

test('installed but unimplemented features are not shown', () => {
    const odd = {features: [
        {id: 'mixer', name: 'Volume Mixer', panel_tab: 'mixer', installed: true, implemented: false,
            state: {status: 'stopped'}},
    ]};
    const m = buildPanelModel(odd, new Map(), 'mixer', healthy);
    eq(m.rows, []);
    eq(m.empty, true);
    eq(m.tabs[0], {id: 'mixer', count: 0, active: true});
});

test('unknown tab falls back to controls', () => {
    eq(buildPanelModel(catalog, new Map(), 'nope', healthy).tab, 'controls');
});

test('formatUntil uses local HH:MM', () => {
    eq(formatUntil(null), null);
    eq(formatUntil(undefined), null);
    eq(formatUntil(new Date(2026, 0, 1, 9, 5).getTime() / 1000), '09:05');
});

test('parsePercent matches the core vectors', () => {
    eq(parsePercent('75', 200), 0.75);
    eq(parsePercent('75%', 200), 0.75);
    eq(parsePercent(' 75 % ', 200), 0.75);
    eq(parsePercent('7,5', 200), 0.075);
    eq(parsePercent('%58', 100), 0.58);
    eq(parsePercent('% 58', 100), 0.58);
    eq(parsePercent(' %7,5 ', 100), 0.075);
    eq(parsePercent('58 %', 100), 0.58);
    eq(parsePercent('250', 200), 2);
    eq(parsePercent('250', 100), 1);
    eq(parsePercent('-5', 200), 0);
    for (const bad of ['', '%', 'abc', 'NaN', 'inf', 'Infinity', '1e999', '5 5', '0x10', '%%', '%5%'])
        eq(parsePercent(bad, 200), null);
});

test('percent, boost and reset', () => {
    eq(percentOf(0.996), 100);
    eq(isBoost(1.004), false);
    eq(isBoost(1.006), true);
    eq(showReset(1.0), false);
    eq(showReset(0.5), true);
});

const OUTPUTS = [
    {id: 'builtin', name: 'Built-in Audio', current: true, headphones: false},
    {id: 'spk', name: 'Speakers', current: false, headphones: false},
];

test('output picker marks the current device', () => {
    const m = outputPicker({devices: OUTPUTS, current: 'builtin'});
    eq(m.button, {kind: 'device', name: 'Built-in Audio'});
    eq(m.options.map(o => [o.id, o.current, o.checked]), [['builtin', true, true], ['spk', false, false]]);
    eq(m.empty, false);
    eq(outputPicker({devices: [], current: null}).button.kind, 'none');
    eq(outputPicker({devices: [], current: null}).empty, true);
});

test('input picker keeps an unavailable preference', () => {
    const m = inputPicker({devices: [{id: 'mic', name: 'Mic', current: true}], selected: 'usb',
        preferred_unavailable: true});
    eq(m.options.map(o => [o.kind, o.id, o.checked]),
        [['default', '', false], ['device', 'mic', false], ['unavailable', 'usb', true]]);
    eq(m.button.kind, 'unavailable');
    eq(m.unavailable, true);
    eq(inputPicker({devices: [], selected: '', preferred_unavailable: false}).button.kind, 'default');
});

test('app row: boost, reset, muted and a missing route', () => {
    const r = appRow({key: 'a', persistent: true, name: 'A', icon: null, volume: 1.5, muted: false, playing: true,
        pinned: false, output: 'gone', output_available: false, streams: 1}, OUTPUTS);
    eq([r.percent, r.boost, r.showReset, r.routeMissing], [150, true, true, true]);
    eq(r.output.button.kind, 'unavailable');
    eq(r.output.options.map(o => [o.kind, o.id, o.checked]),
        [['default', '', false], ['device', 'builtin', false], ['device', 'spk', false], ['unavailable', 'gone', true]]);
    const d = appRow({key: 'b', persistent: true, name: 'B', icon: null, volume: 1, muted: true, playing: false,
        pinned: true, output: '', output_available: true, streams: 2}, OUTPUTS);
    eq([d.showReset, d.muted, d.output.button.kind], [false, true, 'default']);
});

test('apps in the list summary', () => {
    eq(appListSummary([{key: 'a', name: 'A', hidden: false}]), {kind: 'all'});
    eq(appListSummary([{key: 'a', name: 'A', hidden: true}, {key: 'b', name: 'B', hidden: true}]),
        {kind: 'hidden', count: 2});
});

const MIXER = {
    status: 'running', server: 'connected',
    output: {devices: OUTPUTS, current: 'builtin', volume: 0.58, muted: false, error: null},
    input: {devices: [], selected: '', preferred_unavailable: false, priority_active: false, volume: null,
        muted: false, locked: true, error: null},
    apps: [], app_list: [],
    options: {hide_inactive_apps: false, lower_volume_on_headphones_disconnect: false,
        headphones_disconnect_volume_percent: 25},
};

test('mixer model: locked input, empty list, reconnecting, error', () => {
    const m = mixerModel(MIXER);
    eq([m.kind, m.empty, m.input.locked, m.outputVolume], ['ok', true, true, 0.58]);
    eq(mixerModel({...MIXER, server: 'reconnecting'}).kind, 'reconnecting');
    eq(mixerModel({status: 'error', message: 'boom'}), {kind: 'error', message: 'boom'});
});

test('structure key ignores values but not structure', () => {
    const app = {key: 'a', persistent: true, name: 'A', icon: null, volume: 1, muted: false, playing: true,
        pinned: false, output: '', output_available: true, streams: 1};
    const a = structureKey(mixerModel({...MIXER, apps: [app]}));
    const b = structureKey(mixerModel({...MIXER, apps: [{...app, volume: 0.3, playing: false}]}));
    const c = structureKey(mixerModel({...MIXER, apps: [{...app, pinned: true}]}));
    eq(a === b, true);
    eq(a === c, false);
});

test('structure key follows picker state, not values', () => {
    const app = {key: 'a', persistent: true, name: 'A', icon: null, volume: 1, muted: false, playing: true,
        pinned: false, output: '', output_available: true, streams: 1};
    const withSink = {...MIXER, output: {...MIXER.output, devices: [
        {id: 's1', name: 'One', current: true, headphones: false},
        {id: 's2', name: 'Two', current: false, headphones: false}], current: 's1'}};
    const key = state => structureKey(mixerModel(state));
    const base = key({...withSink, apps: [app]});
    eq(base === key({...withSink, apps: [{...app, output: 's2'}]}), false);
    eq(base === key({...withSink, apps: [{...app, name: 'B'}]}), false);
    eq(base === key({...withSink, apps: [{...app, icon: 'x'}]}), false);
    eq(base === key({...withSink, apps: [{...app, volume: 0.4, muted: true, playing: false}]}), true);
    const input = {devices: [{id: 'm1', name: 'M1', current: true}, {id: 'm2', name: 'M2', current: false}],
        selected: '', preferred_unavailable: false, volume: 0.5, muted: false, locked: false};
    const a = key({...withSink, input});
    eq(a === key({...withSink, input: {...input, selected: 'm2'}}), false);
    eq(a === key({...withSink, input: {...input, volume: 0.9, muted: true}}), true);
    const list = [{key: 'a', name: 'A', hidden: false}];
    eq(key({...withSink, app_list: list}) === key({...withSink, app_list: [{...list[0], name: 'Z'}]}), false);
});

test('mixer sections embed the switcher and priority', () => {
    eq(mixerSections(new Set(['mixer', 'sound_output_switcher'])),
        {mixer: true, switcher: 'embedded', priority: null});
    eq(mixerSections(new Set(['audio_priority'])), {mixer: false, switcher: null, priority: 'standalone'});
});

test('keybindings follow running features with the shortcut on', () => {
    const states = new Map([
        ['mic_mute', {status: 'running', shortcut_enabled: true}],
        ['sound_output_switcher', {status: 'running', shortcut_enabled: false}],
    ]);
    eq(wantedKeybindings(states).map(k => k.key), ['ubikit-mic-mute-shortcut']);
    states.set('mic_mute', {status: 'stopped'});
    eq(wantedKeybindings(states), []);
});

test('formatAccelerator', () => {
    eq(formatAccelerator('<Control><Alt><Super>m'), 'Ctrl+Alt+Super+M');
    eq(formatAccelerator('<Primary><Shift>F10'), 'Ctrl+Shift+F10');
    eq(formatAccelerator(''), null);
    eq(formatAccelerator(undefined), null);
});

test('mic row model', () => {
    eq(micRowModel({status: 'running', muted: true, shortcut_enabled: true, shortcut: ['<Control><Alt><Super>m'],
        show_indicator: true}),
    {kind: 'ok', muted: true, sensitive: true, shortcut: 'Ctrl+Alt+Super+M', indicator: true});
    eq(micRowModel({status: 'running', muted: false, shortcut_enabled: false, shortcut: [], show_indicator: true}).shortcut,
        null);
    eq(micRowModel({status: 'error', message: 'x'}), {kind: 'error', message: 'x'});
    eq(micRowModel({status: 'stopped'}).sensitive, false);
    eq(micRowModel({status: 'running', server: 'reconnecting', muted: false}).sensitive, false);
});

test('errors repeat only after 5 s', () => {
    eq(shouldReport(null, 'a', 0), true);
    eq(shouldReport({text: 'a', time: 0}, 'a', 4999), false);
    eq(shouldReport({text: 'a', time: 0}, 'a', 5000), true);
    eq(shouldReport({text: 'a', time: 0}, 'b', 1), true);
});

test('OSD prefers show(-1, ...) and falls back to showAll', () => {
    const calls = [];
    showOnAllMonitors({showAll: (...a) => calls.push(['showAll', ...a])}, 'icon', 'label');
    showOnAllMonitors({show: (...a) => calls.push(['show', ...a])}, 'icon', 'label');
    showOnAllMonitors({show: (...a) => calls.push(['show', ...a]), showAll: () => calls.push(['wrong'])},
        'icon', 'label');
    eq(calls, [['showAll', 'icon', 'label'], ['show', -1, 'icon', 'label'], ['show', -1, 'icon', 'label']]);
});

test('only states shown on the active tab need a re-render', () => {
    const cat = {features: [
        {id: 'keep_awake', panel_tab: 'controls'},
        {id: 'mixer', panel_tab: 'mixer'},
        {id: 'sound_output_switcher', panel_tab: null},
        {id: 'audio_priority', panel_tab: null},
        {id: 'caffeine', panel_tab: 'tools'},
    ]};
    eq(stateChangeNeedsRender(cat, 'controls', 'keep_awake'), true);
    eq(stateChangeNeedsRender(cat, 'controls', 'mixer'), false);
    eq(stateChangeNeedsRender(cat, 'controls', 'caffeine'), false);
    eq(stateChangeNeedsRender(cat, 'mixer', 'mixer'), true);
    eq(stateChangeNeedsRender(cat, 'mixer', 'sound_output_switcher'), true);
    eq(stateChangeNeedsRender(cat, 'mixer', 'audio_priority'), true);
    eq(stateChangeNeedsRender(cat, 'mixer', 'keep_awake'), false);
    eq(stateChangeNeedsRender(cat, 'controls', 'sound_output_switcher'), false);
    eq(stateChangeNeedsRender(cat, 'controls', 'unknown'), true);
    eq(stateChangeNeedsRender(null, 'controls', 'mixer'), true);
});

if (failures > 0)
    System.exit(1);
