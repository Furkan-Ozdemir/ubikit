// SPDX-License-Identifier: GPL-3.0-or-later
// App management model (spec §16.1–16.2, §21.4, §21.6). Run: gjs -m tests/extension/app-mgmt-model.test.js
import GLib from 'gi://GLib';

import {browserUrl, CONFIRM_FAIL_MS, debounce, formatSize, InlineConfirm, PortsCardLogic}
    from '../../extension/ubikit@furkan.github.io/panel/app-mgmt-model.js';
import {done, eq, ok, readJson, test} from './harness.js';

test('formatSize matches the vector', () => {
    const cases = readJson('tests/vectors/format-size.json');
    eq(cases.length, 9);
    for (const {bytes, text} of cases)
        eq(formatSize(bytes), text);
    eq(formatSize(1500, ','), '1,5 kB');
    eq(formatSize(1e15), '1.0 PB');
    eq(formatSize(2e18), '2.0 EB');
});

test('formatSize rounds an exact half to even, as printf does', () => {
    eq(formatSize(1250), '1.2 kB');
    eq(formatSize(1750), '1.8 kB');
    eq(formatSize(1050), '1.1 kB'); // 1.05 is not exact: above the half
    // Same answers as GLib itself, when this process formats in English.
    if (GLib.format_size(1500) === '1.5 kB') {
        for (const bytes of [1000, 1049, 1050, 1250, 1251, 9999, 99950, 125000, 999949, 999950, 1250000,
            123456789, 2.5e9, 1.25e12])
            eq(formatSize(bytes), GLib.format_size(bytes));
    } else {
        print('# skip - the GLib.format_size cross-check: this process does not format sizes in English');
    }
});

test('inline confirm runs once and fails for 2.4 s', () => {
    eq(CONFIRM_FAIL_MS, 2400);
    const c = new InlineConfirm({now: () => 0});
    eq(c.phase, 'idle');
    eq(c.run(), null, 'nothing to run before asking');
    c.ask('a');
    eq([c.phase, c.key], ['confirming', 'a']);
    eq(c.run(), 'a');
    eq(c.phase, 'running');
    eq(c.run(), null, 'a second run sends nothing');
    c.ask('b');
    eq([c.phase, c.key], ['running', 'a'], 'ask is ignored while running');
    c.cancel();
    eq(c.phase, 'running', 'Esc does not stop a sent call');
    const t = 1000;
    c.finish(false, t);
    eq(c.phase, 'failed');
    eq(c.remaining(t + 400), 2000);
    c.tick(t + 2399);
    eq(c.phase, 'failed');
    c.tick(t + 2400);
    eq([c.phase, c.key], ['idle', null]);
});

test('inline confirm: Esc cancels, success goes back to idle', () => {
    const c = new InlineConfirm({now: () => 5});
    c.ask('a');
    c.cancel();
    eq([c.phase, c.key], ['idle', null]);
    c.ask('a');
    c.run();
    c.finish(true);
    eq(c.phase, 'idle');
    c.finish(false);
    eq(c.phase, 'idle', 'finish outside running is ignored');
    c.ask('a');
    c.run();
    c.finish(false);
    eq(c.phase, 'failed');
    c.ask('b');
    eq([c.phase, c.key], ['confirming', 'b'], 'a new question replaces a failure');
});

test('debounce runs the last call once after the wait', () => {
    const pending = new Map();
    let next = 1;
    const timers = {
        add(ms, cb) {
            const id = next++;
            pending.set(id, {ms, cb});
            return id;
        },
        remove(id) {
            if (!pending.delete(id))
                throw new Error(`no timer ${id}`);
        },
    };
    const calls = [];
    const d = debounce(timers, 300, v => calls.push(v));
    d('a');
    d('b');
    eq(pending.size, 1);
    eq([...pending.values()][0].ms, 300);
    const [[id, {cb}]] = [...pending];
    pending.delete(id);
    cb();
    eq(calls, ['b']);
    d.cancel(); // nothing pending: removes nothing
    d('c');
    d.cancel();
    eq(pending.size, 0);
    eq(calls, ['b']);
});

const own = (port, name, extra = {}) => ({proto: 'tcp', address: '127.0.0.1', port, all_interfaces: false,
    inode: 1000 + port, uid: 1000, user: 'furkan', own: true, pid: 4000 + port, start: 900 + port, name, ...extra});
const other = (port, extra = {}) => ({proto: 'tcp', address: '127.0.0.1', port, all_interfaces: false,
    inode: 2000 + port, uid: 0, user: 'root', own: false, ...extra});
const running = {status: 'running', count: null, own: null, rev: 3, busy: false, last: null};

test('ports view shows at most six own rows and a count of the others', () => {
    const logic = new PortsCardLogic();
    const rows = [other(22), ...[1, 2, 3, 4, 5, 6, 7].map(i => own(8000 + i, `srv${i}`)), other(631),
        own(9000, 'node', {proto: 'udp'})];
    const listed = logic.listed({...running, rev: 3, rows});
    ok(listed);
    const v = logic.view(running, logic.rows);
    eq(v.summary, '10 open ports');
    eq(v.rows.length, 6);
    eq(v.rows[0], {key: 'tcp/127.0.0.1/8001/9001', text: '8001 · srv1', allInterfaces: false, browser: true});
    eq(v.rows.map(r => r.text), ['8001 · srv1', '8002 · srv2', '8003 · srv3', '8004 · srv4', '8005 · srv5',
        '8006 · srv6']);
    eq(v.others, 'and 2 system ports');
    const one = logic.view(running, [{rev: 1, row: other(22)}, {rev: 1, row: own(8080, 'python3',
        {address: '0.0.0.0', all_interfaces: true})}, {rev: 1, row: own(5353, 'avahi', {proto: 'udp'})}]);
    eq(one.summary, '3 open ports');
    eq(one.others, 'and 1 system port');
    eq(one.rows.map(r => [r.allInterfaces, r.browser]), [[true, true], [false, false]]);
    eq(logic.view(running, []), {summary: '0 open ports', rows: [], others: null});
    const nothing = {summary: null, rows: [], others: null};
    eq(new PortsCardLogic().view(running, null), nothing);
    eq(new PortsCardLogic().view({...running, count: 1}, null), nothing, 'no list yet: no count');
    eq(logic.view({...running, status: 'stopped'}, logic.rows), nothing, 'nothing stale when not running');
    eq(logic.view(running, [{rev: 1, row: own(8080, 'x', {address: 'not an ip'})}]).rows[0].browser, false);
});

test('the row of a kill keeps the rev of the list it came from', () => {
    const logic = new PortsCardLogic();
    logic.listed({...running, rev: 3, rows: [own(8080, 'python3')]});
    eq(logic.rows[0].rev, 3);
    eq(logic.find('tcp/127.0.0.1/8080/9080').row.pid, 12080);
    eq(logic.find('nope'), null);
    logic.listed({...running, rev: 4, rows: [own(8080, 'python3')]});
    eq(logic.rows[0].rev, 4);
    ok(!logic.listed(null));
    eq(logic.rows, null, 'a failed list shows nothing stale');
    eq(logic.find('tcp/127.0.0.1/8080/9080'), null);
});

test('kill sends confirmed term', () => {
    const logic = new PortsCardLogic();
    eq(logic.kill({rev: 7, row: own(8080, 'python3')}),
        {feature: 'port_manager', action: 'kill',
            args: {rev: 7, pid: 12080, start: 8980, inode: 9080, signal: 'term', confirmed: true}});
    eq(logic.kill({rev: 7, row: other(22)}), null, 'never for another user\'s port');
    eq(logic.confirmText({rev: 7, row: own(8080, 'python3')}), 'Terminate PID 12080 to close port 8080?');
});

test('list once per open and once per new rev', () => {
    const logic = new PortsCardLogic();
    const call = {feature: 'port_manager', action: 'list', args: {}};
    eq(logic.nextList(running), null, 'closed menu: nothing');
    logic.opened();
    eq(logic.nextList({...running, status: 'stopped'}), null);
    eq(logic.nextList(running), call);
    eq(logic.nextList({...running, rev: 4}), null, 'one list in flight');
    logic.listed({...running, rev: 3, rows: []});
    eq(logic.nextList({...running, rev: 3}), null, 'the shown rev');
    ok(!logic.wantsList({...running, rev: 3}));
    ok(logic.wantsList({...running, rev: 4}));
    eq(logic.nextList({...running, rev: 4}), call, 'a new rev lists again');
    ok(!logic.wantsList({...running, rev: 4}), 'in flight');
    ok(!logic.listed(null));
    eq(logic.nextList({...running, rev: 4}), null, 'a failed list is not retried for the same rev');
    eq(logic.nextList({...running, rev: 5}), call);
    logic.listed({...running, rev: 5, rows: []});
    logic.refused();
    eq(logic.nextList({...running, rev: 5}), call, 'a refused kill lists again once');
    logic.listed({...running, rev: 5, rows: []});
    eq(logic.nextList({...running, rev: 5}), null);
    logic.closed();
    eq(logic.nextList({...running, rev: 6}), null, 'no calls while the menu is closed');
    logic.opened();
    eq(logic.nextList({...running, rev: 5}), call, 'each opening lists once');
});

test('the last result shows only when it is new, as plain text', () => {
    const logic = new PortsCardLogic();
    const old = {action: 'kill', outcome: 'failed', message: 'old', at: 1};
    eq(logic.message({...running, last: {...old, at: 0}}), null, 'nothing while the menu is closed');
    logic.opened();
    eq(logic.message({...running, last: old}), null, 'a result from before the opening');
    eq(logic.message({...running, last: old}), null);
    eq(logic.message({...running, last: {...old, message: 'Port <b>x</b>', at: 2}}), 'Port <b>x</b>');
    eq(logic.message({...running, last: {action: 'kill', outcome: 'done', message: 'Force killed', at: 3}}),
        'Force killed');
    eq(logic.message({...running, last: {action: 'kill', outcome: 'gone', at: 4}}), null);
    logic.closed();
    eq(logic.message({...running, last: {action: 'kill', outcome: 'failed', message: 'x', at: 5}}), null);
    logic.opened();
    eq(logic.message({...running, last: {action: 'kill', outcome: 'failed', message: 'x', at: 5}}), null,
        'a result from while the menu was closed');
    eq(logic.message({...running, last: {action: 'kill', outcome: 'failed', message: 'y', at: 5}}), 'y',
        'a second result in the same second');
});

test('browser url opens any-address ports on loopback', () => {
    eq(browserUrl({address: '0.0.0.0', port: 8080}), '127.0.0.1:8080');
    eq(browserUrl({address: '::', port: 8080}), '[::1]:8080');
    eq(browserUrl({address: '192.168.1.5', port: 80}), '192.168.1.5:80');
    eq(browserUrl({address: 'fe80::1', port: 3000}), '[fe80::1]:3000');
    eq(browserUrl({address: '2001:db8:0:0:1:0:0:1', port: 443}), '[2001:db8:0:0:1:0:0:1]:443');
    eq(browserUrl({address: '::ffff:192.0.2.1', port: 80}), '[::ffff:192.0.2.1]:80');
    eq(browserUrl({address: '1:2:3:4:5:6:192.0.2.1', port: 80}), '[1:2:3:4:5:6:192.0.2.1]:80');
    for (const address of ['', 'localhost', 'evil.example', '1.2.3', '256.1.1.1', '1.2.3.4.5', '1::2::3',
        '12345::1', '1:2:3:4:5:6:7', '1:2:3:4:5:6:7:8:9', 'a@b', '[::1]', '127.0.0.1/x', ':::'])
        eq(browserUrl({address, port: 80}), null, address);
    for (const port of [0, 65536, -1, 1.5, '80', null])
        eq(browserUrl({address: '127.0.0.1', port}), null, String(port));
    eq(browserUrl({address: '127.0.0.1', port: 65535}), '127.0.0.1:65535');
});

test('open all closes the menu', () =>
    eq(new PortsCardLogic().openAll(), [{openSettings: 'port_manager'}, {closeMenu: true}]));

done();
