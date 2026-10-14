// SPDX-License-Identifier: GPL-3.0-or-later
// The System tab's structure and value rules (spec §3.9, §8.2–§8.4). Pure.

export const SECTION_FEATURES = {
    system: ['monitor_cpu', 'monitor_gpu', 'monitor_memory', 'connected_devices'],
    network: ['monitor_network'],
    disk: ['monitor_disk'],
    power: ['monitor_power'],
};

export const SECTION_ICONS = {
    system: 'ubikit-cpu-symbolic',
    network: 'network-transmit-receive-symbolic',
    disk: 'drive-harddisk-symbolic',
    power: 'battery-full-charged-symbolic',
};

const SYSTEM_BLOCK_FEATURES = {
    'temps': ['monitor_cpu', 'monitor_gpu'],
    'usage': ['monitor_cpu', 'monitor_gpu'],
    'memory': ['monitor_memory'],
    'uptime': ['monitor_cpu'],
    'connected-devices': ['connected_devices'],
};

/** Monitor features that are running (`status === 'running'`). */
export function runningMonitors(states) {
    const out = new Set();
    for (const ids of Object.values(SECTION_FEATURES)) {
        for (const id of ids) {
            if (states.get(id)?.status === 'running')
                out.add(id);
        }
    }
    return out;
}

/** Monitor features that run or failed to start (their section shows the error). */
export function presentMonitors(states) {
    const out = new Set();
    for (const ids of Object.values(SECTION_FEATURES)) {
        for (const id of ids) {
            const status = states.get(id)?.status;
            if (status === 'running' || status === 'error')
                out.add(id);
        }
    }
    return out;
}

/** Sections whose feature runs (or failed) and that are not hidden, in the stored order. */
export function visibleSections(running, prefs) {
    const hidden = new Set(prefs.hidden);
    return prefs.section_order.filter(s =>
        !hidden.has(`section:${s}`) && (SECTION_FEATURES[s] ?? []).some(id => running.has(id)));
}

/** Blocks of a section in the stored order, minus hidden ones and system blocks without a running feature. */
export function visibleBlocks(section, prefs, running) {
    const hidden = new Set(prefs.hidden);
    const order = prefs.block_orders[section] ?? [];
    return order.filter(b => {
        if (hidden.has(`${section}:${b}`))
            return false;
        if (section !== 'system')
            return true;
        return (SYSTEM_BLOCK_FEATURES[b] ?? []).some(id => running.has(id));
    });
}

/** The section to show: the remembered one if still visible, else the first. */
export function pickSection(visible, remembered) {
    return visible.includes(remembered) ? remembered : visible[0] ?? null;
}

export function usageColor(f) {
    if (f >= 0.85)
        return 'critical';
    return f >= 0.60 ? 'warning' : 'accent';
}

export function diskColor(f) {
    if (f >= 0.90)
        return 'critical';
    return f >= 0.75 ? 'warning' : 'accent';
}

export function chargeColor(f) {
    if (f < 0.20)
        return 'critical';
    return f < 0.40 ? 'warning' : 'good';
}

export function pressureClass(p) {
    return {normal: 'good', caution: 'warning', critical: 'critical'}[p] ?? 'unknown';
}

/** At most `max` peripherals, lowest first; the rest as a count. */
export function peripheralRows(list, max = 5) {
    const sorted = [...(list ?? [])].sort((a, b) => a.percent - b.percent);
    return {rows: sorted.slice(0, max), more: Math.max(0, sorted.length - max)};
}

export function selectVolume(volumes, id) {
    return (volumes ?? []).some(v => v.id === id) ? id : volumes?.[0]?.id ?? null;
}

/** Power blocks show only with a value (§8.3); `access` makes "system" show its note. */
export function powerBlockShown(block, s) {
    const b = s?.battery ?? {};
    switch (block) {
    case 'charge':
        return b.present === true && b.charge !== null && b.charge !== undefined;
    case 'temperature':
        return b.present === true && b.temperature !== null && b.temperature !== undefined;
    case 'system':
        return s?.system_watts !== null && s?.system_watts !== undefined ||
            s?.access?.system_power?.state === 'needs_permission';
    case 'adapter':
        return s?.adapter?.connected === true;
    case 'battery':
        return b.present === true && b.flow_watts !== null && b.flow_watts !== undefined;
    case 'remaining':
        return b.present === true && b.state === 'battery';
    case 'health':
        return b.present === true && b.health !== null && b.health !== undefined;
    case 'peripherals':
        return (s?.peripherals ?? []).length > 0;
    default:
        return false;
    }
}

/**
 * A string that changes when rows appear or go (rebuild); values update in
 * place. Includes which power blocks are shown and whether the CPU/GPU
 * monitors run, since their tiles and usage rows are built only then (§8.8).
 */
export function structureKey(section, blocks, states) {
    const ids = list => (list ?? []).map(x => x.key ?? x.id).join(',');
    const flags = list => list.map(on => (on ? '1' : '0')).join('');
    const cpu = states.get('monitor_cpu');
    const gpu = states.get('monitor_gpu');
    const disk = states.get('monitor_disk');
    const net = states.get('monitor_network');
    const power = states.get('monitor_power');
    return [
        section, blocks.join(','),
        ids(cpu?.apps?.items), ids(gpu?.apps?.items), ids(states.get('monitor_memory')?.apps?.items),
        (cpu?.cores?.usage ?? []).length, ids(disk?.volumes), ids(net?.addresses?.map(a => ({id: a.address}))),
        ids(power?.peripherals), ids(power?.energy_apps?.items),
        Object.keys(power ?? {}).length,
        flags([cpu?.status === 'running', gpu?.status === 'running']),
        flags(BLOCKS.power.map(b => powerBlockShown(b, power))),
    ].join('|');
}

export const SECTIONS = ['system', 'network', 'disk', 'power'];
export const BLOCKS = {
    system: ['temps', 'usage', 'memory', 'uptime', 'connected-devices'],
    network: ['speed', 'totals', 'addresses', 'test'],
    disk: ['usage', 'activity', 'smart', 'protection', 'tools'],
    power: ['charge', 'temperature', 'system', 'adapter', 'battery', 'remaining', 'health', 'peripherals'],
};
const SYSTEM_ROWS = ['cpu', 'gpu', 'cpu-cores'];
const READOUTS = ['cpu', 'cpu-temperature', 'gpu', 'gpu-temperature', 'memory', 'battery', 'battery-time',
    'battery-temperature', 'peripheral-battery', 'network', 'disk-usage', 'disk-activity', 'connected-devices', 'power'];
const COLOR = /^#[0-9A-Fa-f]{6}$/;

/** Known ids in stored order without repeats, then the missing ones (§5.3). */
export function cleanOrder(stored, canonical) {
    const out = [];
    for (const id of stored ?? []) {
        if (canonical.includes(id) && !out.includes(id))
            out.push(id);
    }
    return out.concat(canonical.filter(id => !out.includes(id)));
}

function knownHidden(item) {
    const [section, id] = String(item).split(':');
    if (id === undefined)
        return false;
    if (section === 'section')
        return SECTIONS.includes(id);
    if (section === 'system' && SYSTEM_ROWS.includes(id))
        return true;
    return (BLOCKS[section] ?? []).includes(id);
}

function choice(v, allowed, fallback) {
    return allowed.includes(v) ? v : fallback;
}

/**
 * The extension's view of io.github.furkan.Ubikit.monitor: `raw` maps
 * GSettings keys to unpacked values. Same cleaning as the Rust
 * MonitorPrefs::read (unknown → default, never written back).
 */
export function monitorPrefs(raw) {
    const g = (k, d) => (raw[k] === undefined ? d : raw[k]);
    let medium = g('readout-bar-medium-threshold', 70);
    let high = g('readout-bar-high-threshold', 90);
    if (!(medium >= 1 && medium <= 99 && high >= 2 && high <= 100 && high > medium))
        [medium, high] = [70, 90];
    const readoutOrder = cleanOrder(g('readout-order', READOUTS), READOUTS);
    const enabled = new Set(g('readouts', []));
    const color = (k, d) => (COLOR.test(g(k, d)) ? g(k, d).toUpperCase() : d);
    return {
        interval: choice(g('interval-seconds', 2), [1, 2, 5], 2),
        temperature_unit: choice(g('temperature-unit', 'celsius'), ['celsius', 'fahrenheit'], 'celsius'),
        speed_unit: choice(g('network-speed-unit', 'bytes'), ['bytes', 'bits'], 'bytes'),
        memory_metric: choice(g('memory-metric', 'used'), ['used', 'app'], 'used'),
        graph_scale: g('graph-scale', true),
        graphs: Object.fromEntries(['cpu', 'gpu', 'memory', 'network', 'disk', 'power', 'battery']
            .map(n => [n, g(`graph-${n}`, true)])),
        section_order: cleanOrder(g('panel-section-order', SECTIONS), SECTIONS),
        block_orders: Object.fromEntries(SECTIONS.map(s => [s, cleanOrder(g(`panel-${s}-order`, BLOCKS[s]), BLOCKS[s])])),
        hidden: g('panel-hidden', []).filter(knownHidden),
        readout_order: readoutOrder,
        readouts: readoutOrder.filter(id => enabled.has(id)),
        appearance: choice(g('readout-appearance', 'values'), ['values', 'bars'], 'values'),
        bar_colors: [color('readout-bar-normal-color', '#64D2FF'), color('readout-bar-elevated-color', '#FFD60A'),
            color('readout-bar-critical-color', '#FF453A')],
        medium,
        high,
        combine: g('readout-combine-temperatures', true),
        separate: g('readout-separate', false),
        spacing: choice(g('readout-spacing', 'compact'), ['compact', 'standard'], 'compact'),
        hide_icon: g('readout-hide-icon', false),
        memory_style: choice(g('readout-memory-style', 'percent'), ['percent', 'dot', 'both'], 'percent'),
        disk_style: choice(g('readout-disk-style', 'percent'), ['percent', 'free', 'used'], 'percent'),
        upload_first: g('readout-network-upload-first', false),
    };
}
