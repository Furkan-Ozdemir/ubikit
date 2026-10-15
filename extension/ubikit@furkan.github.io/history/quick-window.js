// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// The Super+V quick window (spec §16.2): a modal St window in Main.uiGroup.
// Nothing of it exists while it is closed.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';
import St from 'gi://St';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as BoxPointer from 'resource:///org/gnome/shell/ui/boxpointer.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {ensureActorVisibleInScrollView} from 'resource:///org/gnome/shell/misc/animationUtils.js';

import {sameAccelerator} from '../clipboard/paste-model.js';
import {MULTI_MIME, writeClipboard} from '../clipboard/source.js';
import {showOnAllMonitors} from '../panel/model.js';
import {batchImagesSkipped, keyAction, moveHighlight, nowParts, nthBadges, PAGE_SIZE, payloadForWrite, placeWindow,
    matchDesktopId, rangeSelect, sections, shouldLoadMore, storedSize, timeLabel, windowSize} from './quick-model.js';
import {FooterBar, HistoryRow, PreviewPane} from './widgets.js';

const ID = 'clipboard_history';
const SEARCH_DELAY_MS = 60;
const HOVER_DELAY_MS = 250;
const MAX_REFRESH = 200;

const KEY_NAMES = new Map([
    [Clutter.KEY_Up, 'Up'], [Clutter.KEY_Down, 'Down'], [Clutter.KEY_Return, 'Return'],
    [Clutter.KEY_KP_Enter, 'KP_Enter'], [Clutter.KEY_Escape, 'Escape'], [Clutter.KEY_BackSpace, 'BackSpace'],
    [Clutter.KEY_space, 'space'], [Clutter.KEY_Menu, 'Menu'],
]);

function keyName(keyval) {
    const named = KEY_NAMES.get(keyval);
    if (named)
        return named;
    const u = Clutter.keysym_to_unicode(keyval);
    return u ? String.fromCodePoint(u).toLowerCase() : Clutter.keyval_name(keyval) ?? '';
}

function accelOf(event) {
    const state = event.get_state();
    let mods = '';
    if (state & Clutter.ModifierType.CONTROL_MASK)
        mods += '<Control>';
    if (state & Clutter.ModifierType.SHIFT_MASK)
        mods += '<Shift>';
    if (state & Clutter.ModifierType.MOD1_MASK)
        mods += '<Alt>';
    if (state & (Clutter.ModifierType.SUPER_MASK | Clutter.ModifierType.MOD4_MASK))
        mods += '<Super>';
    return `${mods}${keyName(event.get_key_symbol())}`;
}

function bell() {
    global.display.get_sound_player().play_from_theme('bell', _('Cannot paste here'), null);
}

export class QuickWindow {
    /**
     * @param {object} p
     * @param {object} p.client UbikitClient
     * @param {{rememberTarget(): object|null, pasteFromHistory(target, payload): Promise<boolean>}} p.paster
     * @param {() => object|null} p.getState clipboard_history state
     */
    constructor({client, paster, getState}) {
        this._client = client;
        this._paster = paster;
        this._getState = getState;
        this._open = false;
        this._seq = 0;
        this._fetchSeq = 0;
        this._previewSeq = 0;
        this._sources = new Set();
        this._reset();
    }

    get isOpen() {
        return this._open;
    }

    toggle() {
        if (this._open)
            this.close();
        else
            this.open();
    }

    _reset() {
        this._items = [];
        this._total = 0;
        this._rev = null;
        this._query = '';
        this._highlight = null;
        this._selection = [];
        this._anchor = null;
        this._navigated = false;
        this._loading = false;
        this._rows = new Map();
        this._searchId = 0;
        this._hoverId = 0;
        this._renderId = 0;
        this._refreshId = 0;
        this._overviewId = 0;
        this._focusId = 0;
        this._focusIdleId = 0;
        this._grab = null;
        this._menu = null;
        this._resize = null;
        // app_id → Shell.App|null for this opening (misses too).
        this._apps = new Map();
        this._desktopIds = null;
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

    _idle(fn) {
        const id = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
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

    open() {
        if (this._open || !this._client)
            return;
        const state = this._getState() ?? {};
        if (state.status !== 'running' && state.status !== 'error')
            return;
        this._target = this._paster.rememberTarget();
        this._seq++;
        this._preview = state.quick_preview === true;
        this._build(state);
        this._grab = Main.pushModal(this._root, {actionMode: Shell.ActionMode.SYSTEM_MODAL});
        if ((this._grab.get_seat_state() & Clutter.GrabState.KEYBOARD) === 0) {
            this._teardown();
            return;
        }
        this._open = true;
        global.stage.set_key_focus(this._search.clutter_text);
        this._overviewId = Main.overview.connect('showing', () => this.close());
        this._focusId = global.stage.connect('notify::key-focus', () => this._onKeyFocus());
        this._updateBand(state);
        this._fetch(true);
    }

    close() {
        if (!this._open && !this._root)
            return;
        this._teardown();
    }

    _teardown() {
        this._open = false;
        this._seq++;
        // The menu first: closing it queues an idle that the loop below removes.
        if (this._menu) {
            const menu = this._menu;
            this._menu = null;
            menu.close(BoxPointer.PopupAnimation.NONE);
            menu.destroy();
            this._menuManager = null;
        }
        for (const id of this._sources)
            GLib.source_remove(id);
        this._sources.clear();
        if (this._overviewId)
            Main.overview.disconnect(this._overviewId);
        if (this._focusId)
            global.stage.disconnect(this._focusId);
        this._resize?.grab.dismiss();
        if (this._grab)
            Main.popModal(this._grab);
        this._root?.destroy();
        this._root = null;
        this._reset();
    }

    destroy() {
        this.close();
        this._client = null;
    }

    // A destroyed focused actor (the preview editor, a footer button) leaves
    // the focus on the stage: give it back to the search field.
    _onKeyFocus() {
        const lost = () => [null, global.stage].includes(global.stage.get_key_focus());
        if (!lost() || this._focusIdleId)
            return;
        this._focusIdleId = this._idle(() => {
            this._focusIdleId = 0;
            if (this._open && !this._menu && lost())
                global.stage.set_key_focus(this._search.clutter_text);
        });
    }

    // ---- building ---------------------------------------------------------

    _build(state) {
        const stage = global.stage;
        this._root = new St.Widget({reactive: true, x: 0, y: 0, width: stage.width, height: stage.height});
        const backdrop = new St.Widget({reactive: true, x: 0, y: 0, width: stage.width, height: stage.height});
        backdrop.connect('button-press-event', () => {
            this.close();
            return Clutter.EVENT_STOP;
        });
        this._root.add_child(backdrop);

        this._window = new St.BoxLayout({vertical: true, style_class: 'ubikit-quick', reactive: true,
            accessible_name: _('Clipboard history')});
        this._window.connect('captured-event', (_a, event) => this._onEvent(event));
        this._root.add_child(this._window);

        const top = new St.BoxLayout({style_class: 'ubikit-quick-top', x_expand: true});
        this._search = new St.Entry({style_class: 'ubikit-quick-search', hint_text: _('Search copied text'),
            can_focus: true, x_expand: true});
        this._search.clutter_text.connect('text-changed', () => this._queueSearch());
        top.add_child(this._search);
        this._previewButton = new St.Button({style_class: 'ubikit-icon-button', can_focus: true, toggle_mode: true,
            checked: this._preview, accessible_name: _('Preview'),
            child: new St.Icon({icon_name: 'view-dual-symbolic', icon_size: 16})});
        this._previewButton.connect('clicked', () => this._setPreview(!this._preview));
        top.add_child(this._previewButton);
        const closeButton = new St.Button({style_class: 'ubikit-icon-button', can_focus: true,
            accessible_name: _('Close'), child: new St.Icon({icon_name: 'window-close-symbolic', icon_size: 16})});
        closeButton.connect('clicked', () => this.close());
        top.add_child(closeButton);
        this._window.add_child(top);

        this._band = new St.BoxLayout({style_class: 'ubikit-quick-band', visible: false, x_expand: true});
        this._bandLabel = new St.Label({x_expand: true, y_align: Clutter.ActorAlign.CENTER});
        this._bandButton = new St.Button({style_class: 'button ubikit-quick-small', can_focus: true});
        this._bandButton.connect('clicked', () => this._onBandButton());
        this._band.add_child(this._bandLabel);
        this._band.add_child(this._bandButton);
        this._window.add_child(this._band);

        const body = new St.BoxLayout({x_expand: true, y_expand: true, style_class: 'ubikit-quick-body'});
        this._list = new St.BoxLayout({vertical: true, x_expand: true, style_class: 'ubikit-quick-list'});
        this._scroll = new St.ScrollView({hscrollbar_policy: St.PolicyType.NEVER,
            vscrollbar_policy: St.PolicyType.AUTOMATIC, x_expand: true, y_expand: true, child: this._list});
        const adjustment = this._vadjustment();
        adjustment.connect('notify::value', () => {
            if (adjustment.value + adjustment.page_size >= adjustment.upper - 5 * 48)
                this._maybeLoadMore(this._items.length - 1);
        });
        body.add_child(this._scroll);
        this._pane = new PreviewPane();
        this._pane.visible = this._preview;
        this._pane.connect('save', (_p, id, text) => this._edit(id, text));
        body.add_child(this._pane);
        this._window.add_child(body);

        const bottom = new St.BoxLayout({x_expand: true});
        this._footer = new FooterBar();
        this._footer.connect('paste-selection', () => this._paste([...this._selection]));
        this._footer.connect('copy-selection', () => this._copy([...this._selection]));
        this._footer.connect('delete-selection', () => this._delete([...this._selection]));
        this._footer.connect('clear-selection', () => this._setSelection([]));
        this._footer.connect('clear-unpinned', () => this._mutate('clear_unpinned', {}));
        bottom.add_child(this._footer);
        const handle = new St.Widget({style_class: 'ubikit-quick-resize', reactive: true,
            y_align: Clutter.ActorAlign.END, accessible_name: _('Resize')});
        handle.connect('button-press-event', (_a, event) => this._startResize(handle, event));
        handle.connect('motion-event', (_a, event) => this._moveResize(event));
        handle.connect('button-release-event', () => this._endResize());
        bottom.add_child(handle);
        this._window.add_child(bottom);

        this._size = null;
        this._place(state);
        Main.uiGroup.add_child(this._root);
    }

    // GNOME 46 has `vadjustment`; the scroll bar's adjustment is the older spelling.
    _vadjustment() {
        return this._scroll.vadjustment ?? this._scroll.vscroll.adjustment;
    }

    _scale() {
        return St.ThemeContext.get_for_stage(global.stage).scale_factor;
    }

    _workArea() {
        let monitor = this._target?.get_monitor?.() ?? -1;
        if (monitor < 0)
            monitor = Main.layoutManager.primaryIndex;
        return Main.layoutManager.getWorkAreaForMonitor(monitor);
    }

    _place(state) {
        const scale = this._scale();
        const logical = this._size ?? windowSize(state?.window, false);
        const size = this._preview
            ? {width: logical.width + 280, height: logical.height + 80}
            : {...logical};
        this._size = logical;
        const p = placeWindow(this._workArea(), {width: size.width * scale, height: size.height * scale});
        this._window.set_position(p.x, p.y);
        this._window.set_size(p.width, p.height);
    }

    // ---- resizing ---------------------------------------------------------

    _startResize(handle, event) {
        const [x, y] = event.get_coords();
        const [w, h] = this._window.get_size();
        this._resize = {x, y, w, h, grab: global.stage.grab(handle)};
        return Clutter.EVENT_STOP;
    }

    _moveResize(event) {
        if (!this._resize)
            return Clutter.EVENT_PROPAGATE;
        const [x, y] = event.get_coords();
        const scale = this._scale();
        const minW = (560 + (this._preview ? 280 : 0)) * scale;
        const minH = (300 + (this._preview ? 80 : 0)) * scale;
        this._window.set_size(Math.max(minW, this._resize.w + x - this._resize.x),
            Math.max(minH, this._resize.h + y - this._resize.y));
        return Clutter.EVENT_STOP;
    }

    _endResize() {
        if (!this._resize)
            return Clutter.EVENT_PROPAGATE;
        this._resize.grab.dismiss();
        this._resize = null;
        const scale = this._scale();
        const [w, h] = this._window.get_size();
        const stored = storedSize({width: w / scale, height: h / scale}, this._preview);
        this._size = stored;
        this._client?.invoke(ID, 'set_window_size', stored, {quiet: true});
        return Clutter.EVENT_STOP;
    }

    // ---- state and data ---------------------------------------------------

    /** Called by ClipboardCore with every clipboard_history state. */
    onState(state) {
        if (!this._open)
            return;
        if (state?.status !== 'running' && state?.status !== 'error') {
            this.close();
            return;
        }
        this._updateBand(state);
        if (state.rev !== undefined && state.rev !== this._rev)
            this._queueRefresh();
    }

    _updateBand(state) {
        if (state.status === 'error') {
            this._bandLabel.text = state.message ?? '';
            this._bandButton.label = _('Try again');
            this._bandAction = 'retry';
            this._band.visible = true;
        } else if (state.recording === false) {
            this._bandLabel.text = _('Clipboard history recording is off');
            this._bandButton.label = _('Turn on');
            this._bandAction = 'record';
            this._band.visible = true;
        } else {
            this._band.visible = false;
        }
        this._unpinned = state.counts?.recent ?? 0;
    }

    _onBandButton() {
        if (this._bandAction === 'retry')
            this._client?.invoke(ID, 'retry', {});
        else
            this._client?.invoke(ID, 'set_recording', {value: true});
    }

    _queueRefresh() {
        if (this._refreshId)
            return;
        this._refreshId = this._idle(() => {
            this._refreshId = 0;
            this._fetch(true, true);
        });
    }

    _queueSearch() {
        this._searchId = this._cancel(this._searchId);
        this._searchId = this._later(SEARCH_DELAY_MS, () => {
            this._searchId = 0;
            this._query = this._search.get_text().trim();
            this._navigated = false;
            this._fetch(true);
        });
    }

    /** `keep`: a refresh after a change keeps every loaded row (up to 200). */
    async _fetch(reset, keep = false) {
        if (!this._client || (!reset && this._loading))
            return;
        const seq = ++this._fetchSeq;
        const openSeq = this._seq;
        this._loading = true;
        const offset = reset ? 0 : this._items.length;
        const limit = reset && keep ? Math.min(MAX_REFRESH, Math.max(PAGE_SIZE, this._items.length)) : PAGE_SIZE;
        const res = await this._client.invoke(ID, 'list', {query: this._query, offset, limit}, {quiet: true});
        if (!this._open || openSeq !== this._seq || seq !== this._fetchSeq)
            return;
        this._loading = false;
        if (!res)
            return;
        // A change shifted the pages: this one may repeat rows, reload instead.
        if (!reset && res.rev !== this._rev) {
            this._queueRefresh();
            return;
        }
        this._rev = res.rev;
        this._total = res.total;
        this._items = reset ? res.items : this._items.concat(res.items);
        const ids = new Set(this._items.map(i => i.id));
        this._selection = this._selection.filter(id => ids.has(id));
        if (!ids.has(this._highlight))
            this._highlight = this._items[0]?.id ?? null;
        if (reset && !keep)
            this._vadjustment().value = 0;
        this._queueRender();
        if (this._preview && this._highlight)
            this._showPreview(this._highlight);
    }

    _maybeLoadMore(index) {
        if (shouldLoadMore({index, loaded: this._items.length, total: this._total}))
            this._fetch(false);
    }

    // ---- rendering --------------------------------------------------------

    _queueRender() {
        if (this._renderId)
            return;
        this._renderId = this._idle(() => {
            this._renderId = 0;
            this._render();
        });
    }

    _timeText(copiedAt) {
        const label = timeLabel(copiedAt, nowParts(new Date()));
        const dt = GLib.DateTime.new_from_unix_local(Math.floor(copiedAt));
        switch (label.kind) {
        case 'time':
            return dt.format('%H:%M');
        case 'yesterday':
            return _('Yesterday');
        case 'weekday':
            return dt.format('%a');
        default:
            return dt.format('%-d %b');
        }
    }

    _rowView(item, badge) {
        const view = {id: item.id, kind: item.kind, time: this._timeText(item.copied_at), badge,
            selected: this._selection.includes(item.id), highlighted: item.id === this._highlight,
            pinned: item.pinned};
        if (item.app_id) {
            const app = this._appFor(item.app_id);
            if (app) {
                view.appName = app.get_name();
                view.appIcon = app.get_icon();
            }
        }
        if (item.kind === 'text') {
            view.segments = item.preview;
            view.color = item.color;
        } else if (item.kind === 'image') {
            view.thumb = item.image.thumb;
            view.imageText = _('Image · %d×%d').replace('%d', () => String(item.image.width))
                .replace('%d', () => String(item.image.height));
        } else {
            const {count, names, missing} = item.files;
            const [type] = Gio.content_type_guess(names[0] ?? '', null);
            view.filesIcon = Gio.content_type_get_symbolic_icon(type);
            view.filesText = count <= 3 && count <= names.length
                ? names.slice(0, 3).join(', ')
                : ngettext('%d file', '%d files', count).replace('%d', () => String(count));
            view.missing = missing > 0;
        }
        return view;
    }

    /**
     * The app of a stored (lowercased) app id: its desktop id as is, the
     * case-insensitive installed match, then a WM class. Cached per opening.
     */
    _appFor(appId) {
        if (this._apps.has(appId))
            return this._apps.get(appId);
        const system = Shell.AppSystem.get_default();
        let app = system.lookup_app(appId.endsWith('.desktop') ? appId : `${appId}.desktop`);
        if (!app) {
            this._desktopIds ??= system.get_installed().map(info => info.get_id()).filter(Boolean);
            const match = matchDesktopId(appId, this._desktopIds);
            app = (match && system.lookup_app(match)) || system.lookup_desktop_wmclass(appId) ||
                system.lookup_startup_wmclass(appId);
        }
        this._apps.set(appId, app ?? null);
        return app ?? null;
    }

    _render() {
        if (!this._open)
            return;
        this._list.destroy_all_children();
        this._rows = new Map();
        const searching = this._query !== '';
        const groups = sections(this._items, searching);
        if (groups.length === 0) {
            this._list.add_child(new St.Label({text: searching ? _('No results') : _('No saved text'),
                style_class: 'ubikit-quick-empty', x_align: Clutter.ActorAlign.CENTER}));
        }
        const badges = nthBadges(this._items.map(i => i.id));
        for (const group of groups) {
            if (group.title) {
                this._list.add_child(new St.Label({style_class: 'ubikit-quick-section',
                    text: group.title === 'pinned' ? _('Pinned') : _('Recent')}));
            }
            for (const item of group.items) {
                const row = new HistoryRow(this._rowView(item, badges.get(item.id) ?? null));
                row.connect('activate-row', (_r, state) => this._onRowClick(item, state));
                row.connect('toggle-pile', () => this._toggleSelect(item.id));
                row.connect('context-menu', () => this._openMenu(row, item));
                row.connect('hover-changed', (_r, hover) => this._onHover(item.id, hover));
                this._list.add_child(row);
                this._rows.set(item.id, row);
            }
        }
        this._updateFooter();
    }

    _updateFooter() {
        this._footer.update({selection: this._selection.length, total: this._total, unpinned: this._unpinned ?? 0});
    }

    _setHighlight(id) {
        if (id === this._highlight)
            return;
        this._rows.get(this._highlight)?.setHighlighted(false);
        this._highlight = id;
        const row = this._rows.get(id);
        if (row) {
            row.setHighlighted(true);
            ensureActorVisibleInScrollView(this._scroll, row);
        }
        if (this._preview && id)
            this._showPreview(id);
        this._maybeLoadMore(this._items.findIndex(i => i.id === id));
    }

    _setSelection(ids) {
        const before = new Set(this._selection);
        this._selection = ids;
        const after = new Set(ids);
        for (const [id, row] of this._rows) {
            if (before.has(id) !== after.has(id))
                row.setSelected(after.has(id));
        }
        this._updateFooter();
    }

    _toggleSelect(id) {
        const ids = this._items.map(i => i.id);
        const set = new Set(this._selection);
        if (set.has(id))
            set.delete(id);
        else
            set.add(id);
        this._anchor = id;
        this._setSelection(ids.filter(x => set.has(x)));
    }

    _onRowClick(item, state) {
        if (state & Clutter.ModifierType.SHIFT_MASK) {
            const ids = this._items.map(i => i.id);
            const range = new Set(rangeSelect(ids, this._anchor ?? this._highlight, item.id));
            const merged = new Set([...this._selection, ...range]);
            this._setSelection(ids.filter(x => merged.has(x)));
            return;
        }
        if (state & Clutter.ModifierType.CONTROL_MASK) {
            this._toggleSelect(item.id);
            return;
        }
        this._paste([item.id]);
    }

    _onHover(id, hover) {
        this._hoverId = this._cancel(this._hoverId);
        if (!hover || !this._preview)
            return;
        this._hoverId = this._later(HOVER_DELAY_MS, () => {
            this._hoverId = 0;
            this._showPreview(id);
        });
    }

    async _showPreview(id) {
        if (!this._preview || this._pane.editing || this._pane.itemId === id)
            return;
        const openSeq = this._seq;
        const token = ++this._previewSeq;
        this._takeFocusFromPane();
        this._pane.showLoading();
        const res = await this._client?.invoke(ID, 'get', {id}, {quiet: true});
        if (!this._open || openSeq !== this._seq || token !== this._previewSeq || !this._preview ||
            this._pane.editing)
            return;
        this._takeFocusFromPane();
        if (res?.item)
            this._pane.showItem(res.item);
        else
            this._pane.clear();
    }

    // The selectable preview text can take the key focus: give it back to the
    // search field before the pane destroys its contents.
    _takeFocusFromPane() {
        const focus = global.stage.get_key_focus();
        if (focus && this._pane.contains(focus))
            global.stage.set_key_focus(this._search.clutter_text);
    }

    _setPreview(on) {
        this._preview = on;
        this._previewButton.checked = on;
        if (!on) {
            this._takeFocusFromPane();
            this._pane.clear();
        }
        this._pane.visible = on;
        this._place(null);
        this._client?.invoke(ID, 'set_option', {name: 'quick_preview', value: on}, {quiet: true});
        if (on && this._highlight)
            this._showPreview(this._highlight);
    }

    // ---- keys -------------------------------------------------------------

    _isHistoryShortcut(event) {
        const s = this._getState()?.shortcut;
        const accel = Array.isArray(s) ? s[0] : s;
        return Boolean(accel) && sameAccelerator(accelOf(event), accel);
    }

    _onEvent(event) {
        if (event.type() !== Clutter.EventType.KEY_PRESS)
            return Clutter.EVENT_PROPAGATE;
        if (this._pane.editing) {
            if (event.get_key_symbol() === Clutter.KEY_Escape) {
                this._pane.cancelEdit();
                global.stage.set_key_focus(this._search.clutter_text);
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        }
        if (this._isHistoryShortcut(event)) {
            this.close();
            return Clutter.EVENT_STOP;
        }
        const state = event.get_state();
        const action = keyAction({
            key: keyName(event.get_key_symbol()),
            ctrl: (state & Clutter.ModifierType.CONTROL_MASK) !== 0,
            alt: (state & Clutter.ModifierType.MOD1_MASK) !== 0,
            shift: (state & Clutter.ModifierType.SHIFT_MASK) !== 0,
            navigatedWithArrows: this._navigated,
            hasSelection: this._selection.length > 0,
            searchEmpty: this._search.get_text() === '',
            preedit: Main.inputMethod?.hasPreedit?.() ?? false,
        });
        if (!action)
            return Clutter.EVENT_PROPAGATE;
        this._run(action);
        return Clutter.EVENT_STOP;
    }

    _highlighted() {
        return this._items.find(i => i.id === this._highlight) ?? null;
    }

    _run({action, index}) {
        const ids = this._items.map(i => i.id);
        const current = this._highlighted();
        switch (action) {
        case 'up':
        case 'down':
            this._navigated = true;
            this._setHighlight(moveHighlight(ids, this._highlight, action === 'up' ? -1 : 1));
            break;
        case 'paste':
            this._paste(this._selection.length > 0 ? [...this._selection] : ids.filter(id => id === this._highlight));
            break;
        case 'copy':
            this._copy(ids.filter(id => id === this._highlight));
            break;
        case 'toggle-select':
            if (current)
                this._toggleSelect(current.id);
            break;
        case 'paste-nth':
            if (ids[index])
                this._paste([ids[index]]);
            break;
        case 'pin':
            if (current)
                this._mutate('pin', {id: current.id, pinned: !current.pinned});
            break;
        case 'delete':
            this._delete(this._selection.length > 0 ? [...this._selection] : ids.filter(id => id === this._highlight));
            break;
        case 'toggle-preview':
            this._setPreview(!this._preview);
            break;
        case 'clear-selection':
            this._setSelection([]);
            break;
        case 'close':
            this.close();
            break;
        case 'select-all':
            this._setSelection(ids);
            break;
        case 'copy-selection':
            this._copy([...this._selection]);
            break;
        case 'menu': {
            const row = this._rows.get(this._highlight);
            if (row && current)
                this._openMenu(row, current);
            break;
        }
        }
    }

    // ---- actions ----------------------------------------------------------

    _forWrite(payload) {
        if (batchImagesSkipped(payload, MULTI_MIME)) {
            showOnAllMonitors(Main.osdWindowManager, Gio.ThemedIcon.new('dialog-warning-symbolic'),
                _('Images were skipped in the batch paste'));
        }
        return payloadForWrite(payload, MULTI_MIME);
    }

    async _use(ids) {
        if (ids.length === 0 || !this._client)
            return null;
        const openSeq = this._seq;
        const res = await this._client.invoke(ID, 'use', {ids}, {quiet: true});
        if (!this._open || openSeq !== this._seq)
            return null;
        if (!res?.payload) {
            bell();
            return null;
        }
        return this._forWrite(res.payload);
    }

    async _paste(ids) {
        const payload = await this._use(ids);
        if (!payload)
            return;
        const target = this._target;
        // Spec §6.4: hide, pop the modal, write, 120 ms, keys.
        this.close();
        await this._paster.pasteFromHistory(target, payload);
    }

    async _copy(ids) {
        const payload = await this._use(ids);
        if (!payload)
            return;
        this.close();
        if (!(await writeClipboard(payload)))
            bell();
    }

    async _mutate(action, args) {
        const res = await this._client?.invoke(ID, action, args);
        if (res && this._open && res.rev !== this._rev)
            this._queueRefresh();
    }

    _delete(ids) {
        if (ids.length === 0)
            return;
        this._setSelection(this._selection.filter(id => !ids.includes(id)));
        this._mutate('delete', {ids});
    }

    async _edit(id, text) {
        await this._mutate('edit', {id, text});
        if (this._open) {
            global.stage.set_key_focus(this._search.clutter_text);
            this._pane.clear();
            this._showPreview(id);
        }
    }

    _openMenu(row, item) {
        if (this._menu) {
            this._menu.close(BoxPointer.PopupAnimation.NONE);
            this._menu.destroy();
        }
        const menu = new PopupMenu.PopupMenu(row, 0.5, St.Side.TOP);
        this._menu = menu;
        Main.uiGroup.add_child(menu.actor);
        this._menuManager = new PopupMenu.PopupMenuManager(row, {actionMode: Shell.ActionMode.SYSTEM_MODAL});
        this._menuManager.addMenu(menu);
        menu.actor.hide();
        menu.addAction(_('Paste'), () => this._paste([item.id]));
        menu.addAction(_('Copy'), () => this._copy([item.id]));
        menu.addAction(item.pinned ? _('Unpin') : _('Pin'), () => this._mutate('pin', {id: item.id, pinned: !item.pinned}));
        menu.addAction(_('Move up'), () => this._mutate('move', {id: item.id, delta: -1}));
        menu.addAction(_('Move down'), () => this._mutate('move', {id: item.id, delta: 1}));
        menu.addAction(_('Delete'), () => this._delete([item.id]));
        menu.connect('open-state-changed', (_m, open) => {
            if (open)
                return;
            // Destroyed after the activated item's handler has returned.
            this._idle(() => {
                if (this._menu === menu) {
                    menu.destroy();
                    this._menu = null;
                    this._menuManager = null;
                }
                // A menu opened meanwhile keeps its focus.
                if (this._open && !this._menu)
                    global.stage.set_key_focus(this._search.clutter_text);
            });
        });
        menu.open(BoxPointer.PopupAnimation.FULL);
    }
}
