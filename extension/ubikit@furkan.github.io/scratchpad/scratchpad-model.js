// SPDX-License-Identifier: GPL-3.0-or-later
// Pure rules of the scratchpad window (spec §10.2, D36): recognising it,
// where it opens and what its Tools card shows.
// No gi:// or resource:/// imports: the gjs tests load this file directly.
import {formatAccelerator} from '../panel/model.js';
import {place, SCRATCHPAD_FROM_BOTTOM} from '../ui/surface-model.js';

export const APP_ID = 'io.github.furkan.Ubikit.Scratchpad';
/** Logical pixels; times the scale on screen. */
export const DEFAULT_SIZE = {width: 380, height: 300};
export const MIN_SIZE = {width: 280, height: 220};
/** The frame is sent this long after the last size or position change. */
export const GEOMETRY_SETTLE_MS = 500;

/** The app id decides when the window has one; otherwise its WM class. */
export function isScratchpadWindow(gtkAppId, wmClass) {
    if (gtkAppId)
        return gtkAppId === APP_ID;
    return wmClass === APP_ID;
}

function overlap(frame, area) {
    const w = Math.min(frame.x + frame.width, area.x + area.width) - Math.max(frame.x, area.x);
    const h = Math.min(frame.y + frame.height, area.y + area.height) - Math.max(frame.y, area.y);
    return w > 0 && h > 0 ? w * h : 0;
}

function isFrame(g) {
    return g !== null && typeof g === 'object' &&
        ['x', 'y', 'width', 'height'].every(k => Number.isFinite(g[k]));
}

/**
 * Where the window goes: the saved frame while it still overlaps a work area
 * (grown to MIN_SIZE), else DEFAULT_SIZE centered on the pointer's monitor,
 * its center 58% of the height above the bottom, ≥ 16 px from every edge.
 *
 * @param {{geometry: object|null, workAreas: Array<{x, y, width, height}>, pointerMonitor: number,
 *     scale: number}} p
 * @returns {{x: number, y: number, width: number, height: number, monitor: number}}
 */
export function windowFrame({geometry, workAreas, pointerMonitor, scale}) {
    if (isFrame(geometry)) {
        let best = -1;
        let bestArea = 0;
        workAreas.forEach((area, i) => {
            const a = overlap(geometry, area);
            if (a > bestArea) {
                best = i;
                bestArea = a;
            }
        });
        if (best >= 0) {
            return {
                x: Math.round(geometry.x),
                y: Math.round(geometry.y),
                width: Math.max(Math.round(geometry.width), Math.round(MIN_SIZE.width * scale)),
                height: Math.max(Math.round(geometry.height), Math.round(MIN_SIZE.height * scale)),
                monitor: best,
            };
        }
    }
    const monitor = workAreas[pointerMonitor] ? pointerMonitor : 0;
    const size = {width: Math.round(DEFAULT_SIZE.width * scale), height: Math.round(DEFAULT_SIZE.height * scale)};
    const {x, y} = place(workAreas[monitor], size, SCRATCHPAD_FROM_BOTTOM, scale);
    return {x, y, width: size.width, height: size.height, monitor};
}

/** What the Tools card shows (spec §14.3). */
export function scratchpadCardModel(state) {
    const running = state?.status === 'running';
    const accel = Array.isArray(state?.shortcut) ? state.shortcut[0] : state?.shortcut;
    return {
        running,
        padCount: Number.isInteger(state?.pad_count) ? state.pad_count : 0,
        shortcut: running && state.shortcut_enabled === true ? formatAccelerator(accel) : null,
    };
}
