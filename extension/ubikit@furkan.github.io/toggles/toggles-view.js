// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// The quick toggles rows (spec §8.4): the Controls tab and the quick panel
// host the same view. Rows are built once and updated in place, so a click
// never destroys the actor it came from. No notifications (spec §14.4): a
// result shows in its row.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {allHidden, FAIL_SHOW_MS, initialUi, noteResults, onCancel, onClick, onConfirm, onReply, ROW_IDS, rowModels}
    from './toggles-model.js';

const FEATURE = 'quick_toggles';

// Functions, so gettext runs after the extension bound its domain.
const TITLES = {
    'empty-trash': () => _('Empty the Trash'),
    'eject-all': () => _('Eject all disks'),
    'show-hidden': () => _('Show hidden files'),
    'hide-hidden': () => _('Hide hidden files'),
};

function fill(template, value) {
    return template.replace('%d', () => String(value));
}

function subtitleText(subtitle) {
    switch (subtitle.kind) {
    case 'items':
        return fill(ngettext('%d item', '%d items', subtitle.count), subtitle.count);
    case 'trash-empty':
        return _('The Trash is empty');
    case 'trash-unavailable':
        return _("The Trash isn't available in this session");
    case 'disks':
        return fill(ngettext('%d disk', '%d disks', subtitle.count), subtitle.count);
    case 'no-disks':
        return _('No disks to eject');
    case 'working':
        return _('Working…');
    case 'failed':
        return subtitle.detail ? `${_('Could not complete.')} ${subtitle.detail}` : _('Could not complete.');
    default:
        return '';
    }
}

function nowMs() {
    return Math.floor(GLib.get_monotonic_time() / 1000);
}

// The service stamps results in UNIX seconds (`last.at`).
function wallSec() {
    return Date.now() / 1000;
}

export class TogglesView {
    constructor({client, extensionPath, getStates, closeMenu = null}) {
        this._client = client;
        this._extensionPath = extensionPath;
        this._getStates = getStates;
        this._closeMenu = closeMenu;
        this._ui = initialUi();
        this._timer = 0;
        this._rows = new Map();

        this.actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-toggle-view', x_expand: true});
        for (const id of ROW_IDS) {
            this._rows.set(id, this._buildRow(id));
            if (id === 'trash')
                this._buildConfirm();
        }
        this._buildAllHidden();
        this.update();
    }

    _buildRow(id) {
        const button = new St.Button({style_class: 'ubikit-toggle-row', can_focus: true, x_expand: true,
            x_align: Clutter.ActorAlign.FILL});
        const box = new St.BoxLayout({style_class: 'ubikit-toggle-row-box', x_expand: true});
        const icon = new St.Icon({style_class: 'ubikit-toggle-icon', icon_size: 16,
            y_align: Clutter.ActorAlign.CENTER});
        box.add_child(icon);
        const texts = new St.BoxLayout({vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER});
        const title = new St.Label({style_class: 'ubikit-toggle-title'});
        const subtitle = new St.Label({style_class: 'ubikit-toggle-subtitle ubikit-secondary'});
        texts.add_child(title);
        texts.add_child(subtitle);
        box.add_child(texts);
        button.set_child(box);
        button.connect('clicked', () => this._click(id));
        this.actor.add_child(button);
        return {button, icon, title, subtitle};
    }

    _buildConfirm() {
        this._confirm = new St.BoxLayout({vertical: true, style_class: 'ubikit-toggle-confirm', visible: false,
            reactive: true});
        this._confirm.add_child(new St.Label({text: _('Empty the Trash?'), style_class: 'ubikit-toggle-confirm-title'}));
        const body = new St.Label({text: _("All items in the Trash will be removed. This can't be undone."),
            style_class: 'ubikit-toggle-confirm-body ubikit-secondary'});
        body.clutter_text.line_wrap = true;
        this._confirm.add_child(body);
        const buttons = new St.BoxLayout({style_class: 'ubikit-toggle-confirm-buttons',
            x_align: Clutter.ActorAlign.END});
        this._cancelButton = new St.Button({label: _('Cancel'), style_class: 'button', can_focus: true});
        this._cancelButton.connect('clicked', () => this._cancel());
        this._emptyButton = new St.Button({label: _('Empty the Trash'),
            style_class: 'button ubikit-toggle-destructive', can_focus: true});
        this._emptyButton.connect('clicked', () => this._confirmEmpty());
        buttons.add_child(this._cancelButton);
        buttons.add_child(this._emptyButton);
        this._confirm.add_child(buttons);
        // Esc cancels here, before the menu sees it and closes.
        this._confirm.connect('key-press-event', (_actor, event) => {
            if (event.get_key_symbol() !== Clutter.KEY_Escape)
                return Clutter.EVENT_PROPAGATE;
            this._cancel();
            return Clutter.EVENT_STOP;
        });
        this.actor.add_child(this._confirm);
    }

    _buildAllHidden() {
        this._allHidden = new St.BoxLayout({vertical: true, style_class: 'ubikit-toggle-hidden-note',
            visible: false});
        const note = new St.Label({text: _('All actions are hidden. You can show them again in Settings.'),
            style_class: 'ubikit-secondary'});
        note.clutter_text.line_wrap = true;
        this._allHidden.add_child(note);
        const settings = new St.Button({label: _('Settings'), style_class: 'button', can_focus: true,
            x_align: Clutter.ActorAlign.START});
        settings.connect('clicked', () => {
            this._client?.openSettings(FEATURE);
            this._closeMenu?.();
        });
        this._allHidden.add_child(settings);
        this.actor.add_child(this._allHidden);
    }

    _state() {
        return this._getStates()?.get(FEATURE) ?? null;
    }

    _click(id) {
        const {ui, call} = onClick(this._ui, id, this._state());
        this._ui = ui;
        this._sync();
        if (ui.confirm === 'trash' && this._confirm.visible)
            this._cancelButton.grab_key_focus();
        if (call)
            this._send(id, call);
    }

    _confirmEmpty() {
        const {ui, call} = onConfirm(this._ui);
        this._ui = ui;
        this._sync();
        this._send('trash', call);
    }

    _cancel() {
        this._ui = onCancel(this._ui);
        this._sync();
        const trash = this._rows.get('trash').button;
        if (trash.visible && trash.can_focus)
            trash.grab_key_focus();
    }

    async _send(id, call) {
        // Quiet: a refused call shows in its row, with the service's reason,
        // instead of a notification.
        let detail = null;
        const reply = await this._client?.invoke(FEATURE, call.action, call.args,
            {quiet: true, onError: message => {
                detail = message;
            }});
        if (!this.actor)
            return;
        this._ui = onReply(this._ui, id, reply !== null && reply !== undefined, nowMs(), detail);
        this._sync();
    }

    /** Redraws from the current state. */
    update() {
        if (!this.actor)
            return;
        this._sync();
    }

    _sync() {
        const state = this._state();
        const now = nowMs();
        this._ui = noteResults(this._ui, state, now, wallSec());
        const rows = rowModels(state, this._ui, now);
        const shown = new Set(rows.map(r => r.id));
        for (const [id, widgets] of this._rows)
            widgets.button.visible = shown.has(id);
        let confirming = false;
        for (const row of rows) {
            const widgets = this._rows.get(row.id);
            widgets.icon.icon_name = row.icon;
            widgets.title.text = TITLES[row.title]();
            const text = subtitleText(row.subtitle);
            widgets.subtitle.text = text;
            widgets.subtitle.visible = text !== '';
            widgets.button.reactive = row.sensitive;
            widgets.button.can_focus = row.sensitive;
            confirming ||= row.confirming;
        }
        const focus = global.stage.get_key_focus();
        const focusLeaves = this._confirm.visible && !confirming && focus !== null && this._confirm.contains(focus);
        this._confirm.visible = confirming;
        // Keep the keyboard in the view when the confirmation goes away.
        if (focusLeaves)
            this._rows.get('trash').button.grab_key_focus();
        this._allHidden.visible = allHidden(state);
        this._scheduleRedraw(rows, now);
    }

    // One timer: redraw when the earliest failure on show expires.
    _scheduleRedraw(rows, now) {
        if (this._timer) {
            GLib.source_remove(this._timer);
            this._timer = 0;
        }
        const ends = rows.filter(r => r.subtitle.kind === 'failed')
            .map(r => this._ui.seen[r.id].ms + FAIL_SHOW_MS - now);
        if (ends.length === 0)
            return;
        const wait = Math.max(1, Math.min(...ends));
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, wait, () => {
            this._timer = 0;
            this.update();
            return GLib.SOURCE_REMOVE;
        });
    }

    /** Asks the service for fresh counts, once per opening. */
    onMenuOpen() {
        if (this._state()?.status === 'running')
            this._client?.invoke(FEATURE, 'refresh', {}, {quiet: true});
        this.update();
    }

    onMenuClose() {
        if (!this.actor || this._ui.confirm === null)
            return;
        this._ui = onCancel(this._ui);
        this._sync();
    }

    destroy() {
        if (this._timer) {
            GLib.source_remove(this._timer);
            this._timer = 0;
        }
        this.actor?.destroy();
        this.actor = null;
        this._rows.clear();
        this._client = null;
        this._closeMenu = null;
    }
}
