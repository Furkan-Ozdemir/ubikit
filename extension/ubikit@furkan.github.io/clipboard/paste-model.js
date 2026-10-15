// SPDX-License-Identifier: GPL-3.0-or-later
// Pure rules for pasting into the app in front (spec §6.4, §8.2). No GNOME
// imports, so gjs can test it. Key and modifier values are X keysyms and
// Clutter.ModifierType bits; both are stable ABI.

/** Apps whose own paste is plain text and needs Ctrl+Shift+Insert (§6.4). */
export const TERMINAL_KEYS = [
    'org.gnome.terminal', 'org.gnome.console', 'kgx', 'org.gnome.ptyxis', 'kitty', 'alacritty',
    'org.wezfurlong.wezterm', 'xterm', 'com.gexperts.tilix', 'terminator', 'org.kde.konsole',
];

const DESKTOP_SUFFIX = '.desktop';

/**
 * App key of a desktop id or WM class: trimmed, lowercased, without
 * ".desktop". Same rule as `ubikit_core::clipboard::paste_rules::app_key`
 * (shared vectors in tests/vectors/clipboard-app-keys.json).
 */
export function appKey(id) {
    if (typeof id !== 'string')
        return '';
    let key = id.trim().toLowerCase();
    if (key.endsWith(DESKTOP_SUFFIX))
        key = key.slice(0, -DESKTOP_SUFFIX.length);
    return key.trim();
}

/** Which paste keys to type: terminals take Ctrl+Shift+Insert. */
export function pasteKey(purposeIsTerminal, key) {
    return purposeIsTerminal || TERMINAL_KEYS.includes(key) ? 'ctrl-shift-insert' : 'shift-insert';
}

export const PASTE_SEQUENCES = {
    'shift-insert': {mods: ['Shift'], key: 'Insert'},
    'ctrl-shift-insert': {mods: ['Control', 'Shift'], key: 'Insert'},
};

const MODIFIER_NAMES = {
    control: 'Control', ctrl: 'Control', primary: 'Control',
    shift: 'Shift',
    alt: 'Alt', mod1: 'Alt',
    super: 'Super', mod4: 'Super',
};
const MODIFIER_ORDER = ['Control', 'Shift', 'Alt', 'Super'];

/**
 * '<Control><Shift>v' → {mods: ['Control', 'Shift'], key: 'v'}; modifiers
 * are deduplicated and ordered Control, Shift, Alt, Super; single letters
 * are lowercased (GTK stores the unshifted key). Anything else → null.
 */
export function parseAccelerator(accel) {
    if (typeof accel !== 'string')
        return null;
    let rest = accel.trim();
    const mods = [];
    for (let m = rest.match(/^<([A-Za-z0-9_]+)>/); m; m = rest.match(/^<([A-Za-z0-9_]+)>/)) {
        const name = MODIFIER_NAMES[m[1].toLowerCase()];
        if (!name)
            return null;
        if (!mods.includes(name))
            mods.push(name);
        rest = rest.slice(m[0].length);
    }
    if (!/^[A-Za-z0-9_]+$/.test(rest))
        return null;
    mods.sort((a, b) => MODIFIER_ORDER.indexOf(a) - MODIFIER_ORDER.indexOf(b));
    return {mods, key: rest.length === 1 ? rest.toLowerCase() : rest};
}

/** Whether two accelerator strings name the same key combination. */
export function sameAccelerator(a, b) {
    const x = parseAccelerator(a);
    const y = parseAccelerator(b);
    return x !== null && y !== null && JSON.stringify(x) === JSON.stringify(y);
}

export const MODIFIER_KEYVALS = {Control: 0xffe3, Shift: 0xffe1, Alt: 0xffe9, Super: 0xffeb};

const NAMED_KEYVALS = {
    Insert: 0xff63, Return: 0xff0d, Tab: 0xff09, space: 0x20, BackSpace: 0xff08, Delete: 0xffff,
    Escape: 0xff1b, Home: 0xff50, End: 0xff57, Left: 0xff51, Up: 0xff52, Right: 0xff53, Down: 0xff54,
};

/** X keysym of a key name ('v', '1', 'F10', 'Insert'), or null. */
export function keyvalOf(name) {
    if (/^[a-z0-9]$/.test(name))
        return name.charCodeAt(0);
    const f = /^F([1-9]|1[0-2])$/.exec(name);
    if (f)
        return 0xffbe + Number(f[1]) - 1;
    return NAMED_KEYVALS[name] ?? null;
}

// Clutter.ModifierType: SHIFT 1<<0, CONTROL 1<<2, MOD1 (Alt) 1<<3,
// MOD4 1<<6, SUPER 1<<26. Lock bits and mouse buttons are left out.
export const HELD_MODIFIER_MASK = (1 << 0) | (1 << 2) | (1 << 3) | (1 << 6) | (1 << 26);

/** Whether the pointer's modifier mask still has Shift/Control/Alt/Super down. */
export function modifiersHeld(mask) {
    return (mask & HELD_MODIFIER_MASK) !== 0;
}

/**
 * {mode: 'native', accel} for a valid native rule of `key`, else {mode: 'generic'}.
 * Valid as in the Rust rules: at least one modifier, then a key.
 */
export function resolveRule(rules, key) {
    const rule = (rules ?? []).find(r => r.app === key);
    const parsed = rule?.mode === 'native' ? parseAccelerator(rule.accel) : null;
    if (parsed && parsed.mods.length > 0)
        return {mode: 'native', accel: rule.accel};
    return {mode: 'generic'};
}

const NAMED_ENTITIES = {amp: '&', lt: '<', gt: '>', quot: '"', nbsp: ' '};

function decodeEntity(match, body) {
    if (body[0] !== '#')
        return NAMED_ENTITIES[body.toLowerCase()] ?? match;
    const code = body[1] === 'x' || body[1] === 'X' ? parseInt(body.slice(2), 16) : parseInt(body.slice(1), 10);
    if (!Number.isInteger(code) || code <= 0 || code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff))
        return match;
    return String.fromCodePoint(code);
}

/**
 * Plain text of an HTML fragment (spec §8.3/4.4): tags dropped, block ends
 * and <br> become line breaks, common entities decoded, at most one blank
 * line in a row, no leading or trailing blank lines.
 */
export function htmlToText(html) {
    let s = String(html ?? '');
    s = s.replace(/<(script|style)\b[^>]*>[\s\S]*?<\/\1\s*>/gi, () => '');
    s = s.replace(/<br\s*\/?>/gi, () => '\n');
    s = s.replace(/<\/(p|div|li|tr|h[1-6])\s*>/gi, () => '\n');
    s = s.replace(/<[^>]*>/g, () => '');
    s = s.replace(/&(#[xX][0-9a-fA-F]+|#[0-9]+|[a-zA-Z]+);/g, (m, body) => decodeEntity(m, body));
    const lines = [];
    for (const line of s.split(/\r?\n/)) {
        const blank = line.trim() === '';
        if (blank && (lines.length === 0 || lines[lines.length - 1] === ''))
            continue;
        lines.push(blank ? '' : line);
    }
    while (lines.length > 0 && lines[lines.length - 1] === '')
        lines.pop();
    return lines.join('\n');
}

/** A single line that is a link or a bare file name: the text side of a copied image. */
export function mediaTextIsFallback(text) {
    const t = String(text ?? '').trim();
    if (t === '' || /[\r\n]/.test(t))
        return false;
    return /^https?:\/\/\S+$/i.test(t) || /^[^/\\]+\.[A-Za-z0-9]{1,5}$/.test(t);
}

export function isMediaMime(mime) {
    return /^(image|audio|video)\//.test(mime) || mime === 'application/pdf';
}
