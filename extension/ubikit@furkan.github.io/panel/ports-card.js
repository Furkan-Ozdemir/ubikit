// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// Tools tab: the Port Manager card (spec §7.4, §16.2). Up to six of the
// user's own ports, each with Terminate (an inline confirmation) and Open
// in browser; other users' ports only as a count. Decisions come from
// PortsCardLogic; process names, addresses and the service's sentences
// are plain St.Label text (D16). The card reads no settings.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {_} from '../i18n/gettext.js';

import {browserUrl, debounce, InlineConfirm, PortsCardLogic} from './app-mgmt-model.js';

// A burst of new revs (a kill's result, then the socket units) lists once.
const RELIST_MS = 200;

const TIMERS = {
    add: (ms, cb) => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
        cb();
        return GLib.SOURCE_REMOVE;
    }),
    remove: id => GLib.source_remove(id),
};

function nowMs() {
    return Math.floor(GLib.get_monotonic_time() / 1000);
}

function plainLabel(styleClass) {
    const label = new St.Label({style_class: styleClass, x_expand: true, y_align: Clutter.ActorAlign.CENTER});
    label.clutter_text.use_markup = false;
    label.clutter_text.line_wrap = true;
    return label;
}

export class PortsCard {
    constructor({client, extensionPath, getState, closeMenu = null}) {
        this._client = client;
        this._getState = getState;
        this._closeMenu = closeMenu;
        this._logic = new PortsCardLogic();
        this._confirm = new InlineConfirm({now: nowMs});
        // The listed row ({rev, row}) asked about: its rev is the one the
        // user saw, also when a newer list arrives meanwhile (D17).
        this._confirmRow = null;
        this._failText = null;
        this._actionsKey = null;
        this._failTimer = 0;
        this._rows = new Map();
        this._relist = debounce(TIMERS, RELIST_MS, () => this._list());

        this.actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-tool-card ubikit-appmgmt-card',
            x_expand: true});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header'});
        header.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-ports-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        header.add_child(new St.Label({text: _('Port Manager'), style_class: 'ubikit-tool-title'}));
        this.actor.add_child(header);

        this._summary = plainLabel('ubikit-appmgmt-summary ubikit-secondary');
        this.actor.add_child(this._summary);
        this._listBox = new St.BoxLayout({vertical: true, style_class: 'ubikit-appmgmt-list', x_expand: true});
        this.actor.add_child(this._listBox);
        this._others = plainLabel('ubikit-appmgmt-note ubikit-secondary');
        this.actor.add_child(this._others);
        this._message = plainLabel('ubikit-appmgmt-note');
        this.actor.add_child(this._message);

        const buttons = new St.BoxLayout({style_class: 'ubikit-tool-buttons'});
        this._showAll = new St.Button({label: _('Show all…'), style_class: 'button', can_focus: true});
        this._showAll.connect('clicked', () => this._openAll());
        buttons.add_child(this._showAll);
        this.actor.add_child(buttons);
        this._sync();
    }

    _state() {
        return this._getState() ?? null;
    }

    // ---- calls -------------------------------------------------------------

    async _list() {
        if (!this._client)
            return;
        const call = this._logic.nextList(this._state());
        if (!call)
            return;
        const reply = await this._client.invoke(call.feature, call.action, call.args, {quiet: true});
        if (!this.actor)
            return;
        this._logic.listed(reply);
        this._sync();
        // The rev may have moved while the call ran, or a kill was refused.
        if (this._logic.wantsList(this._state()))
            this._list();
    }

    async _kill() {
        const call = this._logic.kill(this._confirmRow);
        if (!call) {
            this._cancel();
            return;
        }
        if (this._confirm.run() === null)
            return;
        this._sync();
        let detail = null;
        const reply = await this._client?.invoke(call.feature, call.action, call.args,
            {quiet: true, onError: message => {
                detail = message;
            }});
        if (!this.actor)
            return;
        const ok = reply !== null && reply !== undefined;
        const key = this._confirm.key;
        this._confirm.finish(ok, nowMs());
        if (ok) {
            this._confirmRow = null;
            // The confirmation hides with the focused button: keep the keyboard in the card.
            this._sync();
            const widgets = this._rows.get(key);
            if (widgets?.main.is_mapped())
                widgets.main.grab_key_focus();
            return;
        }
        // An old rev or a port that moved: say why, then list again once.
        this._failText = detail;
        this._logic.refused();
        this._scheduleFailEnd();
        this._list();
        this._sync();
    }

    _openBrowser(key) {
        const url = browserUrl(this._logic.find(key)?.row);
        if (url === null)
            return;
        try {
            Gio.AppInfo.launch_default_for_uri(`http://${url}/`,
                global.create_app_launch_context(0, -1));
        } catch (e) {
            console.warn(`Ubikit: cannot open the port in a browser: ${e.message}`);
            return;
        }
        this._closeMenu?.();
    }

    _openAll() {
        for (const step of this._logic.openAll()) {
            if (step.openSettings)
                this._client?.openSettings(step.openSettings);
            if (step.closeMenu)
                this._closeMenu?.();
        }
    }

    // ---- inline confirmation ---------------------------------------------

    _toggleActions(key) {
        if (this._confirm.phase !== 'idle')
            return;
        this._actionsKey = this._actionsKey === key ? null : key;
        this._sync();
    }

    _ask(key) {
        const listed = this._logic.find(key);
        if (!listed || !this._confirm.ask(key))
            return;
        this._confirmRow = listed;
        this._failText = null;
        this._actionsKey = null;
        this._sync();
        this._rows.get(key)?.cancel.grab_key_focus();
    }

    _cancel() {
        const key = this._confirm.key;
        this._confirm.cancel();
        if (this._confirm.phase === 'idle')
            this._confirmRow = null;
        this._sync();
        const widgets = key !== null ? this._rows.get(key) : null;
        if (widgets?.main.is_mapped())
            widgets.main.grab_key_focus();
    }

    _scheduleFailEnd() {
        if (this._failTimer)
            GLib.source_remove(this._failTimer);
        this._failTimer = 0;
        const wait = this._confirm.remaining(nowMs());
        if (wait <= 0)
            return;
        this._failTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, wait, () => {
            this._failTimer = 0;
            if (this._confirm.tick(nowMs()) === 'idle') {
                this._confirmRow = null;
                this._failText = null;
            } else {
                this._scheduleFailEnd();
            }
            this._sync();
            return GLib.SOURCE_REMOVE;
        });
    }

    // ---- rows ----------------------------------------------------------------

    _buildRow(key) {
        const box = new St.BoxLayout({vertical: true, style_class: 'ubikit-appmgmt-row', x_expand: true});
        const main = new St.Button({style_class: 'ubikit-tool-row-main ubikit-appmgmt-row-main', can_focus: true,
            x_expand: true, x_align: Clutter.ActorAlign.FILL});
        const line = new St.BoxLayout({style_class: 'ubikit-appmgmt-row-line', x_expand: true});
        const text = plainLabel('ubikit-appmgmt-row-text');
        line.add_child(text);
        const badge = new St.BoxLayout({style_class: 'ubikit-appmgmt-badge', y_align: Clutter.ActorAlign.CENTER});
        badge.add_child(new St.Widget({style_class: 'ubikit-appmgmt-dot', y_align: Clutter.ActorAlign.CENTER}));
        badge.add_child(new St.Label({text: _('All interfaces'), style_class: 'ubikit-appmgmt-badge-text',
            y_align: Clutter.ActorAlign.CENTER}));
        line.add_child(badge);
        main.set_child(line);
        main.connect('clicked', () => this._toggleActions(key));
        box.add_child(main);

        const actions = new St.BoxLayout({style_class: 'ubikit-appmgmt-actions', visible: false});
        const terminate = new St.Button({label: _('Terminate'), style_class: 'button', can_focus: true});
        terminate.connect('clicked', () => this._ask(key));
        const open = new St.Button({label: _('Open in browser'), style_class: 'button', can_focus: true});
        open.connect('clicked', () => this._openBrowser(key));
        actions.add_child(terminate);
        actions.add_child(open);
        box.add_child(actions);

        const confirm = new St.BoxLayout({vertical: true, style_class: 'ubikit-appmgmt-confirm', visible: false,
            reactive: true});
        const question = plainLabel('ubikit-appmgmt-confirm-title');
        confirm.add_child(question);
        const status = plainLabel('ubikit-appmgmt-confirm-status ubikit-secondary');
        confirm.add_child(status);
        const buttons = new St.BoxLayout({style_class: 'ubikit-appmgmt-confirm-buttons',
            x_align: Clutter.ActorAlign.END});
        const cancel = new St.Button({label: _('Cancel'), style_class: 'button', can_focus: true});
        cancel.connect('clicked', () => this._cancel());
        const accept = new St.Button({label: _('Terminate'), style_class: 'button ubikit-appmgmt-destructive',
            can_focus: true});
        accept.connect('clicked', () => this._kill());
        buttons.add_child(cancel);
        buttons.add_child(accept);
        confirm.add_child(buttons);
        // Esc cancels here, before the menu sees it and closes.
        confirm.connect('key-press-event', (_actor, event) => {
            if (event.get_key_symbol() !== Clutter.KEY_Escape)
                return Clutter.EVENT_PROPAGATE;
            this._cancel();
            return Clutter.EVENT_STOP;
        });
        box.add_child(confirm);
        return {box, main, text, badge, actions, open, confirm, question, status, cancel, accept};
    }

    _syncRow(widgets, row) {
        widgets.text.text = row.text;
        widgets.badge.visible = row.allInterfaces;
        widgets.open.visible = row.browser;
        const phase = this._confirm.phase;
        const asked = phase !== 'idle' && this._confirm.key === row.key && this._confirmRow !== null;
        widgets.actions.visible = !asked && phase === 'idle' && this._actionsKey === row.key;
        widgets.confirm.visible = asked;
        if (!asked)
            return;
        widgets.question.text = this._logic.confirmText(this._confirmRow);
        let status = '';
        if (phase === 'running')
            status = _('Working…');
        else if (phase === 'failed')
            status = this._failText ?? _('Could not complete.');
        widgets.status.text = status;
        widgets.status.visible = status !== '';
        const live = phase === 'confirming';
        for (const button of [widgets.cancel, widgets.accept]) {
            button.reactive = live;
            button.can_focus = live;
        }
    }

    _sync() {
        if (!this.actor)
            return;
        const state = this._state();
        const view = this._logic.view(state, this._logic.rows);
        const keys = new Set(view.rows.map(r => r.key));
        // A question about a row that is gone has nothing left to ask, and
        // its failure nothing to show it on (it would only block the others).
        const phase = this._confirm.phase;
        if ((phase === 'confirming' || phase === 'failed') && !keys.has(this._confirm.key)) {
            this._confirm.cancel();
            this._confirmRow = null;
            this._failText = null;
            if (this._failTimer) {
                GLib.source_remove(this._failTimer);
                this._failTimer = 0;
            }
        }
        if (this._actionsKey !== null && !keys.has(this._actionsKey))
            this._actionsKey = null;

        this._summary.text = view.summary ?? '';
        this._summary.visible = view.summary !== null;
        const focus = global.stage.get_key_focus();
        for (const [key, widgets] of this._rows) {
            if (keys.has(key))
                continue;
            if (focus !== null && widgets.box.contains(focus))
                this._showAll.grab_key_focus();
            widgets.box.destroy();
            this._rows.delete(key);
        }
        view.rows.forEach((row, index) => {
            let widgets = this._rows.get(row.key);
            if (!widgets) {
                widgets = this._buildRow(row.key);
                this._rows.set(row.key, widgets);
                this._listBox.insert_child_at_index(widgets.box, index);
            } else if (this._listBox.get_child_at_index(index) !== widgets.box) {
                this._listBox.set_child_at_index(widgets.box, index);
            }
            this._syncRow(widgets, row);
        });
        this._listBox.visible = state?.status === 'running' && view.rows.length > 0;
        this._others.text = view.others ?? '';
        this._others.visible = view.others !== null;
        const message = this._logic.message(state);
        this._message.text = message ?? '';
        this._message.visible = message !== null;
    }

    // ---- card contract -------------------------------------------------------

    /** A state changed: redraw, and list again when the shown list is stale. */
    update() {
        if (!this.actor)
            return;
        this._sync();
        if (this._logic.wantsList(this._state()))
            this._relist();
    }

    /** Lists once per opening (spec §16.1). */
    onMenuOpen() {
        if (!this.actor)
            return;
        this._logic.opened();
        this._list();
        this._sync();
    }

    /** No calls while the menu is closed; a question asked is dropped. */
    onMenuClose() {
        if (!this.actor)
            return;
        this._logic.closed();
        this._relist.cancel();
        this._actionsKey = null;
        if (this._confirm.phase === 'confirming') {
            this._confirm.cancel();
            this._confirmRow = null;
        }
        this._sync();
    }

    destroy() {
        this._relist.cancel();
        if (this._failTimer) {
            GLib.source_remove(this._failTimer);
            this._failTimer = 0;
        }
        this._logic.closed();
        this._rows.clear();
        this.actor?.destroy();
        this.actor = null;
        this._client = null;
        this._closeMenu = null;
    }
}
