// SPDX-License-Identifier: GPL-3.0-or-later
// The Escape counter of cleaning mode against the shared vector (spec §9.4, §19.6).
// Run: gjs -m tests/extension/unlock.test.js
import * as capabilities from '../../extension/ubikit@furkan.github.io/cleaning/capabilities.js';
import * as unlock from '../../extension/ubikit@furkan.github.io/cleaning/unlock.js';
import {done, eq, readJson, test} from './harness.js';

const vector = readJson('tests/vectors/cleaning-unlock.json');

for (const c of vector.cases) {
    test(`vector: ${c.name}`, () => {
        const counter = new unlock.UnlockCounter();
        const counts = [];
        const unlocked = [];
        for (const p of c.presses) {
            const r = counter.press({isEscape: p.escape, repeated: p.repeated, timeMs: p.t});
            counts.push(r.count);
            unlocked.push(r.unlocked);
        }
        eq(counts, c.counts);
        eq(unlocked, c.unlocked);
    });
}

test('constants match the vector', () => {
    for (const [name, value] of Object.entries(vector.constants))
        eq([name, unlock[name]], [name, value]);
    eq(unlock.RELEASE_POLL_MS, 15);
});

test('capabilities match the vector', () => {
    for (const [name, value] of Object.entries(vector.capabilities))
        eq([name, capabilities[name]], [name, value]);
});

test('reset starts a new sequence', () => {
    const counter = new unlock.UnlockCounter();
    counter.press({isEscape: true, repeated: false, timeMs: 1000});
    counter.press({isEscape: true, repeated: false, timeMs: 1100});
    counter.reset();
    eq(counter.press({isEscape: true, repeated: false, timeMs: 1200}), {count: 1, unlocked: false});
});

done();
