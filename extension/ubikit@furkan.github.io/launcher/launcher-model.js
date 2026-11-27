// SPDX-License-Identifier: GPL-3.0-or-later
// Pure rules of the quick panel (spec §7.2–7.7): which tiles show, grid
// moves, the key table, the Esc chain and layout edits. No gi:// or
// resource:/// imports: the gjs tests load this file directly.
import {visibleFeatures} from '../panel/model.js';

/** Grid columns. */
export const COLUMNS = 3;

/**
 * What a tile does (spec §7.2). Later phases join by adding a row; the order
 * of the items is the daemon's `order`.
 */
export const RUN = {
    keep_awake: {kind: 'toggle', action: 'toggle'}, mic_mute: {kind: 'toggle', action: 'toggle'},
    quick_toggles: {kind: 'hosted', card: 'toggles'}, url_cleaner: {kind: 'hosted', card: 'url'},
    clipboard_history: {kind: 'launch', delay: 120}, cleaning_mode: {kind: 'launch', delay: 150},
    scratchpad: {kind: 'launch', delay: 100}, shelf: {kind: 'launch', delay: 100},
};

/** Items with inline options in edit mode (spec §7.5, D29). */
const OPTIONS = new Set(['keep_awake', 'clipboard_history']);

/** Badges go on the first nine visible tiles. */
const MAX_BADGE = 9;

function stateOf(id, feature, states) {
    return states?.get?.(id) ?? feature?.state;
}

function featureOf(id, features) {
    return visibleFeatures({features: features ?? []}).find(f => f.id === id) ?? null;
}

function layoutParts(layout) {
    return {
        order: Array.isArray(layout?.order) ? layout.order : [],
        hidden: Array.isArray(layout?.hidden) ? layout.hidden : [],
    };
}

/**
 * Whether item `id` may show at all: it has a RUN entry and its feature is in
 * the visible catalog, implemented, installed, and running or failed.
 *
 * @param {string} id
 * @param {object[]} features catalog entries
 * @param {Map<string, object>} states live feature states
 */
export function available(id, features, states) {
    if (!Object.hasOwn(RUN, id))
        return false;
    const feature = featureOf(id, features);
    if (!feature || feature.implemented !== true || feature.installed !== true)
        return false;
    const status = stateOf(id, feature, states)?.status;
    return status === 'running' || status === 'error';
}

/**
 * Visible tiles in layout order: hidden and unavailable items are left out.
 *
 * @returns {{id: string, name: string, badge: number|null, dot: boolean, error: boolean}[]}
 */
export function tiles(layout, features, states) {
    const {order, hidden} = layoutParts(layout);
    const result = [];
    for (const id of order) {
        if (hidden.includes(id) || !available(id, features, states))
            continue;
        const feature = featureOf(id, features);
        const state = stateOf(id, feature, states);
        result.push({
            id,
            name: feature.name ?? id,
            badge: result.length < MAX_BADGE ? result.length + 1 : null,
            dot: dotOn(id, state),
            error: state?.status === 'error',
        });
    }
    return result;
}

/** Hidden items that are available, in layout order (the "Add back" chips). */
export function hiddenChips(layout, features, states) {
    const {order, hidden} = layoutParts(layout);
    return order
        .filter(id => hidden.includes(id) && available(id, features, states))
        .map(id => ({id, name: featureOf(id, features).name ?? id}));
}

/**
 * Why the grid is empty (spec §7.3): null when it has tiles; 'none-installed'
 * when no RUN item has a visible, implemented and installed catalog entry
 * (the Features hub button); 'all-hidden' otherwise, stopped tools included.
 *
 * @returns {null|'all-hidden'|'none-installed'}
 */
export function emptyState(layout, features, states) {
    if (tiles(layout, features, states).length > 0)
        return null;
    const installed = Object.keys(RUN).some(id => {
        const feature = featureOf(id, features);
        return feature?.implemented === true && feature.installed === true;
    });
    return installed ? 'all-hidden' : 'none-installed';
}

/** Vorssaint QuickToolsSupport.gridIndex: no wrapping; a short last row takes Down from the row above. */
export function gridIndex(index, key, count, columns = COLUMNS) {
    if (count <= 0)
        return -1;
    if (index < 0 || index >= count)
        return 0;
    const col = index % columns;
    switch (key) {
    case 'Left': return col === 0 ? index : index - 1;
    case 'Right': return col === columns - 1 || index === count - 1 ? index : index + 1;
    case 'Up': return index >= columns ? index - columns : index;
    case 'Down':
        if (index + columns < count)
            return index + columns;
        return Math.floor(index / columns) < Math.floor((count - 1) / columns) ? count - 1 : index;
    default: return index;
    }
}

const ARROWS = new Set(['Left', 'Right', 'Up', 'Down']);

function digitOf(key) {
    const m = /^(?:KP_)?([1-9])$/.exec(key ?? '');
    return m ? Number(m[1]) : null;
}

/**
 * The §7.4 key table.
 *
 * @param {{key: string, ctrl?: boolean, alt?: boolean, super?: boolean, preedit?: boolean,
 *     editing?: boolean, isShortcut?: boolean}} e
 * @returns {null|{type: string, key?: string, n?: number, delta?: number}}
 */
export function keyAction(e) {
    if (e.preedit)
        return null;
    if (e.isShortcut)
        return {type: 'close'};
    const key = e.key;
    if (key === 'Escape')
        return {type: 'escape'};
    const editing = e.editing === true;
    if (e.ctrl || e.super)
        return null;
    if (e.alt) {
        if (editing && (key === 'Left' || key === 'Right'))
            return {type: 'move-tile', delta: key === 'Left' ? -1 : 1};
        return null;
    }
    if (ARROWS.has(key))
        return {type: 'move', key};
    if (key === 'Return' || key === 'KP_Enter')
        return editing ? null : {type: 'run-selected'};
    const n = digitOf(key);
    if (n !== null)
        return editing ? null : {type: 'run-nth', n};
    if (editing && (key === 'Delete' || key === 'BackSpace'))
        return {type: 'hide-selected'};
    return null;
}

/** One Esc step back (spec §7.4). */
export function escapeStep({hosted, options, editing}) {
    if (hosted)
        return 'close-hosted';
    if (options)
        return 'close-options';
    if (editing)
        return 'leave-edit';
    return 'hide';
}

/** @returns {{order: string[], hidden: string[]}} a new layout with `id` hidden */
export function hideItem(layout, id) {
    const {order, hidden} = layoutParts(layout);
    return {order: [...order], hidden: hidden.includes(id) ? [...hidden] : [...hidden, id]};
}

/** @returns {{order: string[], hidden: string[]}} a new layout with `id` back in its saved place */
export function restoreItem(layout, id) {
    const {order, hidden} = layoutParts(layout);
    return {order: [...order], hidden: hidden.filter(h => h !== id)};
}

/** Puts `visible` (a reordering of visibleIds) into the slots the visible ids hold in `order`. */
function refill(order, visibleIds, visible) {
    const result = [...order];
    let next = 0;
    for (let i = 0; i < result.length; i++) {
        if (visibleIds.includes(result[i]))
            result[i] = visible[next++];
    }
    return result;
}

/**
 * Swaps `id` with its visible neighbour `delta` places away; hidden and
 * unavailable items keep their places. Unchanged at the ends.
 */
export function moveItem(layout, id, delta, visibleIds) {
    const {order, hidden} = layoutParts(layout);
    const from = visibleIds.indexOf(id);
    const to = from + delta;
    if (from < 0 || to < 0 || to >= visibleIds.length)
        return {order: [...order], hidden: [...hidden]};
    const visible = [...visibleIds];
    [visible[from], visible[to]] = [visible[to], visible[from]];
    return {order: refill(order, visibleIds, visible), hidden: [...hidden]};
}

/** Moves `id` to `visibleIndex` among the visible tiles (a drop); the others keep their places. */
export function moveTo(layout, id, visibleIndex, visibleIds) {
    const {order, hidden} = layoutParts(layout);
    if (!visibleIds.includes(id))
        return {order: [...order], hidden: [...hidden]};
    const visible = visibleIds.filter(v => v !== id);
    const at = Math.max(0, Math.min(Math.trunc(visibleIndex) || 0, visible.length));
    visible.splice(at, 0, id);
    return {order: refill(order, visibleIds, visible), hidden: [...hidden]};
}

/** The green dot (spec §7.2). */
export function dotOn(id, state) {
    if (id === 'keep_awake')
        return state?.active === true;
    if (id === 'mic_mute')
        return state?.muted === true;
    return false;
}

/** Milliseconds between the panel closing and a launch tile's tool opening, or null. */
export function launchDelay(id) {
    return (Object.hasOwn(RUN, id) ? RUN[id].delay : undefined) ?? null;
}

/** An outside click closes the panel unless a hosted tool is open or edit mode is on (spec §7.6). */
export function dismissesOnOutside({hosted, editing}) {
    return !hosted && !editing;
}

/** Whether edit mode opens an inline options card for `id` (spec §7.5). */
export function hasOptions(id) {
    return OPTIONS.has(id);
}
