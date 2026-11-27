// SPDX-License-Identifier: GPL-3.0-or-later
// Pure rules of the Shell modal surfaces (spec §6, §13.5): placement on a
// work area, hit testing and following a daemon sequence number.
// No gi:// or resource:/// imports: the gjs tests load this file directly.

/** Logical pixels kept free on every edge of the work area (times the scale). */
export const EDGE_MARGIN = 16;
/** Where the quick panel's center sits, as a fraction of the height from the bottom. */
export const LAUNCHER_FROM_BOTTOM = 0.62;
/** Where the scratchpad window's center sits, as a fraction of the height from the bottom. */
export const SCRATCHPAD_FROM_BOTTOM = 0.58;

function clamp(v, lo, hi) {
    // When the area is too small, lo wins: the left/top margin is kept.
    return Math.max(lo, Math.min(Math.round(v), hi));
}

/**
 * Top-left corner of a `size` box on the `work` area: centered horizontally,
 * its center `work.height × fromBottom` above the bottom edge, at least
 * EDGE_MARGIN × scale from every edge.
 *
 * @param {{x: number, y: number, width: number, height: number}} work
 * @param {{width: number, height: number}} size
 * @param {number} fromBottom
 * @param {number} scale
 * @returns {{x: number, y: number}}
 */
export function place(work, size, fromBottom, scale) {
    const margin = EDGE_MARGIN * scale;
    const x = work.x + (work.width - size.width) / 2;
    const y = work.y + work.height * (1 - fromBottom) - size.height / 2;
    return {
        x: clamp(x, work.x + margin, work.x + work.width - size.width - margin),
        y: clamp(y, work.y + margin, work.y + work.height - size.height - margin),
    };
}

/** Whether (x, y) is inside `box` = {x1, y1, x2, y2}, edges included. */
export function insideBox(box, x, y) {
    return x >= box.x1 && x <= box.x2 && y >= box.y1 && y <= box.y2;
}

/**
 * Follows the integer `state[field]` of a feature (D32, D41): fires when it
 * grew past `lastSeq`. A feature that is not running forgets the base; the
 * first value seen is only recorded; a smaller value (a restarted daemon) is
 * the new base.
 *
 * @param {number|null} lastSeq
 * @param {object|undefined|null} state
 * @param {string} field
 * @returns {{seq: number|null, fire: boolean}}
 */
export function followSeq(lastSeq, state, field) {
    if (state?.status !== 'running' || !Number.isInteger(state[field]))
        return {seq: null, fire: false};
    const seq = state[field];
    if (lastSeq === null || lastSeq === undefined)
        return {seq, fire: false};
    return {seq, fire: seq > lastSeq};
}
