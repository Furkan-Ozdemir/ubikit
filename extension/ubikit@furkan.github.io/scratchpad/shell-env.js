// SPDX-License-Identifier: GPL-3.0-or-later
// The real `env` of ScratchpadShell (spec §10.2): every GNOME Shell 46 /
// Mutter 14 call the scratchpad window placement makes.
// tests/extension/scratchpad-model.test.js fakes the same shape.
/* global global */
import GLib from 'gi://GLib';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

/** Connects `fn` to each of `signals` of `obj`; returns the disconnect function. */
function subscribe(obj, signals, fn) {
    const ids = signals.map(signal => obj.connect(signal, () => fn()));
    return () => {
        for (const id of ids.splice(0))
            obj.disconnect(id);
    };
}

/**
 * fn() once the window's actor has drawn its first frame. The actor exists
 * at window-created in Mutter 14; if not, it is looked up again from an idle.
 */
function onFirstFrame(win, fn) {
    let off = null;
    let idle = 0;
    const connect = () => {
        const actor = win.get_compositor_private();
        if (!actor)
            return false;
        const id = actor.connect('first-frame', () => fn());
        off = () => actor.disconnect(id);
        return true;
    };
    if (!connect()) {
        idle = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            idle = 0;
            connect();
            return GLib.SOURCE_REMOVE;
        });
    }
    return () => {
        if (idle)
            GLib.source_remove(idle);
        idle = 0;
        off?.();
        off = null;
    };
}

function plainRect(r) {
    return {x: r.x, y: r.y, width: r.width, height: r.height};
}

export function shellScratchpadEnv() {
    return {
        onWindowCreated: fn => {
            const id = global.display.connect('window-created', (_display, win) => fn(win));
            return () => global.display.disconnect(id);
        },
        listWindows: () => global.display.list_all_windows(),
        appIdOf: win => win.get_gtk_application_id?.() ?? null,
        wmClassOf: win => win.get_wm_class() ?? null,
        onFirstFrame,
        makeAbove: win => win.make_above(),
        stick: win => win.stick(),
        // Focus as for any activated window (D41); also leaves the overview.
        activate: win => Main.activateWindow(win),
        moveResize: (win, f) => win.move_resize_frame(true, f.x, f.y, f.width, f.height),
        frameOf: win => ({...plainRect(win.get_frame_rect()), monitor: win.get_monitor()}),
        onFrameChanged: (win, fn) => subscribe(win, ['size-changed', 'position-changed'], fn),
        onUnmanaged: (win, fn) => subscribe(win, ['unmanaged'], fn),
        workAreas: () => Main.layoutManager.monitors.map((_m, i) =>
            plainRect(Main.layoutManager.getWorkAreaForMonitor(i))),
        pointerMonitor: () => global.display.get_current_monitor(),
        scale: () => St.ThemeContext.get_for_stage(global.stage).scale_factor,
        timeout: (ms, fn) => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            fn();
            return GLib.SOURCE_REMOVE;
        }),
        clearTimeout: id => GLib.source_remove(id),
    };
}
