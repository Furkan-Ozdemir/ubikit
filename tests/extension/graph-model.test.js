// SPDX-License-Identifier: GPL-3.0-or-later
import * as G from '../../extension/ubikit@furkan.github.io/panel/graph-model.js';
import {englishLocale} from '../../extension/ubikit@furkan.github.io/panel/monitor-format.js';
import {done, eq, ok, test} from './harness.js';

test('points are right-aligned and clamped', () => {
    const p = G.points([0, 0.5, 2], 238, 30, 1);
    eq(p.map(x => Math.round(x.x)), [234, 236, 238]);
    eq(p.map(x => x.y), [30, 15, 0]);
    eq(G.points(new Array(130).fill(0), 119, 10, 1).length, 120);
    ok(!G.drawable([1]) && G.drawable([1, 2]));
    eq(G.fillPolygon([{x: 1, y: 2}, {x: 3, y: 4}], 30), [{x: 1, y: 2}, {x: 3, y: 4}, {x: 3, y: 30}, {x: 1, y: 30}]);
});

test('ceilings and scale labels', () => {
    const loc = englishLocale('.');
    eq(G.ceilingFor('cpu', [0.2], 'bytes'), 1);
    eq(G.ceilingFor('net_down', [1500, 900], 'bytes'), 2048);
    eq(G.ceilingFor('net_up', [2000], 'bits'), 2500);
    eq(G.ceilingFor('power', [12.4], 'bytes'), 20);
    eq(G.ceilingFor('disk_read', [600 * 1024], 'bytes'), 1048576);
    eq(G.scaleLabel('memory', 1, 'bytes', loc), '100%');
    eq(G.scaleLabel('net_down', 2500, 'bits', loc), '20 Kbps');
    eq(G.scaleLabel('power', 20, 'bytes', loc), '20 W');
    eq(G.scaleLabel('disk_write', 1048576, 'bytes', loc), '1.0 MB/s');
});

test('history follows seq and refetches on gaps', () => {
    eq([G.historyAction(undefined, 3), G.historyAction(3, 4), G.historyAction(3, 3), G.historyAction(3, 9), G.historyAction(3, undefined)],
        ['fetch', 'append', 'none', 'fetch', 'none']);
    const h = new G.HistoryStore();
    ok(h.applyState('monitor_cpu', {seq: 5, point: {cpu: 0.1}}), 'first state fetches');
    h.replace('monitor_cpu', {seq: 5, series: {cpu: [0.1, 0.2]}});
    ok(!h.applyState('monitor_cpu', {seq: 6, point: {cpu: 0.3}}));
    eq(h.values('cpu'), [0.1, 0.2, 0.3]);
    ok(h.applyState('monitor_cpu', {seq: 9, point: {cpu: 0.9}}), 'a gap fetches');
    eq(h.values('cpu'), [0.1, 0.2, 0.3]);
    h.forget('monitor_cpu');
    ok(h.applyState('monitor_cpu', {seq: 10, point: {cpu: 1}}), 'after a restart it fetches');
});

test('core matrix layout balances rows and spaces groups', () => {
    const one = G.coreLayout([{kind: 'cpu', count: 12}]);
    eq(one.bars.length, 12);
    eq([one.bars[1].x, one.width, one.height], [18, 12 * 14 + 11 * 4, 60]);
    const hybrid = G.coreLayout([{kind: 'performance', count: 8}, {kind: 'efficiency', count: 8}]);
    eq(hybrid.height, 2 * 60 + 6);
    eq(hybrid.bars[8].y, 66); // 16 bars → two rows of 8
    eq(hybrid.bars[0].width, 17.5);
    const two = G.coreLayout([{kind: 'performance', count: 2}, {kind: 'efficiency', count: 2}]);
    eq(two.bars[2].x - (two.bars[1].x + two.bars[1].width), 12);
});

done();
