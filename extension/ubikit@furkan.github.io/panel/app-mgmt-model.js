// SPDX-License-Identifier: GPL-3.0-or-later
// Pure model of the app management cards (spec §5.5, §16.1–16.2): card
// texts, sizes as GLib writes them, the inline confirmation, a debounce and
// the Port Manager card's decisions. No GNOME imports, so gjs can test it.
import {_, ngettext} from '../i18n/gettext.js';

const FEATURE_PORTS = 'port_manager';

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

/** `address:port` to open; an any-address port is opened on loopback, IPv6 in brackets. */
export function browserUrl(row) {
    let address = String(row.address ?? '');
    if (address === '0.0.0.0')
        address = '127.0.0.1';
    else if (address === '::')
        address = '::1';
    return address.includes(':') ? `[${address}]:${row.port}` : `${address}:${row.port}`;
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

    /** The `list` reply (null when it failed: the good rows stay). True when the rows changed. */
    listed(reply) {
        this._listing = false;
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

    view(state, rows) {
        const listed = Array.isArray(rows);
        let total = null;
        if (listed)
            total = rows.length;
        else if (Number.isInteger(state?.count))
            total = state.count;
        const summary = total === null ? null : fill(ngettext('%d open port', '%d open ports', total), total);
        if (!listed)
            return {summary, rows: [], others: null};
        const own = rows.filter(l => ownKillable(l.row));
        const others = rows.filter(l => l.row?.own !== true).length;
        return {
            summary,
            rows: own.slice(0, PORTS_CARD_ROWS).map(({row}) => ({
                key: rowKey(row),
                text: typeof row.name === 'string' && row.name !== '' ? `${row.port} · ${row.name}` : String(row.port),
                allInterfaces: row.all_interfaces === true,
                browser: row.proto === 'tcp' || row.proto === 'tcp6',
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
