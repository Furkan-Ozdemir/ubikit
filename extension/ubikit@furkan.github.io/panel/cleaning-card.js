// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab: the cleaning mode card (spec §14.3, §9.5).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';

import {activeCleaningMode} from '../cleaning/cleaning-mode.js';

// The menu closes first; the lock comes 150 ms later (spec §9.5).
const LOCK_DELAY_MS = 150;

export class CleaningCard {
    constructor({extensionPath, getState, closeMenu = null}) {
        this._getState = getState;
        this._closeMenu = closeMenu;
        this._timer = 0;

        this.actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-tool-card', x_expand: true});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header'});
        header.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-cleaning-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        header.add_child(new St.Label({text: _('Cleaning mode'), style_class: 'ubikit-tool-title'}));
        this.actor.add_child(header);

        const body = new St.Label({text: _('Press Escape 5 times to unlock'), style_class: 'ubikit-secondary'});
        body.clutter_text.line_wrap = true;
        this.actor.add_child(body);

        const buttons = new St.BoxLayout({style_class: 'ubikit-tool-buttons'});
        this._lockButton = new St.Button({label: _('Lock keyboard now'), style_class: 'button', can_focus: true});
        this._lockButton.connect('clicked', () => this._lockSoon());
        buttons.add_child(this._lockButton);
        this.actor.add_child(buttons);
        this.update();
    }

    _lockSoon() {
        this._closeMenu?.();
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, LOCK_DELAY_MS, () => {
            this._timer = 0;
            activeCleaningMode()?.start('panel');
            return GLib.SOURCE_REMOVE;
        });
    }

    update() {
        if (!this.actor)
            return;
        this._lockButton.reactive = this._getState()?.status === 'running';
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
