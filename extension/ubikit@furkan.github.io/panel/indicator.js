// SPDX-License-Identifier: GPL-3.0-or-later
// The Ubikit top bar button and its tabbed menu.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {UbikitClient} from '../dbus/client.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil} from './model.js';

// Functions, so gettext runs after the extension bound its domain.
const TAB_LABELS = {
    mixer: () => _('Mixer'),
    system: () => _('System'),
    controls: () => _('Controls'),
    tools: () => _('Tools'),
};

const DURATIONS = [
    [15, () => _('For 15 minutes')],
    [60, () => _('For 1 hour')],
    [180, () => _('For 3 hours')],
    [0, () => _('Until turned off')],
];

export const UbikitIndicator = GObject.registerClass(
class UbikitIndicator extends PanelMenu.Button {
    _init(extension) {
        super._init(0.5, 'Ubikit');
        this._activeTab = DEFAULT_TAB;
        this._catalog = null;
        this._states = new Map();
        this._health = {loading: true, serviceDown: false, versionMismatch: false};
        this._renderId = 0;

        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
        this.add_child(new St.Icon({gicon, style_class: 'system-status-icon'}));

        this._tabItem = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        this._tabBox = new St.BoxLayout({x_expand: true, style_class: 'ubikit-tabs'});
        this._tabItem.add_child(this._tabBox);
        this.menu.addMenuItem(this._tabItem);

        this._content = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._content);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('Ubikit Settings'), () => this._client?.openSettings(''));

        this._client = new UbikitClient({
            onCatalog: catalog => {
                this._catalog = catalog;
                this._states = new Map(catalog.features.map(f => [f.id, f.state]));
                this._queueRender();
            },
            onState: (id, state) => {
                this._states.set(id, state);
                this._queueRender();
            },
            onHealth: health => {
                this._health = health;
                this._queueRender();
            },
            onError: message => Main.notifyError(_('Ubikit'), message),
        });
        this.menu.connect('open-state-changed', (_menu, open) => {
            if (open)
                this._client?.refresh();
        });
        this._render();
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

    _render() {
        const model = buildPanelModel(this._catalog, this._states, this._activeTab, this._health);
        this._tabBox.destroy_all_children();
        this._content.removeAll();
        this._tabItem.visible = model.kind === 'ok';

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
        for (const tab of model.tabs) {
            const name = TAB_LABELS[tab.id]();
            const button = new St.Button({
                label: tab.count > 0 ? `${name} ${tab.count}` : name,
                style_class: tab.active ? 'button ubikit-tab ubikit-tab-active' : 'button ubikit-tab',
                x_expand: true,
                can_focus: true,
            });
            button.connect('clicked', () => {
                this._activeTab = tab.id;
                this._queueRender();
            });
            this._tabBox.add_child(button);
        }

        if (model.empty) {
            this._content.addAction(_('Install features from the Features hub…'),
                () => this._client?.openSettings('hub'));
            return;
        }
        for (const row of model.rows) {
            if (row.id === 'keep_awake')
                this._renderKeepAwake(row);
            else
                this._content.addAction(row.name, () => this._client?.openSettings(row.id));
        }
    }

    _addInfo(text) {
        this._content.addMenuItem(new PopupMenu.PopupMenuItem(text, {reactive: false}));
    }

    _restartService() {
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
            toggle.label.text = `${row.name} · ${_('until %s').replace('%s', until)}`;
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

    destroy() {
        if (this._renderId) {
            GLib.source_remove(this._renderId);
            this._renderId = 0;
        }
        this._client?.destroy();
        this._client = null;
        super.destroy();
    }
});
