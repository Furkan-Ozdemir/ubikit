// SPDX-License-Identifier: GPL-3.0-or-later
// Paster timing with a fake clock, keyboard and pointer (spec §6.4, §22.4).
// Run: gjs -m tests/extension/paster.test.js
import System from 'system';

import {FOCUS_SETTLE_MS, MODIFIER_POLL_LIMIT, MODIFIER_POLL_MS, Paster}
    from '../../extension/ubikit@furkan.github.io/clipboard/paster.js';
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

if (failures > 0) {
    printerr(`${failures} test(s) failed`);
    System.exit(1);
}
