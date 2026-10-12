// SPDX-License-Identifier: GPL-3.0-or-later
// Unit tests for the panel view model. Run: gjs -m tests/extension/run.js
import System from 'system';

import {buildPanelModel, formatUntil, TABS} from '../../extension/ubikit@furkan.github.io/panel/model.js';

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

if (failures > 0)
    System.exit(1);
