// SPDX-License-Identifier: GPL-3.0-or-later
// Ubikit's language option in the Shell (spec §27). The extension reads only
// the root `language` key, read-only (the third exception to "the extension
// reads no settings"). A change switches the translator of i18n/gettext.js
// and asks for the UI to be rebuilt, deferred while cleaning mode is busy.
// Pure: the settings object, the Shell's gettext, the catalog loader and the
// rebuild come from the caller.

import {ENGLISH, setTranslator} from './gettext.js';

export const LANGUAGE_KEY = 'language';

/** `tr` or `en`; anything else (`system`, unknown, missing) is `system`. */
export function normalizeLanguage(value) {
    return value === 'tr' || value === 'en' ? value : 'system';
}

export class LanguageController {
    /**
     * @param {object} p
     * @param {object|null} p.settings Gio.Settings of the root schema (or null)
     * @param {object} p.system the Shell's {gettext, ngettext, pgettext}
     * @param {function(string): object|null} p.loadCatalog language → i18n/mo.js Catalog
     * @param {function(): void} p.rebuild destroys and re-creates the UI
     * @param {function(): boolean} p.isBusy true while cleaning mode is locking or locked
     * @param {function(string): void} [p.warn] where an unreadable catalog is reported
     */
    constructor({settings, system, loadCatalog, rebuild, isBusy, warn = message => console.warn(message)}) {
        this._warn = warn;
        this._settings = settings;
        this._system = system;
        this._loadCatalog = loadCatalog;
        this._rebuild = rebuild;
        this._isBusy = isBusy;
        this._catalogs = new Map();
        this._changedId = 0;
        this._pending = false;
        this._language = this._read();
        setTranslator(this._translator(this._language));
        if (this._settings)
            this._changedId = this._settings.connect(`changed::${LANGUAGE_KEY}`, () => this._onChanged());
    }

    /** The language the UI is shown in now. */
    get language() {
        return this._language;
    }

    /** Whether a rebuild waits for cleaning mode to end. */
    get pending() {
        return this._pending;
    }

    /** Cleaning mode went back to idle: runs a deferred change. */
    onIdle() {
        if (this._pending)
            this._onChanged();
    }

    destroy() {
        if (this._changedId)
            this._settings.disconnect(this._changedId);
        this._changedId = 0;
        this._settings = null;
        this._pending = false;
        this._catalogs.clear();
        setTranslator(null);
    }

    _read() {
        try {
            return normalizeLanguage(this._settings?.get_string(LANGUAGE_KEY));
        } catch {
            return 'system';
        }
    }

    _translator(language) {
        if (language === 'system')
            return this._system;
        if (language === 'en')
            return ENGLISH;
        if (!this._catalogs.has(language)) {
            let catalog = null;
            try {
                catalog = this._loadCatalog(language);
            } catch (e) {
                this._warn(`Ubikit: cannot read the ${language} translations: ${e.message}`);
            }
            // A failed load is tried again on the next change (an install may fix it).
            if (catalog)
                this._catalogs.set(language, catalog);
            return catalog ?? ENGLISH;
        }
        return this._catalogs.get(language);
    }

    _onChanged() {
        if (!this._settings)
            return;
        if (this._isBusy()) {
            this._pending = true;
            return;
        }
        this._pending = false;
        const next = this._read();
        if (next === this._language)
            return;
        this._language = next;
        setTranslator(this._translator(next));
        this._rebuild();
    }
}
