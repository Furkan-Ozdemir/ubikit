// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// Building blocks of the quick window (spec §16.2). Rows never take key
// focus: it stays in the search field, so rebuilding the list is safe.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import St from 'gi://St';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {segmentsMarkup} from './quick-model.js';

const PREVIEW_MAX_CHARS = 200000;

function fill(template, value) {
    return template.replace('%d', () => String(value));
}

/** A label that shows highlighted match segments. */
export const SearchHighlight = GObject.registerClass(
class UbikitSearchHighlight extends St.Label {
    _init(params = {}) {
        super._init({style_class: 'ubikit-clip-text', x_expand: true, ...params});
        this.clutter_text.single_line_mode = false;
        this.clutter_text.line_wrap = true;
        this.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
        this.clutter_text.ellipsize = Pango.EllipsizeMode.END;
    }

    setSegments(segments) {
        this.clutter_text.set_markup(segmentsMarkup(segments ?? []));
    }
});

/**
 * One history row. `view` comes from QuickWindow._rowView():
 * {id, kind, segments?, color?, thumb?, imageText?, filesIcon?, filesText?,
 *  missing?, time, badge, selected, highlighted, pinned, appIcon?, appName?}
 */
export const HistoryRow = GObject.registerClass({
    Signals: {
        'activate-row': {param_types: [GObject.TYPE_UINT]},
        'toggle-pile': {},
        'context-menu': {},
        'hover-changed': {param_types: [GObject.TYPE_BOOLEAN]},
    },
}, class UbikitHistoryRow extends St.Button {
    _init(view) {
        super._init({style_class: 'ubikit-quick-row', can_focus: false, track_hover: true, x_expand: true,
            button_mask: St.ButtonMask.ONE | St.ButtonMask.THREE});
        this.itemId = view.id;
        const box = new St.BoxLayout({style_class: 'ubikit-quick-row-box', x_expand: true});
        this.set_child(box);

        this._pile = new St.Button({style_class: 'ubikit-quick-pile', can_focus: false,
            y_align: Clutter.ActorAlign.CENTER});
        this._pileIcon = new St.Icon({icon_size: 16});
        this._pile.set_child(this._pileIcon);
        this._pile.connect('clicked', () => this.emit('toggle-pile'));
        box.add_child(this._pile);

        box.add_child(this._content(view));

        const right = new St.BoxLayout({style_class: 'ubikit-quick-row-right', y_align: Clutter.ActorAlign.CENTER});
        if (view.appIcon) {
            right.add_child(new St.Icon({gicon: view.appIcon, icon_size: 16, style_class: 'ubikit-quick-app',
                accessible_name: _('From %s').replace('%s', () => view.appName ?? '')}));
        }
        if (view.pinned)
            right.add_child(new St.Icon({icon_name: 'view-pin-symbolic', icon_size: 12}));
        right.add_child(new St.Label({text: view.time, style_class: 'ubikit-secondary ubikit-quick-time'}));
        if (view.badge)
            right.add_child(new St.Label({text: view.badge, style_class: 'ubikit-badge'}));
        box.add_child(right);

        this.setSelected(view.selected);
        this.setHighlighted(view.highlighted);
        this.connect('notify::hover', () => this.emit('hover-changed', this.hover));
        this.connect('clicked', (_b, button) => {
            if (button === 3) {
                this.emit('context-menu');
                return;
            }
            const event = Clutter.get_current_event();
            this.emit('activate-row', event ? event.get_state() : 0);
        });
    }

    _content(view) {
        const column = new St.BoxLayout({vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER});
        if (view.kind === 'text') {
            const line = new St.BoxLayout({x_expand: true});
            if (view.color) {
                line.add_child(new St.Widget({style_class: 'ubikit-clip-swatch', y_align: Clutter.ActorAlign.START,
                    style: `background-color: ${view.color};`}));
            }
            const text = new SearchHighlight();
            text.setSegments(view.segments);
            line.add_child(text);
            column.add_child(line);
        } else if (view.kind === 'image') {
            const line = new St.BoxLayout({x_expand: true});
            line.add_child(new St.Icon({gicon: new Gio.FileIcon({file: Gio.File.new_for_path(view.thumb)}),
                icon_size: 48, style_class: 'ubikit-clip-thumb'}));
            line.add_child(new St.Label({text: view.imageText, y_align: Clutter.ActorAlign.CENTER}));
            column.add_child(line);
        } else {
            const line = new St.BoxLayout({x_expand: true});
            line.add_child(new St.Icon({gicon: view.filesIcon, icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
            const names = new St.Label({text: view.filesText, x_expand: true, y_align: Clutter.ActorAlign.CENTER});
            names.clutter_text.ellipsize = Pango.EllipsizeMode.MIDDLE;
            line.add_child(names);
            column.add_child(line);
            if (view.missing) {
                column.add_style_class_name('ubikit-clip-missing');
                column.add_child(new St.Label({text: _('Not found'), style_class: 'ubikit-warning-text'}));
            }
        }
        return column;
    }

    setSelected(selected) {
        this._pileIcon.icon_name = selected ? 'radio-checked-symbolic' : 'radio-symbolic';
        this._pile.accessible_name = selected ? _('Remove from pile') : _('Add to pile');
        if (selected)
            this.add_style_class_name('ubikit-quick-row-selected');
        else
            this.remove_style_class_name('ubikit-quick-row-selected');
    }

    setHighlighted(highlighted) {
        if (highlighted)
            this.add_style_class_name('ubikit-quick-row-highlight');
        else
            this.remove_style_class_name('ubikit-quick-row-highlight');
    }
});

/** The 280 px preview pane; text items can be edited (spec §16.2). */
export const PreviewPane = GObject.registerClass({
    Signals: {'save': {param_types: [GObject.TYPE_STRING, GObject.TYPE_STRING]}},
}, class UbikitPreviewPane extends St.BoxLayout {
    _init() {
        super._init({vertical: true, style_class: 'ubikit-quick-preview', y_expand: true});
        this._item = null;
        this._editing = false;
        this._destroyed = false;
        this._idleId = 0;
        this.connect('destroy', () => {
            this._destroyed = true;
            if (this._idleId)
                GLib.source_remove(this._idleId);
            this._idleId = 0;
        });
        this._scroll = new St.ScrollView({hscrollbar_policy: St.PolicyType.NEVER,
            vscrollbar_policy: St.PolicyType.AUTOMATIC, x_expand: true, y_expand: true});
        this._body = new St.BoxLayout({vertical: true, x_expand: true});
        this._scroll.set_child(this._body);
        this.add_child(this._scroll);
        this._buttons = new St.BoxLayout({style_class: 'ubikit-quick-preview-buttons', x_align: Clutter.ActorAlign.END});
        this.add_child(this._buttons);
    }

    get itemId() {
        return this._item?.id ?? null;
    }

    get editing() {
        return this._editing;
    }

    clear() {
        this._item = null;
        this._editing = false;
        this._body.destroy_all_children();
        this._buttons.destroy_all_children();
    }

    showLoading() {
        this.clear();
        this._body.add_child(new St.Label({text: '…', style_class: 'ubikit-secondary'}));
    }

    _button(label, handler) {
        const b = new St.Button({label, style_class: 'button ubikit-quick-small', can_focus: true});
        b.connect('clicked', handler);
        this._buttons.add_child(b);
        return b;
    }

    /** `item` is the FullItem of `get {id}` (spec §15.1.1). */
    showItem(item) {
        this.clear();
        this._item = item;
        if (item.kind === 'text') {
            const shown = item.json ?? item.text;
            const text = shown.length > PREVIEW_MAX_CHARS ? `${shown.slice(0, PREVIEW_MAX_CHARS)}…` : shown;
            const label = new St.Label({text, style_class: 'ubikit-quick-preview-text', x_expand: true});
            label.clutter_text.single_line_mode = false;
            label.clutter_text.line_wrap = true;
            label.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
            label.clutter_text.selectable = true;
            label.clutter_text.reactive = true;
            this._body.add_child(label);
            // The clicked button is destroyed by the switch: do it in an idle.
            this._button(_('Edit'), () => this._queue(() => {
                if (this._item === item && !this._editing)
                    this._startEdit();
            }));
        } else if (item.kind === 'image') {
            this._body.add_child(new St.Icon({gicon: new Gio.FileIcon({file: Gio.File.new_for_path(item.path)}),
                icon_size: 256, x_align: Clutter.ActorAlign.CENTER}));
            this._body.add_child(new St.Label({text: `${item.width}×${item.height}`, style_class: 'ubikit-secondary',
                x_align: Clutter.ActorAlign.CENTER}));
        } else {
            item.paths.forEach((path, i) => {
                const label = new St.Label({text: path, style_class: item.exists[i] ? '' : 'ubikit-clip-missing'});
                label.clutter_text.line_wrap = true;
                label.clutter_text.line_wrap_mode = Pango.WrapMode.CHAR;
                this._body.add_child(label);
            });
        }
    }

    _startEdit() {
        const item = this._item;
        this._body.destroy_all_children();
        this._buttons.destroy_all_children();
        this._editing = true;
        const entry = new St.Entry({text: item.text, style_class: 'ubikit-quick-edit', can_focus: true, x_expand: true});
        entry.clutter_text.single_line_mode = false;
        entry.clutter_text.activatable = false;
        entry.clutter_text.line_wrap = true;
        entry.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
        this._body.add_child(entry);
        this._button(_('Cancel'), () => this.cancelEdit());
        this._button(_('Save'), () => {
            const text = entry.get_text();
            this.cancelEdit();
            this.emit('save', item.id, text);
        });
        global.stage.set_key_focus(entry.clutter_text);
    }

    /** Back to the read-only view of the same item. */
    cancelEdit() {
        if (!this._editing || !this._item)
            return;
        const item = this._item;
        // The focused entry is destroyed in an idle, never inside its own
        // key or click handler; the caller moves the stage focus.
        this._queue(() => {
            if (this._item === item)
                this.showItem(item);
        });
        this._editing = false;
    }

    _queue(fn) {
        if (this._idleId)
            GLib.source_remove(this._idleId);
        this._idleId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._idleId = 0;
            if (!this._destroyed)
                fn();
            return GLib.SOURCE_REMOVE;
        });
    }
});

/**
 * Bottom bar: pile actions, or the item count with "Clear unpinned" and its
 * inline confirmation (spec §16.2).
 */
export const FooterBar = GObject.registerClass({
    Signals: {
        'paste-selection': {}, 'copy-selection': {}, 'delete-selection': {}, 'clear-selection': {},
        'clear-unpinned': {},
    },
}, class UbikitFooterBar extends St.BoxLayout {
    _init() {
        super._init({style_class: 'ubikit-quick-footer', x_expand: true});
        this._model = {selection: 0, total: 0, unpinned: 0};
        this._confirming = false;
        this._rebuildId = 0;
        this.connect('destroy', () => {
            if (this._rebuildId)
                GLib.source_remove(this._rebuildId);
            this._rebuildId = 0;
        });
        this._rebuild();
    }

    update(model) {
        this._model = model;
        if (model.selection > 0)
            this._confirming = false;
        this._queueRebuild();
    }

    // A footer button may be the clicked (and focused) actor: rebuild later.
    _queueRebuild() {
        if (this._rebuildId)
            return;
        this._rebuildId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._rebuildId = 0;
            this._rebuild();
            return GLib.SOURCE_REMOVE;
        });
    }

    _button(label, signal, styleClass = '') {
        const b = new St.Button({label, style_class: `button ubikit-quick-small ${styleClass}`, can_focus: true});
        b.connect('clicked', () => this.emit(signal));
        this.add_child(b);
    }

    _rebuild() {
        this.destroy_all_children();
        const {selection, total, unpinned} = this._model;
        if (selection > 0) {
            this._button(fill(ngettext('Paste %d', 'Paste %d', selection), selection), 'paste-selection');
            this._button(fill(ngettext('Copy %d', 'Copy %d', selection), selection), 'copy-selection');
            this._button(fill(ngettext('Delete %d', 'Delete %d', selection), selection), 'delete-selection');
            this.add_child(new St.Widget({x_expand: true}));
            this._button(_('Clear selection'), 'clear-selection');
            return;
        }
        if (this._confirming) {
            const text = new St.BoxLayout({vertical: true, x_expand: true});
            text.add_child(new St.Label({text: _('Clear unpinned (%d)?').replace('%d', () => String(unpinned))}));
            const body = new St.Label({style_class: 'ubikit-secondary',
                text: _("Pinned items stay, and so does anything copied after this. This can't be undone.")});
            body.clutter_text.line_wrap = true;
            text.add_child(body);
            this.add_child(text);
            const cancel = new St.Button({label: _('Cancel'), style_class: 'button ubikit-quick-small', can_focus: true});
            cancel.connect('clicked', () => {
                this._confirming = false;
                this._queueRebuild();
            });
            this.add_child(cancel);
            const clear = new St.Button({label: _('Clear'), style_class: 'button ubikit-quick-small ubikit-destructive',
                can_focus: true});
            clear.connect('clicked', () => {
                this._confirming = false;
                this._queueRebuild();
                this.emit('clear-unpinned');
            });
            this.add_child(clear);
            return;
        }
        this.add_child(new St.Label({text: fill(ngettext('%d item', '%d items', total), total),
            style_class: 'ubikit-secondary', x_expand: true, y_align: Clutter.ActorAlign.CENTER}));
        if (unpinned > 0) {
            const b = new St.Button({label: _('Clear unpinned'), style_class: 'button ubikit-quick-small', can_focus: true});
            b.connect('clicked', () => {
                this._confirming = true;
                this._queueRebuild();
            });
            this.add_child(b);
        }
    }
});
