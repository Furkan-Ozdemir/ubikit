// SPDX-License-Identifier: GPL-3.0-or-later
// Keybinding model of the shortcut manager (spec §16.1). Run: gjs -m tests/extension/shortcuts.test.js
import {actionModeFlags, activationOf, KEYBINDINGS, wantedKeybindings}
    from '../../extension/ubikit@furkan.github.io/panel/model.js';
import {done, eq, test} from './harness.js';

test('clipboard shortcuts and their action modes', () => {
    const byFeature = Object.fromEntries(KEYBINDINGS.map(k => [k.feature, k]));
    eq(byFeature.clipboard_history, {feature: 'clipboard_history', key: 'ubikit-clipboard-history-shortcut',
        schema: 'io.github.furkan.Ubikit.clipboard-history', modes: ['NORMAL', 'OVERVIEW']});
    eq(byFeature.paste_plain, {feature: 'paste_plain', key: 'ubikit-paste-plain-shortcut',
        schema: 'io.github.furkan.Ubikit.paste-plain', modes: ['NORMAL']});
    eq(byFeature.shelf, {feature: 'shelf', key: 'ubikit-shelf-shortcut', schema: 'io.github.furkan.Ubikit.shelf',
        modes: ['NORMAL', 'OVERVIEW']});
    eq(byFeature.mic_mute.modes, ['NORMAL', 'OVERVIEW', 'POPUP']);
    eq(byFeature.sound_output_switcher.modes, ['NORMAL', 'OVERVIEW', 'POPUP']);
});

test('shortcut_ready gates a binding; a missing field counts as ready', () => {
    const states = new Map([
        ['clipboard_history', {status: 'running', shortcut_enabled: true, shortcut_ready: false}],
        ['paste_plain', {status: 'running', shortcut_enabled: true, shortcut_ready: true}],
        ['shelf', {status: 'running', shortcut_enabled: false, shortcut_ready: true}],
        ['mic_mute', {status: 'running', shortcut_enabled: true}],
    ]);
    eq(wantedKeybindings(states).map(k => k.feature), ['mic_mute', 'paste_plain']);
    states.set('clipboard_history', {status: 'running', shortcut_enabled: true, shortcut_ready: true});
    eq(wantedKeybindings(states).map(k => k.feature), ['mic_mute', 'clipboard_history', 'paste_plain']);
    states.set('clipboard_history', {status: 'stopped', shortcut_enabled: true, shortcut_ready: true});
    eq(wantedKeybindings(states).map(k => k.feature), ['mic_mute', 'paste_plain']);
});

test('the scratchpad shortcut: its key, modes and activation (spec §14.1)', () => {
    eq(KEYBINDINGS.find(k => k.feature === 'scratchpad'), {feature: 'scratchpad', key: 'ubikit-scratchpad-shortcut',
        schema: 'io.github.furkan.Ubikit.scratchpad', modes: ['NORMAL', 'OVERVIEW']});
    eq(activationOf('scratchpad'), 'scratchpad');
});

test('the scratchpad shortcut is bound only while it is switched on', () => {
    const states = new Map([['scratchpad', {status: 'running', shortcut_enabled: false, shortcut_ready: true}]]);
    eq(wantedKeybindings(states).map(k => k.feature), []);
    states.set('scratchpad', {status: 'running', shortcut_enabled: true, shortcut_ready: true});
    eq(wantedKeybindings(states).map(k => k.feature), ['scratchpad']);
    states.set('scratchpad', {status: 'stopped', shortcut_enabled: true, shortcut_ready: true});
    eq(wantedKeybindings(states).map(k => k.feature), []);
});

test('the quick panel shortcut: its key, modes and activation (spec §14.1)', () => {
    eq(KEYBINDINGS.find(k => k.feature === 'quick_launcher'), {feature: 'quick_launcher',
        key: 'ubikit-quick-launcher-shortcut', schema: 'io.github.furkan.Ubikit.quick-launcher',
        modes: ['NORMAL', 'OVERVIEW']});
    eq(activationOf('quick_launcher'), 'launcher');
});

test('the quick panel shortcut is bound by default and only while it is switched on', () => {
    // The daemon's default state (spec §13.1): shortcut-enabled is true.
    const states = new Map([['quick_launcher', {status: 'running', shortcut_enabled: true, shortcut_ready: true,
        shortcut: '<Control><Super>v'}]]);
    eq(wantedKeybindings(states).map(k => k.feature), ['quick_launcher']);
    states.set('quick_launcher', {status: 'running', shortcut_enabled: false, shortcut_ready: true});
    eq(wantedKeybindings(states).map(k => k.feature), []);
    states.set('quick_launcher', {status: 'stopped', shortcut_enabled: true, shortcut_ready: true});
    eq(wantedKeybindings(states).map(k => k.feature), []);
});

test('action modes combine into Shell.ActionMode flags', () => {
    const table = {NORMAL: 1, OVERVIEW: 2, POPUP: 8};
    eq(actionModeFlags(['NORMAL', 'OVERVIEW'], table), 3);
    eq(actionModeFlags(['NORMAL'], table), 1);
    eq(actionModeFlags(['NORMAL', 'OVERVIEW', 'POPUP'], table), 11);
});

test('each feature activates its own handler', () => {
    eq(['mic_mute', 'sound_output_switcher', 'clipboard_history', 'paste_plain', 'shelf', 'x'].map(activationOf),
        ['mic', 'switcher', 'quick-window', 'paste-plain', 'shelf', null]);
});

done();
