// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the shared readout vectors against the panel's readout model.
import * as R from '../../extension/ubikit@furkan.github.io/panel/readout-model.js';
import {done, eq, readJson, test} from './harness.js';

const doc = readJson('tests/vectors/monitor-readouts.json');

test('shared vectors', () => {
    for (const c of doc.cases) {
        const values = R.readoutValues(new Map(Object.entries(c.states)), c.prefs);
        eq(values, c.values);
        eq(R.readoutBlocks(c.prefs, values, doc.locales[c.loc]), c.blocks);
    }
});

test('bar levels, quantizing and battery icons', () => {
    eq([R.barLevel(0.69, 70, 90), R.barLevel(0.7, 70, 90), R.barLevel(0.95, 70, 90)], ['normal', 'elevated', 'critical']);
    eq([R.quantize(0.5), R.quantize(null), R.quantize(1.4)], [9, null, 17]);
    eq(R.batteryIcon(100, true), 'battery-level-100-charged-symbolic');
    eq(R.batteryIcon(42, false), 'battery-level-50-symbolic');
});

test('compact templates keep the session high-water digits', () => {
    eq(R.digitCount('↓1.2M'), 2);
    eq(R.paddedTemplate('9W', 2), '00W');
    eq(R.paddedTemplate('42% 67°', 4), '00% 00°');
    eq(R.paddedTemplate('%42', 3), '%000');
});

test('separate mode holds a vanished block for five refreshes', () => {
    const order = ['cpu', 'memory', 'network'];
    let r = R.holdBlocks(['cpu', 'memory'], ['cpu'], {}, order);
    eq(r, {ids: ['cpu', 'memory'], misses: {memory: 1}});
    for (let i = 2; i <= 5; i++)
        r = R.holdBlocks(r.ids, ['cpu'], r.misses, order);
    eq(r, {ids: ['cpu', 'memory'], misses: {memory: 5}});
    r = R.holdBlocks(r.ids, ['cpu'], r.misses, order);
    eq(r, {ids: ['cpu'], misses: {}});
    r = R.holdBlocks(['cpu'], ['network', 'cpu'], {}, order);
    eq(r, {ids: ['cpu', 'network'], misses: {}});
});

test('dropped holds (service down, changed prefs) show only current blocks', () => {
    const order = ['cpu', 'memory', 'network'];
    const held = R.holdBlocks(['cpu', 'memory'], ['cpu'], {}, order);
    eq(held.ids, ['cpu', 'memory']);
    // ReadoutView._dropHolds: no previous ids, no miss counts.
    eq(R.holdBlocks([], ['cpu'], {}, order), {ids: ['cpu'], misses: {}});
    eq(R.holdBlocks([], [], {}, order), {ids: [], misses: {}});
});

done();
