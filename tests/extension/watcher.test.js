// SPDX-License-Identifier: GPL-3.0-or-later
/* global TextDecoder */
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import {CLIPBOARD, DND, FakeClient, FakeSelection, PRIMARY, bytes, importWithMeta, runTests, sleep}
    from './fake-clipboard.js';

const runtime = GLib.dir_make_tmp('ubikit-watch-XXXXXX');
GLib.setenv('XDG_RUNTIME_DIR', runtime, true);
// GLib caches the runtime directory before any test code runs, so setenv()
// alone would let spool.js write into the real $XDG_RUNTIME_DIR.
GLib.get_user_runtime_dir = () => runtime;

const S = await importWithMeta('../../extension/ubikit@furkan.github.io/clipboard/source.js');
const W = await importWithMeta('../../extension/ubikit@furkan.github.io/clipboard/watcher.js');
const {spoolDir} = await importWithMeta('../../extension/ubikit@furkan.github.io/clipboard/spool.js');
const {default: Meta} = await importWithMeta('gi://Meta');
if (!spoolDir().startsWith(`${runtime}/`))
    throw new Error(`refusing to spool outside the test runtime dir: ${spoolDir()}`);

const TEXT = 'text/plain;charset=utf-8';

function states({history = {}, cleaner = null} = {}) {
    const m = new Map();
    if (history !== null) {
        m.set('clipboard_history', {status: 'running', recording: true, include_images_files: true,
            ignored_apps: [], clear_seq: 0, ...history});
    }
    if (cleaner !== null)
        m.set('url_cleaner', {status: 'running', ...cleaner});
    return m;
}

function bench({history = {}, cleaner = null, app = 'org.gnome.texteditor', responses = {}} = {}) {
    const sel = new FakeSelection();
    S.useSelection(sel);
    const client = new FakeClient(responses);
    const st = states({history, cleaner});
    const watcher = new W.ClipboardWatcher({client, getStates: () => st, selection: sel,
        appIdForFocus: () => app, readTimeoutMs: 50});
    watcher.enable();
    return {sel, client, watcher};
}

function finish(b) {
    b.watcher.disable();
    S.releaseSelection();
}

function eq(a, b) {
    if (JSON.stringify(a) !== JSON.stringify(b))
        throw new Error(`expected ${JSON.stringify(b)}, got ${JSON.stringify(a)}`);
}

const record = args => ({feature: 'clipboard_history', action: 'record', args});

/** whenIdle(), but a watcher that stays busy fails the case instead of hanging the run. */
function idle(b, ms = 1000) {
    let timer = 0;
    const stuck = new Promise((_resolve, reject) => {
        timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            timer = 0;
            reject(new Error(`the watcher is still busy after ${ms} ms`));
            return GLib.SOURCE_REMOVE;
        });
    });
    return Promise.race([b.watcher.whenIdle(), stuck]).finally(() => {
        if (timer)
            GLib.source_remove(timer);
    });
}

function spoolFiles() {
    const dir = `${runtime}/ubikit/spool`;
    if (!GLib.file_test(dir, GLib.FileTest.IS_DIR))
        return [];
    const names = [];
    const e = Gio.File.new_for_path(dir).enumerate_children('standard::name', 0, null);
    for (let info = e.next_file(null); info; info = e.next_file(null))
        names.push(info.get_name());
    return names.sort();
}

runTests([
    ['plain text is recorded with the app id', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'merhaba'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'text', text: 'merhaba', app_id: 'org.gnome.texteditor'})]);
        finish(b);
    }],
    ['own sources and their clearing are ignored entirely (D17)', async () => {
        const b = bench();
        await S.writeClipboard({kind: 'text', text: 'mine'});
        S.clearSelections();
        await b.watcher.whenIdle();
        eq(b.client.calls, []);
        finish(b);
    }],
    ['concealed offers are never read', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, ['x-kde-passwordManagerHint', TEXT],
            {'x-kde-passwordManagerHint': 'secret', [TEXT]: 'hunter2'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'concealed'})]);
        eq(b.sel.transfers, []);
        finish(b);
    }],
    ['ignored apps and paused recording skip without reading', async () => {
        let b = bench({history: {ignored_apps: ['org.keepassxc.keepassxc']}, app: 'org.keepassxc.keepassxc'});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'pw'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'ignored_app'})]);
        eq(b.sel.transfers, []);
        finish(b);
        b = bench({history: {recording: false}});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'x'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'paused'})]);
        finish(b);
    }],
    ['the URL cleaner runs first and history records the clean link', async () => {
        const b = bench({cleaner: {}, responses: {
            'url_cleaner.clean': args => args.text.includes('utm_')
                ? {changed: true, outcome: 'removed', text: 'https://e.com/', removed: ['utm_source']}
                : {changed: false, outcome: 'unchanged', removed: []},
        }});
        b.sel.offer(CLIPBOARD, [TEXT, 'text/html'],
            {[TEXT]: 'https://e.com/?utm_source=x', 'text/html': '<a href="https://e.com/?utm_source=x">x</a>'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [
            {feature: 'url_cleaner', action: 'clean', args: {text: 'https://e.com/?utm_source=x',
                html: '<a href="https://e.com/?utm_source=x">x</a>', auto: true}},
            record({kind: 'text', text: 'https://e.com/', app_id: 'org.gnome.texteditor'}),
        ]);
        if (!S.isOwnSource(b.sel.owner(CLIPBOARD)))
            throw new Error('the clean link was not written');
        finish(b);
    }],
    ['the cleaner alone does not record and skips large HTML', async () => {
        const b = bench({history: null, cleaner: {}});
        b.sel.offer(CLIPBOARD, [TEXT, 'text/html'], {[TEXT]: 'https://e.com/?gclid=1', 'text/html': 'x'.repeat(64 * 1024 + 1)});
        await b.watcher.whenIdle();
        eq(b.client.calls, []);
        finish(b);
    }],
    ['a newer offer while reading keeps only the latest', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'A'}, {delayMs: 30});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'B'});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'C'});
        await sleep(60);
        await b.watcher.whenIdle();
        eq(b.client.calls.map(c => c.args.text), ['A', 'C']);
        finish(b);
    }],
    ['a read that does not finish in time is skipped', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'slow'}, {hang: true});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'timeout'})]);
        finish(b);
    }],
    ['PRIMARY and DND are ignored; an emptied clipboard is recorded', async () => {
        const b = bench();
        b.sel.offer(PRIMARY, [TEXT], {[TEXT]: 'selected'});
        b.sel.offer(DND, ['text/uri-list'], {'text/uri-list': 'file:///a\r\n'});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'x'});
        await b.watcher.whenIdle();
        b.client.take();
        b.sel.drop(CLIPBOARD);
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'empty'})]);
        finish(b);
    }],
    ['text over 4 MiB is too large', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: new Uint8Array(4 * 1024 * 1024 + 1).fill(97)});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'too_large'})]);
        finish(b);
    }],
    ['file lists become paths; web URI lists stay text; over 100 files is too large', async () => {
        let b = bench();
        b.sel.offer(CLIPBOARD, ['x-special/gnome-copied-files', TEXT],
            {'x-special/gnome-copied-files': 'copy\nfile:///tmp/a%20b\nfile:///tmp/c', [TEXT]: '/tmp/a b\n/tmp/c'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'files', paths: ['/tmp/a b', '/tmp/c'], app_id: 'org.gnome.texteditor'})]);
        finish(b);
        b = bench();
        b.sel.offer(CLIPBOARD, ['text/uri-list', TEXT], {'text/uri-list': 'https://e.com/\r\n', [TEXT]: 'https://e.com/'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'text', text: 'https://e.com/', app_id: 'org.gnome.texteditor'})]);
        finish(b);
        b = bench();
        const many = Array.from({length: 101}, (_, i) => `file:///tmp/f${i}`).join('\r\n');
        b.sel.offer(CLIPBOARD, ['text/uri-list'], {'text/uri-list': many});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'too_large'})]);
        finish(b);
    }],
    ['images stream into a private spool file', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, ['image/png'], {'image/png': bytes('\x89PNG data')});
        await b.watcher.whenIdle();
        const [call] = b.client.calls;
        eq([call.args.kind, call.args.mime, call.args.app_id], ['image', 'image/png', 'org.gnome.texteditor']);
        const dir = `${runtime}/ubikit/spool`;
        const path = `${dir}/${call.args.spool}`;
        const [, data] = GLib.file_get_contents(path);
        eq(new TextDecoder().decode(data), '\x89PNG data');
        const mode = p => Gio.File.new_for_path(p).query_info('unix::mode', 0, null)
            .get_attribute_uint32('unix::mode') & 0o777;
        eq([mode(path), mode(dir)], [0o600, 0o700]);
        finish(b);
    }],
    ['with images and files off, text is recorded; otherwise unsupported', async () => {
        let b = bench({history: {include_images_files: false}});
        b.sel.offer(CLIPBOARD, ['image/png', TEXT], {'image/png': 'png', [TEXT]: 'caption'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'text', text: 'caption', app_id: 'org.gnome.texteditor'})]);
        finish(b);
        b = bench({history: {include_images_files: false}});
        b.sel.offer(CLIPBOARD, ['image/png'], {'image/png': 'png'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'unsupported'})]);
        finish(b);
        b = bench();
        b.sel.offer(CLIPBOARD, ['application/x-foo'], {'application/x-foo': 'x'});
        await b.watcher.whenIdle();
        eq(b.client.calls, [record({kind: 'skip', reason: 'unsupported'})]);
        finish(b);
    }],
    ['a read whose source ignores cancellation still times out and frees the watcher', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'stuck'}, {hang: true, ignoreCancel: true});
        await idle(b);
        eq(b.client.take(), [record({kind: 'skip', reason: 'timeout'})]);
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'next'});
        await idle(b);
        eq(b.client.calls, [record({kind: 'text', text: 'next', app_id: 'org.gnome.texteditor'})]);
        finish(b);
    }],
    ['a spool file that arrives after the timeout is removed', async () => {
        const before = spoolFiles();
        const b = bench();
        b.sel.offer(CLIPBOARD, ['image/png'], {'image/png': bytes('\x89PNG late')}, {delayMs: 120, ignoreCancel: true});
        await idle(b);
        eq(b.client.calls, [record({kind: 'skip', reason: 'timeout'})]);
        await sleep(200);
        eq(spoolFiles(), before);
        finish(b);
    }],
    ['disable() cancels the read in flight; nothing is recorded afterwards', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'late'}, {delayMs: 30});
        b.watcher.disable();
        eq(b.sel.cancelled, 1);
        await idle(b);
        await sleep(80);
        eq(b.client.calls, []);
        S.releaseSelection();
    }],
    ['disable() during the cleaner call writes nothing and records nothing', async () => {
        let b = null;
        b = bench({cleaner: {}, responses: {
            'url_cleaner.clean': () => {
                b.watcher.disable();
                return {changed: true, outcome: 'removed', text: 'https://e.com/', removed: ['utm_source']};
            },
        }});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'https://e.com/?utm_source=x'});
        await idle(b);
        await sleep(20);
        eq(b.client.calls.map(c => c.action), ['clean']);
        eq(b.sel.setOwnerCalls, []);
        S.releaseSelection();
    }],
    ['a queued app event is dropped once an own source owns the clipboard (D17)', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'A'}, {delayMs: 30});
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'B'});
        await S.writeClipboard({kind: 'text', text: 'mine'});
        await idle(b);
        eq(b.client.calls, [record({kind: 'text', text: 'A', app_id: 'org.gnome.texteditor'})]);
        finish(b);
    }],
    ['the files-to-text fallback never reads a newer password manager offer', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, ['x-special/gnome-copied-files', TEXT],
            {'x-special/gnome-copied-files': 'nonsense', [TEXT]: 'plain'}, {delayMs: 30});
        await sleep(5);
        b.sel.offer(CLIPBOARD, ['x-kde-passwordManagerHint', TEXT],
            {'x-kde-passwordManagerHint': 'secret', [TEXT]: 'hunter2'});
        await idle(b);
        eq(b.client.calls, [record({kind: 'skip', reason: 'concealed'})]);
        eq(b.sel.transfers.map(t => t.mime), ['x-special/gnome-copied-files']);
        finish(b);
    }],
    ['Mutter taking over after a concealed owner exits is skipped unread (F1)', async () => {
        for (const nested of [false, true]) {
            const b = bench();
            b.sel.offer(CLIPBOARD, ['x-kde-passwordManagerHint', TEXT],
                {'x-kde-passwordManagerHint': 'secret', [TEXT]: 'tulip garden'});
            await idle(b);
            b.client.take();
            const mutter = Meta.SelectionSourceMemory.new(TEXT, new GLib.Bytes(bytes('tulip garden')));
            // Mutter may announce its copy before or after the old owner's removal.
            if (!nested)
                b.sel.drop(CLIPBOARD);
            b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'tulip garden'}, {source: mutter});
            if (nested)
                b.sel._emit('owner-changed', CLIPBOARD, null);
            await idle(b);
            eq(b.client.calls.filter(c => c.args.kind !== 'skip' || c.args.reason !== 'empty'),
                [record({kind: 'skip', reason: 'concealed'})]);
            eq(b.sel.transfers, []);
            finish(b);
        }
    }],
    ['only the first memory source after a concealed owner is skipped', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, ['x-kde-passwordManagerHint', TEXT],
            {'x-kde-passwordManagerHint': 'secret', [TEXT]: 'tulip garden'});
        await idle(b);
        const memory = text => Meta.SelectionSourceMemory.new(TEXT, new GLib.Bytes(bytes(text)));
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'tulip garden'}, {source: memory('tulip garden')});
        await idle(b);
        b.client.take();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'from a shell entry'}, {source: memory('from a shell entry')});
        await idle(b);
        eq(b.client.calls, [record({kind: 'text', text: 'from a shell entry', app_id: 'org.gnome.texteditor'})]);
        finish(b);
    }],
    ['a memory source after an ordinary owner is recorded', async () => {
        const b = bench();
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'plain'});
        await idle(b);
        b.client.take();
        const mutter = Meta.SelectionSourceMemory.new(TEXT, new GLib.Bytes(bytes('plain')));
        b.sel.offer(CLIPBOARD, [TEXT], {[TEXT]: 'plain'}, {source: mutter});
        await idle(b);
        eq(b.client.calls, [record({kind: 'text', text: 'plain', app_id: 'org.gnome.texteditor'})]);
        finish(b);
    }],
    ['a higher clear_seq clears; the first sight clears only a pending clear (§7.7)', () => {
        const h = (seq, pending = false) => ({status: 'running', clear_seq: seq, clear_pending: pending});
        // Enable or unlock with nothing pending: nothing happens.
        eq(W.followClearSeq(null, h(0)), {seq: 0, clear: false});
        eq(W.followClearSeq(null, h(3)), {seq: 3, clear: false});
        // The lock clear came while the extension was disabled.
        eq(W.followClearSeq(null, h(4, true)), {seq: 4, clear: true});
        // While enabled: every higher seq clears once.
        eq(W.followClearSeq(4, h(4, true)), {seq: 4, clear: false});
        eq(W.followClearSeq(4, h(5, true)), {seq: 5, clear: true});
        // A restarted service counts from zero again.
        eq(W.followClearSeq(5, h(0)), {seq: 0, clear: false});
        eq(W.followClearSeq(5, h(1, true)), {seq: 1, clear: true});
        // Not running, or no seq: remember nothing new.
        eq(W.followClearSeq(2, {status: 'stopped', clear_seq: 9, clear_pending: true}), {seq: 2, clear: false});
        eq(W.followClearSeq(null, undefined), {seq: null, clear: false});
    }],
    ['window-backed apps fall back to the WM class', () => {
        const display = {focus_window: {get_wm_class: () => 'KeePassXC'}};
        eq(W.focusAppId({focus_app: {get_id: () => 'window:12'}}, display), 'keepassxc');
    }],
    ['focus app ids are normalized', () => {
        const display = {focus_window: {get_wm_class: () => 'Firefox'}};
        eq(W.focusAppId(null, display), 'firefox');
        const tracker = {focus_app: {get_id: () => 'org.gnome.TextEditor.desktop'}};
        eq(W.focusAppId(tracker, display), 'org.gnome.texteditor');
        eq(W.focusAppId(null, {focus_window: null}), null);
    }],
]);
