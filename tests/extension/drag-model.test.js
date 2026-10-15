// SPDX-License-Identifier: GPL-3.0-or-later
import {clampToWorkArea, dragKind, isContentDrag, shakeAnchor, ShakeDetector, shelfCardModel}
    from '../../extension/ubikit@furkan.github.io/shelf/drag-model.js';
import {done, eq, ok, readJson, test} from './harness.js';

for (const v of readJson('tests/vectors/shelf-shake.json')) {
    test(`shake: ${v.name}`, () => {
        const d = new ShakeDetector({scale: v.scale});
        eq(v.samples.map(([x, y, t]) => d.push(x, y, t)), v.expected);
    });
}

test('reset forgets samples but not the cooldown', () => {
    const d = new ShakeDetector();
    const shake = t0 => [100, 160, 220, 160, 100, 160, 220, 160].map((x, i) => d.push(x, 0, t0 + 16 * i));
    eq(shake(0).filter(Boolean).length, 1);
    d.push(100, 0, 140);
    d.reset();
    eq(shake(200).filter(Boolean).length, 0);
    eq(shake(1300).filter(Boolean).length, 1);
});

test('thresholds are options', () => {
    const d = new ShakeDetector({minReversals: 1, minPath: 50, minSamples: 3});
    eq([d.push(0, 0, 0), d.push(30, 0, 16), d.push(0, 0, 32)], [false, false, true]);
});

test('content drags carry files, text, links or images', () => {
    ok(isContentDrag(['text/uri-list']));
    ok(isContentDrag(['x-special/gnome-copied-files']));
    ok(isContentDrag(['image/png']));
    ok(isContentDrag(['text/plain;charset=utf-8']));
    ok(isContentDrag(['UTF8_STRING']));
    ok(isContentDrag(['text/x-moz-url', 'text/html']));
    ok(!isContentDrag([]));
    ok(!isContentDrag(null));
    ok(!isContentDrag(['GTK_NOTEBOOK_TAB']));
    ok(!isContentDrag(['application/x-rootwindow-drop']));
});

test('XWayland drags have no types yet at drag-begin', () => {
    eq(dragKind(['text/uri-list', 'application/x-gtk-local-dnd']), 'content');
    eq(dragKind([]), 'unknown');
    eq(dragKind(['GTK_NOTEBOOK_TAB']), 'other');
    eq(dragKind(null), 'other');
    eq(dragKind(undefined), 'other');
});

test('windows are clamped into the work area', () => {
    const area = {x: 0, y: 32, width: 1280, height: 768};
    eq(clampToWorkArea({x: 100, y: 100, width: 340, height: 260}, area), {x: 100, y: 100});
    eq(clampToWorkArea({x: 1100, y: 700, width: 340, height: 260}, area), {x: 940, y: 540});
    eq(clampToWorkArea({x: -50, y: 0, width: 340, height: 260}, area), {x: 0, y: 32});
    eq(clampToWorkArea({x: 10, y: 10, width: 2000, height: 1000}, area), {x: 0, y: 32});
    eq(clampToWorkArea({x: 2000, y: 100, width: 340, height: 260}, {x: 1280, y: 0, width: 1920, height: 1080}),
        {x: 2000, y: 100});
});

test('a shaken shelf opens just below the pointer', () => {
    eq(shakeAnchor(500, 300), {x: 330, y: 316});
});

test('the Shelf card counts items and clears only unpinned ones', () => {
    eq(shelfCardModel({status: 'running', count: 3, pinned_count: 1, shortcut_enabled: true,
        shortcut: '<Control><Alt><Super>d'}),
    {running: true, count: 3, clearable: true, shortcut: 'Ctrl+Alt+Super+D'});
    eq(shelfCardModel({status: 'running', count: 2, pinned_count: 2, shortcut_enabled: false, shortcut: 'x'}),
        {running: true, count: 2, clearable: false, shortcut: null});
    eq(shelfCardModel(null), {running: false, count: 0, clearable: false, shortcut: null});
});

done();
