// SPDX-License-Identifier: GPL-3.0-or-later
/* global TextEncoder */
// Paster timing with a fake clock, keyboard and pointer (spec §6.4, §22.4).
// Run: gjs -m tests/extension/paster.test.js
import GLib from 'gi://GLib';
import System from 'system';

import {FOCUS_SETTLE_MS, MODIFIER_POLL_LIMIT, MODIFIER_POLL_MS, NATIVE_REBIND_MS, Paster, PASTE_PLAIN_KEY,
    RESTORE_DELAY_MS} from '../../extension/ubikit@furkan.github.io/clipboard/paster.js';
import {FakeClock, FakeKeyboard, fakeSeat, fakeShell} from './fake-clipboard.js';
import {eq, ok} from './harness.js';

let failures = 0;

async function atest(name, fn) {
    try {
        await fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

const SHIFT = 0xffe1;
const CTRL = 0xffe3;
const ALT = 0xffe9;
const INSERT = 0xff63;
const V = 0x76;

function setup(options = {}) {
    const keyboard = new FakeKeyboard();
    const seat = fakeSeat(keyboard);
    const clock = new FakeClock();
    const shell = fakeShell(options);
    const paster = new Paster({seat, clock, focusWindow: () => shell.focused, shell});
    return {keyboard, seat, clock, shell, paster};
}

const editor = {id: 'editor'};
const term = {id: 'term'};

await atest('rememberTarget is the focused window', () => {
    const {paster} = setup({focused: editor});
    eq(paster.rememberTarget(), editor);
});

await atest('Shift+Insert into an ordinary app', async () => {
    const {paster, keyboard, seat} = setup({focused: editor, appIds: {editor: 'org.gnome.TextEditor.desktop'}});
    eq(await paster.pasteToTarget(editor), true);
    eq(keyboard.events, [['press', SHIFT], ['press', INSERT], ['release', INSERT], ['release', SHIFT]]);
    eq(seat.created, 1);
    await paster.pasteToTarget(editor);
    eq(seat.created, 1, 'the virtual keyboard is made once');
});

await atest('Ctrl+Shift+Insert into a terminal by app key or by input purpose', async () => {
    const byKey = setup({focused: term, appIds: {term: 'org.gnome.Ptyxis.desktop'}});
    await byKey.paster.pasteToTarget(term);
    eq(byKey.keyboard.events, [['press', CTRL], ['press', SHIFT], ['press', INSERT], ['release', INSERT],
        ['release', SHIFT], ['release', CTRL]]);
    const byPurpose = setup({focused: editor, terminal: true});
    await byPurpose.paster.pasteToTarget(editor);
    eq(byPurpose.keyboard.events[0], ['press', CTRL]);
});

await atest('waits 15 ms steps until modifiers are released', async () => {
    const {paster, clock, keyboard} = setup({focused: editor, masks: [4, 4, 1 << 26, 0]});
    await paster.pasteToTarget(editor);
    eq(clock.sleeps, [MODIFIER_POLL_MS, MODIFIER_POLL_MS, MODIFIER_POLL_MS]);
    eq(keyboard.events.length, 4);
});

await atest('gives up waiting after 100 polls and pastes anyway', async () => {
    const {paster, clock, keyboard} = setup({focused: editor, masks: [4]});
    eq(await paster.waitForModifiersReleased(), false);
    eq(clock.sleeps.length, MODIFIER_POLL_LIMIT);
    eq(MODIFIER_POLL_LIMIT, 100);
    await paster.pasteToTarget(editor);
    eq(keyboard.events.length, 4);
});

await atest('a target that lost focus is activated and given 120 ms', async () => {
    const {paster, shell, clock} = setup({focused: term});
    await paster.pasteToTarget(editor);
    eq(shell.calls[0], ['activate', 'editor']);
    eq(clock.sleeps[0], FOCUS_SETTLE_MS);
    eq(FOCUS_SETTLE_MS, 120);
});

await atest('a closed target rings the bell and types nothing', async () => {
    const {paster, shell, keyboard} = setup({focused: editor, alive: () => false});
    eq(await paster.pasteToTarget(editor), false);
    eq(shell.calls, [['bell']]);
    eq(keyboard.events, []);
    const none = setup({focused: null});
    eq(await none.paster.pasteToTarget(null), false);
    eq(none.shell.calls, [['bell']]);
});

await atest('history paste: write, 120 ms, then the keys', async () => {
    const {paster, shell, clock, keyboard} = setup({focused: editor});
    const payload = {kind: 'text', text: 'x'};
    eq(await paster.pasteFromHistory(editor, payload), true);
    eq(shell.calls[0], ['write', payload]);
    eq(clock.sleeps[0], FOCUS_SETTLE_MS);
    eq(keyboard.events.length, 4);
});

await atest('history paste: a failed write rings and types nothing', async () => {
    const {paster, shell, keyboard} = setup({focused: editor, writeOk: false});
    eq(await paster.pasteFromHistory(editor, {kind: 'image', path: '/gone.png'}), false);
    eq(shell.calls.map(c => c[0]), ['write', 'bell']);
    eq(keyboard.events, []);
});

await atest('history paste without a target leaves the content on the clipboard', async () => {
    const {paster, shell, keyboard} = setup({focused: null});
    eq(await paster.pasteFromHistory(null, {kind: 'text', text: 'x'}), false);
    eq(shell.calls.map(c => c[0]), ['write', 'bell']);
    eq(keyboard.events, []);
});

await atest('sendAccelerator presses modifiers in order and releases them in reverse', () => {
    const {paster, keyboard} = setup({focused: editor});
    ok(paster.sendAccelerator('<Control><Alt><Shift>v'));
    eq(keyboard.events, [['press', CTRL], ['press', SHIFT], ['press', ALT], ['press', V], ['release', V],
        ['release', ALT], ['release', SHIFT], ['release', CTRL]]);
    ok(!paster.sendAccelerator('<Bogus>v'));
});

await atest('focus moving away during the modifier wait aborts with the bell', async () => {
    const {paster, shell, keyboard} = setup({focused: editor});
    shell.pointerMask = () => {
        shell.focused = term;
        return 0;
    };
    eq(await paster.pasteToTarget(editor), false);
    eq(shell.calls, [['bell']]);
    eq(keyboard.events, []);
});

await atest('a target that closes during the wait aborts with the bell', async () => {
    let open = true;
    const {paster, shell, keyboard} = setup({focused: editor, alive: () => open, masks: [4, 0]});
    const poll = shell.pointerMask;
    shell.pointerMask = () => {
        open = false;
        return poll();
    };
    eq(await paster.pasteToTarget(editor), false);
    eq(shell.calls, [['bell']]);
    eq(keyboard.events, []);
});

await atest('an activation that does not take focus types nothing', async () => {
    const {paster, shell, keyboard} = setup({focused: term});
    shell.activate = win => shell.calls.push(['activate', win.id]);
    eq(await paster.pasteToTarget(editor), false);
    eq(shell.calls, [['activate', 'editor'], ['bell']]);
    eq(keyboard.events, []);
});

await atest('history paste: another owner before typing aborts', async () => {
    for (const other of [{id: 'password-manager'}, null]) {
        const {paster, shell, keyboard} = setup({focused: editor});
        shell.pointerMask = () => {
            shell.setOwner(other);
            return 0;
        };
        eq(await paster.pasteFromHistory(editor, {kind: 'text', text: 'x'}), false);
        eq(shell.calls.map(c => c[0]), ['write', 'bell']);
        eq(keyboard.events, []);
    }
});

await atest('nothing happens after destroy', async () => {
    const {paster, keyboard} = setup({focused: editor});
    paster.destroy();
    eq(await paster.pasteToTarget(editor), false);
    eq(paster.sendAccelerator('<Control>v'), false);
    eq(keyboard.events, []);
});

const bytes = text => new TextEncoder().encode(text);
const firefox = {id: 'firefox'};

/** A FakeClock whose sleeps can change the world (e.g. another copy). */
class HookClock extends FakeClock {
    sleep(ms) {
        this.onSleep?.(ms);
        return super.sleep(ms);
    }
}

function plainSetup(options = {}) {
    const keyboard = new FakeKeyboard();
    const clock = new HookClock();
    const shell = fakeShell({focused: editor, appIds: {editor: 'org.gnome.TextEditor', firefox: 'firefox'},
        ...options});
    const paster = new Paster({seat: fakeSeat(keyboard), clock, focusWindow: () => shell.focused, shell});
    return {keyboard, clock, shell, paster};
}

const writes = shell => shell.calls.filter(c => c[0] === 'write').map(c => c[1]);

await atest('native rule: suspend the binding, type the app accelerator, re-add 150 ms after', async () => {
    const {paster, shell, keyboard} = plainSetup({focused: firefox});
    await paster.pastePlain([{app: 'firefox', mode: 'native', accel: '<Control><Shift>v'}]);
    eq(shell.calls.filter(c => c[0] === 'suspend'),
        [['suspend', PASTE_PLAIN_KEY, 5000], ['suspend', PASTE_PLAIN_KEY, NATIVE_REBIND_MS]]);
    eq(NATIVE_REBIND_MS, 150);
    eq(keyboard.events, [['press', CTRL], ['press', SHIFT], ['press', V], ['release', V], ['release', SHIFT],
        ['release', CTRL]]);
    eq(writes(shell), [], 'the clipboard never changes');
});

await atest('native rule with another bound shortcut needs no suspend', async () => {
    const {paster, shell, keyboard} = plainSetup({focused: firefox, shortcut: '<Super>p'});
    await paster.pastePlain([{app: 'firefox', mode: 'native', accel: '<Control><Shift>v'}]);
    eq(shell.calls.filter(c => c[0] === 'suspend'), []);
    eq(keyboard.events.length, 6);
});

await atest('generic (S): snapshot every MIME, paste plain text, restore after 500 ms', async () => {
    const {paster, shell, keyboard, clock} = plainSetup({
        mimes: ['text/html', 'text/plain;charset=utf-8', 'TARGETS'],
        reads: {'text/plain;charset=utf-8': bytes('Hello'), 'text/html': bytes('<b>Hello</b>')},
    });
    await paster.pastePlain([]);
    const w = writes(shell);
    eq(w[0], {kind: 'text', text: 'Hello'});
    eq(keyboard.events, [['press', SHIFT], ['press', INSERT], ['release', INSERT], ['release', SHIFT]]);
    ok(clock.sleeps.includes(RESTORE_DELAY_MS));
    eq(RESTORE_DELAY_MS, 500);
    eq(w[1].kind, 'snapshot');
    eq(w[1].entries.map(e => e.mime), ['text/html', 'text/plain;charset=utf-8']);
    ok(w[1].entries[0].bytes instanceof GLib.Bytes);
    eq(w[1].entries[1].bytes.get_size(), 5);
    ok(!shell.calls.some(c => c[0] === 'read' && c[1] === 'TARGETS'), 'X11 meta targets are not read');
});

await atest('generic: no restore when something else was copied meanwhile', async () => {
    const {paster, shell, clock} = plainSetup({mimes: ['text/plain;charset=utf-8'],
        reads: {'text/plain;charset=utf-8': bytes('x')}});
    clock.onSleep = ms => {
        if (ms === RESTORE_DELAY_MS)
            shell.setOwner({id: 'someone-else'});
    };
    await paster.pastePlain([]);
    eq(writes(shell).length, 1);
});

await atest('generic (F): only the original text comes back', async () => {
    const {paster, shell} = plainSetup({multiMime: false, mimes: ['text/html', 'text/plain;charset=utf-8'],
        reads: {'text/plain;charset=utf-8': bytes('Orig'), 'text/html': bytes('<i>Orig</i>')}});
    await paster.pastePlain([]);
    eq(writes(shell), [{kind: 'text', text: 'Orig'}, {kind: 'text', text: 'Orig'}]);
});

await atest('an unreadable MIME cancels the whole paste (S)', async () => {
    const {paster, shell, keyboard} = plainSetup({mimes: ['text/plain;charset=utf-8', 'image/png'],
        reads: {'text/plain;charset=utf-8': bytes('x')}});
    await paster.pastePlain([]);
    eq(writes(shell), []);
    eq(keyboard.events, []);
    ok(shell.calls.some(c => c[0] === 'bell'));
});

await atest('concealed and file copies paste as they are', async () => {
    for (const mimes of [['x-kde-passwordManagerHint', 'text/plain;charset=utf-8'],
        ['x-special/gnome-copied-files', 'text/uri-list']]) {
        const {paster, shell, keyboard} = plainSetup({mimes, reads: {'text/plain;charset=utf-8': bytes('secret')}});
        await paster.pastePlain([]);
        eq(writes(shell), []);
        eq(keyboard.events.length, 4);
    }
});

await atest('an image whose text is only its file name pastes as it is', async () => {
    const {paster, shell, keyboard} = plainSetup({mimes: ['image/png', 'text/plain;charset=utf-8'],
        reads: {'text/plain;charset=utf-8': bytes('photo.png'), 'image/png': bytes('PNG')}});
    await paster.pastePlain([]);
    eq(writes(shell), []);
    eq(keyboard.events.length, 4);
});

await atest('an image with HTML text pastes the text', async () => {
    const {paster, shell} = plainSetup({mimes: ['image/png', 'text/html', 'text/plain;charset=utf-8'],
        reads: {'text/plain;charset=utf-8': bytes('Caption'), 'text/html': bytes('<p>Caption</p>'),
            'image/png': bytes('PNG')}});
    await paster.pastePlain([]);
    eq(writes(shell)[0], {kind: 'text', text: 'Caption'});
});

await atest('HTML without a text MIME is converted', async () => {
    const {paster, shell} = plainSetup({mimes: ['text/html'],
        reads: {'text/html': bytes('<p>One</p><p>Two &amp; three</p>')}});
    await paster.pastePlain([]);
    eq(writes(shell)[0], {kind: 'text', text: 'One\nTwo & three'});
});

await atest('no target rings; a second press while busy is ignored', async () => {
    const none = plainSetup({focused: null});
    await none.paster.pastePlain([]);
    eq(none.shell.calls, [['bell']]);
    const {paster, shell} = plainSetup({mimes: ['text/plain;charset=utf-8'],
        reads: {'text/plain;charset=utf-8': bytes('x')}});
    const first = paster.pastePlain([]);
    const second = paster.pastePlain([]);
    await Promise.all([first, second]);
    eq(writes(shell).map(p => p.kind), ['text', 'snapshot'], 'one temporary write and one restore');
});

// The Task 9 fix-round contract (focus and owner checked right before typing)
// holds for plain pastes too.
await atest('native rule: focus moving away during the wait types nothing and still re-adds', async () => {
    const {paster, shell, keyboard} = plainSetup({focused: firefox});
    shell.pointerMask = () => {
        shell.focused = editor;
        return 0;
    };
    await paster.pastePlain([{app: 'firefox', mode: 'native', accel: '<Control><Shift>v'}]);
    eq(keyboard.events, []);
    ok(shell.calls.some(c => c[0] === 'bell'));
    eq(shell.calls.filter(c => c[0] === 'suspend').map(c => c[2]), [5000, NATIVE_REBIND_MS]);
});

await atest('generic: another owner before typing types nothing and does not restore', async () => {
    const {paster, shell, keyboard} = plainSetup({mimes: ['text/plain;charset=utf-8'],
        reads: {'text/plain;charset=utf-8': bytes('x')}});
    shell.pointerMask = () => {
        shell.setOwner({id: 'someone-else'});
        return 0;
    };
    await paster.pastePlain([]);
    eq(keyboard.events, []);
    ok(shell.calls.some(c => c[0] === 'bell'));
    eq(writes(shell).length, 1);
});

if (failures > 0) {
    printerr(`${failures} test(s) failed`);
    System.exit(1);
}
