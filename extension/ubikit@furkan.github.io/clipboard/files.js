// SPDX-License-Identifier: GPL-3.0-or-later
// Pure: GNOME's file clipboard formats (x-special/gnome-copied-files and
// text/uri-list) to and from local paths. Only file:// URIs are files.

export function uriToPath(uri) {
    if (!uri.startsWith('file://'))
        return null;
    let rest = uri.slice('file://'.length);
    if (rest.startsWith('localhost/'))
        rest = rest.slice('localhost'.length);
    if (!rest.startsWith('/'))
        return null;
    try {
        return decodeURIComponent(rest);
    } catch {
        return null;
    }
}

export function pathToUri(path) {
    return `file://${path.split('/').map(segment => encodeURIComponent(segment)).join('/')}`;
}

function paths(lines) {
    const out = [];
    for (const line of lines) {
        const path = uriToPath(line);
        if (path === null)
            return null;
        out.push(path);
    }
    return out;
}

export function parseCopiedFiles(text) {
    const lines = text.split(/\r?\n/).filter(line => line.length > 0);
    if (lines.length < 2 || !['copy', 'cut'].includes(lines[0]))
        return null;
    const list = paths(lines.slice(1));
    return list === null ? null : {op: lines[0], paths: list};
}

export function parseUriList(text) {
    const lines = text.split(/\r?\n/).map(line => line.trim())
        .filter(line => line.length > 0 && !line.startsWith('#'));
    return lines.length === 0 ? null : paths(lines);
}

export function buildCopiedFiles(list) {
    return `copy\n${list.map(pathToUri).join('\n')}`;
}

export function buildUriList(list) {
    return `${list.map(pathToUri).join('\r\n')}\r\n`;
}
