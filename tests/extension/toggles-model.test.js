// SPDX-License-Identifier: GPL-3.0-or-later
// Quick toggles feedback model (spec §8.3, §8.4). Run: gjs -m tests/extension/toggles-model.test.js
import {allHidden, FAIL_SHOW_MS, initialUi, noteResults, onCancel, onClick, onConfirm, onReply, ROW_IDS, rowModels}
    from '../../extension/ubikit@furkan.github.io/toggles/toggles-model.js';
import {done, eq, ok, test} from './harness.js';

const base = {status: 'running', show_empty_trash: true, show_eject_disks: true, show_hidden_files: true,
    hidden_files: false, trash: {available: true, count: 8, busy: false, last: null},
    eject: {candidates: 1, names: ['USB STICK'], busy: false, last: null}};

test('constants', () => {
    eq(FAIL_SHOW_MS, 2400);
    eq(ROW_IDS, ['trash', 'eject', 'hidden']);
    eq(initialUi(), {confirm: null, pending: {}, seen: {}});
});

test('rows, titles and subtitles follow the state', () => {
    const rows = rowModels(base, initialUi(), 0);
    eq(rows.map(r => r.id), ['trash', 'eject', 'hidden']);
    eq(rows[0].subtitle, {kind: 'items', count: 8}); ok(rows[0].sensitive);
    eq(rows[1].subtitle, {kind: 'disks', count: 1});
    eq([rows[2].title, rows[2].icon], ['show-hidden', 'view-reveal-symbolic']);
    const shown = rowModels({...base, hidden_files: true}, initialUi(), 0)[2];
    eq([shown.title, shown.icon], ['hide-hidden', 'view-conceal-symbolic']);
});

test('row titles and icons of the Trash and the disks', () => {
    const rows = rowModels(base, initialUi(), 0);
    eq([rows[0].title, rows[0].icon], ['empty-trash', 'user-trash-symbolic']);
    eq([rows[1].title, rows[1].icon], ['eject-all', 'media-eject-symbolic']);
    eq([rows[2].subtitle, rows[2].sensitive, rows[2].confirming], [{kind: 'none'}, true, false]);
});

test('empty, unavailable and busy rows are insensitive', () => {
    const t = s => rowModels({...base, trash: {...base.trash, ...s}}, initialUi(), 0)[0];
    eq([t({count: 0}).subtitle.kind, t({count: 0}).sensitive], ['trash-empty', false]);
    eq([t({available: false}).subtitle.kind, t({available: false}).sensitive], ['trash-unavailable', false]);
    eq([t({busy: true}).subtitle.kind, t({busy: true}).sensitive], ['working', false]);
    const e = rowModels({...base, eject: {...base.eject, candidates: 0}}, initialUi(), 0)[1];
    eq([e.subtitle.kind, e.sensitive], ['no-disks', false]);
});

test('counts not read yet show nothing and are insensitive', () => {
    const rows = rowModels({...base, trash: {...base.trash, count: null},
        eject: {...base.eject, candidates: null}}, initialUi(), 0);
    eq([rows[0].subtitle, rows[0].sensitive], [{kind: 'none'}, false]);
    eq([rows[1].subtitle, rows[1].sensitive], [{kind: 'none'}, false]);
});

test('a feature that is not running has only insensitive rows', () => {
    eq(rowModels({...base, status: 'stopped'}, initialUi(), 0).map(r => r.sensitive), [false, false, false]);
    eq(onClick(initialUi(), 'hidden', {...base, status: 'stopped'}).call, null);
});

test('visibility follows show_* and all hidden is detected', () => {
    eq(rowModels({...base, show_eject_disks: false}, initialUi(), 0).map(r => r.id), ['trash', 'hidden']);
    ok(allHidden({...base, show_empty_trash: false, show_eject_disks: false, show_hidden_files: false}));
    ok(!allHidden({...base, show_empty_trash: false, show_eject_disks: false}));
});

test('the Trash asks first; cancel does nothing; running ignores clicks', () => {
    const {ui, call} = onClick(initialUi(), 'trash', base);
    eq(call, null); ok(rowModels(base, ui, 0)[0].confirming);
    eq(onConfirm(ui).call, {action: 'empty_trash', args: {confirmed: true}});
    eq(onCancel(ui).confirm, null);
    eq(onClick(initialUi(), 'trash', {...base, trash: {...base.trash, busy: true}}).call, null);
    eq(onClick(initialUi(), 'eject', base).call, {action: 'eject_all', args: {}});
    eq(onClick(initialUi(), 'hidden', base).call, {action: 'set_hidden_files', args: {value: true}});
    eq(onClick(initialUi(), 'hidden', {...base, hidden_files: true}).call,
        {action: 'set_hidden_files', args: {value: false}});
});

test('a sent action keeps its row working and insensitive until the reply', () => {
    const sent = onConfirm(onClick(initialUi(), 'trash', base).ui).ui;
    eq(sent.confirm, null);
    const row = rowModels(base, sent, 0)[0];
    eq([row.subtitle.kind, row.sensitive, row.confirming], ['working', false, false]);
    eq(onClick(sent, 'trash', base).call, null);
    const replied = onReply(sent, 'trash', true, 10);
    eq(rowModels(base, replied, 10)[0].subtitle.kind, 'items');
    const hidden = onClick(initialUi(), 'hidden', base).ui;
    eq(onClick(hidden, 'hidden', base).call, null);
    eq(rowModels(base, hidden, 0)[2].sensitive, false);
});

test('a refused call fails the row for 2.4 s without a detail', () => {
    const sent = onClick(initialUi(), 'eject', base).ui;
    const ui = onReply(sent, 'eject', false, 500);
    eq(rowModels(base, ui, 2899)[1].subtitle, {kind: 'failed', detail: null});
    eq(rowModels(base, ui, 2900)[1].subtitle.kind, 'disks');
    eq(rowModels(base, onReply(onClick(initialUi(), 'hidden', base).ui, 'hidden', false, 0), 1)[2].subtitle,
        {kind: 'failed', detail: null});
});

test('a failure shows for 2.4 s from when it is first seen, once', () => {
    const failed = {...base, trash: {...base.trash, last: {outcome: 'failed', message: '1 item in the Trash could not be removed.', at: 100}}};
    const ui = noteResults(initialUi(), failed, 1000);
    eq(rowModels(failed, ui, 3399)[0].subtitle, {kind: 'failed', detail: '1 item in the Trash could not be removed.'});
    eq(rowModels(failed, ui, 3400)[0].subtitle.kind, 'items');
    eq(rowModels(failed, noteResults(ui, failed, 9000), 9001)[0].subtitle.kind, 'items');
});

test('a newer failure shows again; a success clears it at once', () => {
    const at = (outcome, t) => ({...base, eject: {...base.eject, last: {outcome, message: 'Device is busy', at: t}}});
    const ui = noteResults(noteResults(initialUi(), at('failed', 1), 0), at('failed', 2), 5000);
    eq(rowModels(at('failed', 2), ui, 6000)[1].subtitle, {kind: 'failed', detail: 'Device is busy'});
    eq(rowModels(at('done', 3), noteResults(ui, at('done', 3), 6000), 6000)[1].subtitle.kind, 'disks');
    eq(rowModels(at('failed', 2), initialUi(), 0)[1].subtitle.kind, 'disks');
});

test('working wins over a failure, a failure over unavailable', () => {
    const failed = {...base, trash: {...base.trash, available: false, last: {outcome: 'failed', at: 7}}};
    const ui = noteResults(initialUi(), failed, 0);
    eq(rowModels(failed, ui, 1)[0].subtitle, {kind: 'failed', detail: null});
    eq(rowModels({...failed, trash: {...failed.trash, busy: true}}, ui, 1)[0].subtitle.kind, 'working');
});

test('a refused call shows the service reason', () => {
    const sent = onClick(initialUi(), 'eject', base).ui;
    const ui = onReply(sent, 'eject', false, 0, 'UDisks2 is not running');
    eq(rowModels(base, ui, 1)[1].subtitle, {kind: 'failed', detail: 'UDisks2 is not running'});
    const hidden = onReply(onClick(initialUi(), 'hidden', base).ui, 'hidden', false, 0,
        'Could not change the hidden files setting: denied');
    eq(rowModels(base, hidden, 2399)[2].subtitle,
        {kind: 'failed', detail: 'Could not change the hidden files setting: denied'});
    eq(rowModels(base, hidden, 2400)[2].subtitle, {kind: 'none'});
});

test('a failure is shown at most once in wall time, across views', () => {
    // `at` is UNIX seconds; the wall clock caps what is left of the 2.4 s.
    const failed = {...base, trash: {...base.trash, last: {outcome: 'failed', message: 'x', at: 1000}}};
    const later = noteResults(initialUi(), failed, 50000, 1001);
    eq(rowModels(failed, later, 51399)[0].subtitle, {kind: 'failed', detail: 'x'});
    eq(rowModels(failed, later, 51400)[0].subtitle.kind, 'items');
    const late = noteResults(initialUi(), failed, 50000, 1002.4);
    eq(rowModels(failed, late, 50000)[0].subtitle.kind, 'items');
    eq(rowModels(failed, noteResults(initialUi(), failed, 50000, 5000), 50000)[0].subtitle.kind, 'items');
    // A service clock ahead of ours never lengthens the 2.4 s.
    const ahead = noteResults(initialUi(), failed, 50000, 999);
    eq(rowModels(failed, ahead, 52399)[0].subtitle.kind, 'failed');
    eq(rowModels(failed, ahead, 52400)[0].subtitle.kind, 'items');
});

done();
