// SPDX-License-Identifier: GPL-3.0-or-later
// Pure model of the Tools tab cards and the top bar copy label
// (spec §16.3–16.6). No GNOME imports.
import {formatAccelerator} from './model.js';

/** Card order is fixed (Vorssaint's tools panel order). */
export const TOOL_CARDS = ['clipboard', 'url', 'shelf'];

const FEATURE_OF = {clipboard: 'clipboard_history', url: 'url_cleaner', shelf: 'shelf'};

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
    if (s?.status !== 'running')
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
