// SPDX-License-Identifier: GPL-3.0-or-later
// Pure view model for the top bar menu. No GNOME imports, so gjs can test it.

export const TABS = ['mixer', 'system', 'controls', 'tools'];
export const DEFAULT_TAB = 'controls';

/**
 * @param {object|null} catalog parsed GetCatalog() result
 * @param {Map<string, object>} states live feature states from signals
 * @param {string} activeTab the tab the user picked
 * @param {{loading: boolean, serviceDown: boolean, versionMismatch: boolean}} health
 */
export function buildPanelModel(catalog, states, activeTab, health) {
    if (health.versionMismatch)
        return {kind: 'version-mismatch'};
    if (health.loading)
        return {kind: 'loading'};
    if (health.serviceDown || !catalog)
        return {kind: 'service-down'};

    const tab = TABS.includes(activeTab) ? activeTab : DEFAULT_TAB;
    const shown = catalog.features.filter(f => f.installed && f.implemented && TABS.includes(f.panel_tab));
    const tabs = TABS.map(id => ({
        id,
        count: shown.filter(f => f.panel_tab === id).length,
        active: id === tab,
    }));
    const rows = shown
        .filter(f => f.panel_tab === tab)
        .map(f => ({id: f.id, name: f.name, state: states.get(f.id) ?? f.state}));
    return {kind: 'ok', tab, tabs, rows, empty: rows.length === 0};
}

/** Local wall-clock time for a unix timestamp, or null. */
export function formatUntil(until) {
    if (until === null || until === undefined)
        return null;
    const date = new Date(until * 1000);
    const pad = n => String(n).padStart(2, '0');
    return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export const KEYBINDINGS = [
    {feature: 'mic_mute', key: 'ubikit-mic-mute-shortcut', schema: 'io.github.furkan.Ubikit.mic-mute'},
    {feature: 'sound_output_switcher', key: 'ubikit-output-switcher-shortcut',
        schema: 'io.github.furkan.Ubikit.sound-output-switcher'},
];

/** Keybindings to register: running features with their shortcut switched on. */
export function wantedKeybindings(states) {
    return KEYBINDINGS.filter(k => {
        const s = states.get(k.feature);
        return s?.status === 'running' && s.shortcut_enabled === true;
    });
}

const MODIFIER_NAMES = {Control: 'Ctrl', Primary: 'Ctrl', Ctrl: 'Ctrl', Alt: 'Alt', Super: 'Super', Shift: 'Shift',
    Meta: 'Meta', Hyper: 'Hyper'};

/** '<Control><Alt><Super>m' → 'Ctrl+Alt+Super+M'. */
export function formatAccelerator(accel) {
    if (!accel)
        return null;
    const parts = [];
    let rest = accel;
    for (let m = rest.match(/^<([^>]+)>/); m; m = rest.match(/^<([^>]+)>/)) {
        parts.push(MODIFIER_NAMES[m[1]] ?? m[1]);
        rest = rest.slice(m[0].length);
    }
    if (!rest)
        return null;
    parts.push(rest.length === 1 ? rest.toUpperCase() : rest[0].toUpperCase() + rest.slice(1));
    return parts.join('+');
}

/** The Controls tab row of Mute Microphone. */
export function micRowModel(state) {
    if (state?.status === 'error')
        return {kind: 'error', message: state.message ?? ''};
    const running = state?.status === 'running' && state.server !== 'reconnecting';
    return {
        kind: 'ok',
        muted: running && state.muted === true,
        sensitive: running,
        shortcut: running && state.shortcut_enabled === true ? formatAccelerator(state.shortcut?.[0]) : null,
        indicator: state?.show_indicator !== false,
    };
}

/** Error notifications: the same text at most once per 5 s. */
export function shouldReport(last, text, now) {
    return !last || last.text !== text || now - last.time >= 5000;
}

/**
 * Shows an OSD on every monitor through whichever API the running Shell has:
 * GNOME 46 `show(monitor, icon, label)` (-1 = all), newer Shells `showAll(icon, label)`.
 */
export function showOnAllMonitors(manager, icon, label) {
    if (typeof manager.showAll === 'function')
        manager.showAll(icon, label);
    else
        manager.show(-1, icon, label);
}

// Features whose state the Mixer tab shows, whatever their own `panel_tab` says.
const MIXER_TAB_FEATURES = ['mixer', 'sound_output_switcher', 'audio_priority'];

/**
 * Does a state signal of feature `id` change what the open menu shows? Only
 * the rows of the active tab (and, on the Mixer tab, its embedded sections)
 * come from live states; tab counts follow the catalog, not the state.
 */
export function stateChangeNeedsRender(catalog, activeTab, id) {
    if (!catalog)
        return true;
    const feature = catalog.features.find(f => f.id === id);
    if (!feature)
        return true;
    if (feature.panel_tab === activeTab)
        return true;
    return activeTab === 'mixer' && MIXER_TAB_FEATURES.includes(id);
}
