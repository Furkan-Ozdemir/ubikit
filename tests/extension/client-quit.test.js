// SPDX-License-Identifier: GPL-3.0-or-later
// Quit and Start from the top bar icon (spec §28): after Quit no call may
// D-Bus-activate the service until Start, or until something else starts it.
// A fake proxy and name watcher; nothing touches the bus.
// Run: gjs -m tests/extension/client-quit.test.js
import System from 'system';

import {resetStoppedByUser, UbikitClient} from '../../extension/ubikit@furkan.github.io/dbus/client.js';
import {eq, ok} from './harness.js';

const CATALOG = JSON.stringify({groups: [], presets: [], features: [], language: 'system'});

/** The Gio.DBusProxy wrapper calls the client uses. */
class FakeProxy {
    constructor(log) {
        this.log = log;
        this.ApiVersion = 1;
        this.g_name_owner = ':1.1';
        this.ownerHandlers = [];
    }

    connectSignal() {
        return 1;
    }

    disconnectSignal() {}

    connect(signal, fn) {
        eq(signal, 'notify::g-name-owner');
        this.ownerHandlers.push(fn);
        return 7;
    }

    disconnect() {}

    GetCatalogAsync() {
        this.log.push('GetCatalog');
        return Promise.resolve([CATALOG]);
    }

    InvokeAsync(feature, action) {
        this.log.push(`Invoke ${feature}.${action}`);
        return Promise.resolve(['{}']);
    }

    GetStateAsync(feature) {
        this.log.push(`GetState ${feature}`);
        return Promise.resolve(['{}']);
    }

    OpenSettingsAsync(page) {
        this.log.push(`OpenSettings ${page}`);
        return Promise.resolve([]);
    }

    QuitAsync() {
        this.log.push('Quit');
        return Promise.resolve([]);
    }

    setOwner(owner) {
        this.g_name_owner = owner;
        for (const fn of this.ownerHandlers)
            fn();
    }
}

function setup() {
    const log = [];
    const health = [];
    const watch = {fn: null, unwatched: 0};
    const proxies = [];
    const client = new UbikitClient({
        onCatalog: () => {},
        onState: () => {},
        onHealth: h => health.push(h),
        onError: message => log.push(`error ${message}`),
    }, {
        createProxy: callback => {
            log.push('createProxy');
            const proxy = new FakeProxy(log);
            proxies.push(proxy);
            // Asynchronous, like the real wrapper.
            Promise.resolve().then(() => callback(proxy, null));
        },
        watchName: fn => {
            watch.fn = fn;
            return 42;
        },
        unwatchName: id => {
            eq(id, 42);
            watch.unwatched++;
            watch.fn = null;
        },
    });
    return {client, log, health, watch, proxies};
}

const flush = () => new Promise(resolve => setTimeout(resolve, 0));

/* global setTimeout */
let failures = 0;
async function atest(name, fn) {
    resetStoppedByUser();
    try {
        await fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

await atest('quit asks the service and makes no further calls', async () => {
    const {client, log, health} = setup();
    await flush();
    eq(log, ['createProxy', 'GetCatalog']);
    log.length = 0;
    await client.quitService();
    eq(log, ['Quit']);
    ok(client.stopped);
    eq(health.at(-1), {loading: false, serviceDown: true, versionMismatch: false, stopped: true});
    log.length = 0;
    await client.refresh();
    eq(await client.invoke('clipboard_history', 'add', {}), null);
    eq(await client.getState('keep_awake'), null);
    eq(log, []);
    client.destroy();
});

await atest('start makes the client talk to the service again', async () => {
    const {client, log, health, watch} = setup();
    await flush();
    await client.quitService();
    log.length = 0;
    client.startService();
    await flush();
    ok(!client.stopped);
    eq(watch.unwatched, 1);
    eq(log, ['GetCatalog']);
    eq(health.at(-1).serviceDown, false);
    client.destroy();
});

await atest('a client made while stopped does not start the service', async () => {
    const first = setup();
    await flush();
    await first.client.quitService();
    first.client.destroy();
    const {client, log, health, watch} = setup();
    await flush();
    eq(log, []);
    ok(client.stopped);
    eq(health.at(-1).stopped, true);
    // Start then creates the proxy, which activates the service.
    client.startService();
    await flush();
    eq(log, ['createProxy', 'GetCatalog']);
    eq(watch.unwatched, 1);
    client.destroy();
});

await atest('the service started by someone else ends the stopped state', async () => {
    const {client, log, watch} = setup();
    await flush();
    await client.quitService();
    log.length = 0;
    // Still owned right after Quit: that is the old service leaving.
    watch.fn(true);
    ok(client.stopped);
    watch.fn(false);
    ok(client.stopped);
    watch.fn(true);
    await flush();
    ok(!client.stopped);
    eq(log, ['GetCatalog']);
    client.destroy();
});

await atest('opening the settings starts the service again', async () => {
    const {client, log} = setup();
    await flush();
    await client.quitService();
    log.length = 0;
    client.openSettings('');
    await flush();
    ok(!client.stopped);
    eq(log, ['GetCatalog', 'OpenSettings ']);
    client.destroy();

    // From a client made while stopped: once its proxy exists.
    const first = setup();
    await flush();
    await first.client.quitService();
    first.client.destroy();
    const later = setup();
    later.client.openSettings('keep_awake');
    await flush();
    eq(later.log, ['createProxy', 'OpenSettings keep_awake', 'GetCatalog']);
    later.client.destroy();
});

await atest('a Quit the service gives up leaves the client talking to it', async () => {
    const {client, log, health, proxies, watch} = setup();
    await flush();
    proxies[0].QuitAsync = () => {
        log.push('Quit');
        return Promise.reject(new Error('The scratchpad has unsaved notes'));
    };
    log.length = 0;
    await client.quitService();
    await flush();
    ok(!client.stopped);
    eq(watch.unwatched, 1);
    eq(log, ['Quit', 'error The scratchpad has unsaved notes', 'GetCatalog']);
    eq(health.at(-1).serviceDown, false);
    client.destroy();
});

await atest('a Quit refused after the client was destroyed leaves nothing stopped', async () => {
    // Disabled during the wait (a screen lock), then the service gives up.
    const {client, log, proxies, watch} = setup();
    await flush();
    let refuse = null;
    proxies[0].QuitAsync = () => {
        log.push('Quit');
        return new Promise((_, reject) => (refuse = reject));
    };
    log.length = 0;
    const quit = client.quitService();
    ok(client.stopped);
    client.destroy();
    eq(watch.unwatched, 1);
    refuse(new Error('The scratchpad has unsaved notes'));
    await quit;
    eq(log, ['Quit'], 'no report or refresh through a destroyed client');
    eq(watch.unwatched, 1);
    // The next enable talks to the service, which runs on.
    const next = setup();
    await flush();
    ok(!next.client.stopped);
    eq(next.log, ['createProxy', 'GetCatalog']);
    next.client.destroy();
});

await atest('while stopped only stopped states are passed on', async () => {
    const states = [];
    const log = [];
    let stateSignal = null;
    const client = new UbikitClient({
        onCatalog: () => {},
        onState: (id, state) => states.push([id, state]),
        onHealth: () => {},
        onError: () => {},
    }, {
        createProxy: callback => {
            const proxy = new FakeProxy(log);
            proxy.connectSignal = (name, fn) => {
                if (name === 'FeatureStateChanged')
                    stateSignal = fn;
                return 1;
            };
            Promise.resolve().then(() => callback(proxy, null));
        },
        watchName: () => 42,
        unwatchName: () => {},
    });
    await flush();
    await client.quitService();
    const send = (id, state) => stateSignal(null, ':1.1', [id, JSON.stringify(state)]);
    send('scratchpad', {status: 'running', visible: false});
    send('cleaning_mode', {status: 'stopped', quit: true});
    eq(states, [['cleaning_mode', {status: 'stopped', quit: true}]]);
    client.destroy();
});

await atest('destroy stops watching', async () => {
    const {client, watch} = setup();
    await flush();
    await client.quitService();
    client.destroy();
    eq(watch.unwatched, 1);
});

if (failures > 0) {
    printerr(`${failures} test(s) failed`);
    System.exit(1);
}
