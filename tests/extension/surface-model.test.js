// SPDX-License-Identifier: GPL-3.0-or-later
// The pure placement and sequence rules of the Shell modal surfaces (spec §6, §13.5).
// Run: gjs -m tests/extension/surface-model.test.js
import {followSeq, insideBox, LAUNCHER_FROM_BOTTOM, place, SCRATCHPAD_FROM_BOTTOM}
    from '../../extension/ubikit@furkan.github.io/ui/surface-model.js';
import {done, eq, ok, test} from './harness.js';

test('place centers horizontally and puts the center 62% up from the bottom', () => {
    eq(place({x: 0, y: 0, width: 1920, height: 1080}, {width: 420, height: 300}, LAUNCHER_FROM_BOTTOM, 1), {x: 750, y: 260});
    eq(place({x: 1920, y: 32, width: 1280, height: 768}, {width: 380, height: 300}, SCRATCHPAD_FROM_BOTTOM, 1), {x: 2370, y: 205});
});
test('place keeps 16 px times the scale from every edge', () => {
    eq(place({x: 0, y: 0, width: 400, height: 300}, {width: 420, height: 300}, 0.62, 1), {x: 16, y: 16});
    eq(place({x: 0, y: 0, width: 1000, height: 200}, {width: 300, height: 180}, 0.95, 2), {x: 350, y: 32});
});
test('insideBox includes the edges', () => {
    const b = {x1: 10, y1: 10, x2: 20, y2: 20};
    ok(insideBox(b, 10, 20)); ok(!insideBox(b, 9, 15)); ok(!insideBox(b, 15, 21));
});
test('follow_seq_survives_service_restart', () => {
    const run = (last, state) => followSeq(last, state, 'open_seq');
    eq(run(null, {status: 'running', open_seq: 5}), {seq: 5, fire: false});
    eq(run(5, {status: 'running', open_seq: 6}), {seq: 6, fire: true});
    eq(run(6, undefined), {seq: null, fire: false});
    eq(run(null, {status: 'running', open_seq: 0}), {seq: 0, fire: false});
    eq(run(0, {status: 'running', open_seq: 1}), {seq: 1, fire: true});
    eq(run(6, {status: 'running', open_seq: 0}), {seq: 0, fire: false});
    eq(run(3, {status: 'stopped', open_seq: 4}), {seq: null, fire: false});
});

done();
