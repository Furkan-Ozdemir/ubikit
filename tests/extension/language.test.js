// SPDX-License-Identifier: GPL-3.0-or-later
// The extension's language option (spec §27): the gettext wrapper follows
// the `language` key, and a change rebuilds the UI, never while cleaning
// mode is busy. Run: gjs -m tests/extension/language.test.js
/* global TextDecoder */
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {_, ngettext, pgettext, setTranslator} from '../../extension/ubikit@furkan.github.io/i18n/gettext.js';
import {LanguageController, normalizeLanguage} from '../../extension/ubikit@furkan.github.io/i18n/language.js';
import {Catalog} from '../../extension/ubikit@furkan.github.io/i18n/mo.js';
import {done, eq, ok, test} from './harness.js';

/** The root schema's Gio.Settings, with only what the controller uses. */
class FakeSettings {
    constructor(language) {
        this.language = language;
        this.handlers = new Map();
        this.nextId = 1;
        this.reads = 0;
    }

    get_string(key) {
        eq(key, 'language');
        this.reads++;
        return this.language;
    }

    connect(signal, fn) {
        const id = this.nextId++;
        this.handlers.set(id, {signal, fn});
        return id;
    }

    disconnect(id) {
        ok(this.handlers.delete(id), `unknown handler ${id}`);
    }

    change(language) {
        this.language = language;
        for (const {signal, fn} of [...this.handlers.values()]) {
            if (signal === 'changed::language')
                fn(this, 'language');
        }
    }
}

const SYSTEM = {
    gettext: msgid => `sys:${msgid}`,
    ngettext: (msgid, plural, n) => `sys:${n === 1 ? msgid : plural}`,
    pgettext: (context, msgid) => `sys:${context}:${msgid}`,
};

const TURKISH = new Catalog(new Map([
    ['', ['Plural-Forms: nplurals=1; plural=0;\n']],
    ['Language', ['Dil']],
    ['%d item', ['%d öğe']],
    ['tool\x04Scratchpad', ['Karalama defteri']],
]), () => 0);

function setup(language, {busy = false, catalog = TURKISH} = {}) {
    const settings = new FakeSettings(language);
    const log = {rebuilds: 0, loads: [], warnings: []};
    const state = {busy};
    const controller = new LanguageController({
        settings,
        system: SYSTEM,
        loadCatalog: lang => {
            log.loads.push(lang);
            if (catalog instanceof Error)
                throw catalog;
            return catalog;
        },
        rebuild: () => log.rebuilds++,
        isBusy: () => state.busy,
        warn: message => log.warnings.push(message),
    });
    return {settings, log, state, controller};
}

function strings() {
    return [_('Language'), ngettext('%d item', '%d items', 2), pgettext('tool', 'Scratchpad')];
}

test('values outside the choices count as system', () => {
    eq(['tr', 'en', 'system', 'de', '', undefined, null].map(normalizeLanguage),
        ['tr', 'en', 'system', 'system', 'system', 'system', 'system']);
});

test('the wrapper starts in the key\'s language', () => {
    const tr = setup('tr');
    eq(strings(), ['Dil', '%d öğe', 'Karalama defteri']);
    eq(tr.log.loads, ['tr']);
    tr.controller.destroy();

    const en = setup('en');
    eq(strings(), ['Language', '%d items', 'Scratchpad']);
    eq(en.log.loads, []);
    en.controller.destroy();

    const system = setup('system');
    eq(strings(), ['sys:Language', 'sys:%d items', 'sys:tool:Scratchpad']);
    system.controller.destroy();
});

test('missing words fall back to the msgid', () => {
    const tr = setup('tr');
    eq(_('Not translated'), 'Not translated');
    eq(ngettext('%d disk', '%d disks', 1), '%d disk');
    eq(pgettext('other', 'Scratchpad'), 'Scratchpad');
    tr.controller.destroy();
});

test('a missing or unreadable catalog shows English', () => {
    const missing = setup('tr', {catalog: null});
    eq(strings(), ['Language', '%d items', 'Scratchpad']);
    missing.controller.destroy();
    const broken = setup('tr', {catalog: new Error('bad magic number')});
    eq(strings(), ['Language', '%d items', 'Scratchpad']);
    eq(broken.log.warnings, ['Ubikit: cannot read the tr translations: bad magic number']);
    broken.controller.destroy();
});

test('a failed catalog load is tried again on the next change', () => {
    const settings = new FakeSettings('tr');
    let catalog = null;
    let loads = 0;
    const controller = new LanguageController({
        settings,
        system: SYSTEM,
        loadCatalog: () => {
            loads++;
            return catalog;
        },
        rebuild: () => {},
        isBusy: () => false,
    });
    eq(_('Language'), 'Language');
    settings.change('en');
    catalog = TURKISH;
    settings.change('tr');
    eq(_('Language'), 'Dil');
    settings.change('en');
    settings.change('tr');
    eq(loads, 2, 'a loaded catalog is kept');
    controller.destroy();
});

test('a change switches the language and asks for one rebuild', () => {
    const {settings, log, controller} = setup('system');
    settings.change('tr');
    eq(controller.language, 'tr');
    eq(log.rebuilds, 1);
    eq(_('Language'), 'Dil');
    settings.change('en');
    eq(log.rebuilds, 2);
    eq(_('Language'), 'Language');
    settings.change('tr');
    eq(log.rebuilds, 3);
    // The catalog is read once.
    eq(log.loads, ['tr']);
    controller.destroy();
});

test('a change to the same language rebuilds nothing', () => {
    const {settings, log, controller} = setup('system');
    settings.change('de');
    settings.change('system');
    eq(log.rebuilds, 0);
    eq(_('Language'), 'sys:Language');
    controller.destroy();
});

test('a change while cleaning mode is busy waits for it to end', () => {
    const {settings, log, state, controller} = setup('system', {busy: true});
    settings.change('tr');
    eq(log.rebuilds, 0);
    ok(controller.pending);
    eq(_('Language'), 'sys:Language');
    controller.onIdle();
    eq(log.rebuilds, 0, 'still busy');
    state.busy = false;
    controller.onIdle();
    eq(log.rebuilds, 1);
    ok(!controller.pending);
    eq(_('Language'), 'Dil');
    controller.onIdle();
    eq(log.rebuilds, 1);
    controller.destroy();
});

test('changing back while busy rebuilds nothing', () => {
    const {settings, log, state, controller} = setup('system', {busy: true});
    settings.change('tr');
    settings.change('system');
    state.busy = false;
    controller.onIdle();
    eq(log.rebuilds, 0);
    eq(_('Language'), 'sys:Language');
    controller.destroy();
});

test('without the schema the Shell\'s gettext is used', () => {
    const controller = new LanguageController({
        settings: null,
        system: SYSTEM,
        loadCatalog: () => TURKISH,
        rebuild: () => {
            throw new Error('no rebuild');
        },
        isBusy: () => false,
    });
    eq(controller.language, 'system');
    eq(_('Language'), 'sys:Language');
    controller.onIdle();
    controller.destroy();
});

test('destroy stops listening and goes back to English', () => {
    const {settings, log, controller} = setup('tr');
    controller.destroy();
    eq(settings.handlers.size, 0);
    eq(_('Language'), 'Language');
    settings.change('system');
    eq(log.rebuilds, 0);
    controller.destroy();
});

test('setTranslator(null) is English', () => {
    setTranslator(SYSTEM);
    eq(_('Language'), 'sys:Language');
    setTranslator(null);
    eq(_('Language'), 'Language');
});

/** Every .js file under `dir`, recursively. */
function jsFiles(dir) {
    const out = [];
    const children = dir.enumerate_children('standard::name,standard::type', Gio.FileQueryInfoFlags.NONE, null);
    for (let info = children.next_file(null); info; info = children.next_file(null)) {
        const child = dir.get_child(info.get_name());
        if (info.get_file_type() === Gio.FileType.DIRECTORY)
            out.push(...jsFiles(child));
        else if (info.get_name().endsWith('.js'))
            out.push(child);
    }
    return out;
}

test('every translated string goes through the wrapper', () => {
    const here = GLib.path_get_dirname(GLib.filename_from_uri(import.meta.url)[0]);
    const root = Gio.File.new_for_path(GLib.build_filenamev([here, '..', '..', 'extension', 'ubikit@furkan.github.io']));
    const offenders = [];
    let wrapped = 0;
    for (const file of jsFiles(root)) {
        const text = new TextDecoder().decode(file.load_contents(null)[1]);
        const name = root.get_relative_path(file);
        if (/\b(?:gettext|ngettext|pgettext)\b[^;]*from 'resource:\/\/\/org\/gnome\/shell\/extensions\/extension\.js'/.test(text))
            offenders.push(name);
        if (/from '(?:\.\.?\/)+(?:i18n\/)?gettext\.js'/.test(text))
            wrapped++;
    }
    eq(offenders, []);
    ok(wrapped >= 21, `only ${wrapped} files use the wrapper`);
});

done();
