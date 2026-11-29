// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab model (spec §16.3, §16.4, §16.6). Run: gjs -m tests/extension/tools-model.test.js
import {CARD_MAX_ROWS, cardFetchRange, clipboardCardModel, latestLabel, planRows, rowSignature, TOOL_CARDS, urlStatus,
    visibleToolCards}
    from '../../extension/ubikit@furkan.github.io/panel/tools-model.js';
import {done, eq, ok, test} from './harness.js';

const all = new Set(['clipboard_history', 'url_cleaner', 'shelf']);

test('fixed card order: the Phase 6 cards, then the Phase 8 ones (D43)', () => {
    eq(TOOL_CARDS.slice(0, 6), ['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher']);
    eq(TOOL_CARDS[TOOL_CARDS.length - 1], 'ports');
    eq(TOOL_CARDS[TOOL_CARDS.length - 2], 'updates', 'updates comes right before ports');
});

test('the updates card needs app_updates installed and show_in_panel', () => {
    const states = new Map([['app_updates', {status: 'running', show_in_panel: true}],
        ['port_manager', {status: 'running', show_in_panel: true}]]);
    eq(visibleToolCards(states, new Set(['app_updates', 'port_manager'])), ['updates', 'ports']);
    eq(visibleToolCards(states, new Set(['port_manager'])), ['ports']);
    states.set('app_updates', {status: 'running', show_in_panel: false});
    eq(visibleToolCards(states, new Set(['app_updates'])), []);
});

test('the ports card needs port_manager installed and show_in_panel', () => {
    const states = new Map([['port_manager', {status: 'running', show_in_panel: true}]]);
    eq(visibleToolCards(states, new Set(['port_manager'])), ['ports']);
    eq(visibleToolCards(states, new Set()), []);
    states.set('port_manager', {status: 'running', show_in_panel: false});
    eq(visibleToolCards(states, new Set(['port_manager'])), []);
});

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

test('the cleaning card needs cleaning_mode installed and show_in_panel', () => {
    const states = new Map([['cleaning_mode', {status: 'running', show_in_panel: true}]]);
    eq(visibleToolCards(states, new Set(['cleaning_mode'])), ['cleaning']);
    eq(visibleToolCards(states, new Set()), []);
    states.set('cleaning_mode', {status: 'running', show_in_panel: false});
    eq(visibleToolCards(states, new Set(['cleaning_mode'])), []);
});

test('the scratchpad and quick panel cards follow their features', () => {
    const ids = new Set(['scratchpad', 'quick_launcher']);
    const states = new Map([
        ['scratchpad', {status: 'running', show_in_panel: true}],
        ['quick_launcher', {status: 'running', show_in_panel: true}],
    ]);
    eq(visibleToolCards(states, ids), ['scratchpad', 'launcher']);
    states.set('quick_launcher', {status: 'running', show_in_panel: false});
    eq(visibleToolCards(states, ids), ['scratchpad']);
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
    eq(latestLabel(new Map([['clipboard_history',
        {status: 'running', topbar_preview: false, latest: {kind: 'text', label: 'x'}}]])), null);
});

test('clipboard card model: switch, shortcut hint, counts', () => {
    eq(clipboardCardModel({status: 'running', recording: true, shortcut_enabled: true, shortcut: '<Super>v',
        counts: {pinned: 2, recent: 37}, rev: 4}),
    {running: true, recording: true, shortcut: 'Super+V', pinned: 2, recent: 37, rev: 4});
    eq(clipboardCardModel({status: 'running', recording: false, shortcut_enabled: false, shortcut: ['<Super>v'],
        counts: {pinned: 0, recent: 0}, rev: 0}).shortcut, null);
    eq(clipboardCardModel(null), {running: false, recording: false, shortcut: null, pinned: 0, recent: 0, rev: null});
});

test('card paging: a refetch keeps what is loaded, pages stop at the daemon cap', () => {
    eq(CARD_MAX_ROWS, 200);
    eq(cardFetchRange(true, 0, 0), {offset: 0, limit: 30});
    eq(cardFetchRange(true, 90, 500), {offset: 0, limit: 90});
    eq(cardFetchRange(true, 500, 900), {offset: 0, limit: 200});
    eq(cardFetchRange(false, 30, 100), {offset: 30, limit: 30});
    eq(cardFetchRange(false, 90, 100), {offset: 90, limit: 10});
    eq(cardFetchRange(false, 100, 100), null);
    eq(cardFetchRange(false, 180, 900), {offset: 180, limit: 20});
    eq(cardFetchRange(false, 200, 900), null);
});

test('row signature changes only with what the row shows', () => {
    const a = {id: 'a', kind: 'text', pinned: false, copied_at: 1, preview: [{t: 'x', m: false}], app_id: 'p'};
    eq(rowSignature(a, false), rowSignature({...a, app_id: 'q', lines: 3}, false));
    ok(rowSignature(a, false) !== rowSignature(a, true));
    ok(rowSignature(a, false) !== rowSignature({...a, pinned: true}, false));
    ok(rowSignature(a, false) !== rowSignature({...a, preview: [{t: 'x', m: true}]}, false));
    const img = {id: 'b', kind: 'image', pinned: false, copied_at: 1, image: {thumb: '/t', width: 2, height: 3}};
    ok(rowSignature(img, false) !== rowSignature({...img, image: {thumb: '/t', width: 4, height: 3}}, false));
    const files = {id: 'c', kind: 'files', pinned: false, copied_at: 1, files: {count: 1, names: ['r.pdf'], missing: 0}};
    ok(rowSignature(files, false) !== rowSignature({...files, files: {count: 1, names: ['s.pdf'], missing: 0}}, false));
});

test('row plan: unchanged lists do nothing, others patch only what changed', () => {
    const r = (id, sig = id) => ({id, sig});
    eq(planRows([r('a'), r('b')], [r('a'), r('b')]), {same: true, drop: [], rows: [{id: 'a', reuse: true}, {id: 'b', reuse: true}]});
    eq(planRows([], []).same, true);
    eq(planRows([r('a')], [r('a'), r('b'), r('c')]),
        {same: false, drop: [], rows: [{id: 'a', reuse: true}, {id: 'b', reuse: false}, {id: 'c', reuse: false}]});
    eq(planRows([r('a'), r('b'), r('c')], [r('a'), r('c')]),
        {same: false, drop: ['b'], rows: [{id: 'a', reuse: true}, {id: 'c', reuse: true}]});
    eq(planRows([r('a'), r('b')], [r('a', 'a2'), r('b')]),
        {same: false, drop: ['a'], rows: [{id: 'a', reuse: false}, {id: 'b', reuse: true}]});
    eq(planRows([r('a'), r('b')], [r('b'), r('a')]),
        {same: false, drop: [], rows: [{id: 'b', reuse: true}, {id: 'a', reuse: true}]});
    eq(planRows([r('a')], []), {same: false, drop: ['a'], rows: []});
});

done();
