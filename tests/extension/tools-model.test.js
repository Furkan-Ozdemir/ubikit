// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab model (spec §16.3, §16.4, §16.6). Run: gjs -m tests/extension/tools-model.test.js
import {clipboardCardModel, latestLabel, TOOL_CARDS, urlStatus, visibleToolCards}
    from '../../extension/ubikit@furkan.github.io/panel/tools-model.js';
import {done, eq, test} from './harness.js';

const all = new Set(['clipboard_history', 'url_cleaner', 'shelf']);

test('fixed card order: clipboard, URL, shelf', () => eq(TOOL_CARDS, ['clipboard', 'url', 'shelf']));

test('cards need the feature installed and, except the shelf, show_in_panel', () => {
    const states = new Map([
        ['clipboard_history', {status: 'running', show_in_panel: true}],
        ['url_cleaner', {status: 'running', show_in_panel: true}],
        ['shelf', {status: 'running'}],
    ]);
    eq(visibleToolCards(states, all), ['clipboard', 'url', 'shelf']);
    states.set('url_cleaner', {status: 'running', show_in_panel: false});
    eq(visibleToolCards(states, all), ['clipboard', 'shelf']);
    eq(visibleToolCards(states, new Set(['url_cleaner'])), []);
    states.set('clipboard_history', {status: 'stopped'});
    eq(visibleToolCards(states, all), ['shelf']);
    eq(visibleToolCards(new Map(), new Set()), []);
});

test('URL card status follows the clean outcome', () => {
    eq(urlStatus(null), {kind: 'none', text: null, removed: []});
    eq(urlStatus({outcome: 'not_a_url', changed: false, removed: []}), {kind: 'invalid', text: null, removed: []});
    eq(urlStatus({outcome: 'unchanged', changed: false, removed: []}), {kind: 'unchanged', text: null, removed: []});
    eq(urlStatus({outcome: 'removed', changed: true, text: 'https://a.example/', removed: ['utm_source', 'fbclid']}),
        {kind: 'cleaned', text: 'https://a.example/', removed: ['utm_source', 'fbclid']});
    eq(urlStatus({outcome: 'rewritten', changed: true, text: 'https://b.example/?q=1', removed: ['si']}).kind,
        'cleaned');
});

test('latest copy label only while the history runs and has one', () => {
    eq(latestLabel(new Map([['clipboard_history', {status: 'running', latest: {kind: 'text', label: 'Merhaba…'}}]])),
        'Merhaba…');
    eq(latestLabel(new Map([['clipboard_history', {status: 'running', latest: null}]])), null);
    eq(latestLabel(new Map([['clipboard_history', {status: 'stopped', latest: {kind: 'text', label: 'x'}}]])), null);
    eq(latestLabel(new Map()), null);
});

test('clipboard card model: switch, shortcut hint, counts', () => {
    eq(clipboardCardModel({status: 'running', recording: true, shortcut_enabled: true, shortcut: '<Super>v',
        counts: {pinned: 2, recent: 37}, rev: 4}),
    {running: true, recording: true, shortcut: 'Super+V', pinned: 2, recent: 37, rev: 4});
    eq(clipboardCardModel({status: 'running', recording: false, shortcut_enabled: false, shortcut: ['<Super>v'],
        counts: {pinned: 0, recent: 0}, rev: 0}).shortcut, null);
    eq(clipboardCardModel(null), {running: false, recording: false, shortcut: null, pinned: 0, recent: 0, rev: null});
});

done();
