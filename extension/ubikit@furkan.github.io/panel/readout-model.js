// SPDX-License-Identifier: GPL-3.0-or-later
// Top bar readouts (spec §3.10, §8.7): which blocks show and what they say.
// Pure, no imports besides the formatter; the Rust twin
// (ubikit-core monitor::readouts) reads the same tests/vectors file.
import * as F from './monitor-format.js';

export const READOUT_IDS = ['cpu', 'cpu-temperature', 'gpu', 'gpu-temperature', 'memory', 'battery',
    'battery-time', 'battery-temperature', 'peripheral-battery', 'network', 'disk-usage', 'disk-activity',
    'connected-devices', 'power'];

const KIND_SHORT = {keyboard: 'KBD', mouse: 'MOU', trackpad: 'TRK', audio: 'AUD', device: 'PER'};

function running(states, id) {
    const s = states.get(id);
    return s?.status === 'running' ? s : null;
}

function num(v) {
    return typeof v === 'number' && Number.isFinite(v) ? v : null;
}

/** Feature states → the values readouts need (null = feature not running). */
export function readoutValues(states, prefs) {
    const cpu = running(states, 'monitor_cpu');
    const gpu = running(states, 'monitor_gpu');
    const mem = running(states, 'monitor_memory');
    const net = running(states, 'monitor_network');
    const disk = running(states, 'monitor_disk');
    const power = running(states, 'monitor_power');
    const usb = running(states, 'connected_devices');
    const total = num(mem?.total);
    const used = prefs.memory_metric === 'app' ? num(mem?.app) : num(mem?.used);
    const volume = disk?.volumes?.[0];
    const volumeTotal = num(volume?.total);
    const volumeUsed = num(volume?.used);
    return {
        cpu: cpu ? {usage: num(cpu.usage), temperature: num(cpu.temperature)} : null,
        gpu: gpu ? {usage: num(gpu.usage), temperature: num(gpu.temperature)} : null,
        memory: mem ? {fraction: total && used !== null ? used / total : null, pressure: mem.pressure ?? null} : null,
        battery: power ? {
            present: power.battery?.present === true,
            charge: num(power.battery?.charge),
            state: power.battery?.state ?? 'unknown',
            time_to_empty: num(power.battery?.time_to_empty),
            calculating: power.battery?.calculating === true,
            temperature: num(power.battery?.temperature),
        } : null,
        peripherals: power ? (power.peripherals ?? null) : null,
        network: net ? {down: num(net.down), up: num(net.up)} : null,
        disk: disk ? {
            used_fraction: volumeTotal > 0 && volumeUsed !== null ? volumeUsed / volumeTotal : null,
            available: num(volume?.available),
            used: volumeUsed,
            read: num(disk.read),
            write: num(disk.write),
        } : null,
        usb: usb ? {count: num(usb.count)} : null,
        power: power ? {watts: num(power.system_watts)} : null,
    };
}

export function barLevel(fraction, medium, high) {
    const p = fraction * 100;
    if (p >= high)
        return 'critical';
    if (p >= medium)
        return 'elevated';
    return 'normal';
}

/** Fill height in whole pixels of a 17-step gauge; null when unknown. */
export function quantize(fraction, steps = 17) {
    if (fraction === null || !Number.isFinite(fraction))
        return null;
    return Math.round(Math.min(Math.max(fraction, 0), 1) * steps);
}

export function digitCount(text) {
    return (String(text).match(/\d/g) ?? []).length;
}

/** Digits become 0 and the text is widened to at least `minDigits` digits. */
export function paddedTemplate(text, minDigits) {
    const t = String(text).replace(/\d/g, '0');
    const missing = minDigits - digitCount(t);
    if (missing <= 0)
        return t;
    const i = t.search(/\d/);
    const at = i < 0 ? t.length : i;
    return t.slice(0, at) + '0'.repeat(missing) + t.slice(at);
}

/**
 * Separate mode (§8.7): a block whose value vanished keeps its place for
 * `limit` empty refreshes so the top bar does not flicker.
 *
 * @param {string[]} previous ids shown last time
 * @param {string[]} current ids that have a block now
 * @param {object} misses id → empty refreshes so far
 * @param {string[]} order the readout order
 * @param {number} limit refreshes to hold
 * @returns {{ids: string[], misses: object}} ids to show (in `order`) and the new counts
 */
export function holdBlocks(previous, current, misses, order, limit = 5) {
    const now = new Set(current);
    const next = {};
    for (const id of previous) {
        if (now.has(id))
            continue;
        const n = (misses[id] ?? 0) + 1;
        if (n <= limit)
            next[id] = n;
    }
    return {ids: order.filter(id => now.has(id) || id in next), misses: next};
}

export function batteryIcon(percent, charging) {
    const tier = percent >= 85 ? 100 : percent >= 60 ? 70 : percent >= 35 ? 50 : percent >= 10 ? 20 : 0;
    if (charging && tier === 100)
        return 'battery-level-100-charged-symbolic';
    return `battery-level-${tier}${charging ? '-charging' : ''}-symbolic`;
}

function block(id, label, lines, templates, extra = {}) {
    return {id, label, icon: null, lines, templates, bar: null, dot: null, ...extra};
}

/**
 * Blocks in `prefs.readouts` order. A block appears only when its feature
 * runs, the hardware has it and its value is known (memory shows `--%`).
 */
export function readoutBlocks(prefs, values, loc) {
    const on = new Set(prefs.readouts);
    const bars = prefs.appearance === 'bars';
    const unit = prefs.temperature_unit;
    const tUnit = unit === 'fahrenheit' ? '°F' : '°C';
    const pct = f => F.percent(f, loc);
    const full = pct(1);
    const temp = c => F.compactTemperature(c, unit);
    const combine = !bars && prefs.combine;
    const out = [];
    const usageBlock = (id, letters, fraction, extra = {}) => {
        if (bars) {
            out.push(block(id, null, [], [], {
                bar: {filled: quantize(fraction), level: fraction === null ? 'normal' : barLevel(fraction, prefs.medium, prefs.high), letters},
                ...extra,
            }));
        } else if (fraction !== null) {
            out.push(block(id, letters, [pct(fraction)], [full], extra));
        }
    };
    const chip = (id, label, v) => {
        if (!v)
            return;
        const tempOn = on.has(`${id}-temperature`);
        if (combine && tempOn && v.temperature !== null) {
            if (v.usage !== null)
                out.push(block(id, label, [`${pct(v.usage)} ${temp(v.temperature)}`], [`${full} 999°`]));
            else
                out.push(block(id, `${label}${tUnit}`, [temp(v.temperature)], ['999°']));
            return;
        }
        usageBlock(id, label, v.usage);
    };
    for (const id of prefs.readouts) {
        const v = values;
        switch (id) {
        case 'cpu':
            chip('cpu', 'CPU', v.cpu);
            break;
        case 'gpu':
            chip('gpu', 'GPU', v.gpu);
            break;
        case 'cpu-temperature':
        case 'gpu-temperature': {
            const key = id === 'cpu-temperature' ? 'cpu' : 'gpu';
            const t = v[key]?.temperature ?? null;
            const merged = combine && on.has(key) && v[key] && t !== null;
            if (t !== null && !merged)
                out.push(block(id, `${key.toUpperCase()}${tUnit}`, [temp(t)], ['999°']));
            break;
        }
        case 'memory': {
            if (!v.memory)
                break;
            const dot = prefs.memory_style !== 'percent' ? (v.memory.pressure ?? 'unknown') : null;
            if (bars) {
                usageBlock('memory', 'RAM', v.memory.fraction, {dot});
                break;
            }
            const lines = prefs.memory_style === 'dot' ? [] : [v.memory.fraction === null ? '--%' : pct(v.memory.fraction)];
            out.push(block('memory', 'RAM', lines, prefs.memory_style === 'dot' ? [] : [full], {dot}));
            break;
        }
        case 'battery': {
            const b = v.battery;
            if (!b?.present || b.charge === null)
                break;
            const p = Math.round(b.charge * 100);
            out.push(block('battery', null, [pct(b.charge)], [full],
                {icon: batteryIcon(p, b.state === 'charging' || b.state === 'external')}));
            break;
        }
        case 'battery-time': {
            const b = v.battery;
            if (!b?.present || b.state !== 'battery')
                break;
            if (b.time_to_empty === null && !b.calculating)
                break;
            const text = b.calculating ? '…' : F.remaining(b.time_to_empty, loc);
            out.push(block(id, 'BAT', [text], [F.remaining(99 * 3600 + 59 * 60, loc)]));
            break;
        }
        case 'battery-temperature': {
            const t = v.battery?.present ? v.battery.temperature : null;
            if (t !== null && t !== undefined)
                out.push(block(id, `BAT${tUnit}`, [temp(t)], ['999°']));
            break;
        }
        case 'peripheral-battery': {
            const list = v.peripherals ?? [];
            if (list.length === 0)
                break;
            const low = list.reduce((a, b) => (b.percent < a.percent ? b : a));
            const others = Math.min(9, list.length - 1);
            const text = pct(low.percent / 100) + (others > 0 ? `+${others}` : '');
            out.push(block(id, KIND_SHORT[low.kind] ?? 'PER', [text], [`${full}+9`]));
            break;
        }
        case 'network': {
            const n = v.network;
            if (!n || n.down === null || n.up === null)
                break;
            const down = `↓${F.compactSpeed(n.down, prefs.speed_unit, loc)}`;
            const up = `↑${F.compactSpeed(n.up, prefs.speed_unit, loc)}`;
            const lines = prefs.upload_first ? [up, down] : [down, up];
            out.push(block(id, null, lines, prefs.upload_first ? ['↑0000K', '↓0000K'] : ['↓0000K', '↑0000K']));
            break;
        }
        case 'disk-usage': {
            const d = v.disk;
            if (!d || d.used_fraction === null)
                break;
            if (prefs.disk_style === 'percent') {
                usageBlock(id, 'DSK', d.used_fraction);
            } else {
                const bytes = prefs.disk_style === 'free' ? d.available : d.used;
                if (bytes !== null)
                    out.push(block(id, 'DSK', [F.diskSize(bytes, false, loc)], ['1000 GB']));
            }
            break;
        }
        case 'disk-activity': {
            const d = v.disk;
            if (!d || d.read === null || d.write === null)
                break;
            out.push(block(id, null, [`R${F.compactRate(d.read, loc)}`, `W${F.compactRate(d.write, loc)}`],
                ['R0000K', 'W0000K']));
            break;
        }
        case 'connected-devices':
            if (v.usb && v.usb.count !== null)
                out.push(block(id, 'USB', [String(v.usb.count)], ['99']));
            break;
        case 'power':
            if (v.power && v.power.watts !== null)
                out.push(block(id, 'PWR', [F.compactWatts(v.power.watts)], ['99W']));
            break;
        }
    }
    return out;
}
