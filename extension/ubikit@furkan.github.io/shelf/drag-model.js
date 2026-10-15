// SPDX-License-Identifier: GPL-3.0-or-later
// Pure drag helpers for the shelf (spec §10.5). No GNOME imports, so gjs can test it.
import {appKey} from '../clipboard/paste-model.js';
import {formatAccelerator} from '../panel/model.js';

const CONTENT_MIMES = new Set([
    'text/uri-list',
    'x-special/gnome-copied-files',
    'text/x-moz-url',
    'text/plain',
    'text/plain;charset=utf-8',
    'UTF8_STRING',
    'STRING',
    'TEXT',
]);

/** A drag of files, text, links or images (not a tab, not a window). */
export function isContentDrag(mimes) {
    if (!Array.isArray(mimes))
        return false;
    return mimes.some(m => CONTENT_MIMES.has(m) || m.startsWith('image/'));
}

/**
 * 'content', 'other', or 'unknown': XWayland drags (Chrome, X11 apps) report
 * no types at drag-begin (G2 measurement), so their types are read again
 * while the drag goes on; only content opens anything.
 */
export function dragKind(mimes) {
    if (isContentDrag(mimes))
        return 'content';
    return Array.isArray(mimes) && mimes.length === 0 ? 'unknown' : 'other';
}

const NO_PLAN = Object.freeze({zone: false, shake: false, poll: false});

/**
 * What a drag-begin does (spec §10.5): open the drop zone and/or watch for a
 * shake, only for a content drag from a non-excluded app while no shelf is
 * open. An open shelf (opened by the shortcut or panel, or the source of a
 * drag out of it) is left alone. Unknown types only start polling them.
 * @param {{state: object|null, kind: string, app: string|null, shelfOpen: boolean}} p
 */
export function dragPlan({state, kind, app, shelfOpen}) {
    if (state?.status !== 'running' || state.dnd !== 'supported' || shelfOpen)
        return NO_PLAN;
    const zone = state.drop_zone === true;
    const shake = state.shake_to_open === true;
    if (!(zone || shake) || kind === 'other')
        return NO_PLAN;
    if (app && (state.excluded_apps ?? []).includes(appKey(app)))
        return NO_PLAN;
    if (kind === 'unknown')
        return {zone: false, shake: false, poll: true};
    return {zone, shake, poll: false};
}

/** Moves `rect` ({x, y, width, height}) inside `area`; oversized windows stick to the top left. */
export function clampToWorkArea(rect, area) {
    const maxX = area.x + area.width - rect.width;
    const maxY = area.y + area.height - rect.height;
    return {
        x: Math.max(area.x, Math.min(rect.x, maxX)),
        y: Math.max(area.y, Math.min(rect.y, maxY)),
    };
}

/** Where a shelf opened by shaking goes: under the pointer, centered on the card (340 px). */
export function shakeAnchor(x, y) {
    return {x: x - 170, y: y + 16};
}

/**
 * Vorssaint's shake rule (R§6.1): within the last `windowMs`, at least
 * `minSamples` samples, `minReversals` horizontal direction changes made of
 * steps of at least `minStep` px, a horizontal path over `minPath` px, and
 * `cooldownMs` since the last shake. Pixel thresholds scale with the monitor.
 */
export class ShakeDetector {
    constructor({windowMs = 500, minSamples = 5, minStep = 6, minReversals = 3, minPath = 220,
        cooldownMs = 1000, scale = 1} = {}) {
        this.windowMs = windowMs;
        this.minSamples = minSamples;
        this.minStep = minStep * scale;
        this.minReversals = minReversals;
        this.minPath = minPath * scale;
        this.cooldownMs = cooldownMs;
        this._samples = [];
        this._last = null;
    }

    /** Adds a pointer sample; true when it completes a shake. */
    push(x, y, tMs) {
        this._samples.push({x, t: tMs});
        while (this._samples.length > 0 && tMs - this._samples[0].t > this.windowMs)
            this._samples.shift();
        if (this._samples.length < this.minSamples)
            return false;
        if (this._last !== null && tMs - this._last < this.cooldownMs)
            return false;
        let path = 0;
        let reversals = 0;
        let direction = 0;
        for (let i = 1; i < this._samples.length; i++) {
            const dx = this._samples[i].x - this._samples[i - 1].x;
            path += Math.abs(dx);
            if (Math.abs(dx) < this.minStep)
                continue;
            const d = Math.sign(dx);
            if (direction !== 0 && d !== direction)
                reversals++;
            direction = d;
        }
        if (reversals < this.minReversals || path <= this.minPath)
            return false;
        this._last = tMs;
        this._samples = [];
        return true;
    }

    reset() {
        this._samples = [];
    }
}

/** The Tools tab Shelf card (§16.5): item count, and whether "Clear all" has anything to clear. */
export function shelfCardModel(state) {
    const count = state?.count ?? 0;
    const pinned = state?.pinned_count ?? 0;
    return {
        running: state?.status === 'running',
        count,
        clearable: count - pinned > 0,
        shortcut: state?.shortcut_enabled ? formatAccelerator(state.shortcut) : null,
    };
}
