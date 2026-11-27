// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab: the scratchpad card (spec §14.3).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import St from 'gi://St';

import {gettext as _, ngettext, pgettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {scratchpadCardModel} from '../scratchpad/scratchpad-model.js';

export class ScratchpadCard {
    constructor({client, extensionPath, getState, closeMenu = null}) {
        this._client = client;
        this._getState = getState;
        this._closeMenu = closeMenu;

        this.actor = new St.BoxLayout({vertical: true, x_expand: true,
            style_class: 'ubikit-tool-card ubikit-scratchpad-card'});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header'});
        header.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-scratchpad-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        header.add_child(new St.Label({text: pgettext('tool', 'Scratchpad'), style_class: 'ubikit-tool-title',
            y_align: Clutter.ActorAlign.CENTER}));
        this.actor.add_child(header);

        this._count = new St.Label({style_class: 'ubikit-secondary'});
        this.actor.add_child(this._count);
        this._shortcut = new St.Label({style_class: 'ubikit-secondary'});
        this.actor.add_child(this._shortcut);
        // The daemon's message (a save or activation failure), as plain text.
        this._message = new St.Label({style_class: 'ubikit-warning-text'});
        this._message.clutter_text.line_wrap = true;
        this.actor.add_child(this._message);

        const buttons = new St.BoxLayout({style_class: 'ubikit-tool-buttons'});
        this._open = new St.Button({label: _('Open scratchpad'), style_class: 'button', can_focus: true});
        this._open.connect('clicked', () => {
            this._closeMenu?.();
            this._client?.invoke('scratchpad', 'open');
        });
        buttons.add_child(this._open);
        this.actor.add_child(buttons);
        this.update();
    }

    // Updates in place: the button keeps the keyboard focus across state changes.
    update() {
        if (!this.actor)
            return;
        const state = this._getState();
        const model = scratchpadCardModel(state);
        const count = ngettext('%d scratchpad', '%d scratchpads', model.padCount)
            .replace('%d', () => String(model.padCount));
        if (this._count.text !== count)
            this._count.text = count;
        if (this._shortcut.text !== (model.shortcut ?? ''))
            this._shortcut.text = model.shortcut ?? '';
        this._shortcut.visible = model.shortcut !== null;
        const message = typeof state?.message === 'string' ? state.message : '';
        if (this._message.text !== message)
            this._message.text = message;
        this._message.visible = message !== '';
        this._open.reactive = model.running;
    }

    onMenuOpen() {
        this.update();
    }

    onMenuClose() {}

    destroy() {
        this.actor?.destroy();
        this.actor = null;
        this._client = null;
        this._closeMenu = null;
    }
}
