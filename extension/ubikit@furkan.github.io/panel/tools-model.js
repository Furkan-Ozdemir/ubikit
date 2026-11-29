// SPDX-License-Identifier: GPL-3.0-or-later
// Pure model of the Tools tab cards and the top bar copy label
// (spec §16.3–16.6). No GNOME imports.
import {formatAccelerator} from './model.js';

/** Card order is fixed: the Phase 5 cards, then the Phase 6 ones (D26), then the Phase 8 ones (D43). */
export const TOOL_CARDS = ['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher', 'updates', 'ports'];

const FEATURE_OF = {
    clipboard: 'clipboard_history',
    url: 'url_cleaner',
    shelf: 'shelf',
    scratchpad: 'scratchpad',
    cleaning: 'cleaning_mode',
    launcher: 'quick_launcher',
    updates: 'app_updates',
    ports: 'port_manager',
};

/** @param {Map<string, object>} states @param {Set<string>} installed */
export function visibleToolCards(states, installed) {
    return TOOL_CARDS.filter(card => {
        const id = FEATURE_OF[card];
        if (!installed.has(id))
            return false;
        return card === 'shelf' || states.get(id)?.show_in_panel === true;
    });
}

/** What the URL card shows for a `clean {text}` result (spec §9.4). */
export function urlStatus(result) {
    if (!result)
        return {kind: 'none', text: null, removed: []};
    if (result.outcome === 'not_a_url')
        return {kind: 'invalid', text: null, removed: []};
    if (!result.changed)
        return {kind: 'unchanged', text: null, removed: []};
    return {kind: 'cleaned', text: result.text ?? null, removed: result.removed ?? []};
}

/** Label of the latest copy in the top bar, or null (spec §16.6). */
export function latestLabel(states) {
    const s = states.get('clipboard_history');
    // The daemon sends `latest` only with the preview on; checked here too.
    if (s?.status !== 'running' || s.topbar_preview === false)
        return null;
    return s.latest?.label ?? null;
}

export function clipboardCardModel(state) {
    const running = state?.status === 'running';
    const accel = Array.isArray(state?.shortcut) ? state.shortcut[0] : state?.shortcut;
    return {
        running,
        recording: running && state.recording === true,
        shortcut: running && state.shortcut_enabled === true ? formatAccelerator(accel) : null,
        pinned: state?.counts?.pinned ?? 0,
        recent: state?.counts?.recent ?? 0,
        rev: state?.rev ?? null,
    };
}

/** Rows per page of the clipboard card. */
export const CARD_PAGE = 30;
/** Rows the card holds at most: the daemon's LIST_MAX, so one `list` reloads them all. */
export const CARD_MAX_ROWS = 200;

/**
 * The next `list` window: a reset reloads every loaded row (at least a page),
 * a page appends up to CARD_PAGE more; null when nothing is left to load.
 */
export function cardFetchRange(reset, loaded, total) {
    if (reset)
        return {offset: 0, limit: Math.min(CARD_MAX_ROWS, Math.max(CARD_PAGE, loaded))};
    const limit = Math.min(CARD_PAGE, CARD_MAX_ROWS - loaded, total - loaded);
    return limit > 0 ? {offset: loaded, limit} : null;
}

/** Everything a card row shows; equal signatures render the same row. */
export function rowSignature(item, copied) {
    return JSON.stringify([item.kind, item.pinned === true, item.copied_at, item.preview ?? null,
        item.image ? [item.image.width, item.image.height] : null,
        item.files ? [item.files.count, item.files.names] : null, copied === true]);
}

/**
 * From the rows on screen to `next` (both [{id, sig}], in order): `drop`
 * lists the rows to destroy (gone or changed), `rows` the new order, where
 * `reuse` keeps the existing row; `same` means nothing to do at all.
 */
export function planRows(current, next) {
    const sigs = new Map(current.map(r => [r.id, r.sig]));
    const wanted = new Map(next.map(r => [r.id, r.sig]));
    const drop = current.filter(r => wanted.get(r.id) !== r.sig).map(r => r.id);
    const rows = next.map(r => ({id: r.id, reuse: sigs.get(r.id) === r.sig}));
    const same = drop.length === 0 && current.length === next.length &&
        next.every((r, i) => r.id === current[i].id);
    return {same, drop, rows};
}
