// SPDX-License-Identifier: GPL-3.0-or-later
// Quick toggles rows and their feedback (spec §8.3, §8.4). Pure: no GNOME
// imports, so gjs can test it. Per action: idle → running → (idle | failed);
// a failure shows for FAIL_SHOW_MS from the moment the view first sees it,
// less the time it is already old by the wall clock, so a new view (another
// tab visit, the quick panel) never shows it again.

export const FAIL_SHOW_MS = 2400;
export const ROW_IDS = ['trash', 'eject', 'hidden'];

const SHOW_KEY = {trash: 'show_empty_trash', eject: 'show_eject_disks', hidden: 'show_hidden_files'};

/**
 * `confirm`: the row asking for confirmation (only 'trash'); `pending`: rows
 * whose call has not replied yet; `seen[id]`: {at, ms, local, detail} of the
 * failure on show (`at` = the state's `last.at` already noted, `ms` = when it
 * started showing, `local` = a refused call with the service's `detail`).
 */
export function initialUi() {
    return {confirm: null, pending: {}, seen: {}};
}

function running(state) {
    return state?.status === 'running';
}

function failure(id, state, ui, nowMs) {
    const seen = ui.seen[id];
    if (!seen || nowMs - seen.ms >= FAIL_SHOW_MS)
        return null;
    if (seen.local)
        return {kind: 'failed', detail: seen.detail ?? null};
    const last = state?.[id]?.last;
    if (last?.outcome !== 'failed' || last.at !== seen.at)
        return null;
    return {kind: 'failed', detail: last.message ?? null};
}

function trashRow(state, ui, nowMs) {
    const trash = state?.trash ?? {};
    const busy = trash.busy === true || ui.pending.trash === true;
    const count = typeof trash.count === 'number' ? trash.count : null;
    const sensitive = running(state) && trash.available !== false && count !== null && count > 0 && !busy;
    let subtitle;
    if (busy)
        subtitle = {kind: 'working'};
    else
        subtitle = failure('trash', state, ui, nowMs);
    if (!subtitle) {
        if (trash.available === false)
            subtitle = {kind: 'trash-unavailable'};
        else if (count === null)
            subtitle = {kind: 'none'};
        else
            subtitle = count > 0 ? {kind: 'items', count} : {kind: 'trash-empty'};
    }
    return {id: 'trash', icon: 'user-trash-symbolic', title: 'empty-trash', subtitle, sensitive,
        confirming: sensitive && ui.confirm === 'trash'};
}

function ejectRow(state, ui, nowMs) {
    const eject = state?.eject ?? {};
    const busy = eject.busy === true || ui.pending.eject === true;
    const count = typeof eject.candidates === 'number' ? eject.candidates : null;
    const sensitive = running(state) && count !== null && count > 0 && !busy;
    let subtitle;
    if (busy)
        subtitle = {kind: 'working'};
    else
        subtitle = failure('eject', state, ui, nowMs);
    if (!subtitle) {
        if (count === null)
            subtitle = {kind: 'none'};
        else
            subtitle = count > 0 ? {kind: 'disks', count} : {kind: 'no-disks'};
    }
    return {id: 'eject', icon: 'media-eject-symbolic', title: 'eject-all', subtitle, sensitive, confirming: false};
}

function hiddenRow(state, ui, nowMs) {
    const shown = state?.hidden_files === true;
    return {
        id: 'hidden',
        icon: shown ? 'view-conceal-symbolic' : 'view-reveal-symbolic',
        title: shown ? 'hide-hidden' : 'show-hidden',
        subtitle: failure('hidden', state, ui, nowMs) ?? {kind: 'none'},
        sensitive: running(state) && ui.pending.hidden !== true,
        confirming: false,
    };
}

const ROWS = {trash: trashRow, eject: ejectRow, hidden: hiddenRow};

function visible(state, id) {
    return state?.[SHOW_KEY[id]] !== false;
}

/** The visible rows, in ROW_IDS order. */
export function rowModels(state, ui, nowMs) {
    return ROW_IDS.filter(id => visible(state, id)).map(id => ROWS[id](state, ui, nowMs));
}

/** All three show_* are false. */
export function allHidden(state) {
    return ROW_IDS.every(id => !visible(state, id));
}

function withPending(ui, id, on) {
    const pending = {...ui.pending};
    if (on)
        pending[id] = true;
    else
        delete pending[id];
    return {...ui, pending};
}

/** A row was clicked: the Trash asks first, the others call at once; insensitive rows do nothing. */
export function onClick(ui, id, state) {
    const row = ROWS[id]?.(state, ui, 0);
    if (!row?.sensitive)
        return {ui, call: null};
    if (id === 'trash')
        return {ui: {...ui, confirm: 'trash'}, call: null};
    if (id === 'eject')
        return {ui: withPending(ui, 'eject', true), call: {action: 'eject_all', args: {}}};
    return {ui: withPending(ui, 'hidden', true),
        call: {action: 'set_hidden_files', args: {value: state?.hidden_files !== true}}};
}

/** The user confirmed emptying the Trash. */
export function onConfirm(ui) {
    return {ui: withPending({...ui, confirm: null}, 'trash', true),
        call: {action: 'empty_trash', args: {confirmed: true}}};
}

export function onCancel(ui) {
    return {...ui, confirm: null};
}

/**
 * The call of row `id` replied: `ok` false (the service refused it) shows a
 * failure for FAIL_SHOW_MS, with the service's error text as `detail` if any.
 */
export function onReply(ui, id, ok, nowMs, detail = null) {
    const next = withPending(ui, id, false);
    if (ok)
        return next;
    const at = ui.seen[id]?.at ?? null;
    return {...next, seen: {...next.seen, [id]: {at, ms: nowMs, local: true, detail}}};
}

// How long ago (ms, 0..FAIL_SHOW_MS) the service recorded a result at `at`
// (UNIX seconds), by the wall clock `wallSec`; 0 when either is unknown.
function ageMs(at, wallSec) {
    if (typeof at !== 'number' || typeof wallSec !== 'number')
        return 0;
    return Math.min(FAIL_SHOW_MS, Math.max(0, Math.round((wallSec - at) * 1000)));
}

/**
 * Notes the moment a `trash.last`/`eject.last` failure (by its `at`) is first
 * seen. With the wall clock `wallSec` (UNIX seconds), a failure already old
 * shows only for what is left of FAIL_SHOW_MS.
 */
export function noteResults(ui, state, nowMs, wallSec = null) {
    let seen = ui.seen;
    for (const id of ['trash', 'eject']) {
        const last = state?.[id]?.last;
        if (last?.outcome !== 'failed' || seen[id]?.at === last.at)
            continue;
        seen = {...seen, [id]: {at: last.at, ms: nowMs - ageMs(last.at, wallSec), local: false}};
    }
    return seen === ui.seen ? ui : {...ui, seen};
}
