// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// The Ubikit top bar button and its tabbed menu.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {_} from '../i18n/gettext.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {UbikitClient} from '../dbus/client.js';
import {activeShelfShell} from '../shelf/shelf-shell.js';
import {clipboardCore, ShortcutManager, showMicOutcome} from '../shortcuts.js';
import {HistoryStore} from './graph-model.js';
import {LeaseManager} from './leases.js';
import {MixerView} from './mixer.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil, micRowModel, stateChangeNeedsRender, visibleFeatures} from './model.js';
import {ReadoutView} from './readouts.js';
import {PressRouter, serviceMenuItem} from './service-menu.js';
import {shelfIcon} from './shelf-card.js';
import {closeOpenPicker, closeOpenStrip} from './sound-widgets.js';
import {SystemView} from './system.js';
import {monitorPrefs} from './system-model.js';
import {ShelfButton, TopbarExtras} from './topbar-extras.js';
import {hasToolCard, toolCardFactory} from './tool-cards.js';
import {visibleToolCards} from './tools-model.js';

// Shared System Monitor settings (spec §5.1); the extension only reads them.
const MONITOR_SCHEMA = 'io.github.furkan.Ubikit.monitor';

// Functions, so gettext runs after the extension bound its domain.
const TAB_LABELS = {
    mixer: () => _('Mixer'),
    system: () => _('System'),
    controls: () => _('Controls'),
    tools: () => _('Tools'),
};

export const DURATIONS = [
    [15, () => _('For 15 minutes')],
    [60, () => _('For 1 hour')],
    [180, () => _('For 3 hours')],
    [0, () => _('Until turned off')],
];

// Clutter event types the press router sorts (spec §28).
const PRESS_TYPES = new Map([
    [Clutter.EventType.BUTTON_PRESS, 'button-press'],
    [Clutter.EventType.TOUCH_BEGIN, 'touch-begin'],
    [Clutter.EventType.TOUCH_END, 'touch-end'],
    [Clutter.EventType.TOUCH_CANCEL, 'touch-cancel'],
]);

export const UbikitIndicator = GObject.registerClass(
class UbikitIndicator extends PanelMenu.Button {
    _init(extension) {
        super._init(0.5, 'Ubikit');
        this._activeTab = DEFAULT_TAB;
        this._catalog = null;
        this._states = new Map();
        this._health = {loading: true, serviceDown: false, versionMismatch: false};
        this._renderId = 0;
        this._prefsId = 0;
        this._tabButtons = new Map();
        this._onSystem = false;
        this._systemActive = false;

        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
        this._box = new St.BoxLayout({style_class: 'panel-status-indicators-box'});
        this._icon = new St.Icon({gicon, style_class: 'system-status-icon'});
        this._box.add_child(this._icon);
        this._micIcon = new St.Icon({icon_name: 'microphone-disabled-symbolic',
            style_class: 'system-status-icon ubikit-mic-muted', visible: false});
        this._box.add_child(this._micIcon);
        this.add_child(this._box);

        this._tabItem = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        this._tabBox = new St.BoxLayout({x_expand: true, style_class: 'ubikit-tabs'});
        this._tabItem.add_child(this._tabBox);
        this.menu.addMenuItem(this._tabItem);

        this._content = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._content);

        // The Controls tab's quick toggles (spec §14.2): kept while the tab
        // shows them, so a re-render of the rows above never rebuilds them.
        this._togglesSection = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._togglesSection);
        this._toggles = null;

        this._mixerSection = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._mixerSection);

        this._systemSection = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._systemSection);

        this._toolsSection = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._toolsSection);
        this._toolCards = new Map();
        this._toolOrder = '';
        this._extensionPath = extension.path;

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('Ubikit Settings'), () => this._client?.openSettings(''));

        this._client = new UbikitClient({
            onCatalog: catalog => {
                // Every later consumer sees only the entries the user may see.
                this._catalog = {...catalog, features: visibleFeatures(catalog)};
                this._states = new Map(this._catalog.features.map(f => [f.id, f.state]));
                this._shortcuts?.update(this._states);
                this._updateMicIcon();
                // The service may have restarted and lost every lease.
                this._leases?.resend();
                this._readouts?.update(this._states);
                this._queueRender();
                this._topbarExtras?.update(this._states);
            },
            onState: (id, state) => {
                this._states.set(id, state);
                this._shortcuts?.update(this._states);
                this._updateMicIcon();
                if (id.startsWith('monitor_') || id === 'connected_devices')
                    this._readouts?.update(this._states);
                if (stateChangeNeedsRender(this._catalog, this._activeTab, id))
                    this._queueRender();
                this._topbarExtras?.update(this._states);
            },
            onHealth: health => {
                this._health = health;
                if (health.serviceDown || health.versionMismatch) {
                    this._shortcuts?.removeAll();
                    this._micIcon.visible = false;
                    this._readouts?.reset();
                    this._topbarExtras?.update(new Map());
                }
                this._queueRender();
            },
            onError: message => Main.notifyError(_('Ubikit'), message),
        });
        this._mixerView = new MixerView({client: this._client, extension, section: this._mixerSection});
        this._history = new HistoryStore();
        this._leases = new LeaseManager(this._client);
        this._systemView = new SystemView({
            client: this._client, extension, section: this._systemSection, history: this._history,
            leases: this._leases, closeMenu: () => this.menu.close(),
        });
        this._monitorSettings = this._openMonitorSettings(extension);
        this._monitorSettingsId = this._monitorSettings?.connect('changed', () => this._queuePrefs()) ?? 0;
        this._monitorPrefs = this._readMonitorPrefs();
        this._systemView.setPrefs(this._monitorPrefs);
        this._readouts = new ReadoutView({
            indicator: this, box: this._box, icon: this._icon, uuid: extension.uuid, leases: this._leases,
            onDetail: kind => this.openDetail(kind),
        });
        this._readouts.setPrefs(this._monitorPrefs);
        this._topbarExtras = new TopbarExtras({box: this._box, client: this._client,
            quickWindow: {
                open: () => {
                    const quickWindow = clipboardCore()?.quickWindow ?? null;
                    quickWindow?.open();
                    return quickWindow !== null;
                },
            }});
        this._topbarExtras.addShelfButton(new ShelfButton({
            gicon: shelfIcon(extension.path),
            onClick: () => activeShelfShell()?.toggle('panel'),
        }));
        this._shortcuts = new ShortcutManager(extension, this._client);
        this._buildServiceMenu();
        this.menu.connect('open-state-changed', (_menu, open) => {
            if (open) {
                this._client?.refresh();
            } else {
                closeOpenPicker();
                closeOpenStrip();
            }
            for (const {card} of this._toolCards.values()) {
                if (open)
                    card.onMenuOpen();
                else
                    card.onMenuClose();
            }
            if (open)
                this._toggles?.view.onMenuOpen();
            else
                this._toggles?.view.onMenuClose();
            this._syncSystemActive();
        });
        this._render();
    }

    get client() {
        return this._client;
    }

    /** Below the left edge of the Ubikit icon, where panel-opened windows go. */
    anchorPoint() {
        const [x] = this._icon.get_transformed_position();
        const [, y] = this.get_transformed_position();
        return {x: Math.round(x), y: Math.round(y + this.height)};
    }

    // A missing schema (half-installed update) leaves the defaults in place.
    _openMonitorSettings(extension) {
        try {
            return extension.getSettings(MONITOR_SCHEMA);
        } catch (e) {
            console.warn(`Ubikit: ${e.message}`);
            return null;
        }
    }

    _readMonitorPrefs() {
        const raw = {};
        const settings = this._monitorSettings;
        if (settings) {
            for (const key of settings.settings_schema.list_keys())
                raw[key] = settings.get_value(key).recursiveUnpack();
        }
        return monitorPrefs(raw);
    }

    // The settings app writes several keys at once (a reorder); one rebuild.
    _queuePrefs() {
        if (this._prefsId)
            return;
        this._prefsId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._prefsId = 0;
            this._monitorPrefs = this._readMonitorPrefs();
            this._systemView?.setPrefs(this._monitorPrefs);
            this._readouts?.setPrefs(this._monitorPrefs);
            return GLib.SOURCE_REMOVE;
        });
    }

    // The System tab holds `panel` leases only while it is really on screen.
    _syncSystemActive() {
        const active = this.menu.isOpen && this._onSystem;
        if (active === this._systemActive)
            return;
        this._systemActive = active;
        this._systemView?.setOpen(active);
    }

    /** Opens the menu on the System tab's detail view of `kind` (spec §8.6). */
    openDetail(kind) {
        this._activeTab = 'system';
        this._systemView?.showDetail(kind);
        if (this.menu.isOpen)
            this._queueRender();
        else
            this.menu.open();
    }

    // Rebuilding inside a click handler would destroy the clicked actor.
    _queueRender() {
        if (this._renderId)
            return;
        this._renderId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._renderId = 0;
            this._render();
            return GLib.SOURCE_REMOVE;
        });
    }

    // Dropping or rebuilding the tool cards destroys a focused search field:
    // keep the keyboard focus in the menu.
    _render() {
        const toolFocus = this._toolsHaveFocus();
        this._renderMenu();
        if (toolFocus && this.menu.isOpen && !this._toolsHaveFocus())
            this._refocusMenu();
    }

    _toolsHaveFocus() {
        const focus = global.stage.get_key_focus();
        return focus !== null && this._toolsSection.actor.contains(focus);
    }

    _refocusMenu() {
        if (this._toolCards.size > 0)
            this._toolsSection.actor.navigate_focus(null, St.DirectionType.TAB_FORWARD, false);
        else if (this._tabItem.visible && this._tabButtons.has(this._activeTab))
            this._tabButtons.get(this._activeTab).grab_key_focus();
        else
            this.menu.actor.navigate_focus(null, St.DirectionType.TAB_FORWARD, false);
    }

    _renderMenu() {
        const model = buildPanelModel(this._catalog, this._states, this._activeTab, this._health);
        this._tabItem.visible = model.kind === 'ok';
        const onMixer = model.kind === 'ok' && model.tab === 'mixer' && !model.empty;
        const onSystem = model.kind === 'ok' && model.tab === 'system' && !model.empty;
        const onTools = model.kind === 'ok' && model.tab === 'tools' && !model.empty &&
            this._toolCardIds().length > 0;
        // The Mixer, System and Tools tabs update in place, so sliders,
        // graphs and search fields survive state changes.
        this._mixerSection.actor.visible = onMixer;
        this._systemSection.actor.visible = onSystem;
        this._toolsSection.actor.visible = onTools;
        this._content.actor.visible = !onMixer && !onSystem && !onTools;
        if (!onMixer && !onSystem && !onTools)
            this._content.removeAll();
        if (!onTools)
            this._dropToolCards();
        const togglesRow = model.kind === 'ok' && model.tab === 'controls' && !model.empty
            ? model.rows.find(r => r.id === 'quick_toggles') ?? null : null;
        if (!togglesRow)
            this._dropToggles();
        this._togglesSection.actor.visible = togglesRow !== null;
        this._onSystem = onSystem;
        this._syncSystemActive();

        if (model.kind === 'loading') {
            this._addInfo(_('Loading…'));
            return;
        }
        if (model.kind === 'service-down') {
            this._addInfo(_('Ubikit service is not running'));
            this._content.addAction(_('Restart service'), () => this._restartService());
            return;
        }
        if (model.kind === 'version-mismatch') {
            this._addInfo(_('Version mismatch: update Ubikit'));
            return;
        }

        this._activeTab = model.tab;
        this._syncTabs(model.tabs);

        if (onTools) {
            this._syncToolCards();
            return;
        }
        if (onMixer) {
            const installed = new Set(this._catalog.features.filter(f => f.installed && f.implemented).map(f => f.id));
            const names = new Map(this._catalog.features.map(f => [f.id, f.name]));
            this._mixerView.update(this._states, installed, names);
            return;
        }
        if (onSystem) {
            this._systemView.update(this._states);
            return;
        }
        if (model.empty) {
            this._content.addAction(_('Install features from the Features hub…'),
                () => this._client?.openSettings('hub'));
            return;
        }
        for (const row of model.rows) {
            if (row.id === 'keep_awake')
                this._renderKeepAwake(row);
            else if (row.id === 'mic_mute')
                this._renderMicMute(row);
            else if (row.id !== 'quick_toggles')
                this._content.addAction(row.name, () => this._client?.openSettings(row.id));
        }
        if (togglesRow)
            this._syncToggles();
    }

    // Runs from _render (an idle), never inside the view's own handler.
    _syncToggles() {
        if (!this._toggles) {
            const heading = new PopupMenu.PopupMenuItem(_('Quick toggles'), {reactive: false, can_focus: false});
            heading.label.add_style_class_name('ubikit-toggle-heading');
            this._togglesSection.addMenuItem(heading);
            const view = toolCardFactory('toggles')({client: this._client, extensionPath: this._extensionPath,
                getStates: () => this._states, closeMenu: () => this.menu.close()});
            const item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false,
                style_class: 'ubikit-toggle-item'});
            item.add_child(view.actor);
            this._togglesSection.addMenuItem(item);
            this._toggles = {view, heading, item};
            if (this.menu.isOpen)
                view.onMenuOpen();
        }
        this._toggles.view.update();
    }

    _dropToggles() {
        if (!this._toggles)
            return;
        const {view, heading, item} = this._toggles;
        this._toggles = null;
        view.destroy();
        item.destroy();
        heading.destroy();
    }

    // The tab buttons are created once and updated in place, so focus and
    // hover survive a re-render.
    _syncTabs(tabs) {
        if (this._tabButtons.size === 0) {
            for (const tab of tabs) {
                const button = new St.Button({style_class: 'button ubikit-tab', x_expand: true, can_focus: true});
                button.connect('clicked', () => {
                    this._activeTab = tab.id;
                    this._queueRender();
                });
                this._tabBox.add_child(button);
                this._tabButtons.set(tab.id, button);
            }
        }
        for (const tab of tabs) {
            const button = this._tabButtons.get(tab.id);
            const name = TAB_LABELS[tab.id]();
            const label = tab.count > 0 ? `${name} ${tab.count}` : name;
            if (button.label !== label)
                button.label = label;
            const styleClass = tab.active ? 'button ubikit-tab ubikit-tab-active' : 'button ubikit-tab';
            if (button.style_class !== styleClass)
                button.style_class = styleClass;
        }
    }

    _toolCardIds() {
        const installed = new Set((this._catalog?.features ?? [])
            .filter(f => f.installed && f.implemented).map(f => f.id));
        return visibleToolCards(this._states, installed).filter(id => hasToolCard(id));
    }

    // Runs from _render (an idle), never inside a card's own handler.
    _syncToolCards() {
        const ids = this._toolCardIds();
        const order = ids.join(',');
        if (order !== this._toolOrder) {
            this._dropToolCards();
            this._toolOrder = order;
            for (const id of ids) {
                const card = toolCardFactory(id)({client: this._client, extensionPath: this._extensionPath,
                    getStates: () => this._states, closeMenu: () => this.menu.close()});
                const item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false,
                    style_class: 'ubikit-tool-item'});
                item.add_child(card.actor);
                this._toolsSection.addMenuItem(item);
                this._toolCards.set(id, {card, item});
                if (this.menu.isOpen)
                    card.onMenuOpen();
            }
        }
        for (const {card} of this._toolCards.values())
            card.update();
    }

    _dropToolCards() {
        for (const {card, item} of this._toolCards.values()) {
            card.destroy();
            item.destroy();
        }
        this._toolCards.clear();
        this._toolOrder = '';
    }

    /** Right click or long press: "Quit Ubikit" / "Start Ubikit" (spec §28). */
    _buildServiceMenu() {
        this._serviceMenu = new PopupMenu.PopupMenu(this, 0.5, St.Side.TOP);
        this._serviceMenu.actor.add_style_class_name('panel-menu');
        Main.uiGroup.add_child(this._serviceMenu.actor);
        this._serviceMenu.actor.hide();
        this._serviceMenuManager = new PopupMenu.PopupMenuManager(this);
        this._serviceMenuManager.addMenu(this._serviceMenu);
        this._press = new PressRouter({
            timeout: (ms, fn) => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
                fn();
                return GLib.SOURCE_REMOVE;
            }),
            clearTimeout: id => GLib.source_remove(id),
            openPanel: () => this.menu.toggle(),
            openContext: () => this._openServiceMenu(),
        });
    }

    _openServiceMenu() {
        this.menu.close();
        const item = serviceMenuItem(this._health);
        this._serviceMenu.removeAll();
        this._serviceMenu.addAction(item.label, () => {
            if (item.action === 'quit')
                this._client?.quitService();
            else
                this._client?.startService();
        });
        this._serviceMenu.open();
    }

    vfunc_event(event) {
        const type = PRESS_TYPES.get(event.type());
        if (type && this._press?.handle({type, button: type === 'button-press' ? event.get_button() : 0}))
            return Clutter.EVENT_STOP;
        return super.vfunc_event(event);
    }

    _addInfo(text) {
        this._content.addMenuItem(new PopupMenu.PopupMenuItem(text, {reactive: false}));
    }

    _restartService() {
        // Quit from the right-click menu: start it the same way it was stopped.
        if (this._client?.stopped) {
            this._client.startService();
            return;
        }
        try {
            const proc = Gio.Subprocess.new(['systemctl', '--user', 'restart', 'ubikitd.service'],
                Gio.SubprocessFlags.NONE);
            proc.wait_async(null, (p, res) => {
                try {
                    p.wait_finish(res);
                } catch (e) {
                    logError(e);
                }
                // Re-check right after the restart; the client is gone once destroyed.
                this._client?.refresh();
            });
        } catch (e) {
            logError(e, 'Ubikit: cannot restart the service');
        }
    }

    _renderKeepAwake(row) {
        const state = row.state ?? {};
        if (state.status === 'error') {
            this._addInfo(`${row.name}: ${state.message ?? ''}`);
            this._content.addAction(_('Try again'), () => this._client?.invoke('keep_awake', 'retry'));
            return;
        }
        const active = state.active === true;
        const toggle = new PopupMenu.PopupSwitchMenuItem(row.name, active);
        const until = formatUntil(state.until);
        if (active && until)
            toggle.label.text = `${row.name} · ${_('until %s').replace('%s', () => until)}`;
        toggle.connect('toggled', (_item, on) =>
            this._client?.invoke('keep_awake', on ? 'activate' : 'deactivate'));
        this._content.addMenuItem(toggle);
        if (state.status !== 'running') {
            // Installed but switched off in its settings.
            toggle.setSensitive(false);
            return;
        }
        for (const [minutes, label] of DURATIONS) {
            const item = new PopupMenu.PopupMenuItem(label(), {style_class: 'ubikit-indent'});
            item.connect('activate', () => this._client?.invoke('keep_awake', 'activate', {minutes}));
            this._content.addMenuItem(item);
        }
    }

    _updateMicIcon() {
        const state = this._states.get('mic_mute');
        this._micIcon.visible = state?.status === 'running' && state.muted === true &&
            state.show_indicator !== false;
    }

    _renderMicMute(row) {
        const model = micRowModel(row.state);
        if (model.kind === 'error') {
            this._addInfo(`${row.name}: ${model.message}`);
            this._content.addAction(_('Try again'), () => this._client?.invoke('mic_mute', 'retry'));
            return;
        }
        const item = new PopupMenu.PopupImageMenuItem(
            model.muted ? _('Unmute Microphone') : _('Mute Microphone'),
            model.muted ? 'microphone-disabled-symbolic' : 'audio-input-microphone-symbolic');
        if (model.shortcut) {
            item.add_child(new St.Label({text: model.shortcut, style_class: 'ubikit-secondary', x_expand: true,
                x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.CENTER}));
        }
        item.setSensitive(model.sensitive);
        item.connect('activate', async () => {
            const result = await this._client?.invoke('mic_mute', 'toggle');
            if (result)
                showMicOutcome(result.outcome);
        });
        this._content.addMenuItem(item);
        if (model.muted) {
            const note = new PopupMenu.PopupMenuItem(_('Microphone muted'), {reactive: false, can_focus: false});
            note.label.add_style_class_name('ubikit-warning-text');
            this._content.addMenuItem(note);
        }
    }

    destroy() {
        this._press?.destroy();
        this._press = null;
        if (this._serviceMenu) {
            this._serviceMenuManager.removeMenu(this._serviceMenu);
            this._serviceMenu.destroy();
            this._serviceMenu = null;
        }
        this._shortcuts?.destroy();
        this._shortcuts = null;
        if (this._monitorSettingsId)
            this._monitorSettings.disconnect(this._monitorSettingsId);
        this._monitorSettingsId = 0;
        this._monitorSettings = null;
        if (this._prefsId) {
            GLib.source_remove(this._prefsId);
            this._prefsId = 0;
        }
        // Before the client: the views' last `unwatch` calls still go out.
        this._dropToolCards();
        this._dropToggles();
        this._topbarExtras?.destroy();
        this._topbarExtras = null;
        this._readouts?.destroy();
        this._readouts = null;
        this._systemView?.destroy();
        this._systemView = null;
        this._leases?.destroy();
        this._leases = null;
        // Before the mixer view, so a commit it flushes while closing goes nowhere.
        this._client?.destroy();
        this._client = null;
        this._mixerView?.destroy();
        this._mixerView = null;
        if (this._renderId) {
            GLib.source_remove(this._renderId);
            this._renderId = 0;
        }
        super.destroy();
    }
});
