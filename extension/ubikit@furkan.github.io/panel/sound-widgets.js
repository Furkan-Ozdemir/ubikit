// SPDX-License-Identifier: GPL-3.0-or-later
// Widgets of the Mixer tab: collapsible headers, inline pickers, volume rows.
/* global global */
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Graphene from 'gi://Graphene';
import Pango from 'gi://Pango';
import Shell from 'gi://Shell';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Slider} from 'resource:///org/gnome/shell/ui/slider.js';

import {isBoost, parsePercent, percentOf, SILENT, showReset} from './mixer-model.js';

// Only one inline picker is open at a time (§9.2). The id outlives a rebuild
// of the rows, so a picker stays open when the list is redrawn under it.
let openPicker = null;
let openPickerId = null;

export function closeOpenPicker() {
    const picker = openPicker;
    openPicker = null;
    openPickerId = null;
    picker?.close();
}

// The app whose action strip is open; kept by key so it survives a rebuild
// caused by one of its own actions (Pin, Move, Hide).
let openStrip = null;
let openStripKey = null;

export function closeOpenStrip() {
    const strip = openStrip;
    openStrip = null;
    openStripKey = null;
    strip?.hide();
}

// Expanded/collapsed state of the collapsibles, kept for the session.
const expandedState = new Map();

// Pointers and slider echoes: how long the control keeps the user's value
// after a drag or a typed commit, so late echoes of older values cannot pull it back.
const SETTLE_MS = 400;

/** A vertical box; GNOME 48 deprecates the `vertical` property for `orientation`. */
export function verticalBox(params = {}) {
    const box = new St.BoxLayout(params);
    if ('orientation' in box)
        box.orientation = Clutter.Orientation.VERTICAL;
    else
        box.vertical = true;
    return box;
}

function icon(name, styleClass = 'popup-menu-icon') {
    return new St.Icon({icon_name: name, style_class: styleClass});
}

/** A menu item that runs `callback` and leaves the menu open. */
export const StayItem = GObject.registerClass(
class UbikitStayItem extends PopupMenu.PopupMenuItem {
    _init(text, callback, params) {
        super._init(text, params);
        this._callback = callback;
    }

    activate(_event) {
        this._callback?.();
    }
});

/** A switch item that toggles without closing the menu. */
export const StaySwitchItem = GObject.registerClass(
class UbikitStaySwitchItem extends PopupMenu.PopupSwitchMenuItem {
    activate(_event) {
        if (this._switch.mapped)
            this.toggle();
    }
});

/** Inert row with wrapped text; `styleClass` picks the colour. */
export function noteRow(text, styleClass = 'ubikit-secondary') {
    const item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
    const label = new St.Label({text, style_class: styleClass, x_expand: true});
    label.clutter_text.line_wrap = true;
    label.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
    item.add_child(label);
    return item;
}

/** Inert row with a warning icon and orange text. */
export function warningRow(text) {
    const item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
    item.add_child(icon('dialog-warning-symbolic'));
    const label = new St.Label({text, style_class: 'ubikit-warning-text', x_expand: true,
        y_align: Clutter.ActorAlign.CENTER});
    label.clutter_text.line_wrap = true;
    label.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
    item.add_child(label);
    item.setText = value => (label.text = value);
    return item;
}

/** Header row that shows or hides the `body` section below it. */
export const Collapsible = GObject.registerClass(
class UbikitCollapsible extends PopupMenu.PopupBaseMenuItem {
    _init({id, title}) {
        super._init();
        this._id = id;
        this.label = new St.Label({text: title, y_expand: true, y_align: Clutter.ActorAlign.CENTER});
        this.add_child(this.label);
        this.label_actor = this.label;
        this.add_child(new St.Widget({x_expand: true}));
        this.status = new St.Label({style_class: 'ubikit-secondary', y_align: Clutter.ActorAlign.CENTER});
        this.add_child(this.status);
        this._chevron = icon('pan-end-symbolic');
        this._chevron.pivot_point = new Graphene.Point({x: 0.5, y: 0.5});
        this.add_child(this._chevron);

        this.body = new PopupMenu.PopupMenuSection();
        this.expanded = expandedState.get(id) ?? false;
        this._sync();
    }

    _sync() {
        this._chevron.rotation_angle_z = this.expanded ? 90 : 0;
        this.body.actor.visible = this.expanded;
    }

    toggle() {
        this.expanded = !this.expanded;
        expandedState.set(this._id, this.expanded);
        this._sync();
    }

    // Not chaining up keeps the menu open.
    activate(_event) {
        this.toggle();
    }
});

/**
 * The button and the option list of an inline picker. The caller puts
 * `button` into its layout and `options` into the menu below that row.
 */
export class Picker {
    constructor({id, maxWidth, unavailableLabel, emptyLabel, onSelect}) {
        this._id = id;
        this._unavailableLabel = unavailableLabel;
        this._emptyLabel = emptyLabel;
        this._onSelect = onSelect;
        this._signature = null;
        this._open = false;

        this._label = new St.Label({y_align: Clutter.ActorAlign.CENTER, style: `max-width: ${maxWidth}em;`});
        this._label.clutter_text.ellipsize = Pango.EllipsizeMode.MIDDLE;
        const box = new St.BoxLayout({style_class: 'ubikit-picker-content'});
        box.add_child(this._label);
        box.add_child(icon('pan-down-symbolic'));
        this.button = new St.Button({style_class: 'button ubikit-picker-button', can_focus: true, child: box});
        this.button.connect('clicked', () => this.toggle());

        this.options = new PopupMenu.PopupMenuSection();
        this.options.actor.hide();
        this.options.actor.connect('destroy', () => {
            if (openPicker === this)
                openPicker = null;
        });
        if (id === openPickerId) {
            this._open = true;
            openPicker = this;
            this.options.actor.show();
        }
    }

    _text(kind, name) {
        if (kind === 'default')
            return _('Default');
        if (kind === 'unavailable')
            return this._unavailableLabel;
        if (kind === 'none')
            return '';
        return name;
    }

    /** `button` is {kind, name}; `options` the model's list; `empty` shows the placeholder. */
    setState(button, options, empty) {
        const signature = JSON.stringify([button, options, empty]);
        if (signature === this._signature)
            return;
        this._signature = signature;

        this._label.text = this._text(button.kind, button.name);
        this.options.removeAll();
        for (const o of options) {
            const kind = o.kind ?? 'device';
            let text = this._text(kind, o.name);
            if (kind === 'device' && o.current)
                text = _('%s (current)').replace('%s', () => o.name);
            const item = new StayItem(text, () => {
                closeOpenPicker();
                this._onSelect(o.id);
            });
            item.setOrnament(o.checked ? PopupMenu.Ornament.CHECK : PopupMenu.Ornament.NONE);
            this.options.addMenuItem(item);
        }
        if (empty) {
            this.options.addMenuItem(new PopupMenu.PopupMenuItem(this._emptyLabel, {reactive: false}));
        }
    }

    setEnabled(enabled) {
        this.button.reactive = enabled;
        this.button.can_focus = enabled;
        this.button.opacity = enabled ? 255 : 128;
        if (!enabled)
            this.close();
    }

    toggle() {
        if (this._open) {
            closeOpenPicker();
            return;
        }
        closeOpenPicker();
        this._open = true;
        openPicker = this;
        openPickerId = this._id;
        this.options.actor.show();
    }

    close() {
        this._open = false;
        this.options.actor.hide();
    }
}

/** Menu row: icon, title and a picker button. `options` goes below it. */
export const InlinePicker = GObject.registerClass(
class UbikitInlinePicker extends PopupMenu.PopupBaseMenuItem {
    _init({id, iconName, title, unavailableLabel, emptyLabel, onSelect}) {
        super._init({reactive: false, can_focus: false});
        this.add_child(icon(iconName));
        this.add_child(new St.Label({text: title, style_class: 'ubikit-secondary', y_align: Clutter.ActorAlign.CENTER}));
        this.add_child(new St.Widget({x_expand: true}));
        this.picker = new Picker({id, maxWidth: 13, unavailableLabel, emptyLabel, onSelect});
        this.add_child(this.picker.button);
    }

    get options() {
        return this.picker.options;
    }

    setState(button, options, empty) {
        this.picker.setState(button, options, empty);
    }

    setEnabled(enabled) {
        this.picker.setEnabled(enabled);
    }
});

/** A percent that turns into an entry when clicked. */
export const PercentLabel = GObject.registerClass({
    Signals: {'committed': {param_types: [GObject.TYPE_DOUBLE]}},
}, class UbikitPercentLabel extends St.Bin {
    _init({max, width}) {
        super._init({style_class: 'ubikit-percent', x_align: Clutter.ActorAlign.END,
            y_align: Clutter.ActorAlign.CENTER});
        this._max = max;
        this._value = 0;
        this.editing = false;
        this._button = new St.Button({style_class: 'ubikit-percent-button', can_focus: true});
        this._button.connect('clicked', () => this._edit());
        this.set_style(`width: ${width}em;`);
        this.set_child(this._button);
        this._finish = null;
        // An entry that vanishes (menu closed) must not stay "editing"
        // forever; it commits what was typed, like leaving the field does.
        this.connect('notify::mapped', () => {
            if (!this.mapped && this.editing)
                this._finish?.(true);
        });
        this.connect('destroy', () => {
            this._finish = null;
            this.editing = false;
        });
    }

    setValue(value) {
        this._value = value;
        if (!this.editing)
            this._button.label = _('{}%').replace('{}', () => String(percentOf(value)));
    }

    setEnabled(enabled) {
        this._button.reactive = enabled;
        this._button.can_focus = enabled;
    }

    _edit() {
        this.editing = true;
        const entry = new St.Entry({text: String(percentOf(this._value)), can_focus: true,
            style_class: 'ubikit-percent-entry'});
        const text = entry.clutter_text;
        let done = false;
        const finish = commit => {
            if (done)
                return;
            done = true;
            this._finish = null;
            const parsed = commit ? parsePercent(text.text, this._max) : null;
            if (commit && parsed === null)
                global.display.get_sound_player().play_from_theme('bell', _('Invalid percent'), null);
            this.editing = false;
            this.set_child(this._button);
            if (parsed !== null)
                this.emit('committed', parsed);
            this.setValue(parsed ?? this._value);
        };
        this._finish = finish;
        text.connect('activate', () => finish(true));
        text.connect('key-focus-out', () => finish(true));
        text.connect('key-press-event', (_actor, event) => {
            if (event.get_key_symbol() === Clutter.KEY_Escape) {
                finish(false);
                return Clutter.EVENT_STOP; // keep the menu open
            }
            return Clutter.EVENT_PROPAGATE;
        });
        this.set_child(entry);
        entry.grab_key_focus();
        text.set_selection(0, text.text.length);
    }
});

/**
 * Slider plus percent label, optionally with a leading icon. Changes are
 * sent at most every 50 ms while dragging, and once more at the end.
 */
export const VolumeControl = GObject.registerClass(
class UbikitVolumeControl extends St.BoxLayout {
    _init({iconName = null, mutedIconName = null, max, onChange}) {
        super._init({x_expand: true, style_class: 'ubikit-volume-control'});
        this._iconName = iconName;
        this._mutedIconName = mutedIconName;
        this._onChange = onChange;
        this._pending = null;
        this._throttleId = 0;
        this._settingValue = false;
        this._holdUntil = 0;
        this._holdId = 0;
        this._deferred = null;
        this.dragging = false;

        this._icon = null;
        if (iconName) {
            this._icon = icon(iconName);
            this._icon.y_align = Clutter.ActorAlign.CENTER;
            this.add_child(this._icon);
        }

        this.slider = new Slider(0);
        this.slider.y_align = Clutter.ActorAlign.CENTER;
        if (max > 1) {
            this.slider.maximum_value = max;  // first
            this.slider.overdrive_start = 1;  // then; otherwise BarLevel throws
        }
        this.slider.connect('drag-begin', () => (this.dragging = true));
        this.slider.connect('drag-end', () => {
            this.dragging = false;
            this._flush(true);
            this._hold();
        });
        this.slider.connect('notify::value', () => {
            if (this._settingValue)
                return;
            this._pending = this.slider.value;
            this.percent.setValue(this._pending);
            if (!this._throttleId) {
                this._throttleId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 50, () => {
                    this._throttleId = 0;
                    this._flush(false);
                    return GLib.SOURCE_REMOVE;
                });
            }
        });
        this.add_child(this.slider);

        this.percent = new PercentLabel({max: max * 100, width: max > 1 ? 3.2 : 2.6});
        this.percent.connect('committed', (_label, value) => {
            this._hold();
            this._showLocal(value);
            this._onChange(value, true);
        });
        this.add_child(this.percent);

        // A drag cut short by the menu closing never sends drag-end.
        this.connect('notify::mapped', () => {
            if (!this.mapped && this.dragging) {
                this.dragging = false;
                this._flush(true);
                this._hold();
            }
        });
        this.connect('destroy', () => {
            this.dragging = false;
            if (this._holdId) {
                GLib.source_remove(this._holdId);
                this._holdId = 0;
            }
            if (this._throttleId) {
                GLib.source_remove(this._throttleId);
                this._throttleId = 0;
            }
        });
    }

    _flush(final) {
        if (this._pending === null)
            return;
        const value = this._pending;
        this._pending = null;
        this._onChange(value, final);
    }

    // Keeps the user's value for a moment; the newest value that arrived
    // meanwhile is applied afterwards.
    _hold() {
        this._holdUntil = GLib.get_monotonic_time() / 1000 + SETTLE_MS;
        if (this._holdId)
            GLib.source_remove(this._holdId);
        this._holdId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, SETTLE_MS, () => {
            this._holdId = 0;
            const late = this._deferred;
            this._deferred = null;
            if (late && !this.busy)
                this.setValue(...late);
            return GLib.SOURCE_REMOVE;
        });
    }

    // A typed value moves the slider (and what depends on it) at once.
    _showLocal(value) {
        this._settingValue = true;
        this.slider.value = value;
        this._settingValue = false;
    }

    /** True while the user is dragging or typing, or just did; incoming values must wait. */
    get busy() {
        return this.dragging || this.percent.editing ||
            GLib.get_monotonic_time() / 1000 < this._holdUntil;
    }

    setValue(value, muted = false) {
        if (this.busy) {
            this._deferred = [value, muted];
            return;
        }
        this._deferred = null;
        this._settingValue = true;
        this.slider.value = value;
        this._settingValue = false;
        this.percent.setValue(value);
        if (this._icon)
            this._icon.icon_name = muted || value <= SILENT ? this._mutedIconName : this._iconName;
    }

    setEnabled(enabled) {
        this.slider.reactive = enabled;
        this.slider.can_focus = enabled;
        this.percent.setEnabled(enabled);
        this.opacity = enabled ? 255 : 128;
    }
});

/** Menu row with a VolumeControl. */
export const VolumeRow = GObject.registerClass(
class UbikitVolumeRow extends PopupMenu.PopupBaseMenuItem {
    _init(params) {
        super._init({activate: false});
        this.control = new VolumeControl(params);
        this.add_child(this.control);
    }

    get busy() {
        return this.control.busy;
    }

    setValue(value, muted) {
        this.control.setValue(value, muted);
    }

    setEnabled(enabled) {
        this.control.setEnabled(enabled);
    }
});

function appIcon(key, iconName) {
    const system = Shell.AppSystem.get_default();
    const app = system.lookup_app(`${key}.desktop`) ?? system.lookup_heuristic_basename(key);
    if (app)
        return app.create_icon_texture(32);
    return new St.Icon({icon_name: iconName || 'application-x-executable-symbolic', icon_size: 32});
}

function iconButton(iconName, accessibleName = null) {
    const button = new St.Button({style_class: 'icon-button ubikit-icon-button', can_focus: true,
        y_align: Clutter.ActorAlign.CENTER, child: icon(iconName)});
    if (accessibleName)
        button.accessible_name = accessibleName;
    return button;
}

/**
 * One app of the mixer. `section` holds the row, its warning, the output
 * options and the action strip; the caller adds it to the menu.
 */
export class AppRow {
    /**
     * @param {object} params
     * @param {object} params.extension
     * @param {object} params.model an `appRow()` view model
     * @param {boolean} params.isFirst first of its pin group
     * @param {boolean} params.isLast last of its pin group
     * @param {object} params.handlers callbacks taking the app key first
     */
    constructor({extension, model, isFirst, isLast, handlers}) {
        const key = model.key;
        this.key = key;
        this._persistent = model.persistent;
        this.section = new PopupMenu.PopupMenuSection();

        this.row = new PopupMenu.PopupBaseMenuItem({activate: false});
        const iconBox = new St.Widget({layout_manager: new Clutter.BinLayout(), y_align: Clutter.ActorAlign.START,
            style: 'width: 32px; height: 32px;', style_class: 'ubikit-app-icon'});
        iconBox.add_child(appIcon(key, model.icon));
        this._dot = new St.Widget({style_class: 'ubikit-playing-dot', x_expand: true, y_expand: true,
            x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.END});
        iconBox.add_child(this._dot);
        this.row.add_child(iconBox);

        const column = verticalBox({x_expand: true, style_class: 'ubikit-app-column'});
        this.row.add_child(column);

        const top = new St.BoxLayout({x_expand: true, style_class: 'ubikit-app-top'});
        this._name = new St.Label({y_align: Clutter.ActorAlign.CENTER});
        this._name.clutter_text.ellipsize = Pango.EllipsizeMode.MIDDLE;
        top.add_child(this._name);
        this._pin = icon('view-pin-symbolic');
        this._pin.y_align = Clutter.ActorAlign.CENTER;
        top.add_child(this._pin);
        top.add_child(new St.Widget({x_expand: true}));
        this._more = iconButton('view-more-symbolic', _('More actions'));
        this._more.visible = model.persistent;
        this._more.connect('clicked', () => this._toggleStrip());
        top.add_child(this._more);
        this.picker = new Picker({id: `app:${key}`, maxWidth: 9, unavailableLabel: _('Output unavailable'),
            emptyLabel: _('No outputs found'), onSelect: id => handlers.onOutput(key, id)});
        top.add_child(this.picker.button);
        column.add_child(top);

        this.control = new VolumeControl({max: 2, onChange: (value, final) => handlers.onVolume(key, value, final)});
        // The overdrive colour only paints above 100%, so it is always on.
        this.control.slider.add_style_class_name('ubikit-boost-slider');
        this._boostIcon = new St.Icon({
            gicon: Gio.icon_new_for_string(`${extension.path}/icons/ubikit-boost-symbolic.svg`),
            style_class: 'popup-menu-icon ubikit-boost', y_align: Clutter.ActorAlign.CENTER,
        });
        this.control.insert_child_below(this._boostIcon, this.control.percent);
        this._reset = iconButton('edit-undo-symbolic', _('Reset to 100%'));
        this._reset.connect('clicked', () => handlers.onReset(key));
        this.control.slider.connect('notify::value', () => this._syncBoost());
        this.control.add_child(this._reset);
        this._mute = iconButton('audio-volume-high-symbolic', _('Mute'));
        this._mute.connect('clicked', () => handlers.onMute(key));
        this.control.add_child(this._mute);
        column.add_child(this.control);

        this.section.addMenuItem(this.row);

        this._warning = warningRow(_('Using default until this device returns.'));
        this.section.addMenuItem(this._warning);
        this.section.addMenuItem(this.picker.options);

        this.strip = new PopupMenu.PopupMenuSection();
        this.strip.actor.visible = model.persistent && openStripKey === key;
        if (this.strip.actor.visible)
            openStrip = this.strip.actor;
        this.strip.actor.connect('destroy', () => {
            if (openStrip === this.strip.actor)
                openStrip = null;
        });
        if (model.persistent) {
            this.strip.addMenuItem(new StayItem(model.pinned ? _('Unpin') : _('Pin to Top'),
                () => handlers.onPin(key, !model.pinned), {style_class: 'ubikit-indent'}));
            const up = new StayItem(_('Move Up'), () => handlers.onMove(key, -1), {style_class: 'ubikit-indent'});
            up.setSensitive(!isFirst);
            this.strip.addMenuItem(up);
            const down = new StayItem(_('Move Down'), () => handlers.onMove(key, 1), {style_class: 'ubikit-indent'});
            down.setSensitive(!isLast);
            this.strip.addMenuItem(down);
            this.strip.addMenuItem(new StayItem(_('Hide from the List'), () => handlers.onHide(key),
                {style_class: 'ubikit-indent'}));
            this.row.connect('button-press-event', (_actor, event) => {
                if (event.get_button() !== Clutter.BUTTON_SECONDARY)
                    return Clutter.EVENT_PROPAGATE;
                this._toggleStrip();
                return Clutter.EVENT_STOP;
            });
        }
        this.section.addMenuItem(this.strip);

        this.update(model);
    }

    _toggleStrip() {
        const open = !this.strip.actor.visible;
        closeOpenStrip();
        if (open) {
            this.strip.actor.show();
            openStrip = this.strip.actor;
            openStripKey = this.key;
        }
    }

    get busy() {
        return this.control.busy;
    }

    // Follows the slider itself, so it is live while dragging or typing.
    _syncBoost() {
        const value = this.control.slider.value;
        const boost = isBoost(value);
        for (const actor of [this.control.percent, this._reset]) {
            if (boost)
                actor.add_style_class_name('ubikit-boost');
            else
                actor.remove_style_class_name('ubikit-boost');
        }
        this._boostIcon.visible = boost;
        this._reset.visible = showReset(value);
    }

    /** Values only; the structure was fixed by the constructor. */
    update(model) {
        this._name.text = model.name;
        this._dot.visible = model.playing;
        this._pin.visible = model.pinned;
        this.control.setValue(model.volume, model.muted);
        this._syncBoost();
        this._mute.child.icon_name = model.muted ? 'audio-volume-muted-symbolic' : 'audio-volume-high-symbolic';
        this._mute.accessible_name = model.muted ? _('Unmute') : _('Mute');
        if (model.muted)
            this._mute.add_style_class_name('ubikit-mic-muted');
        else
            this._mute.remove_style_class_name('ubikit-mic-muted');
        this._warning.visible = model.routeMissing;
        this.picker.setState(model.output.button, model.output.options, false);
    }

    setEnabled(enabled) {
        this.control.setEnabled(enabled);
        this.picker.setEnabled(enabled);
        for (const button of [this._reset, this._mute, this._more]) {
            button.reactive = enabled;
            button.can_focus = enabled;
        }
    }
}
