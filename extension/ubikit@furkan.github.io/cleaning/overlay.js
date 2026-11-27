// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// The cleaning mode overlay (spec §9.2, §9.3): one reactive root over the
// whole stage, a view per monitor inside it. Only the Unlock buttons answer
// the mouse; the root stops every other event. ModalSurface makes the root
// modal and destroys it; CleaningMode drives the view.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import St from 'gi://St';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {UNLOCK_PRESSES} from './unlock.js';

const ICON_SIZE = 64;
// Logical pixels, padding included (a CSS width would leave the padding out).
const HUD_WIDTH = 280;
const HUD_MARGIN = 16;

// Events the root takes besides ModalSurface's key-press and button-press.
const STOPPED_EVENTS = ['button-release-event', 'scroll-event', 'touch-event', 'key-release-event'];

function cleaningIcon() {
    const file = Gio.File.new_for_uri(import.meta.url).get_parent().get_parent()
        .get_child('icons').get_child('ubikit-cleaning-symbolic.svg');
    return new Gio.FileIcon({file});
}

function label(text, styleClass) {
    const actor = new St.Label({text, style_class: styleClass, x_align: Clutter.ActorAlign.CENTER});
    actor.clutter_text.line_wrap = true;
    return actor;
}

export class CleaningOverlay {
    /**
     * @param {object} p
     * @param {boolean} p.visible "Keep screen visible": a see-through root and a HUD per monitor
     * @param {boolean} p.mediaNote add the "media keys still work" line (G1 fallback B)
     * @param {number} p.minutes the safety timer, for the remaining time line
     * @param {() => void} p.onUnlock an Unlock button was clicked
     */
    constructor({visible, mediaNote, minutes, onUnlock}) {
        this._visible = visible;
        this._mediaNote = mediaNote;
        this._minutes = minutes;
        this._onUnlock = onUnlock;
        this._progress = 0;
        this._views = [];
        this._rootGone = false;
        this._destroyed = false;
        this._icon = cleaningIcon();

        this.root = new St.Widget({
            reactive: true,
            can_focus: true,
            style_class: visible ? 'ubikit-cleaning-root ubikit-cleaning-root-visible' : 'ubikit-cleaning-root',
        });
        for (const signal of STOPPED_EVENTS)
            this.root.connect(signal, () => Clutter.EVENT_STOP);
        this.root.connect('destroy', () => {
            this._rootGone = true;
            this._views = [];
        });
        // The whole stage is "inside": the cleaning surface has no outside click.
        this.content = this.root;
        this._build();
    }

    /** Fills `n` of the progress dots. */
    setProgress(n) {
        this._progress = n;
        for (const view of this._views) {
            view.dots.forEach((dot, i) => {
                dot.style_class = i < n ? 'ubikit-cleaning-dot ubikit-cleaning-dot-on' : 'ubikit-cleaning-dot';
            });
        }
    }

    setRemaining(minutes) {
        this._minutes = minutes;
        const text = ngettext('Unlocks on its own in %d minute', 'Unlocks on its own in %d minutes', minutes)
            .replace('%d', () => String(minutes));
        for (const view of this._views)
            view.remaining.text = text;
    }

    /** Rebuilds the monitor views (monitors-changed); progress and remaining time are kept. */
    rebuild() {
        if (this._destroyed || this._rootGone)
            return;
        for (const view of this._views)
            view.actor.destroy();
        this._views = [];
        this._build();
    }

    destroy() {
        if (this._destroyed)
            return;
        this._destroyed = true;
        this._onUnlock = null;
        if (!this._rootGone)
            this.root.destroy();
        this._views = [];
    }

    _build() {
        this.root.set_position(0, 0);
        this.root.set_size(global.stage.width, global.stage.height);
        Main.layoutManager.monitors.forEach((monitor, index) => {
            const view = this._visible ? this._hud(index) : this._blackView(monitor);
            this.root.add_child(view.actor);
            this._views.push(view);
        });
        this.setProgress(this._progress);
        this.setRemaining(this._minutes);
    }

    _dots() {
        const box = new St.BoxLayout({style_class: 'ubikit-cleaning-dots', x_align: Clutter.ActorAlign.CENTER});
        const dots = [];
        for (let i = 0; i < UNLOCK_PRESSES; i++) {
            const dot = new St.Widget({style_class: 'ubikit-cleaning-dot', y_align: Clutter.ActorAlign.CENTER});
            box.add_child(dot);
            dots.push(dot);
        }
        return {box, dots};
    }

    _unlockButton() {
        // Not focusable: a key must never press it, only the mouse.
        const button = new St.Button({label: _('Unlock'), style_class: 'ubikit-cleaning-unlock', reactive: true,
            can_focus: false, x_align: Clutter.ActorAlign.CENTER});
        button.connect('clicked', () => this._onUnlock?.());
        return button;
    }

    /** Black mode: the monitor goes black with the message in the middle. */
    _blackView(monitor) {
        const actor = new St.Widget({style_class: 'ubikit-cleaning-monitor', layout_manager: new Clutter.BinLayout(),
            x: monitor.x, y: monitor.y, width: monitor.width, height: monitor.height});
        const box = new St.BoxLayout({vertical: true, style_class: 'ubikit-cleaning-box',
            x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER, x_expand: true, y_expand: true});
        box.add_child(new St.Icon({gicon: this._icon, icon_size: ICON_SIZE, style_class: 'ubikit-cleaning-icon',
            x_align: Clutter.ActorAlign.CENTER}));
        box.add_child(label(_('Keyboard locked for cleaning'), 'ubikit-cleaning-title'));
        box.add_child(label(_('Press Escape 5 times to unlock'), 'ubikit-cleaning-subtitle'));
        const {box: dotBox, dots} = this._dots();
        box.add_child(dotBox);
        box.add_child(this._unlockButton());
        box.add_child(label(_('Only the Unlock button responds to the mouse.'), 'ubikit-cleaning-hint'));
        const remaining = label('', 'ubikit-cleaning-hint');
        box.add_child(remaining);
        if (this._mediaNote)
            box.add_child(label(_('Volume, brightness and media keys still work while locked.'), 'ubikit-cleaning-hint'));
        actor.add_child(box);
        return {actor, dots, remaining};
    }

    /** Visible mode: a small HUD at the top right of the monitor, below the top bar. */
    _hud(index) {
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const work = Main.layoutManager.getWorkAreaForMonitor(index);
        const actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-cleaning-hud',
            width: HUD_WIDTH * scale, x: work.x + work.width - (HUD_WIDTH + HUD_MARGIN) * scale,
            y: work.y + HUD_MARGIN * scale});
        actor.add_child(label(_('Keyboard locked for cleaning'), 'ubikit-cleaning-title'));
        actor.add_child(label(_('Press Escape 5 times to unlock'), 'ubikit-cleaning-subtitle'));
        const {box: dotBox, dots} = this._dots();
        actor.add_child(dotBox);
        actor.add_child(this._unlockButton());
        const remaining = label('', 'ubikit-cleaning-hint');
        actor.add_child(remaining);
        return {actor, dots, remaining};
    }
}
