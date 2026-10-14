// SPDX-License-Identifier: GPL-3.0-or-later
// Graph geometry, ceilings and history bookkeeping (spec §4.3, §4.4, §8.5).
// Pure: the cairo drawing in graph.js only follows these numbers.
import * as F from './monitor-format.js';

export const SLOTS = 120;
const PERCENT_SERIES = new Set(['cpu', 'gpu', 'memory', 'memory_app', 'battery']);

/** At least two points are needed to draw (§4.3). */
export function drawable(values) {
    return Array.isArray(values) && values.length >= 2;
}

/** Newest value at the right edge, 120 fixed slots, y clamped into the box. */
export function points(values, width, height, ceiling) {
    const v = values.slice(-SLOTS);
    const step = width / (SLOTS - 1);
    const top = ceiling > 0 ? ceiling : 1;
    return v.map((value, i) => ({
        x: width - (v.length - 1 - i) * step,
        y: Math.min(Math.max(height * (1 - value / top), 0), height),
    }));
}

/** The filled area under a line: the line, then down to the baseline. */
export function fillPolygon(pts, height) {
    if (pts.length === 0)
        return [];
    return [...pts, {x: pts[pts.length - 1].x, y: height}, {x: pts[0].x, y: height}];
}

/** Graph ceiling of one or more series drawn on a common scale. */
export function ceilingFor(series, values, speedUnit) {
    if (PERCENT_SERIES.has(series))
        return 1;
    const peak = values.reduce((m, v) => Math.max(m, v), 0);
    if (series === 'net_down' || series === 'net_up')
        return F.networkCeiling(peak, speedUnit);
    if (series === 'power')
        return F.graphCeiling(peak, 1000);
    return F.graphCeiling(peak, 1024);
}

export function scaleLabel(series, ceiling, speedUnit, loc) {
    if (PERCENT_SERIES.has(series))
        return F.percent(1, loc);
    if (series === 'net_down' || series === 'net_up')
        return F.ceilingLabel('byte_rate', ceiling, speedUnit, loc);
    if (series === 'power')
        return F.watts(ceiling, loc);
    return F.bytesRate(ceiling, loc);
}

/** What to do with a state that carries `seq` (§7): append its point, fetch the whole history, or nothing. */
export function historyAction(localSeq, stateSeq) {
    if (stateSeq === undefined || stateSeq === null)
        return 'none';
    if (localSeq === undefined || localSeq === null)
        return 'fetch';
    if (stateSeq === localSeq)
        return 'none';
    return stateSeq === localSeq + 1 ? 'append' : 'fetch';
}

/** Per-feature copies of the service's history rings. */
export class HistoryStore {
    constructor() {
        this._seq = new Map();
        this._series = new Map();
    }

    seq(feature) {
        return this._seq.get(feature);
    }

    values(series) {
        return this._series.get(series) ?? [];
    }

    /** Applies a state; returns true when the whole history must be fetched. */
    applyState(feature, state) {
        const action = historyAction(this._seq.get(feature), state?.seq);
        if (action === 'append') {
            for (const [name, v] of Object.entries(state.point ?? {})) {
                const list = this._series.get(name) ?? [];
                list.push(v);
                if (list.length > SLOTS)
                    list.splice(0, list.length - SLOTS);
                this._series.set(name, list);
            }
            this._seq.set(feature, state.seq);
        }
        return action === 'fetch';
    }

    /** `history` action result. */
    replace(feature, history) {
        for (const [name, list] of Object.entries(history?.series ?? {}))
            this._series.set(name, list.slice(-SLOTS));
        this._seq.set(feature, history?.seq);
    }

    forget(feature) {
        this._seq.delete(feature);
    }
}

const BAR_WIDTH = 14;
const BAR_GAP = 4;
const GROUP_GAP = 12;
export const ROW_HEIGHT = 60;
const ROW_GAP = 6;
const PER_ROW = 12;

/** Bar positions: at most 12 per row, rows balanced, a wider gap between groups. */
export function coreLayout(groups) {
    const total = groups.reduce((n, g) => n + g.count, 0);
    const rows = Math.max(1, Math.ceil(total / PER_ROW));
    const perRow = Math.ceil(total / rows) || 1;
    const bars = [];
    let x = 0;
    let row = 0;
    let inRow = 0;
    groups.forEach((g, gi) => {
        for (let i = 0; i < g.count; i++) {
            if (inRow === perRow) {
                row++;
                inRow = 0;
                x = 0;
            } else if (inRow > 0) {
                x += i === 0 && gi > 0 ? GROUP_GAP : BAR_GAP;
            }
            bars.push({x, y: row * (ROW_HEIGHT + ROW_GAP), width: BAR_WIDTH * (g.kind === 'performance' ? 1.25 : 1)});
            x += BAR_WIDTH * (g.kind === 'performance' ? 1.25 : 1);
            inRow++;
        }
    });
    const width = Math.max(0, ...bars.map(b => b.x + b.width));
    return {bars, width, height: rows * ROW_HEIGHT + (rows - 1) * ROW_GAP};
}
