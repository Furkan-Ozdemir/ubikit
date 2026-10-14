// SPDX-License-Identifier: GPL-3.0-or-later
// Which needs the panel, the detail view and the top bar declare (spec §6.5,
// §8.7). Pure; leases.js renews them with timers.
import {visibleBlocks} from './system-model.js';

const READOUT_NEEDS = {
    'cpu': ['monitor_cpu', 'usage'],
    'cpu-temperature': ['monitor_cpu', 'temperature'],
    'gpu': ['monitor_gpu', 'usage'],
    'gpu-temperature': ['monitor_gpu', 'temperature'],
    'memory': ['monitor_memory', 'usage'],
    'battery': ['monitor_power', 'battery'],
    'battery-time': ['monitor_power', 'battery'],
    'battery-temperature': ['monitor_power', 'battery'],
    'peripheral-battery': ['monitor_power', 'peripherals'],
    'network': ['monitor_network', 'rates'],
    'disk-usage': ['monitor_disk', 'usage'],
    'disk-activity': ['monitor_disk', 'activity'],
    'connected-devices': ['connected_devices', 'devices'],
    'power': ['monitor_power', 'power'],
};

export const DETAIL_NEEDS = {
    'cpu': {monitor_cpu: ['usage', 'temperature', 'uptime', 'apps']},
    'gpu': {monitor_gpu: ['usage', 'temperature', 'apps']},
    'memory': {monitor_memory: ['usage', 'apps']},
    'network': {monitor_network: ['rates']},
    'disk': {monitor_disk: ['usage', 'activity']},
    'battery': {monitor_power: ['battery', 'peripherals']},
    'power': {monitor_power: ['battery', 'power', 'energy_apps']},
    'connected-devices': {connected_devices: ['devices']},
};

function add(map, feature, need) {
    const set = map.get(feature) ?? new Set();
    set.add(need);
    map.set(feature, set);
}

/** Sorted keys and needs, only for running features. */
function plain(map, running) {
    const out = {};
    for (const feature of [...map.keys()].sort()) {
        if (running.has(feature))
            out[feature] = [...map.get(feature)].sort();
    }
    return out;
}

/**
 * @param {object} input
 * @param {Set<string>} input.running monitor features whose status is running
 * @param {object} input.prefs panel prefs (section/block orders, hidden)
 * @param {string|null} input.section the visible System tab section, or null when the menu is closed
 * @param {object} input.expanded which rows are open: {cpu, gpu, memory, energy}
 * @param {string|null} input.detail the open detail view kind
 * @param {string[]} input.readouts the readouts shown in the top bar
 * @returns {{panel: object, detail: object, topbar: object}} feature → needs
 */
export function computeLeases({running, prefs, section, expanded, detail, readouts}) {
    const panel = new Map();
    const hidden = new Set(prefs.hidden);
    if (section && !detail) {
        const blocks = new Set(visibleBlocks(section, prefs, running));
        if (section === 'system') {
            if (blocks.has('temps')) {
                add(panel, 'monitor_cpu', 'temperature');
                add(panel, 'monitor_gpu', 'temperature');
            }
            if (blocks.has('usage')) {
                if (!hidden.has('system:cpu')) {
                    add(panel, 'monitor_cpu', 'usage');
                    if (expanded.cpu) {
                        add(panel, 'monitor_cpu', 'apps');
                        if (!hidden.has('system:cpu-cores'))
                            add(panel, 'monitor_cpu', 'cores');
                    }
                }
                if (!hidden.has('system:gpu')) {
                    add(panel, 'monitor_gpu', 'usage');
                    if (expanded.gpu)
                        add(panel, 'monitor_gpu', 'apps');
                }
            }
            if (blocks.has('memory')) {
                add(panel, 'monitor_memory', 'usage');
                if (expanded.memory)
                    add(panel, 'monitor_memory', 'apps');
            }
            if (blocks.has('uptime'))
                add(panel, 'monitor_cpu', 'uptime');
            if (blocks.has('connected-devices'))
                add(panel, 'connected_devices', 'devices');
        } else if (section === 'network') {
            if (blocks.has('speed') || blocks.has('totals'))
                add(panel, 'monitor_network', 'rates');
            if (blocks.has('addresses'))
                add(panel, 'monitor_network', 'addresses');
        } else if (section === 'disk') {
            add(panel, 'monitor_disk', 'usage');
            if (blocks.has('activity'))
                add(panel, 'monitor_disk', 'activity');
            if (blocks.has('smart'))
                add(panel, 'monitor_disk', 'smart');
        } else if (section === 'power') {
            const battery = ['charge', 'temperature', 'adapter', 'battery', 'remaining', 'health'];
            if (battery.some(b => blocks.has(b)))
                add(panel, 'monitor_power', 'battery');
            if (blocks.has('system'))
                add(panel, 'monitor_power', 'power');
            if (blocks.has('peripherals'))
                add(panel, 'monitor_power', 'peripherals');
            if (blocks.has('charge') && expanded.energy)
                add(panel, 'monitor_power', 'energy_apps');
        }
    }
    const detailMap = new Map();
    for (const [feature, needs] of Object.entries(DETAIL_NEEDS[detail] ?? {})) {
        for (const n of needs)
            add(detailMap, feature, n);
    }
    const topbar = new Map();
    for (const id of readouts) {
        const pair = READOUT_NEEDS[id];
        if (pair)
            add(topbar, pair[0], pair[1]);
    }
    return {panel: plain(panel, running), detail: plain(detailMap, running), topbar: plain(topbar, running)};
}
