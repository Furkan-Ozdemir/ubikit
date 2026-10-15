// SPDX-License-Identifier: GPL-3.0-or-later
// Pure: what a clipboard offer is, from its MIME types alone (spec §6.1).
// No gi:// imports, so plain gjs tests and the Python extension share the
// vectors in tests/vectors/clipboard-mime.json.

export const TEXT_MIMES = ['text/plain;charset=utf-8', 'UTF8_STRING', 'text/plain', 'STRING', 'TEXT'];
export const IMAGE_MIMES = ['image/png', 'image/jpeg', 'image/webp', 'image/bmp', 'image/tiff', 'image/gif'];
export const X11_META_TARGETS = ['TARGETS', 'MULTIPLE', 'TIMESTAMP', 'SAVE_TARGETS'];

const PASSWORD_HINT = 'x-kde-passwordManagerHint';
const COPIED_FILES = 'x-special/gnome-copied-files';
const URI_LIST = 'text/uri-list';
const BLOCKING = /^(image|audio|video|application|font|model)\//;

function blocks(mime) {
    return BLOCKING.test(mime) || mime.startsWith('x-special/') || mime === PASSWORD_HINT;
}

export function classifyMimes(mimes) {
    const set = new Set(mimes);
    const concealed = set.has(PASSWORD_HINT);
    let files = null;
    if (set.has(COPIED_FILES))
        files = COPIED_FILES;
    else if (set.has(URI_LIST))
        files = URI_LIST;
    const image = IMAGE_MIMES.find(m => set.has(m)) ?? null;
    const text = TEXT_MIMES.find(m => set.has(m)) ?? null;
    const html = set.has('text/html');
    const rewritable = !concealed && files === null && image === null && text !== null &&
        !mimes.some(blocks);
    return {concealed, files, image, text, html, rewritable};
}
