// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the shared monitor-format vectors against the panel's formatter.
import * as F from '../../extension/ubikit@furkan.github.io/panel/monitor-format.js';
import {done, eq, ok, readJson, test} from './harness.js';

const doc = readJson('tests/vectors/monitor-format.json');

function call(fn, args, loc) {
    switch (fn) {
    case 'diskSize': return F.diskSize(args[0], args[1], loc);
    case 'speed': return F.speed(args[0], args[1], loc);
    case 'compactSpeed': return F.compactSpeed(args[0], args[1], loc);
    case 'compactWatts': return F.compactWatts(args[0]);
    case 'temperature': return F.temperature(args[0], args[1]);
    case 'compactTemperature': return F.compactTemperature(args[0], args[1]);
    case 'graphCeiling': return F.graphCeiling(args[0], args[1]);
    case 'networkCeiling': return F.networkCeiling(args[0], args[1]);
    case 'ceilingLabel': return F.ceilingLabel(args[0], args[1], args[2], loc);
    default: return F[fn](args[0], loc);
    }
}

test('shared vectors', () => {
    ok(doc.cases.length >= 70, 'vector file is complete');
    for (const c of doc.cases) {
        const got = call(c.fn, c.args, doc.locales[c.loc]);
        if (typeof c.out === 'number')
            ok(Math.abs(got - c.out) < 1e-6, `${c.fn}(${c.args}) = ${got}, want ${c.out}`);
        else
            eq(`${c.fn}: ${got}`, `${c.fn}: ${c.out}`);
    }
});

test('compact rates stay within five characters', () => {
    const loc = F.englishLocale('.');
    for (let v = 0.1; v < 1e14; v *= 1.37) {
        ok(F.compactRate(v, loc).length <= 5, `${v} → ${F.compactRate(v, loc)}`);
        ok(F.compactBits(v, loc).length <= 5, `${v} → ${F.compactBits(v, loc)}`);
    }
});

test('non-finite values never throw', () => {
    const loc = F.englishLocale('.');
    eq(F.bitsRate(NaN, loc), '0 bps');
    eq(F.bytes(Infinity, loc), '0 B');
    eq(F.percent(NaN, loc), '0%');
    eq(F.compactRate(-5, loc), '0B');
});

test('region radix is a single character', () => {
    eq(F.regionRadix().length, 1);
});

done();
