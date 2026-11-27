// SPDX-License-Identifier: GPL-3.0-or-later
// UbikitClient.invoke error paths with a fake proxy; nothing touches the bus.
// Run: gjs -m tests/extension/client.test.js
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import System from 'system';

import {UbikitClient} from '../../extension/ubikit@furkan.github.io/dbus/client.js';
import {eq, ok} from './harness.js';

// Without the constructor, which would create a proxy on the session bus.
function fakeClient(invokeAsync) {
    const client = Object.create(UbikitClient.prototype);
    const reported = [];
    Object.assign(client, {
        _destroyed: false,
        _proxy: {ApiVersion: 1, InvokeAsync: invokeAsync},
        _callbacks: {onError: message => reported.push(message)},
        _lastError: null,
        _lastFailedRefresh: GLib.get_monotonic_time() / 1000,
    });
    return {client, reported};
}

function remoteError(text) {
    return new GLib.Error(Gio.DBusError, Gio.DBusError.FAILED,
        `GDBus.Error:io.github.furkan.Ubikit1.Error.Failed: ${text}`);
}

let failures = 0;
async function atest(name, fn) {
    try {
        await fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

await atest('a quiet call hands the stripped error text to onError, no banner', async () => {
    const {client, reported} = fakeClient(() => Promise.reject(remoteError('UDisks2 is not running')));
    const seen = [];
    const reply = await client.invoke('quick_toggles', 'eject_all', {}, {quiet: true, onError: m => seen.push(m)});
    eq([reply, seen, reported], [null, ['UDisks2 is not running'], []]);
});

await atest('a loud call still reports, and onError gets the text too', async () => {
    const {client, reported} = fakeClient(() => Promise.reject(remoteError('boom')));
    const seen = [];
    eq(await client.invoke('x', 'y', {}, {onError: m => seen.push(m)}), null);
    eq([seen, reported], [['boom'], ['boom']]);
});

await atest('callers without onError are unchanged; a success never calls it', async () => {
    const {client, reported} = fakeClient(() => Promise.reject(remoteError('quiet one')));
    eq(await client.invoke('x', 'y', {}, {quiet: true}), null);
    eq(reported, []);
    const good = fakeClient(() => Promise.resolve(['{"status":"running"}'])).client;
    let called = false;
    eq(await good.invoke('x', 'y', {}, {quiet: true, onError: () => {
        called = true;
    }}), {status: 'running'});
    ok(!called, 'onError called on success');
});

await atest('a throwing onError does not reject the call', async () => {
    const {client} = fakeClient(() => Promise.reject(remoteError('boom')));
    eq(await client.invoke('x', 'y', {}, {quiet: true, onError: () => {
        throw new Error('handler');
    }}), null);
});

if (failures > 0) {
    printerr(`${failures} test(s) failed`);
    System.exit(1);
}
