// SPDX-License-Identifier: GPL-3.0-or-later
// Pure model of the quick window (spec §16.2). Run: gjs -m tests/extension/quick-model.test.js
import * as Q from '../../extension/ubikit@furkan.github.io/history/quick-model.js';
import {done, eq, ok, test} from './harness.js';

const base = {key: '', ctrl: false, alt: false, shift: false, navigatedWithArrows: false, hasSelection: false,
    searchEmpty: true, preedit: false};
const act = e => Q.keyAction({...base, ...e});

test('arrows and Ctrl+P/N move the highlight', () => {
    eq(act({key: 'Up'}), {action: 'up'});
    eq(act({key: 'Down'}), {action: 'down'});
    eq(act({key: 'p', ctrl: true}), {action: 'up'});
    eq(act({key: 'n', ctrl: true}), {action: 'down'});
    eq(act({key: 'p'}), null, 'a bare p goes to the search field');
});

test('Return pastes, Shift+Return copies, Ctrl+Return toggles the pile', () => {
    eq(act({key: 'Return'}), {action: 'paste'});
    eq(act({key: 'KP_Enter'}), {action: 'paste'});
    eq(act({key: 'Return', shift: true}), {action: 'copy'});
    eq(act({key: 'Return', ctrl: true}), {action: 'toggle-select'});
    eq(act({key: 'Return', alt: true}), null);
});

test('Ctrl+1…9 paste the nth visible item', () => {
    for (let n = 1; n <= 9; n++)
        eq(act({key: String(n), ctrl: true}), {action: 'paste-nth', index: n - 1});
    eq(act({key: '0', ctrl: true}), null);
    eq(act({key: '1'}), null);
});

test('Ctrl+C and Ctrl+A belong to the list only with a pile (Ctrl+A also with an empty search)', () => {
    eq(act({key: 'c', ctrl: true}), null);
    eq(act({key: 'c', ctrl: true, hasSelection: true}), {action: 'copy-selection'});
    eq(act({key: 'a', ctrl: true, searchEmpty: false}), null);
    eq(act({key: 'a', ctrl: true, searchEmpty: true}), {action: 'select-all'});
    eq(act({key: 'a', ctrl: true, searchEmpty: false, hasSelection: true}), {action: 'select-all'});
});

test('Alt+P pins, Alt+BackSpace deletes, Ctrl+BackSpace deletes only a pile', () => {
    eq(act({key: 'p', alt: true}), {action: 'pin'});
    eq(act({key: 'BackSpace', alt: true}), {action: 'delete'});
    eq(act({key: 'BackSpace', ctrl: true}), null);
    eq(act({key: 'BackSpace', ctrl: true, hasSelection: true}), {action: 'delete'});
    eq(act({key: 'BackSpace'}), null);
});

test('Space previews only after arrow navigation', () => {
    eq(act({key: 'space'}), null);
    eq(act({key: 'space', navigatedWithArrows: true}), {action: 'toggle-preview'});
    eq(act({key: 'space', navigatedWithArrows: true, shift: true}), null);
});

test('Escape clears the pile first, then closes; Menu opens the context menu', () => {
    eq(act({key: 'Escape', hasSelection: true}), {action: 'clear-selection'});
    eq(act({key: 'Escape'}), {action: 'close'});
    eq(act({key: 'Menu'}), {action: 'menu'});
});

test('input method preedit gets every key', () => {
    for (const key of ['Return', 'Escape', 'Up', 'space', 'BackSpace'])
        eq(act({key, preedit: true, alt: key === 'BackSpace'}), null);
});

test('range selection follows display order in both directions', () => {
    const ids = ['a', 'b', 'c', 'd'];
    eq(Q.rangeSelect(ids, 'b', 'd'), ['b', 'c', 'd']);
    eq(Q.rangeSelect(ids, 'd', 'b'), ['b', 'c', 'd']);
    eq(Q.rangeSelect(ids, 'zz', 'c'), ['c']);
    eq(Q.rangeSelect(ids, 'a', 'zz'), []);
});

test('Ctrl+n badges for the first nine items', () => {
    const ids = Array.from({length: 12}, (_x, i) => `i${i}`);
    const badges = Q.nthBadges(ids);
    eq(badges.size, 9);
    eq(badges.get('i0'), 'Ctrl+1');
    eq(badges.get('i8'), 'Ctrl+9');
    eq(badges.has('i9'), false);
});

test('time labels: today, yesterday, this week, older', () => {
    const now = Q.nowParts(new Date(2026, 9, 14, 15, 0));
    const at = (...a) => new Date(...a).getTime() / 1000;
    eq(Q.timeLabel(at(2026, 9, 14, 14, 5), now), {kind: 'time', h: 14, min: 5});
    eq(Q.timeLabel(at(2026, 9, 13, 23, 59), now), {kind: 'yesterday'});
    eq(Q.timeLabel(at(2026, 9, 9, 8, 0), now), {kind: 'weekday', weekday: new Date(2026, 9, 9).getDay()});
    eq(Q.timeLabel(at(2026, 9, 7, 8, 0), now), {kind: 'date', d: 7, m: 10});
    eq(Q.timeLabel(at(2026, 9, 15, 1, 0), now).kind, 'time', 'a clock skew into tomorrow still shows the time');
});

test('sections: pinned then recent, only non-empty; none while searching', () => {
    const items = [{id: 'p', pinned: true}, {id: 'r1', pinned: false}, {id: 'r2', pinned: false}];
    eq(Q.sections(items, false).map(s => [s.title, s.items.map(i => i.id)]), [['pinned', ['p']], ['recent', ['r1', 'r2']]]);
    eq(Q.sections(items.slice(1), false).map(s => s.title), ['recent']);
    eq(Q.sections(items, true).map(s => [s.title, s.items.length]), [[null, 3]]);
    eq(Q.sections([], true), []);
    eq(Q.sections([], false), []);
});

test('window size: defaults, minimums, preview extra, stored size', () => {
    eq(Q.windowSize({width: 0, height: 0}, false), {width: 560, height: 420});
    eq(Q.windowSize(null, false), {width: 560, height: 420});
    eq(Q.windowSize({width: 800, height: 500}, true), {width: 1080, height: 580});
    eq(Q.windowSize({width: 100, height: 5000}, false), {width: 560, height: 420});
    eq(Q.storedSize({width: 1080, height: 580}, true), {width: 800, height: 500});
    eq(Q.storedSize({width: 300, height: 100}, false), {width: 560, height: 300});
    eq(Q.storedSize({width: 9000, height: 9000}, false), {width: 4096, height: 4096});
});

test('placement: centered, at least 54 px from the top, shrunk to the work area', () => {
    const area = {x: 0, y: 32, width: 1920, height: 1048};
    eq(Q.placeWindow(area, {width: 560, height: 420}), {x: 680, y: 346, width: 560, height: 420});
    eq(Q.placeWindow(area, {width: 560, height: 1040}).y, 86);
    eq(Q.placeWindow({x: 1920, y: 0, width: 800, height: 600}, {width: 1080, height: 580}),
        {x: 1920, y: 54, width: 800, height: 546});
});

test('next page five rows before the end', () => {
    ok(Q.shouldLoadMore({index: 45, loaded: 50, total: 120}));
    ok(!Q.shouldLoadMore({index: 44, loaded: 50, total: 120}));
    ok(!Q.shouldLoadMore({index: 49, loaded: 50, total: 50}));
    eq(Q.PAGE_SIZE, 50);
});

test('highlight moves and stops at the ends', () => {
    const ids = ['a', 'b', 'c'];
    eq(Q.moveHighlight(ids, 'b', 1), 'c');
    eq(Q.moveHighlight(ids, 'c', 1), 'c');
    eq(Q.moveHighlight(ids, 'a', -1), 'a');
    eq(Q.moveHighlight(ids, 'gone', 1), 'a');
    eq(Q.moveHighlight([], null, 1), null);
});

test('match segments become escaped Pango markup', () => {
    eq(Q.segmentsMarkup([{t: 'a<b', m: false}, {t: '&c', m: true}]),
        'a&lt;b<span background="#3584e4" bgalpha="30%"><b>&amp;c</b></span>');
    eq(Q.segmentsMarkup([{t: '"\'', m: false}]), '&quot;&#39;');
});

test('batch payloads: F drops the HTML and reports skipped images', () => {
    const withImages = {kind: 'batch', text: 't', html: '<p>t</p>', skipped_images: 0};
    eq(Q.batchImagesSkipped(withImages, true), false);
    eq(Q.batchImagesSkipped(withImages, false), true);
    eq(Q.batchImagesSkipped({kind: 'batch', text: 't', html: null, skipped_images: 2}, true), true);
    eq(Q.batchImagesSkipped({kind: 'batch', text: 't', html: null, skipped_images: 0}, false), false);
    eq(Q.batchImagesSkipped({kind: 'text', text: 't'}, false), false);
    eq(Q.payloadForWrite(withImages, false), {kind: 'batch', text: 't', html: null, skipped_images: 0});
    eq(Q.payloadForWrite(withImages, true), withImages);
});

test('stored app ids find their case-sensitive desktop id', () => {
    const ids = ['org.gnome.TextEditor.desktop', 'firefox_firefox.desktop', 'org.gnome.texteditor.desktop.bak'];
    eq(Q.matchDesktopId('org.gnome.texteditor', ids), 'org.gnome.TextEditor.desktop');
    eq(Q.matchDesktopId('org.gnome.texteditor.desktop', ids), 'org.gnome.TextEditor.desktop');
    eq(Q.matchDesktopId('firefox_firefox', ids), 'firefox_firefox.desktop');
    eq(Q.matchDesktopId('org.gnome.TextEditor', ['org.gnome.texteditor.desktop', 'org.gnome.TextEditor.desktop']),
        'org.gnome.TextEditor.desktop');
    eq(Q.matchDesktopId('gimp', ids), null);
    eq(Q.matchDesktopId('', ids), null);
    eq(Q.matchDesktopId(null, ids), null);
});

done();
