// SPDX-License-Identifier: GPL-3.0-or-later
/* global TextDecoder */
import GLib from 'gi://GLib';
import {CLIPBOARD, FakeSelection, PRIMARY, bytes, importWithMeta, runTests}
    from './fake-clipboard.js';

const S = await importWithMeta('../../extension/ubikit@furkan.github.io/clipboard/source.js');

function text(source, mime) {
    const ctx = GLib.MainContext.default();
    let out = null;
    let ready = false;
    source.read_async(mime, null, (src, res) => {
        const stream = src.read_finish(res);
        out = new TextDecoder().decode(stream.read_bytes(1 << 20, null).toArray());
        ready = true;
    });
    while (!ready)
        ctx.iteration(true);
    return out;
}

const tmp = GLib.dir_make_tmp('ubikit-source-XXXXXX');

runTests([
    ['G1 constants have the measured shape', () => {
        if (typeof S.MULTI_MIME !== 'boolean' || typeof S.CLEAR_BY_UNSET !== 'boolean')
            throw new Error('MULTI_MIME and CLEAR_BY_UNSET must be booleans');
        if (!Array.isArray(S.FILES_MIMES) || S.FILES_MIMES.length === 0)
            throw new Error('FILES_MIMES must list at least one MIME type');
        if (!S.MULTI_MIME && S.MultiSource !== null)
            throw new Error('MultiSource must be null on the F path');
    }],
    ['text is written with an own source and tracked as the owner', async () => {
        const sel = new FakeSelection();
        S.useSelection(sel);
        const ok = await S.writeClipboard({kind: 'text', text: 'merhaba'});
        if (!ok)
            throw new Error('write failed');
        const src = sel.owner(CLIPBOARD);
        if (!S.isOwnSource(src) || S.currentOwner() !== src)
            throw new Error('own source not tracked');
        if (sel.get_mimetypes(CLIPBOARD)[0] !== 'text/plain;charset=utf-8')
            throw new Error(`mimes ${sel.get_mimetypes(CLIPBOARD)}`);
        if (text(src, 'text/plain;charset=utf-8') !== 'merhaba')
            throw new Error('wrong bytes');
        S.releaseSelection();
        if (sel.handlerCount !== 0)
            throw new Error('owner tracking not disconnected');
    }],
    ['only the last four own sources count as own', async () => {
        const sel = new FakeSelection();
        S.useSelection(sel);
        await S.writeClipboard({kind: 'text', text: '0'});
        const first = sel.owner(CLIPBOARD);
        for (let i = 1; i <= 4; i++)
            await S.writeClipboard({kind: 'text', text: `${i}`});
        if (S.isOwnSource(first))
            throw new Error('fifth-oldest source still own');
        if (!S.isOwnSource(sel.owner(CLIPBOARD)))
            throw new Error('newest source not own');
        const app = sel.offer(CLIPBOARD, ['text/plain'], {'text/plain': 'x'});
        if (S.isOwnSource(app) || S.currentOwner() !== app)
            throw new Error('app source confused with own');
        S.releaseSelection();
    }],
    ['files use FILES_MIMES and the first one is offered', async () => {
        const sel = new FakeSelection();
        S.useSelection(sel);
        await S.writeClipboard({kind: 'files', paths: ['/tmp/a b.txt']});
        const src = sel.owner(CLIPBOARD);
        const mimes = sel.get_mimetypes(CLIPBOARD);
        if (mimes[0] !== S.FILES_MIMES[0])
            throw new Error(`mimes ${mimes}`);
        const expected = {
            'x-special/gnome-copied-files': 'copy\nfile:///tmp/a%20b.txt',
            'text/uri-list': 'file:///tmp/a%20b.txt\r\n',
            'text/plain;charset=utf-8': '/tmp/a b.txt',
        };
        if (text(src, mimes[0]) !== expected[mimes[0]])
            throw new Error('wrong file list');
        S.releaseSelection();
    }],
    ['images are read from the file; a missing file writes nothing', async () => {
        const sel = new FakeSelection();
        S.useSelection(sel);
        const path = `${tmp}/a.png`;
        GLib.file_set_contents(path, bytes('\x89PNG fake'));
        if (!await S.writeClipboard({kind: 'image', path}))
            throw new Error('image write failed');
        if (sel.get_mimetypes(CLIPBOARD)[0] !== 'image/png')
            throw new Error('not image/png');
        const before = sel.setOwnerCalls.length;
        if (await S.writeClipboard({kind: 'image', path: `${tmp}/missing.png`}))
            throw new Error('missing image written');
        if (sel.setOwnerCalls.length !== before)
            throw new Error('clipboard changed on failure');
        S.releaseSelection();
    }],
    ['batch and snapshot follow MULTI_MIME', async () => {
        const sel = new FakeSelection();
        S.useSelection(sel);
        await S.writeClipboard({kind: 'batch', text: 'a\nb', html: '<p>a</p><p>b</p>'});
        const mimes = sel.get_mimetypes(CLIPBOARD);
        const want = S.MULTI_MIME ? ['text/plain;charset=utf-8', 'text/html'] : ['text/plain;charset=utf-8'];
        if (JSON.stringify(mimes) !== JSON.stringify(want))
            throw new Error(`batch mimes ${mimes}`);
        const entries = [
            {mime: 'text/html', bytes: new GLib.Bytes(bytes('<b>x</b>'))},
            {mime: 'text/plain;charset=utf-8', bytes: new GLib.Bytes(bytes('x'))},
        ];
        await S.writeClipboard({kind: 'snapshot', entries});
        const snap = sel.get_mimetypes(CLIPBOARD);
        const wantSnap = S.MULTI_MIME ? ['text/html', 'text/plain;charset=utf-8'] : ['text/plain;charset=utf-8'];
        if (JSON.stringify(snap) !== JSON.stringify(wantSnap))
            throw new Error(`snapshot mimes ${snap}`);
        const before = sel.setOwnerCalls.length;
        const imageOnly = [{mime: 'image/png', bytes: new GLib.Bytes(bytes('png'))}];
        const wrote = await S.writeClipboard({kind: 'snapshot', entries: imageOnly});
        if (!S.MULTI_MIME && (wrote || sel.setOwnerCalls.length !== before))
            throw new Error('F path must not restore a snapshot without text');
        S.releaseSelection();
    }],
    ['clearSelections empties CLIPBOARD and PRIMARY with own sources', () => {
        const sel = new FakeSelection();
        S.useSelection(sel);
        sel.offer(CLIPBOARD, ['text/plain'], {'text/plain': 'secret'});
        sel.offer(PRIMARY, ['text/plain'], {'text/plain': 'secret'});
        S.clearSelections();
        for (const type of [CLIPBOARD, PRIMARY]) {
            const owner = sel.owner(type);
            if (S.CLEAR_BY_UNSET ? owner !== null : !S.isOwnSource(owner))
                throw new Error(`selection ${type} not cleared`);
        }
        if (sel.setOwnerCalls.length !== 2 || !sel.setOwnerCalls.every(c => S.isOwnSource(c.source)))
            throw new Error('clear must own the selections first');
        S.releaseSelection();
    }],
]);
