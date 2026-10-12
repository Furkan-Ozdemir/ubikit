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
