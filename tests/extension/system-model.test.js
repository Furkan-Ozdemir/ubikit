// SPDX-License-Identifier: GPL-3.0-or-later
import * as S from '../../extension/ubikit@furkan.github.io/panel/system-model.js';
import {computeLeases} from '../../extension/ubikit@furkan.github.io/panel/lease-model.js';
import {done, eq, ok, test} from './harness.js';

const prefs = S.monitorPrefs({});
const all = new Set(['monitor_cpu', 'monitor_gpu', 'monitor_memory', 'connected_devices', 'monitor_network',
    'monitor_disk', 'monitor_power']);

test('prefs are cleaned like the service cleans them', () => {
    const p = S.monitorPrefs({
        'interval-seconds': 3, 'panel-section-order': ['power', 'bogus', 'power'],
        'panel-hidden': ['section:disk', 'power:fan', 'system:cpu-cores'], 'readouts': ['power', 'cpu', 'fan-speed'],
        'readout-bar-normal-color': '#12ab3c', 'readout-bar-medium-threshold': 80, 'readout-bar-high-threshold': 80,
        'temperature-unit': 'kelvin',
    });
    eq(p.interval, 2);
    eq(p.section_order, ['power', 'system', 'network', 'disk']);
    eq(p.hidden, ['section:disk', 'system:cpu-cores']);
    eq(p.readouts, ['cpu', 'power']);
    eq(p.bar_colors[0], '#12AB3C');
    eq([p.medium, p.high], [70, 90]);
    eq(p.temperature_unit, 'celsius');
});

test('a failed feature keeps its section so the error shows', () => {
    const states = new Map([['monitor_disk', {status: 'error'}], ['monitor_cpu', {status: 'stopped'}]]);
    eq([...S.presentMonitors(states)], ['monitor_disk']);
    eq([...S.runningMonitors(states)], []);
    eq(S.visibleSections(S.presentMonitors(states), prefs), ['disk']);
});

test('sections need a running feature and are hideable', () => {
    eq(S.visibleSections(all, prefs), ['system', 'network', 'disk', 'power']);
    eq(S.visibleSections(new Set(['monitor_disk']), prefs), ['disk']);
    eq(S.visibleSections(all, {...prefs, hidden: ['section:network']}), ['system', 'disk', 'power']);
    eq(S.visibleSections(new Set(), prefs), []);
    eq(S.pickSection(['system', 'disk'], 'disk'), 'disk');
    eq(S.pickSection(['system'], 'disk'), 'system');
    eq(S.pickSection([], 'disk'), null);
});

test('system blocks follow their features', () => {
    eq(S.visibleBlocks('system', prefs, new Set(['monitor_memory'])), ['memory']);
    eq(S.visibleBlocks('system', {...prefs, hidden: ['system:uptime']}, all), ['temps', 'usage', 'memory', 'connected-devices']);
    eq(S.visibleBlocks('power', prefs, all).length, 8);
});

test('colors, pressure and peripherals', () => {
    eq([S.usageColor(0.59), S.usageColor(0.6), S.usageColor(0.85)], ['accent', 'warning', 'critical']);
    eq([S.diskColor(0.74), S.diskColor(0.75), S.diskColor(0.9)], ['accent', 'warning', 'critical']);
    eq([S.chargeColor(0.19), S.chargeColor(0.2), S.chargeColor(0.4)], ['critical', 'warning', 'good']);
    eq([S.pressureClass('caution'), S.pressureClass(null)], ['warning', 'unknown']);
    const p = S.peripheralRows([70, 10, 50, 90, 20, 30, 40].map(percent => ({percent})));
    eq(p.rows.map(r => r.percent), [10, 20, 30, 40, 50]);
    eq(p.more, 2);
    eq(S.selectVolume([{id: 'a'}, {id: 'b'}], 'b'), 'b');
    eq(S.selectVolume([{id: 'a'}], 'gone'), 'a');
});

test('power blocks show only with a value', () => {
    const charging = {battery: {present: true, charge: 0.23, state: 'charging', flow_watts: null, health: null, temperature: null},
        system_watts: null, adapter: {connected: true}, peripherals: [], access: {system_power: {state: 'needs_permission'}}};
    const shown = S.BLOCKS.power.filter(b => S.powerBlockShown(b, charging));
    eq(shown, ['charge', 'system', 'adapter']);
});

test('leases declare what is visible', () => {
    const base = {running: all, prefs, section: 'system', expanded: {}, detail: null, readouts: []};
    eq(computeLeases(base).panel, {
        connected_devices: ['devices'], monitor_cpu: ['temperature', 'uptime', 'usage'],
        monitor_gpu: ['temperature', 'usage'], monitor_memory: ['usage'],
    });
    const open = computeLeases({...base, expanded: {cpu: true}});
    eq(open.panel.monitor_cpu, ['apps', 'cores', 'temperature', 'uptime', 'usage']);
    const noCores = computeLeases({...base, expanded: {cpu: true}, prefs: {...prefs, hidden: ['system:cpu-cores']}});
    eq(noCores.panel.monitor_cpu, ['apps', 'temperature', 'uptime', 'usage']);
    eq(computeLeases({...base, section: 'power', expanded: {energy: true}}).panel,
        {monitor_power: ['battery', 'energy_apps', 'peripherals', 'power']});
    eq(computeLeases({...base, section: null, readouts: ['cpu', 'cpu-temperature', 'power']}).topbar,
        {monitor_cpu: ['temperature', 'usage'], monitor_power: ['power']});
    const detail = computeLeases({...base, detail: 'disk'});
    eq(detail.panel, {});
    eq(detail.detail, {monitor_disk: ['activity', 'usage']});
    eq(computeLeases({...base, running: new Set(['monitor_memory'])}).panel, {monitor_memory: ['usage']});
});

test('structure keys change with rows, not values', () => {
    const states = new Map([['monitor_cpu', {usage: 0.1, apps: {items: [{key: 'app:a'}]}}]]);
    const a = S.structureKey('system', ['usage'], states);
    states.get('monitor_cpu').usage = 0.9;
    eq(S.structureKey('system', ['usage'], states), a);
    states.get('monitor_cpu').apps.items.push({key: 'kernel'});
    ok(S.structureKey('system', ['usage'], states) !== a);
});

test('structure keys change when a power block appears or goes', () => {
    const power = {status: 'running', battery: {present: true, charge: 0.5, state: 'charging'},
        adapter: {connected: true, watts: null, max_watts: null}, peripherals: []};
    const states = new Map([['monitor_power', power]]);
    const a = S.structureKey('power', S.BLOCKS.power, states);
    power.battery.charge = 0.6;
    eq(S.structureKey('power', S.BLOCKS.power, states), a);
    power.adapter = {connected: false, watts: null, max_watts: null};
    power.battery.state = 'battery';
    const b = S.structureKey('power', S.BLOCKS.power, states);
    ok(b !== a, 'unplugging must rebuild');
    power.battery.calculating = true;
    eq(S.structureKey('power', S.BLOCKS.power, states), b);
});

test('structure keys change when the CPU or GPU monitor stops', () => {
    const states = new Map([['monitor_cpu', {status: 'running'}], ['monitor_gpu', {status: 'running'}]]);
    const a = S.structureKey('system', ['temps', 'usage'], states);
    states.get('monitor_gpu').status = 'stopped';
    ok(S.structureKey('system', ['temps', 'usage'], states) !== a, 'a stopped GPU must drop its rows');
    states.get('monitor_gpu').status = 'running';
    eq(S.structureKey('system', ['temps', 'usage'], states), a);
});

done();
