// SPDX-License-Identifier: GPL-3.0-or-later
// Regenerates tests/vectors/monitor-readouts.json from readout-model.js.
// Run from the repository root:
//   gjs -m tests/vectors/gen-monitor-readouts.js > tests/vectors/monitor-readouts.json
import * as R from '../../extension/ubikit@furkan.github.io/panel/readout-model.js';
import * as F from '../../extension/ubikit@furkan.github.io/panel/monitor-format.js';
const base = {readouts: [], appearance: 'values', combine: true, memory_style: 'percent', disk_style: 'percent',
    upload_first: false, temperature_unit: 'celsius', speed_unit: 'bytes', memory_metric: 'used', medium: 70, high: 90};
const run = s => ({status: 'running', ...s});
const states = {
    monitor_cpu: run({usage: 0.42, temperature: 67.2}),
    monitor_gpu: run({usage: null, temperature: 69.0}),
    monitor_memory: run({total: 1000, used: 610, app: 300, pressure: 'caution'}),
    monitor_network: run({down: 1258291.2, up: 327680}),
    monitor_disk: run({read: 0, write: 1048576, volumes: [{total: 250e9, used: 157.5e9, available: 81e9}]}),
    monitor_power: run({battery: {present: true, charge: 0.23, state: 'charging', time_to_empty: null, calculating: false, temperature: 31.0},
        peripherals: [{kind: 'keyboard', percent: 100}, {kind: 'mouse', percent: 40}, {kind: 'audio', percent: 80}],
        system_watts: 9.4}),
    connected_devices: run({count: 1}),
};
const all = R.READOUT_IDS;
const cases = [
    {name: 'everything, values, combined', loc: 'en', prefs: {...base, readouts: all}, states},
    {name: 'turkish percent, fahrenheit, bits, upload first', loc: 'tr',
        prefs: {...base, readouts: ['cpu', 'cpu-temperature', 'network'], temperature_unit: 'fahrenheit', speed_unit: 'bits', upload_first: true}, states},
    {name: 'not combined', loc: 'en', prefs: {...base, readouts: ['cpu', 'cpu-temperature'], combine: false}, states},
    {name: 'combined with only a temperature', loc: 'en', prefs: {...base, readouts: ['gpu', 'gpu-temperature']}, states},
    {name: 'bars', loc: 'en', prefs: {...base, appearance: 'bars', memory_style: 'both', readouts: ['cpu', 'cpu-temperature', 'memory', 'disk-usage']}, states},
    {name: 'memory dot and app metric, disk free', loc: 'en', prefs: {...base, memory_style: 'dot', memory_metric: 'app', disk_style: 'free', readouts: ['memory', 'disk-usage']}, states},
    {name: 'on battery with time and calculating', loc: 'tr', prefs: {...base, readouts: ['battery', 'battery-time']},
        states: {monitor_power: run({battery: {present: true, charge: 0.9, state: 'battery', time_to_empty: 11100, calculating: false, temperature: null}, system_watts: null})}},
    {name: 'calculating time left', loc: 'en', prefs: {...base, readouts: ['battery-time', 'battery-temperature', 'power']},
        states: {monitor_power: run({battery: {present: true, charge: 0.5, state: 'battery', time_to_empty: null, calculating: true, temperature: null}, system_watts: null})}},
    {name: 'stopped features and no battery draw nothing', loc: 'en', prefs: {...base, readouts: all},
        states: {monitor_cpu: {status: 'stopped'}, monitor_power: run({battery: {present: false}, peripherals: [], system_watts: null}),
            monitor_memory: run({total: null, used: null, pressure: null})}},
    {name: 'disk with an unknown used size', loc: 'en', prefs: {...base, readouts: ['disk-usage']},
        states: {monitor_disk: run({read: null, write: null, volumes: [{total: 250e9, used: null, available: 81e9}]})}},
    {name: 'disk with a non-numeric total', loc: 'en', prefs: {...base, readouts: ['disk-usage']},
        states: {monitor_disk: run({read: 0, write: 0, volumes: [{total: '250000000000', used: 157.5e9, available: 81e9}]})}},
];
const out = {locales: {
    en: F.englishLocale('.'),
    tr: {radix: ',', percent: '%{}', days_hours: '{}g {}sa', hours_minutes: '{}sa {}dk', minutes: '{}dk', remaining: '{}sa {}dk'},
}, cases: []};
for (const c of cases) {
    const m = new Map(Object.entries(c.states));
    const values = R.readoutValues(m, c.prefs);
    out.cases.push({...c, values, blocks: R.readoutBlocks(c.prefs, values, out.locales[c.loc])});
}
print(JSON.stringify(out, null, 1));
