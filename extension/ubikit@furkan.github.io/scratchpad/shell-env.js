// SPDX-License-Identifier: GPL-3.0-or-later
// The real `env` of ScratchpadShell (spec §10.2): every GNOME Shell 46 /
// Mutter 14 call the scratchpad window placement makes.
// tests/extension/scratchpad-model.test.js fakes the same shape.
/* global global */
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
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
        // `fn(window, began)` for every move/resize grab the compositor starts or ends.
        onGrabOp: fn => {
            const ids = [
                global.display.connect('grab-op-begin', (_display, win) => fn(win, true)),
                global.display.connect('grab-op-end', (_display, win) => fn(win, false)),
            ];
            return () => {
                for (const id of ids.splice(0))
                    global.display.disconnect(id);
            };
        },
        appIdOf: win => win.get_gtk_application_id?.() ?? null,
        wmClassOf: win => win.get_wm_class() ?? null,
        // A NORMAL toplevel with no parent; the app's dialogs are not.
        isMainWindow: win => win.get_window_type() === Meta.WindowType.NORMAL && !win.get_transient_for(),
        // MetaWindow `shown`: the window is mapped and has its app id by then.
        // MetaWindowActor `first-frame` never fires for a Wayland client in
        // Mutter 14 (measured in an isolated headless shell); ScratchpadShell
        // only takes the first emission (a hidden scratchpad is unmanaged and
        // comes back as a new MetaWindow).
        onShown: (win, fn) => subscribe(win, ['shown'], fn),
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
