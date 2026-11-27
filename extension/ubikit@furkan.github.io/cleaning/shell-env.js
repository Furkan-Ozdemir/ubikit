// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// The real `env` of CleaningMode (spec §9.2): shellModalEnv() plus the
// pointer, timers, OSD, overlay, session and monitor calls of GNOME Shell 46.
// tests/extension/cleaning-mode.test.js fakes the same shape.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as LoginManager from 'resource:///org/gnome/shell/misc/loginManager.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {activeLauncherPanel} from '../launcher/active.js';
import {clipboardCore, showOsd} from '../shortcuts.js';
import {shellModalEnv} from '../ui/shell-env.js';
import {CleaningOverlay} from './overlay.js';

const BUTTONS_MASK = Clutter.ModifierType.BUTTON1_MASK | Clutter.ModifierType.BUTTON2_MASK |
    Clutter.ModifierType.BUTTON3_MASK | Clutter.ModifierType.BUTTON4_MASK | Clutter.ModifierType.BUTTON5_MASK;

/**
 * fn(active) whenever the Active property of this login session changes
 * (VT switch, fast user switching); returns the unsubscribe function.
 */
function onSessionActive(fn) {
    let proxy = null;
    let id = 0;
    let off = false;
    LoginManager.getLoginManager().getCurrentSessionProxy().then(session => {
        if (off || !session)
            return;
        proxy = session;
        id = session.connect('g-properties-changed', (_proxy, changed) => {
            if (changed.lookup_value('Active', null) !== null)
                fn(session.Active);
        });
    }).catch(e => console.warn(`Ubikit: cleaning mode cannot follow the session: ${e.message}`));
    return () => {
        off = true;
        if (proxy && id)
            proxy.disconnect(id);
        proxy = null;
        id = 0;
    };
}

/** @param {{closeMenu: () => void}} p closes the Ubikit menu */
export function shellCleaningEnv({closeMenu}) {
    return {
        ...shellModalEnv(),
        pointerButtonsHeld: () => (global.get_pointer()[2] & BUTTONS_MASK) !== 0,
        timeout: (ms, fn) => {
            const run = () => {
                fn();
                return GLib.SOURCE_REMOVE;
            };
            // Whole seconds (the safety and minute timers) wake up together with other sources.
            return ms >= 1000 && ms % 1000 === 0
                ? GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, ms / 1000, run)
                : GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, run);
        },
        clearTimeout: id => GLib.source_remove(id),
        nowMs: () => GLib.get_monotonic_time() / 1000,
        // CleaningMode passes msgids; they are translated here.
        osd: (iconName, text) => showOsd(iconName, _(text)),
        closeUbikitSurfaces: () => {
            clipboardCore()?.quickWindow?.close();
            activeLauncherPanel()?.close('cleaning');
            closeMenu?.();
        },
        buildOverlay: options => new CleaningOverlay(options),
        onSessionActive,
        onMonitorsChanged: fn => {
            const id = Main.layoutManager.connect('monitors-changed', () => fn());
            return () => Main.layoutManager.disconnect(id);
        },
        // G1 (spec §4.1) blocked the media keys and the gestures under the NONE
        // action mode (capabilities.js), so neither fallback is built: CleaningMode
        // calls these only when MEDIA_KEYS_VIA_INJECTION / !GESTURES_BLOCKED.
        suppressAccelerators: () => () => {},
        disableSwipes: () => () => {},
    };
}
