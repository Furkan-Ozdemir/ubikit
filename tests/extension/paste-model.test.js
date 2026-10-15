// SPDX-License-Identifier: GPL-3.0-or-later
// Pure paste rules (spec §6.4, §22.4). Run: gjs -m tests/extension/paste-model.test.js
import {appKey, HELD_MODIFIER_MASK, htmlToText, isMediaMime, keyvalOf, MODIFIER_KEYVALS, mediaTextIsFallback,
    modifiersHeld, parseAccelerator, PASTE_SEQUENCES, pasteKey, resolveRule, sameAccelerator, TERMINAL_KEYS}
    from '../../extension/ubikit@furkan.github.io/clipboard/paste-model.js';
import {done, eq, ok, readJson, test} from './harness.js';

test('appKey matches the shared Rust vectors', () => {
    const vectors = readJson('tests/vectors/clipboard-app-keys.json');
    ok(vectors.length > 0, 'vectors present');
    for (const {input, expected} of vectors)
        eq([input, appKey(input)], [input, expected]);
});

test('appKey of nothing is empty', () => {
    eq(appKey(null), '');
    eq(appKey(undefined), '');
    eq(appKey('  '), '');
});

test('terminal list is the spec list', () => {
    eq(TERMINAL_KEYS, ['org.gnome.terminal', 'org.gnome.console', 'kgx', 'org.gnome.ptyxis', 'kitty', 'alacritty',
        'org.wezfurlong.wezterm', 'xterm', 'com.gexperts.tilix', 'terminator', 'org.kde.konsole']);
});

test('terminals get Ctrl+Shift+Insert, everything else Shift+Insert', () => {
    eq(pasteKey(false, 'org.gnome.texteditor'), 'shift-insert');
    eq(pasteKey(false, 'kitty'), 'ctrl-shift-insert');
    eq(pasteKey(true, 'code'), 'ctrl-shift-insert');
    eq(pasteKey(false, ''), 'shift-insert');
    eq(PASTE_SEQUENCES['shift-insert'], {mods: ['Shift'], key: 'Insert'});
    eq(PASTE_SEQUENCES['ctrl-shift-insert'], {mods: ['Control', 'Shift'], key: 'Insert'});
});

test('parseAccelerator normalizes modifier names and order', () => {
    eq(parseAccelerator('<Control><Shift>v'), {mods: ['Control', 'Shift'], key: 'v'});
    eq(parseAccelerator('<Shift><Primary>V'), {mods: ['Control', 'Shift'], key: 'v'});
    eq(parseAccelerator('<Mod4>v'), {mods: ['Super'], key: 'v'});
    eq(parseAccelerator('<Control><Alt><Shift>v'), {mods: ['Control', 'Shift', 'Alt'], key: 'v'});
    eq(parseAccelerator('<Super>Insert'), {mods: ['Super'], key: 'Insert'});
    eq(parseAccelerator('F10'), {mods: [], key: 'F10'});
    for (const bad of ['', '<Control>', '<Bogus>v', '<Control>v x', null, undefined, 42])
        eq(parseAccelerator(bad), null);
});

test('sameAccelerator compares meaning, not spelling', () => {
    ok(sameAccelerator('<Super>v', '<Mod4>V'));
    ok(sameAccelerator('<Control><Shift>v', '<Shift><Control>v'));
    ok(!sameAccelerator('<Control><Shift>v', '<Control>v'));
    ok(!sameAccelerator('<Control>v', 'nonsense'));
});

test('keyvals of letters, digits, function and named keys', () => {
    eq(keyvalOf('v'), 0x76);
    eq(keyvalOf('1'), 0x31);
    eq(keyvalOf('F1'), 0xffbe);
    eq(keyvalOf('F12'), 0xffc9);
    eq(keyvalOf('Insert'), 0xff63);
    eq(keyvalOf('Return'), 0xff0d);
    eq(keyvalOf('NoSuchKey'), null);
    eq(MODIFIER_KEYVALS, {Control: 0xffe3, Shift: 0xffe1, Alt: 0xffe9, Super: 0xffeb});
});

test('held modifiers: Shift, Control, Alt, Super; locks do not count', () => {
    ok(modifiersHeld(1 << 0));
    ok(modifiersHeld(1 << 2));
    ok(modifiersHeld(1 << 3));
    ok(modifiersHeld(1 << 6));
    ok(modifiersHeld(1 << 26));
    ok(!modifiersHeld(0));
    ok(!modifiersHeld(1 << 1), 'Caps Lock is not held');
    ok(!modifiersHeld(1 << 4), 'Num Lock is not held');
    ok(!modifiersHeld(1 << 8), 'a mouse button is not a modifier');
    eq(HELD_MODIFIER_MASK, 1 | 4 | 8 | 64 | (1 << 26));
});

const RULES = [
    {app: 'firefox', mode: 'native', accel: '<Control><Shift>v', source: 'builtin'},
    {app: 'gedit', mode: 'generic', accel: null, source: 'user'},
    {app: 'broken', mode: 'native', accel: 'nonsense', source: 'user'},
];

test('resolveRule: native with its accelerator, generic otherwise', () => {
    eq(resolveRule(RULES, 'firefox'), {mode: 'native', accel: '<Control><Shift>v'});
    eq(resolveRule(RULES, 'gedit'), {mode: 'generic'});
    eq(resolveRule(RULES, 'broken'), {mode: 'generic'});
    eq(resolveRule(RULES, 'unknown'), {mode: 'generic'});
    eq(resolveRule(null, 'firefox'), {mode: 'generic'});
});

test('htmlToText: tags, line breaks, entities, blank lines', () => {
    eq(htmlToText('<p>Hello <b>world</b></p><p>Two</p>'), 'Hello world\nTwo');
    eq(htmlToText('a<br>b<br/>c<BR />d'), 'a\nb\nc\nd');
    eq(htmlToText('<ul><li>x</li><li>y</li></ul>'), 'x\ny');
    eq(htmlToText('<h2>T</h2><div>d</div>'), 'T\nd');
    eq(htmlToText('&amp; &lt; &gt; &quot; &#39; &nbsp;|&#65;&#x42;'), '& < > " \'  |AB');
    eq(htmlToText('&bogus; &#xFFFFFFF;'), '&bogus; &#xFFFFFFF;');
    eq(htmlToText('<p>a</p>\n\n\n<p>b</p>'), 'a\n\nb');
    eq(htmlToText('\n\n<p>a</p>\n\n'), 'a');
    eq(htmlToText('<style>p{}</style><script>x()</script>ok'), 'ok');
});

test('media text that is only a fallback name or link', () => {
    for (const t of ['https://example.com/a.png', 'photo.png', 'Report 2026.pdf', '  x.jpeg  '])
        ok(mediaTextIsFallback(t), t);
    for (const t of ['two\nlines.png', 'a/b.png', 'no extension', 'file.toolong', '', 'ftp://x/y'])
        ok(!mediaTextIsFallback(t), t);
});

test('media MIME types', () => {
    for (const m of ['image/png', 'audio/ogg', 'video/mp4', 'application/pdf'])
        ok(isMediaMime(m), m);
    for (const m of ['text/html', 'application/json', 'text/uri-list'])
        ok(!isMediaMime(m), m);
});

done();
