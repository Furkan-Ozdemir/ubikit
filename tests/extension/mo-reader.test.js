// SPDX-License-Identifier: GPL-3.0-or-later
// The pure .mo reader of the extension's language option (spec §27).
// Run: gjs -m tests/extension/mo-reader.test.js
/* global TextDecoder */
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {Catalog, parseMo, pluralRule} from '../../extension/ubikit@furkan.github.io/i18n/mo.js';
import {done, eq, ok, test} from './harness.js';

/** Compiles tests/vectors/mo-reader.po with msgfmt, to stdout. */
function compiledFixture(...flags) {
    const here = GLib.path_get_dirname(GLib.filename_from_uri(import.meta.url)[0]);
    const po = GLib.build_filenamev([here, '..', 'vectors', 'mo-reader.po']);
    // Gio.Subprocess, not GLib.spawn_sync: that one's stdout stops at the first NUL.
    const proc = Gio.Subprocess.new(['msgfmt', ...flags, '-o', '-', po],
        Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_PIPE);
    const [, stdout, stderr] = proc.communicate(null, null);
    if (!proc.get_successful())
        throw new Error(`msgfmt failed: ${new TextDecoder().decode(stderr.toArray())}`);
    return stdout.toArray();
}

const catalog = parseMo(compiledFixture());

test('singular messages are translated', () => {
    ok(catalog instanceof Catalog);
    eq(catalog.gettext('Language'), 'Dil');
    eq(catalog.gettext('Copied'), 'Kopyalandı');
});

test('a missing or untranslated msgid falls back to itself', () => {
    eq(catalog.gettext('Not in the catalog'), 'Not in the catalog');
    eq(catalog.gettext('Untranslated'), 'Untranslated');
    eq(catalog.gettext(''), '');
});

test('plural forms follow the Plural-Forms header', () => {
    eq([1, 2, 3, 4, 5, 11, 12, 21, 22, 25, 0].map(n => catalog.ngettext('%d item', '%d items', n)), [
        '%d öğe (bir)', '%d öğe (birkaç)', '%d öğe (birkaç)', '%d öğe (birkaç)', '%d öğe (çok)',
        '%d öğe (çok)', '%d öğe (çok)', '%d öğe (çok)', '%d öğe (birkaç)', '%d öğe (çok)', '%d öğe (çok)',
    ]);
    eq(catalog.ngettext('%d disk', '%d disks', 1), '%d disk');
    eq(catalog.ngettext('%d disk', '%d disks', 2), '%d disks');
});

test('a context keeps its own translation', () => {
    eq(catalog.pgettext('tool', 'Scratchpad'), 'Karalama Defteri');
    eq(catalog.gettext('Scratchpad'), 'Karalama defteri');
    eq(catalog.pgettext('other', 'Scratchpad'), 'Scratchpad');
    eq(catalog.pgettext('tool', 'Copied'), 'Copied');
});

test('plural rules of other languages', () => {
    const one = pluralRule('Plural-Forms: nplurals=1; plural=0;\n');
    eq([0, 1, 2, 100].map(one), [0, 0, 0, 0]);
    const two = pluralRule('Plural-Forms: nplurals=2; plural=(n != 1);\n');
    eq([0, 1, 2].map(two), [1, 0, 1]);
    const french = pluralRule('Plural-Forms: nplurals=2; plural=n>1;');
    eq([0, 1, 2].map(french), [0, 0, 1]);
    // No header, or one this parser cannot read: English rules.
    eq([1, 2].map(pluralRule('')), [0, 1]);
    eq([1, 2].map(pluralRule('Plural-Forms: nplurals=2; plural=n +;')), [0, 1]);
    // An index past nplurals is clamped.
    eq(pluralRule('Plural-Forms: nplurals=2; plural=n;')(7), 1);
});

test('a big-endian catalog reads the same', () => {
    const big = parseMo(compiledFixture('--endianness=big'));
    eq(big.gettext('Language'), 'Dil');
    eq(big.ngettext('%d item', '%d items', 3), '%d öğe (birkaç)');
    eq(big.pgettext('tool', 'Scratchpad'), 'Karalama Defteri');
});

test('a valid header with cut-off tables is refused', () => {
    const bytes = compiledFixture();
    // The last byte is the NUL after the last string: cutting two reaches into it.
    for (const length of [28, 40, Math.floor(bytes.length / 2), bytes.length - 2]) {
        let error = null;
        try {
            parseMo(bytes.slice(0, length));
        } catch (e) {
            error = e;
        }
        ok(error !== null, `expected an error at ${length} bytes`);
    }
});

test('bytes that are not a catalog are refused', () => {
    let error = null;
    try {
        parseMo(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
            23, 24, 25, 26, 27, 28]));
    } catch (e) {
        error = e;
    }
    ok(error !== null, 'expected an error');
    let short = null;
    try {
        parseMo(new Uint8Array([0xde, 0x12, 0x04, 0x95]));
    } catch (e) {
        short = e;
    }
    ok(short !== null, 'expected an error for a short file');
});

done();
