// SPDX-License-Identifier: GPL-3.0-or-later
// Inside the Ubikit button, left of the icon and the readouts: the latest
// copy label (spec §16.6) and, from the shelf task, the shelf button.
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import St from 'gi://St';

import {latestLabel} from './tools-model.js';

export class TopbarExtras {
    /** @param {{box: St.BoxLayout, client: object, quickWindow: {open(): (boolean|void)}}} p */
    constructor({box, client, quickWindow}) {
        this._client = client;
        this._quickWindow = quickWindow;
        this._actor = new St.BoxLayout({style_class: 'ubikit-topbar-extras', y_align: Clutter.ActorAlign.CENTER});
        this._label = new St.Label({style_class: 'ubikit-topbar-preview', reactive: true, track_hover: true,
            visible: false, y_align: Clutter.ActorAlign.CENTER});
        this._label.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        // Stopping the press keeps PanelMenu.Button from opening the menu;
        // other buttons, or no quick window (open() → false), open the menu.
        this._label.connect('button-press-event', (_actor, event) => {
            if (event.get_button() !== Clutter.BUTTON_PRIMARY || this._quickWindow.open() === false)
                return Clutter.EVENT_PROPAGATE;
            return Clutter.EVENT_STOP;
        });
        // PanelMenu.Button toggles its menu on a touch begin as well.
        this._label.connect('touch-event', (_actor, event) => {
            if (event.type() !== Clutter.EventType.TOUCH_BEGIN || this._quickWindow.open() === false)
                return Clutter.EVENT_PROPAGATE;
            return Clutter.EVENT_STOP;
        });
        this._actor.add_child(this._label);
        box.insert_child_at_index(this._actor, 0);
    }

    update(states) {
        const text = latestLabel(states);
        this._label.visible = text !== null;
        if (text !== null && this._label.text !== text)
            this._label.text = text;
        this._shelfButton?.update(states.get('shelf'));
    }

    /** Slot for the shelf task's top bar button. */
    addShelfButton(button) {
        this._shelfButton = button;
        this._actor.add_child(button);
    }

    destroy() {
        // The button goes with the box.
        this._shelfButton = null;
        this._actor.destroy();
        this._actor = null;
        this._label = null;
    }
}

/** Shelf button left of the Ubikit icon while the drop zone holds items (spec §10.5). */
export const ShelfButton = GObject.registerClass(
class ShelfButton extends St.Button {
    _init({gicon, onClick}) {
        super._init({style_class: 'ubikit-shelf-button', reactive: true, can_focus: true, visible: false,
            y_align: Clutter.ActorAlign.CENTER});
        const box = new St.BoxLayout();
        box.add_child(new St.Icon({gicon, style_class: 'system-status-icon'}));
        this._count = new St.Label({style_class: 'ubikit-shelf-count', y_align: Clutter.ActorAlign.CENTER});
        box.add_child(this._count);
        this.set_child(box);
        this.connect('clicked', () => onClick());
    }

    update(state) {
        const count = state?.count ?? 0;
        this.visible = state?.status === 'running' && state.drop_zone === true && count > 0;
        const text = String(count);
        if (this._count.text !== text)
            this._count.text = text;
    }
});
