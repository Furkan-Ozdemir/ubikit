// SPDX-License-Identifier: GPL-3.0-or-later
// Pure model of the app management cards (spec §5.5, §16.1–16.2): card
// texts, sizes as GLib writes them, the inline confirmation, a debounce and
// the Port Manager and App Updates cards' decisions. No GNOME imports, so gjs can test it.
import {_, ngettext, pgettext} from '../i18n/gettext.js';

const FEATURE_PORTS = 'port_manager';
const FEATURE_UPDATES = 'app_updates';

function fill(template, value) {
    return template.replace('%d', () => String(value));
}

// GLib's decimal units (g_format_size, default flags).
const UNITS = [
    [1e18, () => _('%s EB')],
    [1e15, () => _('%s PB')],
    [1e12, () => _('%s TB')],
    [1e9, () => _('%s GB')],
    [1e6, () => _('%s MB')],
    [1e3, () => _('%s kB')],
];

// printf("%.1f"): the nearest tenth of the double's exact value, an exact
// half to even. toFixed takes the larger one on a half, which only
// differs for x.25 (x.75 goes up either way).
function oneDecimal(value) {
    const quarters = value * 4;
    if (Number.isInteger(quarters) && quarters % 2 === 1) {
        const lower = Math.floor(value * 10);
        const tenths = lower % 2 === 0 ? lower : lower + 1;
        return `${Math.floor(tenths / 10)}.${tenths % 10}`;
    }
    return value.toFixed(1);
}

/**
 * `bytes` as GLib.format_size writes it ("1.5 MB" with a no-break space,
 * "999 bytes"); `sep` is the decimal separator. Shared with the Rust side
 * through tests/vectors/format-size.json (spec §21.6).
 */
export function formatSize(bytes, sep = '.') {
    const n = Math.max(0, Math.floor(Number(bytes) || 0));
    const unit = UNITS.find(([factor]) => n >= factor);
    if (!unit)
        return fill(ngettext('%d byte', '%d bytes', n), n);
    const number = oneDecimal(n / unit[0]).replace('.', () => sep);
    return unit[1]().replace('%s', () => number);
}

/** How long a refused inline confirmation shows its failure (spec §16.2). */
export const CONFIRM_FAIL_MS = 2400;

/**
 * The inline confirmation: idle → confirming → running → (idle | failed
 * for CONFIRM_FAIL_MS) → idle; Esc (`cancel`) leaves a question, never a
 * call already sent. `key` names what is being confirmed.
 */
export class InlineConfirm {
    constructor({now = () => 0} = {}) {
        this._now = now;
        this._phase = 'idle';
        this._key = null;
        this._failedAt = 0;
    }

    get phase() {
        return this._phase;
    }

    get key() {
        return this._key;
    }

    /** Asks about `key`; ignored (false) while a call runs. */
    ask(key) {
        if (this._phase === 'running')
            return false;
        this._phase = 'confirming';
        this._key = key;
        return true;
    }

    cancel() {
        if (this._phase === 'confirming' || this._phase === 'failed')
            this._reset();
    }

    /** The user confirmed: the key to act on, once; null otherwise. */
    run() {
        if (this._phase !== 'confirming')
            return null;
        this._phase = 'running';
        return this._key;
    }

    finish(ok, now = this._now()) {
        if (this._phase !== 'running')
            return;
        if (ok) {
            this._reset();
        } else {
            this._phase = 'failed';
            this._failedAt = now;
        }
    }

    tick(now = this._now()) {
        if (this._phase === 'failed' && now - this._failedAt >= CONFIRM_FAIL_MS)
            this._reset();
        return this._phase;
    }

    /** Milliseconds a failure still shows; 0 when none does. */
    remaining(now = this._now()) {
        return this._phase === 'failed' ? Math.max(0, this._failedAt + CONFIRM_FAIL_MS - now) : 0;
    }

    _reset() {
        this._phase = 'idle';
        this._key = null;
        this._failedAt = 0;
    }
}

/**
 * fn after `ms` of quiet: each call restarts the wait and the last call's
 * arguments win. `timers` is {add(ms, cb) → id, remove(id)}; the returned
 * function has `cancel()`.
 */
export function debounce(timers, ms, fn) {
    let id = null;
    const call = (...args) => {
        if (id !== null)
            timers.remove(id);
        id = timers.add(ms, () => {
            id = null;
            fn(...args);
        });
    };
    call.cancel = () => {
        if (id !== null)
            timers.remove(id);
        id = null;
    };
    return call;
}

// ---- Port Manager card (spec §7.4, §15.2, §16.2) ---------------------------

/** Own ports the card lists at most. */
export const PORTS_CARD_ROWS = 6;

function ownKillable(row) {
    return row?.own === true && Number.isInteger(row.pid) && Number.isInteger(row.start) &&
        Number.isInteger(row.inode);
}

function rowKey(row) {
    return `${row.proto}/${row.address}/${row.port}/${row.inode}`;
}

function ipv4(text) {
    const parts = text.split('.');
    return parts.length === 4 && parts.every(p => /^[0-9]{1,3}$/.test(p) && Number(p) <= 255);
}

function hexGroups(text) {
    return text === '' ? [] : text.split(':');
}

function ipv6(text) {
    if (!/^[0-9a-fA-F:.]+$/.test(text) || !text.includes(':'))
        return false;
    let groups = 8;
    let body = text;
    const lastColon = text.lastIndexOf(':');
    if (text.includes('.')) {
        // An IPv4 tail ("::ffff:192.0.2.1") counts as two groups.
        if (!ipv4(text.slice(lastColon + 1)))
            return false;
        body = text.slice(0, lastColon + 1);
        body = body.endsWith('::') ? body : body.slice(0, -1);
        groups = 6;
    }
    const halves = body.split('::');
    if (halves.length > 2)
        return false;
    const parts = halves.flatMap(hexGroups);
    if (!parts.every(g => /^[0-9a-fA-F]{1,4}$/.test(g)))
        return false;
    return halves.length === 2 ? parts.length < groups : parts.length === groups;
}

/**
 * `address:port` to open, or null unless the row has an IP literal and a
 * port in 1–65535; an any-address port is opened on loopback, IPv6 in
 * brackets.
 */
export function browserUrl(row) {
    const port = row?.port;
    if (!Number.isInteger(port) || port < 1 || port > 65535 || typeof row.address !== 'string')
        return null;
    let address = row.address;
    if (address === '0.0.0.0')
        address = '127.0.0.1';
    else if (address === '::')
        address = '::1';
    if (ipv4(address))
        return `${address}:${port}`;
    if (ipv6(address))
        return `[${address}]:${port}`;
    return null;
}

/**
 * What the Port Manager card shows and sends. Rows are kept as {rev, row}:
 * the `rev` of the `list` reply the row came from, which a kill carries
 * (D17). One `list` per menu opening and one per new state `rev`, never
 * while one is in flight or the menu is closed.
 */
export class PortsCardLogic {
    constructor() {
        this._rows = null;
        this._shownRev = null;
        this._requestedFor = null;
        this._listing = false;
        this._open = false;
        this._force = false;
        this._seenLast = undefined;
        this._message = null;
    }

    /** The rows of the last good `list`, or null before one. */
    get rows() {
        return this._rows;
    }

    opened() {
        this._open = true;
        this._force = true;
    }

    closed() {
        this._open = false;
        this._force = false;
        this._seenLast = undefined;
        this._message = null;
    }

    /** Whether a `list` is due: the menu opened, a kill was refused, or the state has a new `rev`. */
    wantsList(state) {
        if (!this._open || this._listing || state?.status !== 'running')
            return false;
        if (this._force)
            return true;
        const rev = Number.isInteger(state.rev) ? state.rev : null;
        return rev !== null && rev !== this._shownRev && rev !== this._requestedFor;
    }

    /** The `list` call to send now (and noted as in flight), or null. */
    nextList(state) {
        if (!this.wantsList(state))
            return null;
        const rev = Number.isInteger(state.rev) ? state.rev : null;
        this._force = false;
        this._listing = true;
        this._requestedFor = rev;
        return {feature: FEATURE_PORTS, action: 'list', args: {}};
    }

    /** The `list` reply (null when it failed: the good rows stay). True for a good list. */
    listed(reply) {
        this._listing = false;
        // A failed read keeps the last good rows (spec §7.2, R§6).
        if (!reply || !Array.isArray(reply.rows) || !Number.isInteger(reply.rev))
            return false;
        this._shownRev = reply.rev;
        this._rows = reply.rows.map(row => ({rev: reply.rev, row}));
        return true;
    }

    /** A kill was refused (an old rev, a port that moved): list again once. */
    refused() {
        this._force = true;
    }

    /** The listed row with `key`, or null. */
    find(key) {
        return this._rows?.find(l => rowKey(l.row) === key) ?? null;
    }

    /** Nothing (null summary, no rows) unless the feature runs and a list succeeded. */
    view(state, rows) {
        if (state?.status !== 'running' || !Array.isArray(rows))
            return {summary: null, rows: [], others: null};
        const own = rows.filter(l => ownKillable(l.row));
        const others = rows.filter(l => l.row?.own !== true).length;
        return {
            summary: fill(ngettext('%d open port', '%d open ports', rows.length), rows.length),
            rows: own.slice(0, PORTS_CARD_ROWS).map(({row}) => ({
                key: rowKey(row),
                text: typeof row.name === 'string' && row.name !== '' ? `${row.port} · ${row.name}` : String(row.port),
                allInterfaces: row.all_interfaces === true,
                browser: (row.proto === 'tcp' || row.proto === 'tcp6') && browserUrl(row) !== null,
            })),
            others: others > 0 ? fill(ngettext('and %d system port', 'and %d system ports', others), others) : null,
        };
    }

    /** The question of the inline confirmation for a listed row. */
    confirmText(listed) {
        return _('Terminate PID %d to close port %d?')
            .replace('%d', () => String(listed.row.pid))
            .replace('%d', () => String(listed.row.port));
    }

    /** The confirmed TERM of a listed own row, with the rev that list had; null for any other row. */
    kill(listed) {
        if (!ownKillable(listed?.row) || !Number.isInteger(listed.rev))
            return null;
        const {pid, start, inode} = listed.row;
        return {feature: FEATURE_PORTS, action: 'kill',
            args: {rev: listed.rev, pid, start, inode, signal: 'term', confirmed: true}};
    }

    openAll() {
        return [{openSettings: FEATURE_PORTS}, {closeMenu: true}];
    }

    /**
     * The service's sentence about a result that came while the menu was
     * open (`last.message`), or null; shown as plain text (D16). The first
     * state seen after opening is the baseline.
     */
    message(state) {
        if (!this._open) {
            this._seenLast = undefined;
            this._message = null;
            return null;
        }
        const last = state?.last ?? null;
        // `at` has a one-second grain: the whole result tells two apart.
        const seen = last === null ? null : JSON.stringify(last);
        if (this._seenLast === undefined)
            this._seenLast = seen;
        if (seen === null || seen === this._seenLast)
            return this._message;
        this._seenLast = seen;
        this._message = typeof last.message === 'string' && last.message !== '' ? last.message : null;
        return this._message;
    }
}

// ---- App Updates card (spec §9.2, §15.4, §16.2) ----------------------------

/** Opening a surface checks again when the last check is older than this (seconds, spec §3.6). */
export const UPDATES_STALE_S = 600;

function count(value) {
    return Number.isInteger(value) && value >= 0 ? value : null;
}

/**
 * The line of one source, given its state object (null: no such backend,
 * D19); undefined when the source's last check failed or is malformed, so
 * the last good line stays.
 */
function sourceLine(source, line) {
    if (source === null || source === undefined)
        return null;
    if (typeof source !== 'object' || (source.error !== null && source.error !== undefined))
        return undefined;
    const n = count(source.count);
    if (n === null)
        return undefined;
    return n > 0 ? line(n, source) : null;
}

function aptLine(n, apt) {
    const security = count(apt.security);
    if (security === null)
        return undefined;
    if (security === 0)
        return fill(ngettext('System updates (%d)', 'System updates (%d)', n), n);
    return ngettext('System updates (%d, %d security)', 'System updates (%d, %d security)', n)
        .replace('%d', () => String(n))
        .replace('%d', () => String(security));
}

const SOURCES = [
    ['apt', aptLine],
    ['snap', n => fill(ngettext('%d snap update', '%d snap updates', n), n)],
    ['flatpak', n => fill(ngettext('%d Flatpak update', '%d Flatpak updates', n), n)],
];

/**
 * What the App Updates card shows and sends. The counts come from the
 * state only (D16: no list on the card); a source whose check failed keeps
 * its last good line, and the summary is new only when every present
 * source answered, else the last good one stays (spec §7.2(5)). The menu opening checks once (read only) when the
 * last check is stale (spec §9.4).
 */
export class UpdatesCardLogic {
    constructor() {
        this._good = null;
        this._checkSent = false;
    }

    /**
     * {title, lines: [summary, apt|null, snap|null, flatpak|null] (none before
     * a good check), checking, reboot}; nothing unless the feature runs.
     */
    view(state) {
        const title = pgettext('tool', 'App Updates');
        if (state?.status !== 'running') {
            this._good = null;
            return {title, lines: [], checking: false, reboot: false};
        }
        const checked = Number.isInteger(state.last_check);
        const total = count(state.total);
        const lines = SOURCES.map(([key, line], i) => {
            const fresh = checked ? sourceLine(state[key], line) : undefined;
            return fresh === undefined ? this._good?.[i + 1] ?? null : fresh;
        });
        // `total` counts only the sources that answered: a fresh summary
        // needs every present source to have answered, so it never says
        // "up to date" beside a source that failed.
        const present = SOURCES.filter(([key]) => state[key] !== null && state[key] !== undefined);
        const answered = present.length > 0 &&
            present.every(([key, line]) => sourceLine(state[key], line) !== undefined);
        let summary;
        if (checked && total !== null && answered) {
            summary = total > 0
                ? fill(ngettext('%d update', '%d updates', total), total)
                : _('Everything is up to date');
        } else {
            summary = this._good?.[0] ?? null;
        }
        if (summary !== null)
            this._good = [summary, ...lines];
        return {
            title,
            lines: summary !== null ? [summary, ...lines] : [],
            checking: state.checking === true,
            reboot: state.reboot_required === true,
        };
    }

    /** "Check now": refreshes the apt cache too (spec §9.2). */
    checkNow() {
        this._checkSent = true;
        return {feature: FEATURE_UPDATES, action: 'check', args: {refresh: true}};
    }

    /**
     * The menu is open with `state` at UNIX time `nowS`: the read-only check
     * to send (noted as sent), or null. At most one check per opening, none
     * while one runs; a missing or future last check is stale.
     */
    onOpen(state, nowS) {
        if (this._checkSent || state?.status !== 'running' || state.checking === true)
            return null;
        const last = state.last_check;
        // A last check in the future (the clock went back) is stale too.
        if (Number.isInteger(last) && last <= nowS && nowS - last <= UPDATES_STALE_S)
            return null;
        this._checkSent = true;
        return {feature: FEATURE_UPDATES, action: 'check', args: {refresh: false}};
    }

    /** The menu closed: the next opening may check again. */
    closed() {
        this._checkSent = false;
    }

    show() {
        return [{openSettings: FEATURE_UPDATES}, {closeMenu: true}];
    }
}
