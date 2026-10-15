// SPDX-License-Identifier: GPL-3.0-or-later
// Pure model of the clipboard quick window (spec §16.2): keys, selection,
// badges, time labels, sections, size and placement. No GNOME imports.

export const PAGE_SIZE = 50;
export const LOAD_AHEAD = 5;
export const DEFAULT_SIZE = {width: 560, height: 420};
export const MIN_SIZE = {width: 560, height: 300};
export const MAX_SIDE = 4096;
export const PREVIEW_EXTRA = {width: 280, height: 80};
export const TOP_MARGIN = 54;

/**
 * What a key press does in the quick window (spec §16.2 table), or null
 * when the search field should get it.
 * @param {{key: string, ctrl: boolean, alt: boolean, shift: boolean,
 *   navigatedWithArrows: boolean, hasSelection: boolean, searchEmpty: boolean,
 *   preedit: boolean}} e `key` is a keysym name ('Up', 'Return') or the
 *   lowercased character ('p', '1').
 */
export function keyAction(e) {
    if (e.preedit)
        return null;
    const {key, ctrl, alt, shift} = e;
    const onlyCtrl = ctrl && !alt;
    const noCtrlAlt = !ctrl && !alt;
    if ((key === 'Up' && noCtrlAlt) || (onlyCtrl && key === 'p'))
        return {action: 'up'};
    if ((key === 'Down' && noCtrlAlt) || (onlyCtrl && key === 'n'))
        return {action: 'down'};
    if (key === 'Return' || key === 'KP_Enter') {
        if (alt)
            return null;
        if (ctrl)
            return {action: 'toggle-select'};
        return {action: shift ? 'copy' : 'paste'};
    }
    if (onlyCtrl && /^[1-9]$/.test(key))
        return {action: 'paste-nth', index: Number(key) - 1};
    if (onlyCtrl && key === 'c')
        return e.hasSelection ? {action: 'copy-selection'} : null;
    if (onlyCtrl && key === 'a')
        return e.hasSelection || e.searchEmpty ? {action: 'select-all'} : null;
    if (alt && !ctrl && key === 'p')
        return {action: 'pin'};
    if (key === 'BackSpace') {
        if (alt && !ctrl)
            return {action: 'delete'};
        if (onlyCtrl && e.hasSelection)
            return {action: 'delete'};
        return null;
    }
    if (key === 'space' && noCtrlAlt && !shift)
        return e.navigatedWithArrows ? {action: 'toggle-preview'} : null;
    if (key === 'Escape')
        return {action: e.hasSelection ? 'clear-selection' : 'close'};
    if (key === 'Menu' && noCtrlAlt)
        return {action: 'menu'};
    return null;
}

/** Shift+click: every id between the anchor and the target, in display order. */
export function rangeSelect(ids, anchorId, targetId) {
    const to = ids.indexOf(targetId);
    if (to < 0)
        return [];
    const from = ids.indexOf(anchorId);
    if (from < 0)
        return [targetId];
    return ids.slice(Math.min(from, to), Math.max(from, to) + 1);
}

/** 'Ctrl+1' … 'Ctrl+9' for the first nine items. */
export function nthBadges(visibleIds) {
    return new Map(visibleIds.slice(0, 9).map((id, i) => [id, `Ctrl+${i + 1}`]));
}

/** Broken-down local "now" for timeLabel(). */
export function nowParts(date) {
    return {y: date.getFullYear(), m: date.getMonth() + 1, d: date.getDate(), h: date.getHours(),
        min: date.getMinutes(), weekday: date.getDay()};
}

function dayNumber(y, m, d) {
    return Math.round(Date.UTC(y, m - 1, d) / 86400000);
}

/**
 * Today → time, yesterday, within a week → weekday, older → day and month.
 * The shell formats each kind with GLib.DateTime ('%H:%M', '%a', '%-d %b').
 */
export function timeLabel(copiedAt, now) {
    const c = new Date(copiedAt * 1000);
    const diff = dayNumber(now.y, now.m, now.d) - dayNumber(c.getFullYear(), c.getMonth() + 1, c.getDate());
    if (diff <= 0)
        return {kind: 'time', h: c.getHours(), min: c.getMinutes()};
    if (diff === 1)
        return {kind: 'yesterday'};
    if (diff < 7)
        return {kind: 'weekday', weekday: c.getDay()};
    return {kind: 'date', d: c.getDate(), m: c.getMonth() + 1};
}

/** "Pinned" and "Recent" groups; one untitled group (rank order) while searching. */
export function sections(items, searching) {
    if (searching)
        return items.length > 0 ? [{title: null, items}] : [];
    const out = [];
    const pinned = items.filter(i => i.pinned);
    const recent = items.filter(i => !i.pinned);
    if (pinned.length > 0)
        out.push({title: 'pinned', items: pinned});
    if (recent.length > 0)
        out.push({title: 'recent', items: recent});
    return out;
}

function pick(value, fallback, min) {
    return Number.isInteger(value) && value >= min && value <= MAX_SIDE ? value : fallback;
}

/** Logical size from the `window` state field, plus the preview pane. */
export function windowSize(win, preview) {
    const width = pick(win?.width, DEFAULT_SIZE.width, MIN_SIZE.width);
    const height = pick(win?.height, DEFAULT_SIZE.height, MIN_SIZE.height);
    return preview
        ? {width: width + PREVIEW_EXTRA.width, height: height + PREVIEW_EXTRA.height}
        : {width, height};
}

/** The size to store after a resize: without the preview, clamped (spec §15.1 set_window_size). */
export function storedSize(size, preview) {
    const w = size.width - (preview ? PREVIEW_EXTRA.width : 0);
    const h = size.height - (preview ? PREVIEW_EXTRA.height : 0);
    const clamp = (v, min) => Math.min(MAX_SIDE, Math.max(min, Math.round(v)));
    return {width: clamp(w, MIN_SIZE.width), height: clamp(h, MIN_SIZE.height)};
}

/** Centered in the work area, at least 54 px below its top, shrunk to fit. */
export function placeWindow(area, size) {
    const width = Math.min(size.width, area.width);
    const height = Math.min(size.height, area.height - TOP_MARGIN);
    const x = area.x + Math.floor((area.width - width) / 2);
    const y = Math.max(area.y + TOP_MARGIN, area.y + Math.floor((area.height - height) / 2));
    return {x, y, width, height};
}

/** Ask for the next page when the highlight is within five rows of the end. */
export function shouldLoadMore({index, loaded, total}) {
    return loaded < total && index >= loaded - LOAD_AHEAD;
}

export function moveHighlight(ids, currentId, delta) {
    if (ids.length === 0)
        return null;
    const i = ids.indexOf(currentId);
    if (i < 0)
        return ids[0];
    return ids[Math.min(ids.length - 1, Math.max(0, i + delta))];
}

function escapeMarkup(text) {
    return text.replace(/[&<>"']/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'})[c]);
}

/** [{t, m}] → Pango markup; matches bold on an accent background. */
export function segmentsMarkup(segments) {
    return segments.map(({t, m}) => {
        const text = escapeMarkup(t);
        return m ? `<span background="#3584e4" bgalpha="30%"><b>${text}</b></span>` : text;
    }).join('');
}

/**
 * Whether the OSD "Images were skipped in the batch paste" shows: in the F
 * path (single-MIME clipboard) any image is dropped; in S only those that
 * did not fit in the HTML.
 */
export function batchImagesSkipped(payload, multiMime) {
    if (payload?.kind !== 'batch')
        return false;
    if (multiMime)
        return payload.skipped_images > 0;
    return payload.html !== null || payload.skipped_images > 0;
}

/** The F path never writes the batch HTML. */
export function payloadForWrite(payload, multiMime) {
    if (payload?.kind === 'batch' && !multiMime)
        return {...payload, html: null};
    return payload;
}

/**
 * The installed desktop id that a stored `app_id` names, or null. The daemon
 * keeps app ids lowercased while desktop ids are case-sensitive: an exact
 * match wins, then a case-insensitive one.
 */
export function matchDesktopId(appId, desktopIds) {
    if (typeof appId !== 'string' || appId === '')
        return null;
    const want = appId.endsWith('.desktop') ? appId : `${appId}.desktop`;
    if (desktopIds.includes(want))
        return want;
    const key = want.toLowerCase();
    return desktopIds.find(id => id.toLowerCase() === key) ?? null;
}
