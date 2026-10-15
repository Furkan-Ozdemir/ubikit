// SPDX-License-Identifier: GPL-3.0-or-later
import {classifyMimes, IMAGE_MIMES, TEXT_MIMES, X11_META_TARGETS}
    from '../../extension/ubikit@furkan.github.io/clipboard/classify.js';
import {done, eq, readJson, test} from './harness.js';

for (const c of readJson('tests/vectors/clipboard-mime.json'))
    test(`classify: ${c.name}`, () => eq(classifyMimes(c.mimes), c.expected));

test('priority lists are the spec ones', () => {
    eq(TEXT_MIMES, ['text/plain;charset=utf-8', 'UTF8_STRING', 'text/plain', 'STRING', 'TEXT']);
    eq(IMAGE_MIMES, ['image/png', 'image/jpeg', 'image/webp', 'image/bmp', 'image/tiff', 'image/gif']);
    eq(X11_META_TARGETS, ['TARGETS', 'MULTIPLE', 'TIMESTAMP', 'SAVE_TARGETS']);
});

test('font, audio, video and model types block rewriting', () => {
    for (const blocker of ['font/ttf', 'audio/ogg', 'video/mp4', 'model/gltf+json', 'x-special/foo'])
        eq(classifyMimes(['text/plain', blocker]).rewritable, false);
    eq(classifyMimes(['text/plain', 'text/x-moz-url-priv', 'chromium/x-web-custom-data']).rewritable, true);
});

done();
