// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab: the Shelf card (spec §16.5).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import St from 'gi://St';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {activeShelfShell} from '../shelf/shelf-shell.js';
import {shelfCardModel} from '../shelf/drag-model.js';

export function shelfIcon(extensionPath) {
    return Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-shelf-symbolic.svg`);
}

export class ShelfCard {
    constructor({client, extensionPath, getState, closeMenu = null}) {
        this._client = client;
        this._getState = getState;
        this._closeMenu = closeMenu;
        this.actor = new St.BoxLayout({vertical: true, x_expand: true, style_class: 'ubikit-shelf-card'});

        const header = new St.BoxLayout({style_class: 'ubikit-tool-header', x_expand: true});
        header.add_child(new St.Icon({gicon: shelfIcon(extensionPath), style_class: 'popup-menu-icon'}));
        header.add_child(new St.Label({text: _('Shelf'), style_class: 'ubikit-shelf-card-title',
            y_align: Clutter.ActorAlign.CENTER}));
        this._count = new St.Label({style_class: 'ubikit-secondary', x_expand: true,
            x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.CENTER});
        header.add_child(this._count);
        this.actor.add_child(header);

        const buttons = new St.BoxLayout({style_class: 'ubikit-shelf-card-buttons', x_expand: true});
        this._open = new St.Button({label: _('Open shelf'), style_class: 'button', can_focus: true, x_expand: true});
        this._open.connect('clicked', () => {
            // The shelf opens below the icon, where the menu is.
            this._closeMenu?.();
            const shell = activeShelfShell();
            if (shell)
                shell.open('panel');
            else
                this._client?.invoke('shelf', 'open', {reason: 'panel'});
        });
        this._clear = new St.Button({label: _('Clear all'), style_class: 'button', can_focus: true, x_expand: true});
        this._clear.connect('clicked', () => this._client?.invoke('shelf', 'clear', {}));
        buttons.add_child(this._open);
        buttons.add_child(this._clear);
        this.actor.add_child(buttons);

        this._shortcut = new St.Label({style_class: 'ubikit-secondary'});
        this.actor.add_child(this._shortcut);
        this.update();
    }

    // Updates in place: the buttons keep the keyboard focus across state changes.
    update() {
        if (!this.actor)
            return;
        const model = shelfCardModel(this._getState());
        const count = ngettext('%d item', '%d items', model.count).replace('%d', () => String(model.count));
        if (this._count.text !== count)
            this._count.text = count;
        this._open.reactive = model.running;
        this._clear.reactive = model.running && model.clearable;
        this._shortcut.text = model.shortcut ?? '';
        this._shortcut.visible = model.shortcut !== null;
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
