// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// The quick panel's St view (spec §7.3–7.7): a floating grid of tools on
// the pointer's monitor, its edit mode with drag-and-drop, and the hosted
// tool views. Every decision is LauncherController's; this file only draws
// its model and passes events on. Nothing of the grid is kept while closed.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Pango from 'gi://Pango';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as DND from 'resource:///org/gnome/shell/ui/dnd.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {sameAccelerator} from '../clipboard/paste-model.js';
import {DURATIONS} from '../panel/indicator.js';
import {ModalSurface} from '../ui/modal-surface.js';
import {shellModalEnv} from '../ui/shell-env.js';
import {LAUNCHER_FROM_BOTTOM, place} from '../ui/surface-model.js';
import {activeLauncherPanel, setActiveLauncher} from './active.js';
import {closeHosted, createHosted} from './hosted.js';
import {COLUMNS} from './launcher-model.js';
import {LauncherController} from './launcher-controller.js';

const FEATURE = 'quick_launcher';
/** Logical width of the panel (spec §7.1), times the scale. */
const WIDTH = 420;
/** Gap between grid cells, times the scale. */
const GRID_SPACING = 8;
/** The fade in (spec §7.3); none when Reduce motion is on. */
const FADE_MS = 130;
/** "Add back" chips per row. */
const CHIP_COLUMNS = 2;

// The same symbolic icons as the features' panel cards and rows.
const ICONS = {
    keep_awake: {name: 'display-brightness-symbolic'},
    quick_toggles: {file: 'ubikit-toggles-symbolic.svg'},
    mic_mute: {name: 'audio-input-microphone-symbolic', on: 'microphone-disabled-symbolic'},
    url_cleaner: {file: 'ubikit-link-clean-symbolic.svg'},
    clipboard_history: {file: 'ubikit-clipboard-symbolic.svg'},
    cleaning_mode: {file: 'ubikit-cleaning-symbolic.svg'},
    scratchpad: {file: 'ubikit-scratchpad-symbolic.svg'},
    shelf: {file: 'ubikit-shelf-symbolic.svg'},
};

function iconOf(id, on, extensionPath) {
    const icon = ICONS[id];
    if (icon?.file)
        return Gio.icon_new_for_string(`${extensionPath}/icons/${icon.file}`);
    return Gio.ThemedIcon.new((on ? icon?.on : null) ?? icon?.name ?? 'application-x-executable-symbolic');
}

/** The accelerator of a feature state ("<Control><Super>v"), or null. */
function shortcutOf(state) {
    const accel = Array.isArray(state?.shortcut) ? state.shortcut[0] : state?.shortcut;
    return typeof accel === 'string' && accel !== '' ? accel : null;
}

function iconButton(iconName, accessibleName, styleClass) {
    return new St.Button({style_class: `ubikit-icon-button ${styleClass}`, can_focus: true,
        accessible_name: accessibleName, child: new St.Icon({icon_name: iconName, icon_size: 16})});
}

export class LauncherPanel {
    /**
     * @param {object} p
     * @param {object} p.client dbus/client.js
     * @param {string} p.extensionPath
     * @param {() => Map<string, object>} p.getStates live feature states
     * @param {() => object|null} p.getCatalog the catalog with its visible entries
     * @param {{quickWindow: () => void, cleaning: (source: string) => void}} p.openers the launch tiles' tools
     */
    constructor({client, extensionPath, getStates, getCatalog, openers}) {
        this._client = client;
        this._extensionPath = extensionPath;
        this._getStates = getStates;
        this._env = shellModalEnv();
        this._surface = null;
        this._root = null;
        this._model = null;
        this._hosted = null;
        this._focusHosted = false;
        this._tiles = new Map();     // id → tile widgets, built for _tilesEditing
        this._tilesEditing = false;
        this._gridOrder = '';
        this._options = null;        // {id, actor, update}
        this._chipOrder = '';
        this._marker = null;         // {id, styleClass} of the drop place indicator
        this._controller = new LauncherController({
            client,
            view: {
                render: model => this._render(model),
                showHosted: card => this._showHosted(card),
                hideHosted: () => this._hideHosted(),
                close: reason => this._close(reason),
                bell: () => this._env.bell('Ubikit quick panel'),
            },
            getStates,
            getFeatures: () => getCatalog?.()?.features ?? [],
            openers,
            timers: {
                timeout: (ms, fn) => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
                    fn();
                    return GLib.SOURCE_REMOVE;
                }),
                clearTimeout: id => GLib.source_remove(id),
            },
        });
        setActiveLauncher(this);
    }

    get isOpen() {
        return this._controller.isOpen;
    }

    open() {
        this._controller.open();
    }

    close(reason = 'closed') {
        this._controller.close(reason);
    }

    toggle() {
        this._controller.toggle();
    }

    /** Feature states changed (client.addStatesListener): tiles update in place. */
    onStates(states) {
        this._controller.onStates(states);
    }

    destroy() {
        this._controller.destroy();
        this._close('destroy');
        if (activeLauncherPanel() === this)
            setActiveLauncher(null);
    }

    // ---- the controller's view -------------------------------------------

    _render(model) {
        if (!this._root && !this._build())
            return;
        this._model = model;
        const hosted = model.hosted !== null && this._hosted !== null;
        this._syncHeader(model, hosted);
        this._gridArea.visible = !hosted;
        this._hostedBox.visible = hosted;
        this._syncTiles(model);
        this._syncOptions(model);
        this._layoutGrid(model);
        this._syncChips(model);
        this._syncEmpty(model);
        this._footer.visible = !hosted && !model.editing && model.tiles.length > 0;
        if (hosted) {
            this._hosted.update();
            if (this._focusHosted) {
                this._focusHosted = false;
                if (!this._hosted.actor.navigate_focus(null, St.DirectionType.TAB_FORWARD, false))
                    global.stage.set_key_focus(this._box);
            }
        }
        this._place();
    }

    _showHosted(card) {
        this._dropHosted();
        if (!this._root)
            return;
        const view = createHosted(card, {
            client: this._client,
            extensionPath: this._extensionPath,
            getStates: this._getStates,
            closePanel: () => this._controller.close('hosted'),
        });
        if (!view)
            return;
        this._hosted = view;
        this._hostedBox.add_child(view.actor);
        // The keyboard goes into the tool once it is on show (next render).
        this._focusHosted = true;
    }

    _hideHosted() {
        this._dropHosted();
        // Keys come back to the grid.
        if (this._root)
            global.stage.set_key_focus(this._root);
    }

    _close(reason) {
        // The hosted view goes first, while its actor is still alive.
        this._dropHosted();
        const surface = this._surface;
        this._surface = null;
        if (surface)
            surface.close(reason);
        else
            this._root?.destroy();
    }

    // ---- building ---------------------------------------------------------

    /** Builds the panel and makes it modal; false (after a bell) without a keyboard grab. */
    _build() {
        const env = this._env;
        this._scale = env.scale();
        this._monitor = Math.max(0, env.pointerMonitor());
        const clearMarker = {handleDragOver: () => {
            this._setDropMarker(null);
            return DND.DragMotionResult.NO_DROP;
        }};

        const root = new St.Widget({reactive: true});
        root.add_constraint(new Clutter.BindConstraint({source: global.stage, coordinate: Clutter.BindCoordinate.ALL}));
        root._delegate = clearMarker;
        const box = new St.BoxLayout({vertical: true, style_class: 'ubikit-launcher', reactive: true, opacity: 0,
            width: WIDTH * this._scale, accessible_name: _('Quick panel')});
        box._delegate = clearMarker;
        root.add_child(box);
        this._root = root;
        this._box = box;

        box.add_child(this._buildHeader());

        this._gridArea = new St.BoxLayout({vertical: true, style_class: 'ubikit-launcher-body', x_expand: true});
        this._gridLayout = new Clutter.GridLayout({column_homogeneous: true,
            column_spacing: GRID_SPACING * this._scale, row_spacing: GRID_SPACING * this._scale});
        this._grid = new St.Widget({layout_manager: this._gridLayout, x_expand: true});
        this._grid._delegate = {
            handleDragOver: (source, _actor, x, y) => this._dragOver(source, x, y),
            acceptDrop: (source, _actor, x, y) => this._drop(source, x, y),
        };
        this._gridArea.add_child(this._grid);

        this._empty = new St.Label({style_class: 'ubikit-launcher-empty', x_expand: true, visible: false,
            text: _('All tools are hidden. Use the tune button to add them back.')});
        this._empty.clutter_text.line_wrap = true;
        this._empty.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        this._gridArea.add_child(this._empty);
        this._hub = new St.Button({label: _('Install tools from the Features hub…'), style_class: 'button',
            can_focus: true, x_align: Clutter.ActorAlign.CENTER, visible: false});
        this._hub.connect('clicked', () => {
            this._client.openSettings('hub');
            this._controller.close('settings');
        });
        this._gridArea.add_child(this._hub);

        this._chipsTitle = new St.Label({text: _('Add back'), style_class: 'ubikit-launcher-section', visible: false});
        this._gridArea.add_child(this._chipsTitle);
        this._chipsLayout = new Clutter.GridLayout({column_homogeneous: true, column_spacing: 6 * this._scale,
            row_spacing: 6 * this._scale});
        this._chips = new St.Widget({x_expand: true, visible: false, layout_manager: this._chipsLayout});
        this._gridArea.add_child(this._chips);
        box.add_child(this._gridArea);

        this._hostedBox = new St.BoxLayout({vertical: true, style_class: 'ubikit-launcher-hosted', x_expand: true,
            visible: false});
        box.add_child(this._hostedBox);

        this._footer = new St.BoxLayout({style_class: 'ubikit-launcher-footer', x_expand: true});
        const hint = new St.Label({text: _('Arrows navigate, Enter opens, 1 to 9 open directly'), x_expand: true,
            y_align: Clutter.ActorAlign.CENTER});
        hint.clutter_text.line_wrap = true;
        hint.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        this._footer.add_child(hint);
        this._footer.add_child(new St.Label({text: 'Esc', style_class: 'ubikit-launcher-key',
            y_align: Clutter.ActorAlign.CENTER}));
        box.add_child(this._footer);

        // Before any child goes: the hosted view is told and destroyed while alive.
        root.connect('destroy', () => this._onRootDestroyed());

        const surface = new ModalSurface({
            env,
            actionMode: env.actionModes.SYSTEM_MODAL,
            onKey: key => this._onKey(key),
            onOutsideClick: () => this._controller.onOutsideClick(),
            onClosed: reason => this._onSurfaceClosed(reason),
        });
        if (!surface.open(root, box)) {
            // Another client holds a grab (spec §6): the surface destroyed the root.
            this._controller.close('grab_failed');
            env.bell('Ubikit quick panel');
            return false;
        }
        this._surface = surface;
        global.focus_manager.add_group(box);
        if (St.Settings.get().enable_animations)
            box.ease({opacity: 255, duration: FADE_MS, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
        else
            box.opacity = 255;
        return true;
    }

    _buildHeader() {
        const header = new St.BoxLayout({style_class: 'ubikit-launcher-header', x_expand: true});
        this._closeButton = iconButton('window-close-symbolic', _('Close'), 'ubikit-launcher-close');
        this._closeButton.connect('clicked', () => {
            if (this._hosted)
                this._controller.onKey({key: 'Escape'});
            else
                this._controller.close('button');
        });
        header.add_child(this._closeButton);

        const title = new St.BoxLayout({style_class: 'ubikit-launcher-title-box', x_expand: true,
            x_align: Clutter.ActorAlign.CENTER});
        title.add_child(new St.Icon({gicon: Gio.icon_new_for_string(`${this._extensionPath}/icons/ubikit-symbolic.svg`),
            icon_size: 16, y_align: Clutter.ActorAlign.CENTER}));
        title.add_child(new St.Label({text: 'Ubikit', style_class: 'ubikit-launcher-title',
            y_align: Clutter.ActorAlign.CENTER}));
        header.add_child(title);

        this._editButton = iconButton('emblem-system-symbolic', _('Edit'), 'ubikit-launcher-edit');
        this._editButton.toggle_mode = true;
        this._editButton.connect('clicked', () => this._controller.toggleEdit());
        header.add_child(this._editButton);
        return header;
    }

    _syncHeader(model, hosted) {
        const icon = hosted ? 'go-previous-symbolic' : 'window-close-symbolic';
        if (this._closeButton.child.icon_name !== icon)
            this._closeButton.child.icon_name = icon;
        this._closeButton.accessible_name = hosted ? _('Back') : _('Close');
        // Kept in the layout, so the title stays centered.
        this._editButton.opacity = hosted ? 0 : 255;
        this._editButton.reactive = !hosted;
        this._editButton.can_focus = !hosted;
        if (this._editButton.checked !== model.editing)
            this._editButton.checked = model.editing;
    }

    // ---- tiles ------------------------------------------------------------

    _syncTiles(model) {
        // Edit mode changes what a tile is made of (hide badge, drag): rebuild them all.
        if (this._tilesEditing !== model.editing) {
            this._dropTiles();
            this._tilesEditing = model.editing;
        }
        const wanted = new Set(model.tiles.map(t => t.id));
        for (const [id, widgets] of this._tiles) {
            if (!wanted.has(id)) {
                widgets.button.destroy();
                this._tiles.delete(id);
                this._gridOrder = '';
            }
        }
        model.tiles.forEach((tile, i) => {
            let widgets = this._tiles.get(tile.id);
            if (!widgets) {
                widgets = this._buildTile(tile.id, model.editing);
                this._tiles.set(tile.id, widgets);
                this._gridOrder = '';
            }
            this._updateTile(widgets, tile, i === model.selected);
        });
    }

    _dropTiles() {
        this._setDropMarker(null);
        for (const widgets of this._tiles.values())
            widgets.button.destroy();
        this._tiles.clear();
        this._gridOrder = '';
    }

    _buildTile(id, editing) {
        const button = new St.Button({style_class: 'ubikit-launcher-tile', can_focus: false, x_expand: true});
        const overlay = new St.Widget({layout_manager: new Clutter.BinLayout(), x_expand: true});
        const column = new St.BoxLayout({vertical: true, style_class: 'ubikit-launcher-tile-box', x_expand: true});
        const icon = new St.Icon({icon_size: 22, x_expand: true, y_expand: true,
            x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER});
        column.add_child(new St.Bin({style_class: 'ubikit-launcher-icon', x_align: Clutter.ActorAlign.CENTER,
            child: icon}));
        const name = new St.Label({style_class: 'ubikit-launcher-name', x_expand: true});
        name.clutter_text.line_wrap = true;
        // Two lines at most (the CSS max-height), then an ellipsis.
        name.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        column.add_child(name);
        const hint = new St.Label({style_class: 'ubikit-launcher-hint', x_expand: true, visible: false});
        hint.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        column.add_child(hint);
        overlay.add_child(column);
        // BinLayout aligns a child only when it expands.
        const dot = new St.Widget({style_class: 'ubikit-launcher-dot', visible: false, x_expand: true, y_expand: true,
            x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.START});
        overlay.add_child(dot);
        const badge = new St.Label({style_class: 'ubikit-launcher-badge', visible: false, x_expand: true,
            y_expand: true, x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.END});
        overlay.add_child(badge);
        button.set_child(overlay);
        button.connect('clicked', () => this._controller.activate(id));
        if (editing)
            this._makeEditable(id, button, overlay);
        return {id, button, icon, name, hint, dot, badge, shownIcon: null};
    }

    /** Edit mode (spec §7.5): the red "−" badge hides the tile; dragging reorders it. */
    _makeEditable(id, button, overlay) {
        const hide = new St.Button({style_class: 'ubikit-launcher-hide', can_focus: false, accessible_name: _('Hide'),
            x_expand: true, y_expand: true, x_align: Clutter.ActorAlign.START, y_align: Clutter.ActorAlign.START,
            child: new St.Icon({icon_name: 'list-remove-symbolic', icon_size: 12})});
        hide.connect('clicked', () => this._controller.hide(id));
        overlay.add_child(hide);

        button._delegate = {
            tileId: id,
            // A copy follows the pointer; the tile keeps its place until the drop.
            getDragActor: () => new Clutter.Clone({source: button, width: button.width, height: button.height}),
            getDragActorSource: () => button,
        };
        const draggable = DND.makeDraggable(button);
        draggable.connect('drag-begin', () => {
            button.fake_release();
            button.opacity = 90;
        });
        const ended = () => {
            this._setDropMarker(null);
            if (this._tiles.get(id)?.button === button)
                button.opacity = this._tileOpacity(id);
        };
        draggable.connect('drag-cancelled', ended);
        draggable.connect('drag-end', ended);
    }

    _tileOpacity(id) {
        return this._model?.tiles.find(t => t.id === id)?.error ? 128 : 255;
    }

    _updateTile(widgets, tile, selected) {
        const {button, icon, name, hint, dot, badge} = widgets;
        const iconKey = `${tile.id}:${tile.dot}`;
        if (widgets.shownIcon !== iconKey) {
            icon.gicon = iconOf(tile.id, tile.dot, this._extensionPath);
            widgets.shownIcon = iconKey;
        }
        if (name.text !== tile.name)
            name.text = tile.name;
        dot.visible = tile.dot;
        const badgeText = tile.badge === null ? '' : String(tile.badge);
        if (badge.text !== badgeText)
            badge.text = badgeText;
        badge.visible = badgeText !== '';
        // A failed tool is dimmed and says why; activating it opens its settings.
        const message = tile.error ? this._getStates()?.get?.(tile.id)?.message : null;
        const reason = typeof message === 'string' ? message : '';
        if (hint.text !== reason)
            hint.text = reason;
        hint.visible = tile.error && reason !== '';
        button.opacity = tile.error ? 128 : 255;
        let accessible = tile.dot ? `${tile.name}, ${_('On')}` : tile.name;
        if (hint.visible)
            accessible = `${accessible}, ${reason}`;
        button.accessible_name = accessible;
        if (selected)
            button.add_style_class_name('ubikit-launcher-tile-selected');
        else
            button.remove_style_class_name('ubikit-launcher-tile-selected');
    }

    /** Places the tiles in model order, with an open options card on the row below its tile. */
    _layoutGrid(model) {
        const optionsAt = this._options ? model.tiles.findIndex(t => t.id === this._options.id) : -1;
        const order = `${model.tiles.map(t => t.id).join(',')}|${optionsAt}`;
        if (order === this._gridOrder)
            return;
        this._gridOrder = order;
        for (const child of this._grid.get_children())
            this._grid.remove_child(child);
        const optionsRow = optionsAt >= 0 ? Math.floor(optionsAt / COLUMNS) : -1;
        model.tiles.forEach((tile, i) => {
            const row = Math.floor(i / COLUMNS);
            this._gridLayout.attach(this._tiles.get(tile.id).button, i % COLUMNS,
                optionsRow >= 0 && row > optionsRow ? row + 1 : row, 1, 1);
        });
        if (optionsRow >= 0)
            this._gridLayout.attach(this._options.actor, 0, optionsRow + 1, COLUMNS, 1);
        this._grid.visible = model.tiles.length > 0;
    }

    // ---- drag and drop (spec §7.5) ----------------------------------------

    _dragOver(source, x, y) {
        if (!this._acceptsDrag(source)) {
            this._setDropMarker(null);
            return DND.DragMotionResult.NO_DROP;
        }
        this._setDropMarker(this._dropSlot(x, y));
        return DND.DragMotionResult.MOVE_DROP;
    }

    _drop(source, x, y) {
        const slot = this._acceptsDrag(source) ? this._dropSlot(x, y) : null;
        this._setDropMarker(null);
        if (!slot)
            return false;
        const ids = this._model.tiles.map(t => t.id);
        const from = ids.indexOf(source.tileId);
        // `slot.index` counts the dragged tile; dropAt counts the tiles without it.
        this._controller.dropAt(source.tileId, slot.index > from ? slot.index - 1 : slot.index);
        return true;
    }

    _acceptsDrag(source) {
        return this._model?.editing === true && this._model.hosted === null &&
            typeof source?.tileId === 'string' && this._tiles.has(source.tileId);
    }

    /**
     * Where a drop at grid point (x, y) lands: the nearest row, then before the
     * first tile whose center is right of x, or after the row's last tile.
     *
     * @returns {{index: number, id: string, before: boolean}|null}
     */
    _dropSlot(x, y) {
        const boxes = this._model.tiles.map((tile, index) => ({index, id: tile.id,
            box: this._tiles.get(tile.id)?.button.get_allocation_box()})).filter(t => t.box);
        if (boxes.length === 0)
            return null;
        const distance = b => y < b.box.y1 ? b.box.y1 - y : Math.max(0, y - b.box.y2);
        const nearest = Math.min(...boxes.map(distance));
        const row = boxes.filter(b => distance(b) === nearest);
        const before = row.find(b => x < (b.box.x1 + b.box.x2) / 2);
        if (before)
            return {index: before.index, id: before.id, before: true};
        const last = row[row.length - 1];
        return {index: last.index + 1, id: last.id, before: false};
    }

    /** The place indicator: a bar on the left or right edge of a tile. */
    _setDropMarker(slot) {
        const styleClass = slot ? (slot.before ? 'ubikit-launcher-drop-before' : 'ubikit-launcher-drop-after') : null;
        if (this._marker && (this._marker.id !== slot?.id || this._marker.styleClass !== styleClass)) {
            this._tiles.get(this._marker.id)?.button.remove_style_class_name(this._marker.styleClass);
            this._marker = null;
        }
        if (slot && !this._marker) {
            this._tiles.get(slot.id)?.button.add_style_class_name(styleClass);
            this._marker = {id: slot.id, styleClass};
        }
    }

    // ---- options cards (spec §7.5, D29) -------------------------------------

    _syncOptions(model) {
        if (this._options && this._options.id !== model.options) {
            this._options.actor.destroy();
            this._options = null;
            this._gridOrder = '';
        }
        if (!this._options && model.options !== null) {
            this._options = this._buildOptions(model.options, model.tiles.find(t => t.id === model.options));
            this._gridOrder = '';
        }
        this._options?.update();
    }

    _buildOptions(id, tile) {
        const actor = new St.BoxLayout({vertical: true, style_class: 'ubikit-launcher-options', x_expand: true});
        actor.add_child(new St.Label({text: tile?.name ?? id, style_class: 'ubikit-launcher-options-title'}));
        if (id === 'keep_awake') {
            const layout = new Clutter.GridLayout({column_homogeneous: true, column_spacing: 6 * this._scale,
                row_spacing: 6 * this._scale});
            const grid = new St.Widget({layout_manager: layout, x_expand: true});
            DURATIONS.forEach(([minutes, label], i) => {
                const button = new St.Button({label: label(), style_class: 'button ubikit-launcher-option',
                    can_focus: false, x_expand: true});
                button.connect('clicked', () => this._client.invoke('keep_awake', 'activate', {minutes}));
                layout.attach(button, i % 2, Math.floor(i / 2), 1, 1);
            });
            actor.add_child(grid);
            return {id, actor, update: () => {}};
        }
        // clipboard_history: the recording switch; the history limit stays in Settings.
        const row = new St.BoxLayout({style_class: 'ubikit-launcher-options-row', x_expand: true});
        row.add_child(new St.Label({text: _('Save clipboard history'), x_expand: true,
            y_align: Clutter.ActorAlign.CENTER}));
        const toggle = new PopupMenu.Switch(false);
        const button = new St.Button({child: toggle, can_focus: false, y_align: Clutter.ActorAlign.CENTER,
            accessible_name: _('Save clipboard history')});
        button.connect('clicked', () =>
            this._client.invoke('clipboard_history', 'set_recording', {value: !toggle.state}));
        row.add_child(button);
        actor.add_child(row);
        return {
            id, actor,
            update: () => {
                const state = this._getStates()?.get?.('clipboard_history');
                toggle.state = state?.recording === true;
                button.reactive = state?.status === 'running';
            },
        };
    }

    // ---- hidden items and empty states ---------------------------------------

    _syncChips(model) {
        const shown = model.editing && model.chips.length > 0;
        this._chipsTitle.visible = shown;
        this._chips.visible = shown;
        const order = shown ? model.chips.map(c => c.id).join(',') : '';
        if (order === this._chipOrder)
            return;
        this._chipOrder = order;
        this._chips.destroy_all_children();
        if (!shown)
            return;
        model.chips.forEach((chip, i) => {
            const box = new St.BoxLayout({style_class: 'ubikit-launcher-chip-box'});
            box.add_child(new St.Icon({gicon: iconOf(chip.id, false, this._extensionPath), icon_size: 16,
                y_align: Clutter.ActorAlign.CENTER}));
            box.add_child(new St.Label({text: chip.name, y_align: Clutter.ActorAlign.CENTER}));
            const button = new St.Button({style_class: 'ubikit-launcher-chip', can_focus: false, child: box,
                x_align: Clutter.ActorAlign.START, accessible_name: `${_('Add back')}: ${chip.name}`});
            button.connect('clicked', () => this._controller.restore(chip.id));
            this._chipsLayout.attach(button, i % CHIP_COLUMNS, Math.floor(i / CHIP_COLUMNS), 1, 1);
        });
    }

    _syncEmpty(model) {
        this._empty.visible = model.empty === 'all-hidden' && !model.editing;
        this._hub.visible = model.empty === 'none-installed';
    }

    /** On the pointer's monitor at open, centered, its center 0.62 of the height from the bottom. */
    _place() {
        const work = this._env.workAreaAt(this._monitor);
        if (!work)
            return;
        const width = WIDTH * this._scale;
        const [, height] = this._box.get_preferred_height(width);
        const {x, y} = place({x: work.x, y: work.y, width: work.width, height: work.height}, {width, height},
            LAUNCHER_FROM_BOTTOM, this._scale);
        this._box.set_position(x, y);
    }

    // ---- events ---------------------------------------------------------------

    /** A key the focused widget did not take (spec §7.4). */
    _onKey(key) {
        const own = this._getStates()?.get?.(FEATURE);
        const accel = own?.shortcut_enabled === true ? shortcutOf(own) : null;
        const isShortcut = accel !== null && sameAccelerator(key.accel, accel);
        // Holding the shortcut that opened the panel must not close it again.
        if (isShortcut && key.repeated)
            return true;
        return this._controller.onKey({...key, isShortcut}) || this._navigateHosted(key);
    }

    /**
     * Tab and the vertical arrows move the focus inside a hosted tool: the
     * modal grab keeps them from St's focus manager.
     */
    _navigateHosted(key) {
        if (!this._hosted || !this._box || key.ctrl || key.alt || key.super)
            return false;
        let direction;
        switch (key.key) {
        case 'Tab':
            direction = key.shift ? St.DirectionType.TAB_BACKWARD : St.DirectionType.TAB_FORWARD;
            break;
        case 'ISO_Left_Tab':
            direction = St.DirectionType.TAB_BACKWARD;
            break;
        case 'Up':
            direction = St.DirectionType.UP;
            break;
        case 'Down':
            direction = St.DirectionType.DOWN;
            break;
        default:
            return false;
        }
        const focus = global.stage.get_key_focus();
        const from = focus && this._box.contains(focus) ? focus : null;
        const wrap = direction === St.DirectionType.TAB_FORWARD || direction === St.DirectionType.TAB_BACKWARD;
        return this._box.navigate_focus(from, direction, wrap);
    }

    _onSurfaceClosed(reason) {
        // The overview, the screen lock, or our own close: the controller follows.
        this._surface = null;
        this._controller.close(reason);
    }

    _dropHosted() {
        const hosted = this._hosted;
        this._hosted = null;
        this._focusHosted = false;
        if (hosted)
            closeHosted(hosted);
    }

    _onRootDestroyed() {
        this._dropHosted();
        this._marker = null;
        this._tiles.clear();
        this._options = null;
        this._root = null;
        this._box = null;
        this._grid = null;
        this._gridLayout = null;
        this._gridArea = null;
        this._hostedBox = null;
        this._empty = null;
        this._hub = null;
        this._chips = null;
        this._chipsLayout = null;
        this._chipsTitle = null;
        this._footer = null;
        this._closeButton = null;
        this._editButton = null;
        this._model = null;
        this._gridOrder = '';
        this._chipOrder = '';
        this._tilesEditing = false;
    }
}
