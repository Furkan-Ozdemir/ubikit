// SPDX-License-Identifier: GPL-3.0-or-later
/* global global, TextDecoder */
// Tools tab: the manual URL cleaning card (spec §16.4, §9.4).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';

import {writeClipboard} from '../clipboard/source.js';
import {readMime} from '../clipboard/watcher.js';
import {urlStatus} from './tools-model.js';

const DELAY_MS = 150;
// The cleaner takes links of at most 64 KiB (ubikit_core::url_clean::MAX_URL).
const MAX_TEXT = 64 << 10;

export class UrlCard {
    constructor({client, getState, extensionPath}) {
        this._client = client;
        this._getState = getState;
        this._seq = 0;
        this._timer = 0;
        this._destroyed = false;
        this._result = urlStatus(null);

        this.actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-tool-card', x_expand: true});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header'});
        header.add_child(new St.Icon({gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-link-clean-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        header.add_child(new St.Label({text: _('Clean URL'), style_class: 'ubikit-tool-title'}));
        this.actor.add_child(header);

        this._entry = new St.Entry({hint_text: _('Paste a URL'), can_focus: true, x_expand: true,
            style_class: 'ubikit-tool-search'});
        this._entry.clutter_text.connect('text-changed', () => this._queueClean());
        this.actor.add_child(this._entry);

        this._output = new St.Label({style_class: 'ubikit-url-output', visible: false, x_expand: true});
        this._output.clutter_text.selectable = true;
        this._output.clutter_text.reactive = true;
        this._output.clutter_text.line_wrap = true;
        this.actor.add_child(this._output);
        this._status = new St.Label({style_class: 'ubikit-secondary', visible: false});
        this._status.clutter_text.line_wrap = true;
        this.actor.add_child(this._status);

        const buttons = new St.BoxLayout({style_class: 'ubikit-tool-buttons'});
        const paste = new St.Button({label: _('Paste'), style_class: 'button', can_focus: true});
        paste.connect('clicked', () => this._paste());
        this._copyButton = new St.Button({label: _('Copy'), style_class: 'button', can_focus: true, reactive: false});
        this._copyButton.connect('clicked', () => this._copy());
        const clear = new St.Button({label: _('Clear field'), style_class: 'button', can_focus: true});
        clear.connect('clicked', () => this._entry.set_text(''));
        buttons.add_child(paste);
        buttons.add_child(this._copyButton);
        buttons.add_child(clear);
        this.actor.add_child(buttons);
    }

    update() {}

    // A clean cut short by the last close (or its stale result) is redone.
    onMenuOpen() {
        if (this._entry.get_text().trim())
            this._queueClean();
    }

    onMenuClose() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        this._seq++;
    }

    _queueClean() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, DELAY_MS, () => {
            this._timer = 0;
            this._clean();
            return GLib.SOURCE_REMOVE;
        });
    }

    async _clean() {
        const text = this._entry.get_text().trim();
        const seq = ++this._seq;
        const res = text ? await this._client.invoke('url_cleaner', 'clean', {text}, {quiet: true}) : null;
        if (seq !== this._seq)
            return;
        // No reply (service down) is not an invalid URL: show nothing.
        this._show(text && res ? urlStatus(res) : urlStatus(null));
    }

    _show(result) {
        this._result = result;
        this._output.visible = result.text !== null;
        this._output.text = result.text ?? '';
        this._copyButton.reactive = result.text !== null;
        let status = null;
        if (result.kind === 'invalid')
            status = _('Paste a valid URL.');
        else if (result.kind === 'unchanged')
            status = _('Nothing to clean.');
        else if (result.kind === 'cleaned')
            status = `${_('URL cleaned.')} ${_('Removed %s').replace('%s', () => result.removed.join(', '))}`;
        this._status.visible = status !== null;
        this._status.text = status ?? '';
    }

    async _paste() {
        let bytes;
        try {
            bytes = await readMime(global.display.get_selection(), 'text/plain;charset=utf-8', MAX_TEXT);
        } catch (e) {
            console.debug(`Ubikit: cannot read the clipboard: ${e.message}`);
            return;
        }
        if (this._destroyed || !(bytes instanceof Uint8Array))
            return;
        this._entry.set_text(new TextDecoder('utf-8').decode(bytes).trim());
    }

    async _copy() {
        if (this._result.text !== null && !(await writeClipboard({kind: 'text', text: this._result.text})))
            global.display.get_sound_player().play_from_theme('bell', _('Cannot copy'), null);
    }

    destroy() {
        this._destroyed = true;
        this.onMenuClose();
        this.actor.destroy();
    }
}
