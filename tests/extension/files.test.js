// SPDX-License-Identifier: GPL-3.0-or-later
import {buildCopiedFiles, buildUriList, parseCopiedFiles, parseUriList, pathToUri, uriToPath}
    from '../../extension/ubikit@furkan.github.io/clipboard/files.js';
import {done, eq, test} from './harness.js';

test('gnome-copied-files round trip with spaces and unicode', () => {
    const paths = ['/home/u/Belgeler/rapor 1.pdf', '/tmp/çiçek.txt'];
    const text = buildCopiedFiles(paths);
    eq(text, 'copy\nfile:///home/u/Belgeler/rapor%201.pdf\nfile:///tmp/%C3%A7i%C3%A7ek.txt');
    eq(parseCopiedFiles(text), {op: 'copy', paths});
    eq(parseCopiedFiles('cut\nfile:///a\n'), {op: 'cut', paths: ['/a']});
});

test('gnome-copied-files rejects other operations and non-file URIs', () => {
    eq(parseCopiedFiles('move\nfile:///a'), null);
    eq(parseCopiedFiles('copy'), null);
    eq(parseCopiedFiles('copy\nhttps://example.com/a'), null);
    eq(parseCopiedFiles('copy\nfile:///bad%ZZ'), null);
});

test('uri lists are files only when every line is file://', () => {
    eq(parseUriList('file:///a\r\nfile://localhost/b%20c\r\n'), ['/a', '/b c']);
    eq(parseUriList('# comment\nfile:///a\n'), ['/a']);
    eq(parseUriList('file:///a\nhttps://example.com/\n'), null);
    eq(parseUriList('https://example.com/'), null);
    eq(parseUriList(''), null);
    eq(buildUriList(['/a', '/b c']), 'file:///a\r\nfile:///b%20c\r\n');
});

test('uri helpers', () => {
    eq(pathToUri('/x/a#b?c'), 'file:///x/a%23b%3Fc');
    eq(uriToPath('file:///x/a%23b%3Fc'), '/x/a#b?c');
    eq(uriToPath('file://remote/x'), null);
});

done();
