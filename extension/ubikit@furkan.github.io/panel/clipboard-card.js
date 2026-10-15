// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// Tools tab: the clipboard history card (spec §16.3). A click only copies.
// The list exists only while the menu is open.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Pango from 'gi://Pango';
import St from 'gi://St';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {MULTI_MIME, writeClipboard} from '../clipboard/source.js';
import {payloadForWrite, segmentsMarkup} from '../history/quick-model.js';
import {clipboardCardModel} from './tools-model.js';

const ID = 'clipboard_history';
const PAGE = 30;
const SEARCH_DELAY_MS = 60;
const COPIED_MS = 1500;

function iconButton(iconName, accessibleName, handler) {
    const b = new St.Button({style_class: 'ubikit-icon-button', can_focus: true, accessible_name: accessibleName,
        child: new St.Icon({icon_name: iconName, icon_size: 16})});
    b.connect('clicked', handler);
    return b;
}

export class ClipboardCard {
    constructor({client, getState, extensionPath}) {
        this._client = client;
        this._getState = getState;
        this._open = false;
        this._seq = 0;
        this._items = [];
        this._total = 0;
        this._rev = null;
        this._query = '';
        this._confirming = false;
        this._copiedId = null;
        this._sources = new Set();
        this._renderId = 0;
        this._searchId = 0;
        this._copiedTimer = 0;
        // Key → focusable row/footer button of the last render, so a
        // rebuild can hand the key focus to the rebuilt counterpart.
        this._focusables = new Map();
        this._rowIds = [];

        this.actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-tool-card', x_expand: true});
        const header = new St.BoxLayout({style_class: 'ubikit-tool-header', x_expand: true});
        header.add_child(new St.Icon({gicon: Gio.icon_new_for_string(`${extensionPath}/icons/ubikit-clipboard-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        const titles = new St.BoxLayout({vertical: true, x_expand: true});
        titles.add_child(new St.Label({text: _('Clipboard history'), style_class: 'ubikit-tool-title'}));
        this._hint = new St.Label({style_class: 'ubikit-secondary', visible: false});
        titles.add_child(this._hint);
        header.add_child(titles);
        this._switch = new PopupMenu.Switch(false);
        this._switchButton = new St.Button({child: this._switch, can_focus: true, y_align: Clutter.ActorAlign.CENTER,
            accessible_name: _('Save clipboard history')});
        this._switchButton.connect('clicked', () =>
            this._client.invoke(ID, 'set_recording', {value: !this._switch.state}));
        header.add_child(this._switchButton);
        this.actor.add_child(header);

        this._search = new St.Entry({hint_text: _('Search copied text'), can_focus: true, x_expand: true,
            style_class: 'ubikit-tool-search'});
        this._search.clutter_text.connect('text-changed', () => this._queueSearch());
        this.actor.add_child(this._search);

        this._list = new St.BoxLayout({vertical: true, x_expand: true});
        this._scroll = new St.ScrollView({style_class: 'ubikit-tool-list', hscrollbar_policy: St.PolicyType.NEVER,
            vscrollbar_policy: St.PolicyType.AUTOMATIC, x_expand: true, child: this._list});
        const adjustment = this._scroll.vadjustment ?? this._scroll.vscroll.adjustment;
        this._adjustment = adjustment;
        this._adjustmentId = adjustment.connect('notify::value', () => {
            if (adjustment.value + adjustment.page_size >= adjustment.upper - 40 && this._items.length < this._total)
                this._fetch(false);
        });
        this.actor.add_child(this._scroll);

        this._footer = new St.BoxLayout({style_class: 'ubikit-tool-footer', x_expand: true});
        this.actor.add_child(this._footer);
        this.update();
    }

    _later(ms, fn) {
        const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            this._sources.delete(id);
            fn();
            return GLib.SOURCE_REMOVE;
        });
        this._sources.add(id);
        return id;
    }

    _cancel(id) {
        if (id && this._sources.delete(id))
            GLib.source_remove(id);
        return 0;
    }

    /** Called on every panel render: switch, hint, counts; refetch on a new `rev`. */
    update() {
        const m = clipboardCardModel(this._getState());
        this._switch.state = m.recording;
        this._switchButton.reactive = m.running;
        this._hint.visible = m.shortcut !== null;
        if (m.shortcut)
            this._hint.text = m.shortcut;
        this._counts = m;
        this._queueRender();
        if (this._open && m.rev !== null && m.rev !== this._rev)
            this._fetch(true);
    }

    onMenuOpen() {
        this._open = true;
        this._fetch(true);
    }

    onMenuClose() {
        this._open = false;
        this._seq++;
        for (const id of this._sources)
            GLib.source_remove(id);
        this._sources.clear();
        this._renderId = this._searchId = this._copiedTimer = 0;
        this._items = [];
        this._rev = null;
        this._confirming = false;
        this._copiedId = null;
        this._list.destroy_all_children();
        this._rowIds = [];
        for (const key of [...this._focusables.keys()]) {
            if (!key.startsWith('footer:'))
                this._focusables.delete(key);
        }
    }

    _queueSearch() {
        this._searchId = this._cancel(this._searchId);
        this._searchId = this._later(SEARCH_DELAY_MS, () => {
            this._searchId = 0;
            this._query = this._search.get_text().trim();
            this._fetch(true);
        });
    }

    async _fetch(reset) {
        if (!this._open)
            return;
        const seq = ++this._seq;
        const offset = reset ? 0 : this._items.length;
        const limit = reset ? Math.max(PAGE, Math.min(200, this._items.length)) : PAGE;
        const res = await this._client.invoke(ID, 'list', {query: this._query, offset, limit}, {quiet: true});
        if (!this._open || seq !== this._seq || !res)
            return;
        this._rev = res.rev;
        this._total = res.total;
        this._items = reset ? res.items : this._items.concat(res.items);
        this._queueRender();
    }

    // Rows hold the clicked button; they are rebuilt only from an idle.
    _queueRender() {
        if (this._renderId)
            return;
        const id = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._sources.delete(id);
            this._renderId = 0;
            this._render();
            return GLib.SOURCE_REMOVE;
        });
        this._sources.add(id);
        this._renderId = id;
    }

    _itemText(item) {
        if (item.kind === 'text')
            return segmentsMarkup(item.preview);
        if (item.kind === 'image')
            return GLib.markup_escape_text(`${_('Image')} · ${item.image.width}×${item.image.height}`, -1);
        const {count, names} = item.files;
        const text = count <= names.length
            ? names.join(', ')
            : ngettext('%d file', '%d files', count).replace('%d', () => String(count));
        return GLib.markup_escape_text(text, -1);
    }

    _row(item) {
        const row = new St.BoxLayout({style_class: 'ubikit-tool-row', x_expand: true});
        const main = new St.Button({style_class: 'ubikit-tool-row-main', can_focus: true, x_expand: true,
            accessible_name: _('Copy')});
        const label = new St.Label({x_expand: true});
        label.clutter_text.single_line_mode = false;
        label.clutter_text.line_wrap = true;
        label.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        label.clutter_text.set_markup(this._itemText(item));
        main.set_child(label);
        main.connect('clicked', () => this._copy(item.id));
        row.add_child(this._focusable(`${item.id}:main`, main));
        const time = GLib.DateTime.new_from_unix_local(Math.floor(item.copied_at)).format('%H:%M');
        row.add_child(new St.Label({text: time, style_class: 'ubikit-secondary', y_align: Clutter.ActorAlign.CENTER}));
        row.add_child(this._focusable(`${item.id}:up`, iconButton('go-up-symbolic', _('Move up'),
            () => this._mutate('move', {id: item.id, delta: -1}))));
        row.add_child(this._focusable(`${item.id}:down`, iconButton('go-down-symbolic', _('Move down'),
            () => this._mutate('move', {id: item.id, delta: 1}))));
        row.add_child(this._focusable(`${item.id}:pin`, iconButton('view-pin-symbolic',
            item.pinned ? _('Unpin') : _('Pin'), () => this._mutate('pin', {id: item.id, pinned: !item.pinned}))));
        const copied = this._copiedId === item.id;
        row.add_child(this._focusable(`${item.id}:copy`, iconButton(copied ? 'object-select-symbolic' : 'edit-copy-symbolic',
            copied ? _('Copied') : _('Copy'), () => this._copy(item.id))));
        row.add_child(this._focusable(`${item.id}:delete`, iconButton('user-trash-symbolic', _('Delete'),
            () => this._mutate('delete', {ids: [item.id]}))));
        if (item.pinned)
            row.add_style_class_name('ubikit-tool-row-pinned');
        return row;
    }

    _focusable(key, actor) {
        this._focusables.set(key, actor);
        return actor;
    }

    /** Key of the row/footer button holding the key focus, '' for another actor in them, else null. */
    _focusedKey() {
        const focus = global.stage.get_key_focus();
        if (!focus || !(this._list.contains(focus) || this._footer.contains(focus)))
            return null;
        for (const [key, actor] of this._focusables) {
            if (actor.contains(focus))
                return key;
        }
        return '';
    }

    // The rebuilt counterpart: the same button, the same button of the row
    // now at that place, the first footer button, else the search field.
    _restoreFocus(key, oldRowIds) {
        let target = this._focusables.get(key);
        const sep = key.lastIndexOf(':');
        if (!target && key.startsWith('footer:'))
            target = [...this._focusables].find(([k]) => k.startsWith('footer:'))?.[1];
        if (!target && sep > 0 && this._rowIds.length > 0) {
            const index = Math.min(Math.max(oldRowIds.indexOf(key.slice(0, sep)), 0), this._rowIds.length - 1);
            target = this._focusables.get(`${this._rowIds[index]}${key.slice(sep)}`);
        }
        (target ?? this._search).grab_key_focus();
    }

    // A rebuild destroys the focused button: hand the focus on (see _restoreFocus).
    _render() {
        const focused = this._focusedKey();
        const oldRowIds = this._rowIds;
        this._renderFooter();
        if (this._open)
            this._renderList();
        if (focused !== null)
            this._restoreFocus(focused, oldRowIds);
    }

    _renderFooter() {
        for (const key of [...this._focusables.keys()]) {
            if (key.startsWith('footer:'))
                this._focusables.delete(key);
        }
        this._footer.destroy_all_children();
        const m = this._counts;
        if (this._confirming) {
            const text = new St.BoxLayout({vertical: true, x_expand: true});
            text.add_child(new St.Label({text: _('Clear unpinned (%d)?').replace('%d', () => String(m.recent))}));
            const body = new St.Label({style_class: 'ubikit-secondary',
                text: _("Pinned items stay, and so does anything copied after this. This can't be undone.")});
            body.clutter_text.line_wrap = true;
            text.add_child(body);
            this._footer.add_child(text);
            const cancel = new St.Button({label: _('Cancel'), style_class: 'button', can_focus: true});
            cancel.connect('clicked', () => {
                this._confirming = false;
                this._queueRender();
            });
            const clear = new St.Button({label: _('Clear'), style_class: 'button ubikit-destructive', can_focus: true});
            clear.connect('clicked', () => {
                this._confirming = false;
                this._queueRender();
                this._mutate('clear_unpinned', {});
            });
            this._footer.add_child(this._focusable('footer:cancel', cancel));
            this._footer.add_child(this._focusable('footer:clear', clear));
        } else {
            const counts = _('%d pinned · %d recent').replace('%d', () => String(m.pinned))
                .replace('%d', () => String(m.recent));
            this._footer.add_child(new St.Label({text: counts, style_class: 'ubikit-secondary', x_expand: true,
                y_align: Clutter.ActorAlign.CENTER}));
            if (m.recent > 0) {
                const b = new St.Button({label: _('Clear unpinned'), style_class: 'button', can_focus: true});
                b.connect('clicked', () => {
                    this._confirming = true;
                    this._queueRender();
                });
                this._footer.add_child(this._focusable('footer:ask', b));
            }
        }
    }

    _renderList() {
        for (const key of [...this._focusables.keys()]) {
            if (!key.startsWith('footer:'))
                this._focusables.delete(key);
        }
        this._list.destroy_all_children();
        this._rowIds = this._items.map(item => item.id);
        if (this._items.length === 0) {
            this._list.add_child(new St.Label({text: this._query ? _('No results') : _('No saved text'),
                style_class: 'ubikit-secondary', x_align: Clutter.ActorAlign.CENTER}));
            return;
        }
        for (const item of this._items)
            this._list.add_child(this._row(item));
    }

    async _copy(id) {
        const res = await this._client.invoke(ID, 'use', {ids: [id]}, {quiet: true});
        if (!this._open)
            return;
        if (!res?.payload || !(await writeClipboard(payloadForWrite(res.payload, MULTI_MIME)))) {
            global.display.get_sound_player().play_from_theme('bell', _('Cannot paste here'), null);
            return;
        }
        // The write awaited: the menu may have closed meanwhile.
        if (!this._open)
            return;
        this._copiedId = id;
        this._copiedTimer = this._cancel(this._copiedTimer);
        this._copiedTimer = this._later(COPIED_MS, () => {
            this._copiedTimer = 0;
            this._copiedId = null;
            this._queueRender();
        });
        this._queueRender();
    }

    async _mutate(action, args) {
        const res = await this._client.invoke(ID, action, args);
        if (res && this._open && res.rev !== this._rev)
            this._fetch(true);
    }

    destroy() {
        this.onMenuClose();
        if (this._adjustmentId)
            this._adjustment.disconnect(this._adjustmentId);
        this._adjustmentId = 0;
        this._adjustment = null;
        this._focusables.clear();
        this.actor.destroy();
    }
}
