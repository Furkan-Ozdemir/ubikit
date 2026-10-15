// SPDX-License-Identifier: GPL-3.0-or-later
// Inside the Ubikit button, left of the icon and the readouts: the latest
// copy label (spec §16.6) and, from the shelf task, the shelf button.
import Clutter from 'gi://Clutter';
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
    }

    /** Slot for the shelf task's top bar button. */
    addShelfButton(button) {
        this._actor.add_child(button);
    }

    destroy() {
        this._actor.destroy();
        this._actor = null;
        this._label = null;
    }
}
