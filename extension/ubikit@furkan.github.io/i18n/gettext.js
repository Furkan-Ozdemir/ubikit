// SPDX-License-Identifier: GPL-3.0-or-later
// The extension's translation functions. Every user-visible string goes
// through these, so Ubikit's language option (spec §27) can differ from
// gnome-shell's process-wide locale. Pure: the translator is set by
// i18n/language.js (the Shell's gettext for "system", a .mo catalog for a
// chosen language, the msgids themselves for English).

/** English: the msgids as they are. */
export const ENGLISH = Object.freeze({
    gettext: msgid => msgid,
    ngettext: (msgid, msgidPlural, n) => (n === 1 ? msgid : msgidPlural),
    pgettext: (_context, msgid) => msgid,
});

let translator = ENGLISH;

/** Sets the translator every call below uses; null goes back to English. */
export function setTranslator(next) {
    translator = next ?? ENGLISH;
}

export function _(msgid) {
    return translator.gettext(msgid);
}

export function ngettext(msgid, msgidPlural, n) {
    return translator.ngettext(msgid, msgidPlural, n);
}

export function pgettext(context, msgid) {
    return translator.pgettext(context, msgid);
}
