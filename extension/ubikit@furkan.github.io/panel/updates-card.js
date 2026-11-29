// SPDX-License-Identifier: GPL-3.0-or-later
// Tools tab: the App Updates card (spec §9.4, §15.4, §16.2). The update
// counts from the state (no list: D16), "Checking…", "Restart required",
// Check now and Show updates…; opening the menu checks once (read only)
// when the last check is stale. Decisions come from UpdatesCardLogic; the
// lines are plain St.Label text. The card reads no settings and offers no
// update confirmation (D15).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {_} from '../i18n/gettext.js';

import {UpdatesCardLogic} from './app-mgmt-model.js';

// The summary, then the apt, snap and Flatpak lines.
const LINES = 4;

function nowS() {
    return Math.floor(GLib.get_real_time() / 1000000);
}

function plainLabel(styleClass) {
    const label = new St.Label({style_class: styleClass, x_expand: true, y_align: Clutter.ActorAlign.CENTER});
    label.clutter_text.use_markup = false;
    label.clutter_text.line_wrap = true;
    return label;
}

export class UpdatesCard {
    constructor({client, extensionPath, getState, closeMenu = null}) {
        this._client = client;
        this._getState = getState;
        this._closeMenu = closeMenu;
        this._logic = new UpdatesCardLogic();
        this._open = false;
        this._sending = false;

        this.actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-tool-card ubikit-appmgmt-card',
            x_expand: true});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header'});
        header.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-updates-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        this._title = new St.Label({style_class: 'ubikit-tool-title', y_align: Clutter.ActorAlign.CENTER});
        header.add_child(this._title);
        this.actor.add_child(header);

        this._lines = [];
        const box = new St.BoxLayout({vertical: true, style_class: 'ubikit-updates-lines', x_expand: true});
        for (let i = 0; i < LINES; i++) {
            const label = plainLabel(i === 0 ? 'ubikit-appmgmt-summary' : 'ubikit-appmgmt-note ubikit-secondary');
            label.visible = false;
            box.add_child(label);
            this._lines.push(label);
        }
        this.actor.add_child(box);
        this._checking = plainLabel('ubikit-appmgmt-note ubikit-secondary');
        this._checking.text = _('Checking…');
        this.actor.add_child(this._checking);
        this._reboot = plainLabel('ubikit-updates-reboot');
        this._reboot.text = _('Restart required');
        this.actor.add_child(this._reboot);

        const buttons = new St.BoxLayout({style_class: 'ubikit-tool-buttons'});
        this._checkNow = new St.Button({label: _('Check now'), style_class: 'button', can_focus: true});
        this._checkNow.connect('clicked', () => this._checkNowClicked());
        buttons.add_child(this._checkNow);
        this._show = new St.Button({label: _('Show updates…'), style_class: 'button', can_focus: true});
        this._show.connect('clicked', () => this._showAll());
        buttons.add_child(this._show);
        this.actor.add_child(buttons);
        this._sync();
    }

    _state() {
        return this._getState() ?? null;
    }

    // ---- calls -------------------------------------------------------------

    /** The stale check of this opening, once the state allows it. */
    _openCheck() {
        if (!this._client || !this._open || this._sending)
            return;
        const call = this._logic.onOpen(this._state(), nowS());
        if (call)
            this._check(call);
    }

    _checkNowClicked() {
        const state = this._state();
        if (!this._client || this._sending || state?.status !== 'running' || state.checking === true)
            return;
        this._check(this._logic.checkNow());
    }

    async _check(call) {
        if (!this._client || this._sending)
            return;
        this._sending = true;
        this._sync();
        // The new `checking` and counts arrive with the state signal.
        await this._client.invoke(call.feature, call.action, call.args, {quiet: true});
        if (!this.actor)
            return;
        this._sending = false;
        this._sync();
    }

    _showAll() {
        for (const step of this._logic.show()) {
            if (step.openSettings)
                this._client?.openSettings(step.openSettings);
            if (step.closeMenu)
                this._closeMenu?.();
        }
    }

    // ---- view ----------------------------------------------------------------

    _sync() {
        if (!this.actor)
            return;
        const state = this._state();
        const view = this._logic.view(state);
        this._title.text = view.title;
        this._lines.forEach((label, i) => {
            const text = view.lines[i] ?? null;
            label.text = text ?? '';
            label.visible = text !== null;
        });
        this._checking.visible = view.checking;
        this._reboot.visible = view.reboot;
        const live = state?.status === 'running' && !view.checking && !this._sending;
        if (!live && this._checkNow.has_key_focus() && this._show.is_mapped())
            this._show.grab_key_focus();
        this._checkNow.reactive = live;
        this._checkNow.can_focus = live;
    }

    // ---- card contract -------------------------------------------------------

    /** A state changed: redraw; a state that arrives after the opening may still be stale. */
    update() {
        if (!this.actor)
            return;
        this._sync();
        this._openCheck();
    }

    /** At most one read-only check per opening (spec §9.4, §16.1). */
    onMenuOpen() {
        if (!this.actor)
            return;
        this._open = true;
        this._openCheck();
        this._sync();
    }

    /** No calls while the menu is closed. */
    onMenuClose() {
        if (!this.actor)
            return;
        this._open = false;
        this._logic.closed();
        this._sync();
    }

    destroy() {
        this._open = false;
        this._logic.closed();
        this.actor?.destroy();
        this.actor = null;
        this._client = null;
        this._closeMenu = null;
    }
}
