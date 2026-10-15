// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// G2 probe (spec §4.2): logs drag-begin/drag-end, the SELECTION_DND MIME
// types and 16 ms pointer samples, shows the shelf-dnd prototype window on
// drag-begin and moves it under the pointer on its first frame. Read the
// log with: journalctl --user -b -o cat _COMM=gnome-shell | grep '\[dnd-probe\]'
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const APP_ID = 'io.github.furkan.Ubikit.ShelfProbe';
const APP_PATH = '/io/github/furkan/Ubikit/ShelfProbe';

function nowMs() {
    return Math.round(GLib.get_monotonic_time() / 1000);
}

function log(message) {
    console.log(`[dnd-probe] t=${nowMs()} ${message}`);
}

export default class DndProbe extends Extension {
    enable() {
        this._handlers = [
            [Main.xdndHandler, Main.xdndHandler.connect('drag-begin', () => this._begin())],
            [Main.xdndHandler, Main.xdndHandler.connect('drag-end', () => this._end())],
            [global.display, global.display.connect('window-created', (_d, win) => this._created(win))],
        ];
        this._sampler = 0;
        this._samples = [];
        this._beganAt = 0;
        this._frame = null;
        this._hideId = 0;
        log('enabled');
    }

    _begin() {
        this._beganAt = nowMs();
        const mimes = global.display.get_selection().get_mimetypes(Meta.SelectionType.SELECTION_DND);
        const focus = global.display.focus_window;
        log(`drag-begin mimes=${JSON.stringify(mimes)} focus=${focus?.get_gtk_application_id() ?? focus?.get_wm_class() ?? null}`);
        this._samples = [];
        if (this._sampler)
            GLib.source_remove(this._sampler);
        this._sampler = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 16, () => {
            const [x, y] = global.get_pointer();
            this._samples.push([x, y]);
            return GLib.SOURCE_CONTINUE;
        });
        if (this._hideId)
            GLib.source_remove(this._hideId);
        this._hideId = 0;
        const [x, y] = global.get_pointer();
        this._action('show', [new GLib.Variant('(ii)', [x, y])]);
    }

    _action(name, params) {
        Gio.DBus.session.call(APP_ID, APP_PATH, 'org.freedesktop.Application', 'ActivateAction',
            new GLib.Variant('(sava{sv})', [name, params, {}]),
            null, Gio.DBusCallFlags.NONE, -1, null, (conn, res) => {
                try {
                    conn.call_finish(res);
                    log(`${name} sent after ${nowMs() - this._beganAt} ms`);
                } catch (e) {
                    log(`${name} failed: ${e.message}`);
                }
            });
    }

    _end() {
        if (this._sampler)
            GLib.source_remove(this._sampler);
        this._sampler = 0;
        let distinct = 0;
        for (let i = 1; i < this._samples.length; i++) {
            const [a, b] = [this._samples[i - 1], this._samples[i]];
            if (a[0] !== b[0] || a[1] !== b[1])
                distinct++;
        }
        log(`drag-end after ${nowMs() - this._beganAt} ms samples=${this._samples.length} changes=${distinct}`);
        // Hidden again so the next drag maps (and measures) a fresh window.
        if (this._hideId)
            GLib.source_remove(this._hideId);
        this._hideId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 1500, () => {
            this._hideId = 0;
            this._action('hide', []);
            return GLib.SOURCE_REMOVE;
        });
    }

    _created(win) {
        // A Wayland window has no app id yet at window-created (measured in
        // the G2 run: wm_class and gtk_application_id are null), so the
        // probe window is recognised on its first frame instead.
        const createdAt = nowMs();
        const actor = win.get_compositor_private();
        if (!actor)
            return;
        this._dropFrame();
        const id = actor.connect('first-frame', () => {
            this._dropFrame();
            if (win.get_gtk_application_id() !== APP_ID && win.get_wm_class() !== APP_ID)
                return;
            log(`window-created ${this._beganAt ? `${createdAt - this._beganAt} ms after drag-begin` : 'outside a drag'}`);
            const [x, y] = global.get_pointer();
            win.move_frame(true, x - 170, y + 16);
            win.make_above();
            win.stick();
            log(`first-frame ${this._beganAt ? `${nowMs() - this._beganAt} ms after drag-begin` : ''} placed=${x - 170},${y + 16}`);
        });
        this._frame = [actor, id];
    }

    _dropFrame() {
        if (this._frame) {
            const [actor, id] = this._frame;
            actor.disconnect(id);
            this._frame = null;
        }
    }

    disable() {
        for (const [object, id] of this._handlers)
            object.disconnect(id);
        this._handlers = [];
        if (this._sampler)
            GLib.source_remove(this._sampler);
        this._sampler = 0;
        if (this._hideId)
            GLib.source_remove(this._hideId);
        this._hideId = 0;
        this._dropFrame();
        log('disabled');
    }
}
