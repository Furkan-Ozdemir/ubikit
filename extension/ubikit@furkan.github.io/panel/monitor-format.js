// SPDX-License-Identifier: GPL-3.0-or-later
// Number formats of the monitor (spec §4.4). Pure, no imports: the Rust twin
// (ubikit-core monitor::format) reads the same tests/vectors file.
// A locale is {radix, percent, days_hours, hours_minutes, minutes, remaining};
// the patterns hold `{}` placeholders and come from gettext in the view.

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
const COMPACT_UNITS = ['B', 'K', 'M', 'G', 'T', 'P'];
const BIT_UNITS = ['bps', 'Kbps', 'Mbps', 'Gbps', 'Tbps'];
const COMPACT_BIT_UNITS = ['b', 'Kb', 'Mb', 'Gb', 'Tb'];
const CEILING_STEPS = [1, 2, 5, 10, 20, 50, 100, 200, 500];

export function englishLocale(radix) {
    return {radix, percent: '{}%', days_hours: '{}d {}h', hours_minutes: '{}h {}min',
        minutes: '{}min', remaining: '{}h {}m'};
}

/** The region's decimal separator (not the UI language). */
export function regionRadix() {
    try {
        const part = new Intl.NumberFormat().formatToParts(1.5).find(p => p.type === 'decimal');
        return part?.value ?? '.';
    } catch {
        return '.';
    }
}

function fill(pattern, args) {
    let i = 0;
    return pattern.split('{}').reduce((out, part, index) =>
        index === 0 ? part : `${out}${args[i++] ?? '{}'}${part}`, '');
}

function radix(text, loc) {
    return loc.radix === '.' ? text : text.replaceAll('.', () => loc.radix);
}

function finite(v) {
    return Number.isFinite(v) ? Math.max(v, 0) : 0;
}

function round1(v) {
    return Math.round(v * 10) / 10;
}

/** Round half-away-from-zero: ties always round away from zero.
 * For positive: Math.round behavior. For negative: -(round(abs(v))). */
function roundHalfAwayZero(v) {
    return v >= 0 ? Math.floor(v + 0.5) : Math.ceil(v - 0.5);
}

function scale(value, base, units, firstWhole) {
    let v = finite(value);
    let i = 0;
    for (;;) {
        const whole = (i === 0 && firstWhole) || round1(v) >= 10;
        const shown = whole ? Math.round(v) : round1(v);
        if (shown >= base && i + 1 < units.length) {
            v /= base;
            i++;
            continue;
        }
        return [whole ? String(shown) : shown.toFixed(1), units[i]];
    }
}

export function bytes(v, loc) {
    const [n, unit] = scale(v, 1024, BYTE_UNITS, true);
    return radix(`${n} ${unit}`, loc);
}

export function bytesRate(v, loc) {
    return `${bytes(v, loc)}/s`;
}

export function diskSize(v, precise, loc) {
    const [n, unit] = scale(v, 1000, BYTE_UNITS, true);
    if (precise && (unit === 'TB' || unit === 'PB')) {
        const exact = finite(v) / 1000 ** (unit === 'TB' ? 4 : 5);
        // Round to 2 decimals using half-away-from-zero, then format
        const rounded = roundHalfAwayZero(exact * 100) / 100;
        return radix(`${rounded.toFixed(2)} ${unit}`, loc);
    }
    return radix(`${n} ${unit}`, loc);
}

export function compactRate(v, loc) {
    const [n, unit] = scale(v, 1024, COMPACT_UNITS, true);
    return radix(`${n}${unit}`, loc);
}

export function bitsRate(v, loc) {
    const [n, unit] = scale(finite(v) * 8, 1000, BIT_UNITS, true);
    return radix(`${n} ${unit}`, loc);
}

export function compactBits(v, loc) {
    const [n, unit] = scale(finite(v) * 8, 1000, COMPACT_BIT_UNITS, true);
    return radix(`${n}${unit}`, loc);
}

export function speed(v, unit, loc) {
    return unit === 'bits' ? bitsRate(v, loc) : bytesRate(v, loc);
}

export function compactSpeed(v, unit, loc) {
    return unit === 'bits' ? compactBits(v, loc) : compactRate(v, loc);
}

export function percent(f, loc) {
    const c = Number.isFinite(f) ? Math.min(Math.max(f, 0), 1) : 0;
    return fill(loc.percent, [String(Math.round(c * 100))]);
}

export function watts(w, loc) {
    const v = finite(w);
    return radix(round1(v) >= 10 ? `${Math.round(v)} W` : `${round1(v).toFixed(1)} W`, loc);
}

export function compactWatts(w) {
    return `${Math.round(finite(w))}W`;
}

function degrees(c, unit) {
    return unit === 'fahrenheit' ? c * 9 / 5 + 32 : c;
}

export function temperature(c, unit) {
    const deg = degrees(c, unit);
    if (!Number.isFinite(deg)) {
        return `0 ${unit === 'fahrenheit' ? '°F' : '°C'}`;
    }
    const rounded = Math.trunc(roundHalfAwayZero(deg));
    return `${rounded} ${unit === 'fahrenheit' ? '°F' : '°C'}`;
}

export function compactTemperature(c, unit) {
    const deg = degrees(c, unit);
    if (!Number.isFinite(deg)) {
        return '0°';
    }
    const rounded = Math.trunc(roundHalfAwayZero(deg));
    return `${rounded}°`;
}

export function uptime(secs, loc) {
    const s = Math.floor(finite(secs));
    const d = Math.floor(s / 86400);
    const h = Math.floor(s % 86400 / 3600);
    const m = Math.floor(s % 3600 / 60);
    if (d >= 1)
        return fill(loc.days_hours, [String(d), String(h)]);
    if (h >= 1)
        return fill(loc.hours_minutes, [String(h), String(m)]);
    return fill(loc.minutes, [String(m)]);
}

export function remaining(secs, loc) {
    const minutes = Math.max(1, Math.floor(finite(secs) / 60));
    return fill(loc.remaining, [String(Math.floor(minutes / 60)), String(minutes % 60)]);
}

export function mbps(v, loc) {
    const x = finite(v);
    return x < 100 ? radix(round1(x).toFixed(1), loc) : String(Math.round(x));
}

export function graphCeiling(peak, step) {
    const p = finite(peak);
    const s = Math.max(step, 2);  // Guard against infinite loops with step <= 1
    for (let scale = 1; Number.isFinite(scale); scale *= s) {
        for (const m of CEILING_STEPS) {
            if (m * scale >= p)
                return m * scale;
        }
    }
    return p;
}

export function networkCeiling(peakBytes, unit) {
    return unit === 'bits' ? graphCeiling(finite(peakBytes) * 8, 1000) / 8 : graphCeiling(peakBytes, 1024);
}

export function ceilingLabel(kind, ceiling, unit, loc) {
    if (kind === 'percent')
        return percent(1, loc);
    if (kind === 'watts')
        return watts(ceiling, loc);
    return speed(ceiling, unit, loc);
}
