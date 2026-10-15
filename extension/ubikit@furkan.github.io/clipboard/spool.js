// SPDX-License-Identifier: GPL-3.0-or-later
// Streams large clipboard data straight into $XDG_RUNTIME_DIR/ubikit/spool
// (spec §5.6, D6): 0700 directory, private 0600 file, no bytes kept in the
// Shell. The daemon validates, reads and deletes the file.
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';

import {getSelection} from './source.js';

export function spoolDir() {
    return GLib.build_filenamev([GLib.get_user_runtime_dir(), 'ubikit', 'spool']);
}

function ensureDir() {
    const dir = spoolDir();
    if (GLib.mkdir_with_parents(dir, 0o700) !== 0)
        throw new Error('cannot create the spool directory');
    Gio.File.new_for_path(dir).set_attribute_uint32('unix::mode', 0o700,
        Gio.FileQueryInfoFlags.NOFOLLOW_SYMLINKS, null);
    return dir;
}

/**
 * Copies CLIPBOARD's `mime` into a new spool file: `{uuid}` on success,
 * `{tooLarge: true}` (file removed) past `maxBytes`. Rejects on errors or
 * when `cancellable` fires (the file is removed in both cases).
 */
export function spoolTransfer(mime, maxBytes, cancellable, sel = getSelection()) {
    const uuid = GLib.uuid_string_random();
    const file = Gio.File.new_for_path(GLib.build_filenamev([ensureDir(), uuid]));
    const stream = file.create(Gio.FileCreateFlags.PRIVATE, null);
    const discard = () => {
        try {
            file.delete(null);
        } catch {
            // Already gone.
        }
    };
    return new Promise((resolve, reject) => {
        sel.transfer_async(Meta.SelectionType.SELECTION_CLIPBOARD, mime, maxBytes + 1, stream, cancellable,
            (source, res) => {
                try {
                    source.transfer_finish(res);
                    stream.close(null);
                    const size = file.query_info('standard::size',
                        Gio.FileQueryInfoFlags.NOFOLLOW_SYMLINKS, null).get_size();
                    if (size > maxBytes) {
                        discard();
                        resolve({tooLarge: true});
                    } else {
                        resolve({uuid});
                    }
                } catch (e) {
                    try {
                        stream.close(null);
                    } catch {
                        // Closed already.
                    }
                    discard();
                    reject(e);
                }
            });
    });
}
