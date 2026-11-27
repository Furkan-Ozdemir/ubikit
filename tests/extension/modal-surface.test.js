// SPDX-License-Identifier: GPL-3.0-or-later
// ModalSurface against a fake Shell (spec §6).
// Run: gjs -m tests/extension/modal-surface.test.js
import {ModalSurface} from '../../extension/ubikit@furkan.github.io/ui/modal-surface.js';
import {done, eq, FakeActor, FakeMain, ok, test} from './harness.js';

function setup(options = {}) {
    const main = new FakeMain();
    const closed = [];
    const surface = new ModalSurface({env: main, actionMode: main.actionModes.SYSTEM_MODAL,
        onClosed: reason => closed.push(reason), ...options});
    const root = new FakeActor('root');
    const content = new FakeActor('content');
    main.boxes.set(content, {x1: 0, y1: 0, x2: 100, y2: 100});
    return {main, surface, root, content, closed};
}

test('open pushes the modal with its action mode and adds the root', () => {
    const {main, surface, root, content} = setup();
    ok(surface.open(root, content));
    eq(main.pushed.length, 1);
    ok(main.pushed[0].actor === root);
    ok(main.pushed[0].mode === main.actionModes.SYSTEM_MODAL);
    ok(main.added.includes(root));
    ok(surface.isOpen);
});

test('no keyboard in the grab: popped, destroyed, false, no onClosed', () => {
    const {main, surface, root, content, closed} = setup();
    main.keyboard = false;
    ok(surface.open(root, content) === false);
    eq(main.popped.length, 1);
    eq(main.held, 0);
    ok(root.destroyed);
    eq(closed, []);
    ok(!surface.isOpen);
    eq(main.listeners, 0);
});

test('outside click reaches onOutsideClick, inside does not', () => {
    let outside = 0;
    const {main, surface, root, content} = setup({onOutsideClick: () => outside++});
    surface.open(root, content);
    ok(root.emit('button-press-event', {x: 150, y: 50}) === main.stop);
    eq(outside, 1);
    ok(root.emit('button-press-event', {x: 50, y: 50}) === main.stop);
    eq(outside, 1);
});

test('overview and lock close with their reasons unless disabled', () => {
    const a = setup();
    a.surface.open(a.root, a.content);
    a.main.showOverview();
    eq(a.closed, ['overview']);
    ok(!a.surface.isOpen);

    const b = setup({closeOnOverview: false, closeOnLock: false});
    b.surface.open(b.root, b.content);
    b.main.showOverview();
    b.main.lock();
    eq(b.closed, []);
    ok(b.surface.isOpen);

    const c = setup();
    c.surface.open(c.root, c.content);
    c.main.lock();
    eq(c.closed, ['locked']);
});

test('keys go to onKey unless preedit', () => {
    const keys = [];
    const {main, surface, root, content} = setup({onKey: key => {
        keys.push(key.key);
        return true;
    }});
    surface.open(root, content);
    main.setPreedit(true);
    ok(root.emit('key-press-event', {key: 'Escape'}) === main.propagate);
    eq(keys, []);
    main.setPreedit(false);
    ok(root.emit('key-press-event', {key: 'Escape'}) === main.stop);
    eq(keys, ['Escape']);
});

test('a key onKey does not take propagates', () => {
    const {main, surface, root, content} = setup({onKey: () => false});
    surface.open(root, content);
    ok(root.emit('key-press-event', {key: 'a'}) === main.propagate);
});

test('close is idempotent', () => {
    const {main, surface, root, content, closed} = setup();
    surface.open(root, content);
    surface.close('x');
    surface.close('x');
    eq(closed, ['x']);
    eq(main.popped.length, 1);
    eq(main.held, 0);
    ok(root.destroyed);
    eq(root.handlerCount, 0);
    eq(main.listeners, 0);
});

// The QuickWindow wiring (preflight F24): its close() goes through the
// surface, whose onClosed runs the owner's teardown; the modal is released
// once whichever way the window closes.
class Owner {
    constructor(main) {
        this.teardowns = 0;
        this.surface = new ModalSurface({env: main, actionMode: main.actionModes.SYSTEM_MODAL,
            onOutsideClick: () => this.close(), onClosed: () => this.teardown()});
    }

    close() {
        this.surface.close('closed');
    }

    teardown() {
        this.teardowns++;
    }
}

test('an owner closing through the surface releases the modal exactly once', () => {
    for (const how of ['close', 'outside', 'overview', 'lock']) {
        const main = new FakeMain();
        const owner = new Owner(main);
        const root = new FakeActor('root');
        const content = new FakeActor('content');
        main.boxes.set(content, {x1: 0, y1: 0, x2: 100, y2: 100});
        owner.surface.open(root, content);
        if (how === 'close')
            owner.close();
        else if (how === 'outside')
            root.emit('button-press-event', {x: 500, y: 500});
        else if (how === 'overview')
            main.showOverview();
        else
            main.lock();
        owner.close();
        main.showOverview();
        main.lock();
        eq([how, main.popped.length, main.held, owner.teardowns, root.destroyed], [how, 1, 0, 1, true]);
    }
});

test('a surface opens again after closing', () => {
    const {main, surface, root, content, closed} = setup();
    surface.open(root, content);
    surface.close('x');
    const root2 = new FakeActor('root2');
    ok(surface.open(root2, content));
    ok(surface.isOpen);
    main.showOverview();
    eq(closed, ['x', 'overview']);
    eq(main.popped.length, 2);
});

done();
