// SPDX-License-Identifier: GPL-3.0-or-later
// A reader for GNU gettext .mo catalogs, for Ubikit's language option
// (spec §27): gnome-shell's locale is process-wide, so a language other than
// the session's is looked up here. Pure: bytes in, lookups out.
/* global TextDecoder */

const MAGIC = 0x950412de;
const HEADER_SIZE = 28;
/** Separates msgctxt from msgid in a .mo key. */
export const CONTEXT_SEPARATOR = '\x04';

/** Lookups in one parsed catalog; a missing or empty translation is the msgid. */
export class Catalog {
    /**
     * @param {Map<string, string[]>} messages msgid (with context) → msgstr forms
     * @param {function(number): number} plural n → form index
     */
    constructor(messages, plural) {
        this._messages = messages;
        this._plural = plural;
    }

    gettext(msgid) {
        if (msgid === '')
            return '';
        return this._messages.get(msgid)?.[0] || msgid;
    }

    ngettext(msgid, msgidPlural, n) {
        const forms = this._messages.get(msgid);
        const translated = forms?.[this._plural(n)];
        if (translated)
            return translated;
        return n === 1 ? msgid : msgidPlural;
    }

    pgettext(context, msgid) {
        return this._messages.get(`${context}${CONTEXT_SEPARATOR}${msgid}`)?.[0] || msgid;
    }
}

/**
 * Parses a .mo file (either byte order). Strings are read as UTF-8, which
 * is what Ubikit's catalogs use.
 *
 * @param {Uint8Array} bytes
 * @returns {Catalog}
 */
export function parseMo(bytes) {
    if (bytes.byteLength < HEADER_SIZE)
        throw new Error('not a .mo file: too short');
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    let little;
    if (view.getUint32(0, true) === MAGIC)
        little = true;
    else if (view.getUint32(0, false) === MAGIC)
        little = false;
    else
        throw new Error('not a .mo file: bad magic number');
    const u32 = offset => {
        if (offset + 4 > bytes.byteLength)
            throw new Error('not a .mo file: truncated');
        return view.getUint32(offset, little);
    };
    if (u32(4) >>> 16 > 1)
        throw new Error('unsupported .mo revision');
    const count = u32(8);
    const originals = u32(12);
    const translations = u32(16);
    const decoder = new TextDecoder('utf-8');
    const string = (table, i) => {
        const length = u32(table + i * 8);
        const offset = u32(table + i * 8 + 4);
        if (offset + length > bytes.byteLength)
            throw new Error('not a .mo file: string out of bounds');
        return decoder.decode(bytes.subarray(offset, offset + length));
    };
    const messages = new Map();
    for (let i = 0; i < count; i++) {
        // A plural entry's key is "msgid\0msgid_plural"; its forms are \0-separated.
        const key = string(originals, i).split('\0')[0];
        messages.set(key, string(translations, i).split('\0'));
    }
    return new Catalog(messages, pluralRule(messages.get('')?.[0] ?? ''));
}

const ENGLISH = n => (n === 1 ? 0 : 1);

/**
 * The form index function of a catalog header's Plural-Forms line. A header
 * without one, or with an expression this parser cannot read, gets English
 * rules; the index is clamped below nplurals.
 *
 * @param {string} header the msgstr of the "" entry
 * @returns {function(number): number}
 */
export function pluralRule(header) {
    const nplurals = Math.max(1, Number(/nplurals\s*=\s*(\d+)/.exec(header)?.[1] ?? 2));
    const source = /plural\s*=\s*([^;\n]+)/.exec(header)?.[1];
    let rule = ENGLISH;
    if (source) {
        try {
            rule = compilePlural(source);
        } catch {
            rule = ENGLISH;
        }
    }
    return n => {
        let index;
        try {
            index = Number(rule(Math.abs(Math.trunc(n))));
        } catch {
            index = 0;
        }
        if (!Number.isFinite(index) || index < 0)
            return 0;
        return Math.min(index, nplurals - 1);
    };
}

const TOKEN = /\s*(\d+|n|\|\||&&|==|!=|<=|>=|[-+*/%<>!?:()])/y;

/** Compiles a C plural expression (the subset gettext allows) into a function of n. */
export function compilePlural(source) {
    const tokens = [];
    TOKEN.lastIndex = 0;
    while (TOKEN.lastIndex < source.length) {
        if (/^\s*$/.test(source.slice(TOKEN.lastIndex)))
            break;
        const at = TOKEN.lastIndex;
        const match = TOKEN.exec(source);
        if (!match)
            throw new Error(`bad plural expression at ${at}`);
        tokens.push(match[1]);
    }
    let pos = 0;
    const peek = () => tokens[pos];
    const take = expected => {
        const token = tokens[pos++];
        if (expected !== undefined && token !== expected)
            throw new Error(`expected ${expected}`);
        if (token === undefined)
            throw new Error('unexpected end of plural expression');
        return token;
    };
    const binary = (next, operators) => () => {
        let left = next();
        while (operators[peek()]) {
            const op = operators[take()];
            const l = left;
            const r = next();
            left = n => op(l(n), r(n));
        }
        return left;
    };
    const bool = value => (value ? 1 : 0);
    const divide = (a, b) => {
        if (b === 0)
            throw new Error('division by zero');
        return Math.trunc(a / b);
    };
    const modulo = (a, b) => {
        if (b === 0)
            throw new Error('division by zero');
        return a % b;
    };
    let ternary;
    const primary = () => {
        const token = take();
        if (token === 'n')
            return n => n;
        if (/^\d+$/.test(token)) {
            const value = Number(token);
            return () => value;
        }
        if (token === '(') {
            const inner = ternary();
            take(')');
            return inner;
        }
        throw new Error(`unexpected ${token}`);
    };
    const unary = () => {
        if (peek() === '!') {
            take();
            const operand = unary();
            return n => bool(!operand(n));
        }
        return primary();
    };
    const multiplicative = binary(unary, {'*': (a, b) => a * b, '/': divide, '%': modulo});
    const additive = binary(multiplicative, {'+': (a, b) => a + b, '-': (a, b) => a - b});
    const relational = binary(additive, {
        '<': (a, b) => bool(a < b), '>': (a, b) => bool(a > b),
        '<=': (a, b) => bool(a <= b), '>=': (a, b) => bool(a >= b),
    });
    const equality = binary(relational, {'==': (a, b) => bool(a === b), '!=': (a, b) => bool(a !== b)});
    const and = binary(equality, {'&&': (a, b) => bool(a && b)});
    const or = binary(and, {'||': (a, b) => bool(a || b)});
    ternary = () => {
        const condition = or();
        if (peek() !== '?')
            return condition;
        take('?');
        const yes = ternary();
        take(':');
        const no = ternary();
        return n => (condition(n) ? yes(n) : no(n));
    };
    const expression = ternary();
    if (pos !== tokens.length)
        throw new Error('trailing tokens in plural expression');
    return expression;
}
