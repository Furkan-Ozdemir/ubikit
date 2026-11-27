// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab: the quick panel card (spec §14.3, §7.7).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';

import {activeLauncherPanel} from '../launcher/active.js';
import {formatAccelerator} from './model.js';

// The menu closes first; the panel comes 100 ms later (spec §7.7).
const OPEN_DELAY_MS = 100;

/** The bound shortcut as "Ctrl+Super+V", or null while it is off. */
function shortcutHint(state) {
    if (state?.status !== 'running' || state.shortcut_enabled !== true)
        return null;
    const accel = Array.isArray(state.shortcut) ? state.shortcut[0] : state.shortcut;
    return formatAccelerator(accel);
}

export class LauncherCard {
    constructor({extensionPath, getState, closeMenu = null}) {
        this._getState = getState;
        this._closeMenu = closeMenu;
        this._timer = 0;

        this.actor = new St.BoxLayout({vertical: true, x_expand: true, style_class: 'ubikit-tool-card'});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header'});
        header.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-launcher-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        header.add_child(new St.Label({text: _('Quick panel'), style_class: 'ubikit-tool-title',
            y_align: Clutter.ActorAlign.CENTER}));
        this.actor.add_child(header);

        this._shortcut = new St.Label({style_class: 'ubikit-secondary'});
        this.actor.add_child(this._shortcut);

        const buttons = new St.BoxLayout({style_class: 'ubikit-tool-buttons'});
        this._open = new St.Button({label: _('Open quick panel'), style_class: 'button', can_focus: true});
        this._open.connect('clicked', () => this._openSoon());
        buttons.add_child(this._open);
        this.actor.add_child(buttons);
        this.update();
    }

    _openSoon() {
        this._closeMenu?.();
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, OPEN_DELAY_MS, () => {
            this._timer = 0;
            activeLauncherPanel()?.open();
            return GLib.SOURCE_REMOVE;
        });
    }

    // Updates in place: the button keeps the keyboard focus across state changes.
    update() {
        if (!this.actor)
            return;
        const state = this._getState();
        const hint = shortcutHint(state);
        if (this._shortcut.text !== (hint ?? ''))
            this._shortcut.text = hint ?? '';
        this._shortcut.visible = hint !== null;
        this._open.reactive = state?.status === 'running';
    }

    onMenuOpen() {
        this.update();
    }

    onMenuClose() {}

    destroy() {
        if (this._timer) {
            GLib.source_remove(this._timer);
            this._timer = 0;
        }
        this.actor?.destroy();
        this.actor = null;
        this._closeMenu = null;
    }
}
