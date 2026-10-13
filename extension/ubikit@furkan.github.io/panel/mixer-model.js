// SPDX-License-Identifier: GPL-3.0-or-later
// Pure view models for the Mixer tab. No GNOME imports, so gjs can test it.

export const SILENT = 0.001;
const NUMBER = /^[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?$/;

/** Same rules as ubikit_core::sound::percent::parse_percent. */
export function parsePercent(text, max) {
    let t = String(text ?? '').trim();
    // A trailing or a leading sign ("%58" in Turkish).
    if (t.endsWith('%'))
        t = t.slice(0, -1).trim();
    else if (t.startsWith('%'))
        t = t.slice(1).trim();
    t = t.replace(',', '.');
    if (!NUMBER.test(t))
        return null;
    const n = Number(t);
    if (!Number.isFinite(n))
        return null;
    return Math.min(Math.max(n / 100, 0), max / 100);
}

export function percentOf(value) {
    return Math.round((value ?? 0) * 100);
}

export function isBoost(value) {
    return percentOf(value) > 100;
}

export function showReset(value) {
    return percentOf(value) !== 100;
}

export function outputPicker(output) {
    const devices = output?.devices ?? [];
    const current = devices.find(d => d.id === output?.current);
    return {
        button: current ? {kind: 'device', name: current.name} : {kind: 'unavailable', name: null},
        options: devices.map(d => ({id: d.id, name: d.name, current: d.current, checked: d.id === output.current})),
        empty: devices.length === 0,
    };
}

export function inputPicker(input) {
    const devices = input?.devices ?? [];
    const selected = input?.selected ?? '';
    const options = [{id: '', kind: 'default', name: null, current: false, checked: selected === ''}];
    for (const d of devices)
        options.push({id: d.id, kind: 'device', name: d.name, current: d.current, checked: d.id === selected});
    const unavailable = input?.preferred_unavailable === true;
    if (unavailable)
        options.push({id: selected, kind: 'unavailable', name: null, current: false, checked: true});
    let button = {kind: 'default', name: null};
    if (unavailable)
        button = {kind: 'unavailable', name: null};
    else if (selected !== '')
        button = {kind: 'device', name: devices.find(d => d.id === selected)?.name ?? selected};
    return {button, options, unavailable, empty: devices.length === 0};
}

export function appRow(app, outputs) {
    const options = [{id: '', kind: 'default', name: null, current: false, checked: app.output === ''}];
    for (const d of outputs ?? [])
        options.push({id: d.id, kind: 'device', name: d.name, current: d.current, checked: d.id === app.output});
    const routeMissing = app.output !== '' && app.output_available === false;
    if (routeMissing)
        options.push({id: app.output, kind: 'unavailable', name: null, current: false, checked: true});
    let button = {kind: 'default', name: null};
    if (routeMissing)
        button = {kind: 'unavailable', name: null};
    else if (app.output !== '')
        button = {kind: 'device', name: (outputs ?? []).find(d => d.id === app.output)?.name ?? app.output};
    return {
        key: app.key, name: app.name, icon: app.icon, volume: app.volume, percent: percentOf(app.volume),
        boost: isBoost(app.volume), showReset: showReset(app.volume), muted: app.muted === true,
        playing: app.playing === true, pinned: app.pinned === true, persistent: app.persistent === true,
        output: {button, options}, routeMissing,
    };
}

export function appListSummary(appList) {
    const count = (appList ?? []).filter(a => a.hidden).length;
    return count === 0 ? {kind: 'all'} : {kind: 'hidden', count};
}

export function mixerModel(state) {
    if (state?.status === 'error')
        return {kind: 'error', message: state.message ?? ''};
    if (state?.server === 'reconnecting')
        return {kind: 'reconnecting'};
    const output = state?.output ?? {};
    const input = state?.input ?? {};
    const apps = (state?.apps ?? []).map(a => appRow(a, output.devices));
    return {
        kind: 'ok',
        output: outputPicker(output),
        outputVolume: Math.min(output.volume ?? 0, 1),
        outputMuted: output.muted === true || (output.volume ?? 0) <= SILENT,
        outputHasVolume: output.volume !== null && output.volume !== undefined,
        outputError: output.error ?? null,
        input: {
            ...inputPicker(input),
            volume: input.volume ?? null,
            muted: input.muted === true || (input.volume ?? 0) <= SILENT,
            locked: input.locked === true,
            error: input.error ?? null,
            priorityActive: input.priority_active === true,
        },
        apps,
        empty: apps.length === 0,
        appList: {summary: appListSummary(state?.app_list), rows: state?.app_list ?? []},
        options: state?.options ?? {},
    };
}

export function mixerSections(installed) {
    const mixer = installed.has('mixer');
    const place = id => {
        if (!installed.has(id))
            return null;
        return mixer ? 'embedded' : 'standalone';
    };
    return {mixer, switcher: place('sound_output_switcher'), priority: place('audio_priority')};
}

/**
 * Changes when rows, pickers (options, checkmarks, labels) or sections change,
 * not when only volumes, mute states or the playing dot move.
 */
export function structureKey(model) {
    if (model.kind !== 'ok')
        return model.kind;
    const option = o => [o.kind ?? 'device', o.id, o.name, o.current, o.checked];
    return JSON.stringify([
        model.output.button, model.output.options.map(option),
        model.input.button, model.input.options.map(option),
        model.outputHasVolume, model.input.volume === null,
        model.apps.map(a => [a.key, a.name, a.icon, a.pinned, a.persistent, a.routeMissing,
            a.output.button, a.output.options.map(option)]),
        model.appList.rows.map(r => [r.key, r.name, r.hidden]),
        model.options.lower_volume_on_headphones_disconnect === true,
    ]);
}
