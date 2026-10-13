// SPDX-License-Identifier: GPL-3.0-or-later
// The System tab (spec §8.2–§8.6): a section bar, the blocks of one section
// and the detail view. Rebuilt only when its structure changes; values and
// graphs update in place.
/* global global */
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import Shell from 'gi://Shell';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {ceilingFor, scaleLabel} from './graph-model.js';
import {CoreMatrix, GraphBox, readAccent} from './graph.js';
import {computeLeases} from './lease-model.js';
import * as F from './monitor-format.js';
import {
    BLOCKS, chargeColor, diskColor, peripheralRows, pickSection, powerBlockShown, presentMonitors, pressureClass,
    runningMonitors, SECTION_FEATURES, SECTION_ICONS, selectVolume, structureKey, usageColor, visibleBlocks,
    visibleSections,
} from './system-model.js';
import {
    AppList, accessNote, CapsuleBar, divider, hbox, KeyValueRow, label, pill, setPill, spacer, Tile, UsageRow, vbox,
} from './system-widgets.js';

const SECTION_NAMES = {
    system: () => _('System'),
    network: () => _('Network'),
    disk: () => _('Disks'),
    power: () => _('Power'),
};

const MONITORS = ['monitor_cpu', 'monitor_gpu', 'monitor_memory', 'monitor_network', 'monitor_disk',
    'monitor_power'];

function fmt(template, value) {
    return template.replace('%s', () => value);
}

export class SystemView {
    /**
     * @param {object} params
     * @param {object} params.client UbikitClient
     * @param {object} params.extension the Extension (icon paths)
     * @param {object} params.section PopupMenuSection that hosts the tab
     * @param {object} params.history HistoryStore
     * @param {object} params.leases LeaseManager
     * @param {Function} params.closeMenu closes the Ubikit menu
     */
    constructor({client, extension, section, history, leases, closeMenu}) {
        this._client = client;
        this._extension = extension;
        this._section = section;
        this._history = history;
        this._leases = leases;
        this._closeMenu = closeMenu;
        this._states = new Map();
        this._prefs = null;
        this._open = false;
        this._chosen = 'system';
        this._detail = null;
        this._detailOrigin = null;
        this._expanded = {cpu: false, gpu: false, memory: false, energy: false};
        this._volume = null;
        this._fetching = new Set();
        this._key = null;
        this._refreshers = [];
        this._focusables = new Map();
        this._renderId = 0;
        this._pendingFocus = null;
        this._accent = null;

        this._item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false, style_class: 'ubikit-system-item'});
        this._box = vbox('ubikit-system');
        this._scroll = new St.ScrollView({
            child: this._box, x_expand: true,
            hscrollbar_policy: St.PolicyType.NEVER, vscrollbar_policy: St.PolicyType.AUTOMATIC,
        });
        this._item.add_child(this._scroll);
        this._section.addMenuItem(this._item);
    }

    get loc() {
        return {radix: F.regionRadix(), percent: _('{}%'), days_hours: _('{}d {}h'), hours_minutes: _('{}h {}min'),
            minutes: _('{}min'), remaining: _('{}h {}m')};
    }

    _gicon(name) {
        return Gio.icon_new_for_string(`${this._extension.path}/icons/${name}.svg`);
    }

    _icon(name, styleClass = 'ubikit-block-icon') {
        return name.startsWith('ubikit-')
            ? new St.Icon({gicon: this._gicon(name), style_class: styleClass})
            : new St.Icon({icon_name: name, style_class: styleClass});
    }

    setPrefs(prefs) {
        this._prefs = prefs;
        this._key = null;
        this._render();
    }

    /** Live states; also feeds the graph history. */
    update(states) {
        this._states = states;
        for (const id of MONITORS) {
            const s = states.get(id);
            if (s?.status !== 'running') {
                this._history.forget(id);
                continue;
            }
            if (this._history.applyState(id, s))
                this._fetchHistory(id);
        }
        this._render();
    }

    async _fetchHistory(id) {
        if (this._fetching.has(id))
            return;
        this._fetching.add(id);
        const h = await this._client?.invoke(id, 'history', {}, {quiet: true});
        this._fetching.delete(id);
        if (h) {
            this._history.replace(id, h);
            this._refresh();
        }
    }

    setOpen(open) {
        this._open = open;
        if (!open) {
            this._detail = null;
            this._detailOrigin = null;
        }
        this._key = null;
        this._render();
    }

    /** Opens on a metric's detail view (separate readouts, Connected Devices row). */
    showDetail(kind) {
        this._detail = kind;
        this._detailOrigin = null;
        this._key = null;
        this._render();
    }

    destroy() {
        if (this._renderId) {
            GLib.source_remove(this._renderId);
            this._renderId = 0;
        }
        this._leases?.set('panel', {});
        this._leases?.set('detail', {});
        this._client = null;
        this._leases = null;
    }

    _syncLeases(section) {
        if (!this._leases || !this._prefs)
            return;
        const leases = computeLeases({
            running: runningMonitors(this._states), prefs: this._prefs, section: this._open ? section : null,
            expanded: this._expanded, detail: this._open ? this._detail : null, readouts: [],
        });
        this._leases.set('panel', leases.panel);
        this._leases.set('detail', leases.detail);
    }

    _render() {
        if (!this._prefs)
            return;
        const running = runningMonitors(this._states);
        const visible = visibleSections(presentMonitors(this._states), this._prefs);
        const section = pickSection(visible, this._chosen);
        const blocks = section ? visibleBlocks(section, this._prefs, running) : [];
        this._volume = selectVolume(this._volumes(), this._volume);
        const errors = MONITORS.concat('connected_devices').map(id => this._states.get(id)?.status === 'error');
        const key = JSON.stringify([section, visible, this._detail, this._expanded, this._volume, errors,
            this._open, structureKey(section, blocks, this._states)]);
        if (key !== this._key) {
            this._key = key;
            // A live update (new app ranking, addresses arriving) rebuilds
            // too: keep the keyboard focus on the rebuilt counterpart.
            const focused = this._focusedId();
            this._rebuild(visible, section, blocks);
            if (focused !== null)
                (this._focusables.get(focused) ?? this._focusables.values().next().value)?.grab_key_focus();
        }
        this._refresh();
        this._syncLeases(section);
    }

    /** The registered widget holding the key focus, '' for another one inside the view, else null. */
    _focusedId() {
        const focus = global.stage.get_key_focus();
        if (!focus || !this._box.contains(focus))
            return null;
        for (const [id, actor] of this._focusables) {
            if (actor.contains(focus))
                return id;
        }
        return '';
    }

    /**
     * Rebuilding inside a click handler would destroy the clicked actor and,
     * with it, the keyboard focus: render from an idle instead and, if
     * `actor` had key focus, hand it to the rebuilt widget registered as
     * `focusId` (or to the first registered one when that is gone).
     */
    _renderSoon(actor, focusId) {
        this._pendingFocus = actor.has_key_focus() ? focusId ?? '' : null;
        if (this._renderId)
            return;
        this._renderId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._renderId = 0;
            const focus = this._pendingFocus;
            this._pendingFocus = null;
            this._render();
            if (focus !== null) {
                const target = this._focusables.get(focus) ?? this._focusables.values().next().value;
                target?.grab_key_focus();
            }
            return GLib.SOURCE_REMOVE;
        });
    }

    /** Registers a widget that a deferred render can give the key focus back to. */
    _focusable(id, actor) {
        this._focusables.set(id, actor);
        return actor;
    }

    _refresh() {
        if (!this._accent && this._box.get_stage())
            this._accent = readAccent(this._box);
        for (const r of this._refreshers)
            r();
    }

    _rebuild(visible, section, blocks) {
        this._box.destroy_all_children();
        this._refreshers = [];
        this._focusables.clear();
        this._accent = null;
        this._applyMaxHeight();
        if (this._detail) {
            this._buildDetail(this._detail);
            return;
        }
        if (!section) {
            const empty = new St.Button({label: _('Install features from the Features hub…'), style_class: 'ubikit-link', can_focus: true});
            empty.connect('clicked', () => this._client?.openSettings('hub'));
            this._box.add_child(empty);
            return;
        }
        if (visible.length > 1)
            this._box.add_child(this._sectionBar(visible, section));
        const errors = SECTION_FEATURES[section].map(id => this._errorBlock(id)).filter(Boolean);
        for (const e of errors)
            this._box.add_child(e);
        if (section !== 'system' && errors.length > 0)
            return;
        let first = errors.length === 0;
        for (const block of blocks) {
            const built = this._buildBlock(section, block);
            if (!built)
                continue;
            if (!first)
                this._box.add_child(divider());
            first = false;
            this._box.add_child(built);
        }
    }

    /** 70 % of the work area at most; the menu's own max-height is reset on every open. */
    _applyMaxHeight() {
        const area = Main.layoutManager.getWorkAreaForMonitor(Main.layoutManager.primaryIndex);
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        this._scroll.style = `max-height: ${Math.round(0.7 * area.height / scale)}px;`;
    }

    _sectionBar(visible, section) {
        const bar = hbox('ubikit-section-bar');
        for (const s of visible) {
            const button = new St.Button({
                child: this._icon(SECTION_ICONS[s], 'ubikit-section-icon'),
                style_class: s === section ? 'button ubikit-section ubikit-section-active' : 'button ubikit-section',
                accessible_name: SECTION_NAMES[s](), x_expand: true, can_focus: true,
            });
            button.connect('clicked', b => {
                this._chosen = s;
                this._renderSoon(b, `section:${s}`);
            });
            bar.add_child(this._focusable(`section:${s}`, button));
        }
        return bar;
    }

    /** A feature in the error state shows its message and "Try again" (Phase 0 rule). */
    _errorBlock(id) {
        const s = this._states.get(id);
        if (s?.status !== 'error')
            return null;
        const box = vbox('ubikit-block');
        box.add_child(label(s.message ?? '', 'ubikit-warning-text'));
        const retry = new St.Button({label: _('Try again'), style_class: 'button', x_align: Clutter.ActorAlign.START});
        retry.connect('clicked', () => this._client?.invoke(id, 'retry'));
        box.add_child(retry);
        return box;
    }

    _graph(series, primary, secondary, height = 30) {
        const box = new GraphBox({series, height});
        const refresh = () => {
            const a = this._history.values(primary);
            const b = secondary ? this._history.values(secondary) : [];
            const on = this._graphOn(series);
            box.visible = on;
            if (!on)
                return;
            const ceiling = ceilingFor(primary, a.concat(b), this._prefs.speed_unit);
            const text = this._prefs.graph_scale ? scaleLabel(primary, ceiling, this._prefs.speed_unit, this.loc) : null;
            box.setData(a, b, ceiling, text, this._accent);
        };
        this._refreshers.push(refresh);
        return box;
    }

    _graphOn(series) {
        const g = this._prefs.graphs;
        return {cpu: g.cpu, gpu: g.gpu, memory: g.memory, net: g.network, disk: g.disk, power: g.power, battery: g.battery}[series] ?? true;
    }

    /**
     * A list of key/value rows that is rebuilt only when its titles change
     * and otherwise updated in place (§8.8). Returns `update(pairs)`.
     */
    _kvList(box) {
        let titles = null;
        let rows = [];
        return pairs => {
            const next = JSON.stringify(pairs.map(([k]) => k));
            if (next !== titles) {
                titles = next;
                box.destroy_all_children();
                rows = pairs.map(([k]) => {
                    const r = new KeyValueRow(k);
                    box.add_child(r.actor);
                    return r;
                });
            }
            pairs.forEach(([, v], i) => rows[i].update(v));
        };
    }

    _title(text, extra = null) {
        const row = hbox('ubikit-block-title-row');
        row.add_child(label(text, 'ubikit-block-title', {x_expand: true}));
        if (extra)
            row.add_child(extra);
        return row;
    }

    /** One decimal for app shares: "49.8%" (§4.14). */
    _appPercent(v) {
        const text = (Math.round(v * 10) / 10).toFixed(1);
        const loc = this.loc;
        return loc.percent.replace('{}', () => (loc.radix === '.' ? text : text.replace('.', () => loc.radix)));
    }

    _buildBlock(section, block) {
        const builders = {
            'system:temps': () => this._temps(),
            'system:usage': () => this._usage(),
            'system:memory': () => this._memory(),
            'system:uptime': () => this._uptime(),
            'system:connected-devices': () => this._devices(),
            'network:speed': () => this._speed(),
            'network:totals': () => this._totals(),
            'network:addresses': () => this._addresses(),
            'network:test': () => this._speedTest(),
            'disk:usage': () => this._diskUsage(),
            'disk:activity': () => this._diskActivity(),
            'disk:smart': () => this._smart(),
            'disk:protection': () => this._protection(),
            'disk:tools': () => this._tools(),
        };
        if (section === 'power')
            return this._powerBlock(block);
        return builders[`${section}:${block}`]?.() ?? null;
    }

    // ---- System -----------------------------------------------------------

    _temps() {
        const cpu = this._states.get('monitor_cpu');
        const gpu = this._states.get('monitor_gpu');
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Temperatures')));
        const row = hbox('ubikit-tiles');
        const tiles = [];
        if (cpu?.status === 'running')
            tiles.push(['monitor_cpu', new Tile(null, this._gicon('ubikit-thermometer-symbolic'), 'CPU')]);
        if (gpu?.status === 'running')
            tiles.push(['monitor_gpu', new Tile(null, this._gicon('ubikit-gpu-symbolic'), 'GPU')]);
        for (const [, t] of tiles)
            row.add_child(t.actor);
        const none = label(_('Sensors unavailable on this computer'), 'ubikit-secondary', {visible: false});
        box.add_child(row);
        box.add_child(none);
        this._refreshers.push(() => {
            let known = false;
            for (const [id, tile] of tiles) {
                const s = this._states.get(id);
                const asleep = id === 'monitor_gpu' && (s?.gpus ?? []).length > 0 && s.gpus.every(g => g.asleep);
                const t = s?.temperature;
                known ||= t !== null && t !== undefined;
                tile.update(asleep ? _('Asleep') : t === null || t === undefined ? '–' : F.temperature(t, this._prefs.temperature_unit));
            }
            row.visible = known;
            none.visible = !known;
        });
        return box;
    }

    _usage() {
        const box = vbox('ubikit-block');
        const monitorApp = Shell.AppSystem.get_default().lookup_app('org.gnome.SystemMonitor.desktop');
        let open = null;
        if (monitorApp) {
            open = new St.Button({child: new St.Icon({icon_name: 'utilities-system-monitor-symbolic', fallback_icon_name: 'computer-symbolic', style_class: 'popup-menu-icon'}),
                style_class: 'ubikit-icon-button', accessible_name: _('Open System Monitor'), can_focus: true});
            open.connect('clicked', () => {
                monitorApp.activate();
                this._closeMenu();
            });
        }
        box.add_child(this._title(_('Hardware usage'), open));
        const hidden = new Set(this._prefs.hidden);
        const rows = [
            ['cpu', 'monitor_cpu', 'CPU', _('Apps using CPU')],
            ['gpu', 'monitor_gpu', 'GPU', _('Apps using GPU')],
        ];
        for (const [key, id, name, appsTitle] of rows) {
            if (hidden.has(`system:${key}`) || this._states.get(id)?.status !== 'running')
                continue;
            const row = new UsageRow(name);
            row.setExpanded(this._expanded[key]);
            row.connect('toggled', (r, on) => {
                this._expanded[key] = on;
                this._renderSoon(r, `usage:${key}`);
            });
            box.add_child(this._focusable(`usage:${key}`, row));
            box.add_child(this._graph(key, key));
            const note = key === 'gpu' ? label('', 'ubikit-secondary', {visible: false}) : null;
            if (note)
                box.add_child(note);
            const more = vbox('ubikit-indent', {visible: this._expanded[key]});
            let matrix = null;
            let matrixTitle = null;
            if (key === 'cpu' && !hidden.has('system:cpu-cores')) {
                matrixTitle = label('', 'ubikit-secondary', {accessible_name: _('Logical CPU cores')});
                matrix = new CoreMatrix();
                // A property, not set_description(): StWidgetAccessible also
                // implements Atk.Action, whose set_description takes two arguments.
                const accessible = matrix.get_accessible();
                if (accessible) {
                    accessible.accessible_description =
                        _('Each bar is one logical core. Fill height shows usage, not remaining performance.');
                }
                more.add_child(matrixTitle);
                more.add_child(matrix);
            }
            more.add_child(label(appsTitle, 'ubikit-list-title'));
            const apps = new AppList({
                kernelGicon: this._gicon('ubikit-cpu-symbolic'),
                emptyText: _('No significant use right now'), measuringText: _('Measuring…'),
                format: v => this._appPercent(v),
                onActivate: app => {
                    app.activate();
                    this._closeMenu();
                },
            });
            more.add_child(apps.actor);
            box.add_child(more);
            this._refreshers.push(() => {
                const s = this._states.get(id);
                const u = s?.usage;
                const known = u !== null && u !== undefined;
                row.update(known ? u : null, known ? F.percent(u, this.loc) : '–', known ? usageColor(u) : 'accent', this._accent);
                if (note) {
                    const unavailable = s?.access?.gpu_usage?.state === 'unavailable';
                    note.visible = unavailable && !known;
                    note.text = _('This driver does not report GPU usage. Temperature is shown.');
                }
                if (matrix && s?.cores) {
                    matrixTitle.text = s.cores.groups.map(g => `${g.name} ×${g.count}`).join(' · ');
                    matrix.setCores(s.cores.groups, s.cores.usage, this._accent);
                }
                apps.update(s?.apps);
            });
        }
        return box;
    }

    _memory() {
        const box = vbox('ubikit-block');
        const head = new St.Button({x_expand: true, can_focus: true, style_class: 'ubikit-row-button'});
        const line = hbox();
        const chevron = new St.Icon({icon_name: this._expanded.memory ? 'pan-down-symbolic' : 'pan-end-symbolic', style_class: 'ubikit-chevron'});
        line.add_child(chevron);
        line.add_child(label(_('Memory'), 'ubikit-block-title'));
        line.add_child(label(_('Pressure'), 'ubikit-secondary'));
        const pressure = pill('–', 'unknown');
        line.add_child(pressure);
        line.add_child(spacer());
        const value = label('', 'ubikit-kv-value');
        line.add_child(value);
        head.set_child(line);
        head.connect('clicked', b => {
            this._expanded.memory = !this._expanded.memory;
            this._renderSoon(b, 'memory');
        });
        box.add_child(this._focusable('memory', head));
        const compressed = new KeyValueRow(_('Compressed'), 'ubikit-kv ubikit-indent');
        const cached = new KeyValueRow(_('Cached files'), 'ubikit-kv ubikit-indent');
        const swap = new KeyValueRow(_('Swap used'), 'ubikit-kv ubikit-indent');
        for (const r of [compressed, cached, swap])
            box.add_child(r.actor);
        const app = this._prefs.memory_metric === 'app';
        box.add_child(this._graph('memory', app ? 'memory_app' : 'memory'));
        const more = vbox('ubikit-indent', {visible: this._expanded.memory});
        more.add_child(label(_('Apps using memory'), 'ubikit-list-title'));
        const apps = new AppList({
            kernelGicon: this._gicon('ubikit-cpu-symbolic'),
            emptyText: _('No significant use right now'), measuringText: _('Measuring…'),
            format: v => F.bytes(v, this.loc),
            onActivate: a => {
                a.activate();
                this._closeMenu();
            },
        });
        more.add_child(apps.actor);
        box.add_child(more);
        const names = {normal: _('Normal'), caution: _('Caution'), critical: _('Critical')};
        this._refreshers.push(() => {
            const s = this._states.get('monitor_memory') ?? {};
            setPill(pressure, names[s.pressure] ?? '–', pressureClass(s.pressure));
            const used = app ? s.app : s.used;
            value.text = s.total ? `${F.bytes(used, this.loc)} / ${F.bytes(s.total, this.loc)}` : '–';
            compressed.actor.visible = s.compressed !== null && s.compressed !== undefined;
            compressed.update(F.bytes(s.compressed ?? 0, this.loc));
            cached.actor.visible = s.cached !== null && s.cached !== undefined;
            cached.update(F.bytes(s.cached ?? 0, this.loc));
            swap.actor.visible = s.swap_used !== null && s.swap_used !== undefined;
            swap.update(F.bytes(s.swap_used ?? 0, this.loc));
            apps.update(s.apps);
        });
        return box;
    }

    _uptime() {
        const row = hbox('ubikit-block');
        row.add_child(this._icon('preferences-system-time-symbolic'));
        const text = label('', null, {x_expand: true});
        row.add_child(text);
        this._refreshers.push(() => {
            const up = this._states.get('monitor_cpu')?.uptime;
            text.text = fmt(_('Up for %s'), up === null || up === undefined ? '–' : F.uptime(up, this.loc));
        });
        return row;
    }

    _devices() {
        const button = new St.Button({x_expand: true, can_focus: true, style_class: 'ubikit-row-button ubikit-block'});
        const row = hbox();
        row.add_child(this._icon('ubikit-usb-symbolic'));
        row.add_child(label(_('Connected Devices'), null, {x_expand: true}));
        const count = label('', 'ubikit-kv-value');
        row.add_child(count);
        row.add_child(new St.Icon({icon_name: 'go-next-symbolic', style_class: 'ubikit-chevron'}));
        button.set_child(row);
        button.connect('clicked', b => {
            this._detail = 'connected-devices';
            this._detailOrigin = 'devices';
            this._renderSoon(b, 'back');
        });
        this._focusable('devices', button);
        this._refreshers.push(() => {
            const n = this._states.get('connected_devices')?.count;
            count.text = n === null || n === undefined ? '–' : String(n);
        });
        return button;
    }

    // ---- Network ----------------------------------------------------------

    _speed() {
        const box = vbox('ubikit-block');
        // The settings app's names for the two units.
        const unit = new St.Button({label: this._prefs.speed_unit === 'bits' ? _('Mbps') : _('MB/s'), style_class: 'ubikit-unit-button', can_focus: true});
        unit.connect('clicked', () => this._client?.invoke('monitor_network', 'set_speed_unit',
            {unit: this._prefs.speed_unit === 'bits' ? 'bytes' : 'bits'}));
        const cols = hbox('ubikit-speed');
        const down = label('', 'ubikit-speed-value');
        const up = label('', 'ubikit-speed-value');
        const col = (arrow, title, value) => {
            const c = vbox();
            c.add_child(label(`${arrow} ${title}`, 'ubikit-secondary'));
            c.add_child(value);
            return c;
        };
        cols.add_child(col('↓', _('Download'), down));
        cols.add_child(col('↑', _('Upload'), up));
        cols.add_child(unit);
        box.add_child(cols);
        box.add_child(this._graph('net', 'net_down', 'net_up'));
        this._refreshers.push(() => {
            const s = this._states.get('monitor_network') ?? {};
            const text = v => (v === null || v === undefined ? _('Measuring…') : F.speed(v, this._prefs.speed_unit, this.loc));
            down.text = text(s.down);
            up.text = text(s.up);
        });
        return box;
    }

    _totals() {
        const row = new KeyValueRow(_('This session'), 'ubikit-kv ubikit-block');
        this._refreshers.push(() => {
            const t = this._states.get('monitor_network')?.session ?? {down: 0, up: 0};
            row.update(`↓ ${F.bytes(t.down, this.loc)}  ↑ ${F.bytes(t.up, this.loc)}`);
        });
        return row.actor;
    }

    _addresses() {
        const row = hbox('ubikit-block');
        row.add_child(label(_('Local IPv4'), null, {y_align: Clutter.ActorAlign.START}));
        const list = label('', 'ubikit-kv-value', {x_expand: true, x_align: Clutter.ActorAlign.END});
        list.clutter_text.reactive = true;
        list.clutter_text.selectable = true;
        list.clutter_text.line_wrap = true;
        row.add_child(list);
        const kinds = {wifi: _('Wi-Fi'), ethernet: _('Ethernet'), wwan: _('Mobile broadband')};
        this._refreshers.push(() => {
            const a = this._states.get('monitor_network')?.addresses ?? [];
            list.text = a.length ? a.map(x => (kinds[x.kind] ? `${x.address} (${kinds[x.kind]})` : x.address)).join('\n') : '–';
        });
        return row;
    }

    _speedTest() {
        const box = vbox('ubikit-block');
        const line = hbox();
        const button = new St.Button({label: _('Speed test'), style_class: 'button', can_focus: true});
        button.connect('clicked', () => this._client?.invoke('monitor_network', 'speed_test'));
        line.add_child(button);
        line.add_child(spacer());
        const result = label('', 'ubikit-kv-value');
        line.add_child(result);
        box.add_child(line);
        const note = label('', 'ubikit-secondary');
        box.add_child(note);
        box.add_child(label(_('Connects to speed.cloudflare.com'), 'ubikit-secondary ubikit-small'));
        this._refreshers.push(() => {
            const t = this._states.get('monitor_network')?.speed_test ?? {phase: 'idle'};
            const running = ['latency', 'download', 'upload'].includes(t.phase);
            button.reactive = !running;
            button.label = running ? _('Testing…') : t.phase === 'done' || t.phase === 'failed' ? _('Test again') : _('Speed test');
            const mbps = v => _('%s Mbps').replace('%s', () => F.mbps(v, this.loc));
            result.text = t.phase === 'done' ? `↓ ${mbps(t.down_mbps)}  ↑ ${mbps(t.up_mbps)}` : '';
            note.visible = t.phase === 'done' || t.phase === 'failed';
            note.style_class = t.phase === 'failed' ? 'ubikit-warning-text' : 'ubikit-secondary';
            note.text = t.phase === 'failed' ? _('Test failed')
                : _('Latency: %d ms').replace('%d', () => (t.latency_ms === null || t.latency_ms === undefined ? '–' : String(t.latency_ms)));
        });
        return box;
    }

    // ---- Disks ------------------------------------------------------------

    _volumes() {
        return this._states.get('monitor_disk')?.volumes ?? [];
    }

    _selected() {
        const volumes = this._volumes();
        this._volume = selectVolume(volumes, this._volume);
        return volumes.find(v => v.id === this._volume) ?? null;
    }

    _diskUsage() {
        const box = vbox('ubikit-block');
        const volumes = this._volumes();
        if (volumes.length === 0) {
            box.add_child(label(_('No mounted disks found.'), 'ubikit-secondary'));
            return box;
        }
        if (volumes.length > 1) {
            const flow = new St.Widget({
                layout_manager: new Clutter.FlowLayout({orientation: Clutter.Orientation.HORIZONTAL, column_spacing: 6, row_spacing: 6}),
                x_expand: true, accessible_name: _('Select disk'),
            });
            for (const v of volumes) {
                const b = hbox();
                b.add_child(new St.Icon({icon_name: v.internal ? 'drive-harddisk-symbolic' : 'drive-removable-media-symbolic', style_class: 'popup-menu-icon'}));
                b.add_child(label(v.name));
                b.add_child(label(fmt(_('%s used'), F.percent(v.used / v.total, this.loc)), 'ubikit-secondary'));
                if (v.ejectable)
                    b.add_child(new St.Icon({icon_name: 'media-eject-symbolic', style_class: 'popup-menu-icon'}));
                const button = new St.Button({child: b, can_focus: true,
                    style_class: v.id === this._volume ? 'button ubikit-volume ubikit-volume-active' : 'button ubikit-volume'});
                button.connect('clicked', btn => {
                    this._volume = v.id;
                    this._renderSoon(btn, `volume:${v.id}`);
                });
                flow.add_child(this._focusable(`volume:${v.id}`, button));
            }
            box.add_child(flow);
        }
        const head = hbox();
        const name = label('', 'ubikit-block-title');
        const fs = label('', 'ubikit-badge');
        const where = label('', 'ubikit-secondary', {x_expand: true, x_align: Clutter.ActorAlign.END});
        head.add_child(name);
        head.add_child(fs);
        head.add_child(where);
        box.add_child(head);
        const capsule = new CapsuleBar();
        box.add_child(capsule);
        const line = hbox();
        const used = label('', null, {x_expand: true});
        const avail = label('', 'ubikit-secondary');
        line.add_child(used);
        line.add_child(avail);
        box.add_child(line);
        const total = label('', 'ubikit-secondary');
        box.add_child(total);
        this._refreshers.push(() => {
            const v = this._selected();
            if (!v)
                return;
            const f = v.used / v.total;
            name.text = v.name;
            fs.visible = Boolean(v.fs);
            fs.text = v.fs ?? '';
            where.text = v.internal ? _('Internal') : _('External');
            capsule.update(f, diskColor(f), this._accent);
            used.text = fmt(_('%s used'), F.percent(f, this.loc));
            avail.text = fmt(_('%s available'), F.diskSize(v.available, false, this.loc));
            total.text = `${F.diskSize(v.used, false, this.loc)} / ${F.diskSize(v.total, false, this.loc)}`;
        });
        return box;
    }

    _diskActivity() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Live activity')));
        const read = new KeyValueRow(_('Read'), 'ubikit-kv ubikit-disk-read');
        const write = new KeyValueRow(_('Write'), 'ubikit-kv ubikit-disk-write');
        box.add_child(read.actor);
        box.add_child(write.actor);
        box.add_child(this._graph('disk', 'disk_read', 'disk_write'));
        const session = new KeyValueRow(_('This session'));
        box.add_child(session.actor);
        this._refreshers.push(() => {
            const v = this._selected();
            const rate = x => (x === null || x === undefined ? _('Measuring…') : F.bytesRate(x, this.loc));
            read.update(rate(v?.read));
            write.update(rate(v?.write));
            session.update(`↓ ${F.bytes(v?.session_read ?? 0, this.loc)}  ↑ ${F.bytes(v?.session_written ?? 0, this.loc)}`);
        });
        return box;
    }

    _smart() {
        const box = vbox('ubikit-block');
        box.add_child(this._title('SMART'));
        const rows = {
            status: new KeyValueRow(_('Status')),
            total_written: new KeyValueRow(_('Total written')),
            total_read: new KeyValueRow(_('Total read')),
            temperature: new KeyValueRow(_('Temperature')),
            health: new KeyValueRow(_('Health')),
            power_cycles: new KeyValueRow(_('Power cycles')),
            power_on_hours: new KeyValueRow(_('Power on hours')),
        };
        for (const r of Object.values(rows))
            box.add_child(r.actor);
        const none = label(_('SMART unavailable for this disk'), 'ubikit-secondary');
        box.add_child(none);
        const note = accessNote(_('Access needed · Settings…'), () => {
            this._client?.openSettings('monitor_disk');
            this._closeMenu();
        });
        box.add_child(note);
        const statusText = {verified: _('Verified'), failing: _('Failing')};
        this._refreshers.push(() => {
            const s = this._selected()?.smart ?? null;
            const values = s ? {
                status: statusText[s.status] ?? null,
                total_written: s.total_written === null ? null : F.diskSize(s.total_written, false, this.loc),
                total_read: s.total_read === null ? null : F.diskSize(s.total_read, false, this.loc),
                temperature: s.temperature === null ? null : F.temperature(s.temperature, this._prefs.temperature_unit),
                health: s.health === null ? null : F.percent(s.health / 100, this.loc),
                power_cycles: s.power_cycles === null ? null : String(s.power_cycles),
                power_on_hours: s.power_on_hours === null ? null : String(s.power_on_hours),
            } : {};
            let any = false;
            for (const [k, r] of Object.entries(rows)) {
                const v = values[k] ?? null;
                r.actor.visible = v !== null;
                any ||= v !== null;
                r.update(v);
            }
            none.visible = !any;
            note.visible = this._states.get('monitor_disk')?.access?.disk_health?.state === 'needs_permission';
        });
        return box;
    }

    _protection() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('External protection')));
        const line = hbox();
        const eject = new St.Button({label: _('Eject'), style_class: 'button', can_focus: true});
        const all = new St.Button({label: _('Eject all'), style_class: 'button', can_focus: true});
        eject.connect('clicked', () => {
            const v = this._selected();
            if (v?.ejectable)
                this._client?.invoke('monitor_disk', 'eject', {id: v.id});
        });
        all.connect('clicked', () => this._client?.invoke('monitor_disk', 'eject_all'));
        line.add_child(eject);
        line.add_child(all);
        box.add_child(line);
        const caption = label('', 'ubikit-secondary');
        box.add_child(caption);
        this._refreshers.push(() => {
            const s = this._states.get('monitor_disk') ?? {};
            const ready = this._volumes().some(v => v.ejectable && !v.excluded);
            eject.reactive = this._selected()?.ejectable === true && !s.eject?.busy;
            all.reactive = ready && !s.eject?.busy;
            const last = s.eject?.last;
            if (s.eject?.busy)
                caption.text = _('Ejecting…');
            else if (last?.outcome === 'ejected')
                caption.text = _('Safe to remove');
            else if (last?.outcome === 'failed')
                caption.text = _('Could not eject: %s').replace('%s', () => last.message ?? '');
            else
                caption.text = ready ? _('Eject before unplugging.') : _('No external disk ready to eject.');
        });
        return box;
    }

    _tools() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Tools')));
        const line = hbox();
        const open = new St.Button({label: _('Open'), style_class: 'button', can_focus: true});
        open.connect('clicked', () => {
            const v = this._selected();
            if (!v)
                return;
            try {
                Gio.AppInfo.launch_default_for_uri(Gio.File.new_for_path(v.mount).get_uri(), global.create_app_launch_context(0, -1));
            } catch (e) {
                logError(e, 'Ubikit: cannot open the disk');
            }
            this._closeMenu();
        });
        line.add_child(open);
        const baobab = Shell.AppSystem.get_default().lookup_app('org.gnome.baobab.desktop');
        if (baobab) {
            const storage = new St.Button({label: _('Storage'), style_class: 'button', can_focus: true});
            storage.connect('clicked', () => {
                baobab.activate();
                this._closeMenu();
            });
            line.add_child(storage);
        }
        box.add_child(line);
        return box;
    }

    // ---- Power ------------------------------------------------------------

    _powerBlock(block) {
        const s = this._states.get('monitor_power');
        if (!powerBlockShown(block, s)) {
            const anything = BLOCKS.power.some(b => powerBlockShown(b, s));
            const first = visibleBlocks('power', this._prefs, runningMonitors(this._states))[0];
            if (!anything && block === first)
                return label(_('Power metrics unavailable on this computer'), 'ubikit-secondary ubikit-block');
            return null;
        }
        switch (block) {
        case 'charge':
            return this._charge();
        case 'temperature':
            return this._kv(_('Battery temperature'), st => F.temperature(st.battery.temperature, this._prefs.temperature_unit));
        case 'system':
            return this._systemPower();
        case 'adapter':
            return this._kv(_('Adapter'), st => (st.adapter.watts === null ? '' : F.watts(st.adapter.watts, this.loc)),
                st => (st.adapter.max_watts === null ? _('Plugged in') : fmt(_('%s max'), F.watts(st.adapter.max_watts, this.loc))));
        case 'battery':
            return this._kv(_('Battery'), st => F.watts(Math.abs(st.battery.flow_watts), this.loc),
                st => (st.battery.flow_watts > 0 ? _('Charging') : _('On battery')));
        case 'remaining':
            return this._kv(_('Battery time remaining'),
                st => (st.battery.calculating || st.battery.time_to_empty === null ? '…' : F.remaining(st.battery.time_to_empty, this.loc)),
                st => (st.battery.calculating || st.battery.time_to_empty === null ? _('Calculating…') : _('System estimate')));
        case 'health':
            return this._kv(_('Battery health'), st => F.percent(st.battery.health / 100, this.loc),
                st => (st.battery.cycles ? ngettext('%d cycle', '%d cycles', st.battery.cycles).replace('%d', () => String(st.battery.cycles)) : null));
        case 'peripherals':
            return this._peripherals();
        }
        return null;
    }

    _kv(title, value, subtitle = () => null) {
        const row = new KeyValueRow(title, 'ubikit-kv ubikit-block');
        this._refreshers.push(() => {
            const st = this._states.get('monitor_power');
            if (st?.status === 'running')
                row.update(value(st), subtitle(st));
        });
        return row.actor;
    }

    _charge() {
        const box = vbox('ubikit-block');
        const row = new UsageRow(_('Battery'));
        row.setExpanded(this._expanded.energy);
        row.connect('toggled', (r, on) => {
            this._expanded.energy = on;
            this._renderSoon(r, 'usage:energy');
        });
        box.add_child(this._focusable('usage:energy', row));
        box.add_child(this._graph('battery', 'battery'));
        const more = vbox('ubikit-indent', {visible: this._expanded.energy});
        more.add_child(label(_('Apps using significant energy'), 'ubikit-list-title'));
        const apps = new AppList({
            kernelGicon: this._gicon('ubikit-cpu-symbolic'),
            emptyText: _('No significant energy use'), measuringText: _('Measuring…'),
            format: v => this._appPercent(v),
            onActivate: a => {
                a.activate();
                this._closeMenu();
            },
        });
        more.add_child(apps.actor);
        box.add_child(more);
        this._refreshers.push(() => {
            const st = this._states.get('monitor_power') ?? {};
            const c = st.battery?.charge ?? 0;
            row.update(c, F.percent(c, this.loc), chargeColor(c), this._accent);
            apps.update(st.energy_apps);
        });
        return box;
    }

    _systemPower() {
        const box = vbox('ubikit-block');
        const row = new KeyValueRow(_('System'));
        box.add_child(row.actor);
        box.add_child(this._graph('power', 'power'));
        const note = accessNote(_('Access needed · Settings…'), () => {
            this._client?.openSettings('monitor_power');
            this._closeMenu();
        });
        box.add_child(note);
        this._refreshers.push(() => {
            const st = this._states.get('monitor_power') ?? {};
            const w = st.system_watts;
            row.update(w === null || w === undefined ? '–' : F.watts(w, this.loc),
                st.system_source === 'package' ? _('CPU package only') : null);
            note.visible = (w === null || w === undefined) && st.access?.system_power?.state === 'needs_permission';
        });
        return box;
    }

    _peripherals() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Peripheral battery')));
        const list = vbox();
        box.add_child(list);
        const extra = label('', 'ubikit-secondary');
        box.add_child(extra);
        const update = this._kvList(list);
        this._refreshers.push(() => {
            const {rows, more} = peripheralRows(this._states.get('monitor_power')?.peripherals);
            update(rows.map(p => [p.name, F.percent(p.percent / 100, this.loc)]));
            extra.visible = more > 0;
            extra.text = `+${more}`;
        });
        return box;
    }

    // ---- Detail view (§8.6) -----------------------------------------------

    _buildDetail(kind) {
        const back = new St.Button({style_class: 'ubikit-row-button', can_focus: true, x_expand: true});
        const backRow = hbox();
        backRow.add_child(new St.Icon({icon_name: 'go-previous-symbolic', style_class: 'popup-menu-icon'}));
        backRow.add_child(label(_('Back')));
        back.set_child(backRow);
        back.connect('clicked', b => {
            const origin = this._detailOrigin;
            this._detail = null;
            this._detailOrigin = null;
            this._renderSoon(b, origin);
        });
        this._box.add_child(this._focusable('back', back));
        const card = vbox('ubikit-detail-card');
        const top = hbox();
        const icons = {cpu: 'ubikit-cpu-symbolic', gpu: 'ubikit-gpu-symbolic', memory: 'ubikit-memory-symbolic',
            network: 'network-transmit-receive-symbolic', disk: 'drive-harddisk-symbolic', battery: 'battery-full-charged-symbolic',
            power: 'battery-full-charged-symbolic', 'connected-devices': 'ubikit-usb-symbolic'};
        top.add_child(this._icon(icons[kind] ?? 'computer-symbolic', 'ubikit-detail-icon'));
        const primary = label('', 'ubikit-detail-primary');
        const secondary = label('', 'ubikit-detail-secondary');
        const texts = vbox();
        texts.add_child(primary);
        texts.add_child(secondary);
        top.add_child(texts);
        card.add_child(top);
        const graphs = {cpu: ['cpu', 'cpu'], gpu: ['gpu', 'gpu'], memory: ['memory', this._prefs.memory_metric === 'app' ? 'memory_app' : 'memory'],
            network: ['net', 'net_down', 'net_up'], disk: ['disk', 'disk_read', 'disk_write'], battery: ['battery', 'battery'], power: ['power', 'power']};
        if (graphs[kind])
            card.add_child(this._graph(graphs[kind][0], graphs[kind][1], graphs[kind][2], 38));
        this._box.add_child(card);
        const rows = vbox('ubikit-block');
        this._box.add_child(rows);
        const updateRows = this._kvList(rows);
        if (kind === 'network')
            this._box.add_child(this._speedTest());
        const appsTitle = {cpu: _('Apps using CPU'), gpu: _('Apps using GPU'), memory: _('Apps using memory'), power: _('Apps using significant energy')}[kind];
        let apps = null;
        if (appsTitle) {
            const procs = vbox('ubikit-block');
            procs.add_child(label(appsTitle, 'ubikit-list-title'));
            apps = new AppList({
                kernelGicon: this._gicon('ubikit-cpu-symbolic'),
                emptyText: kind === 'power' ? _('No significant energy use') : _('No significant use right now'),
                measuringText: _('Measuring…'),
                format: v => (kind === 'memory' ? F.bytes(v, this.loc) : this._appPercent(v)),
                onActivate: a => {
                    a.activate();
                    this._closeMenu();
                },
            });
            procs.add_child(apps.actor);
            this._box.add_child(procs);
        }
        this._refreshers.push(() => {
            const d = this._detailValues(kind);
            primary.text = d.primary;
            secondary.text = d.secondary;
            updateRows(d.rows);
            apps?.update(d.apps);
        });
    }

    /** Summary text, detail rows and apps of one detail kind (R§2.5). */
    _detailValues(kind) {
        const loc = this.loc;
        const unit = this._prefs.temperature_unit;
        const t = v => (v === null || v === undefined ? '–' : F.temperature(v, unit));
        const p = v => (v === null || v === undefined ? '–' : F.percent(v, loc));
        const s = id => this._states.get(id) ?? {};
        switch (kind) {
        case 'cpu': {
            const c = s('monitor_cpu');
            return {primary: p(c.usage), secondary: t(c.temperature), apps: c.apps,
                rows: [[_('Usage'), p(c.usage)], [_('Temperatures'), t(c.temperature)],
                    [_('Uptime'), c.uptime === null || c.uptime === undefined ? '–' : F.uptime(c.uptime, loc)]]};
        }
        case 'gpu': {
            const g = s('monitor_gpu');
            return {primary: p(g.usage), secondary: t(g.temperature), apps: g.apps,
                rows: (g.gpus ?? []).map(x => [x.name, `${p(x.usage)} · ${x.asleep ? _('Asleep') : t(x.temperature)}`])};
        }
        case 'memory': {
            const m = s('monitor_memory');
            const names = {normal: _('Normal'), caution: _('Caution'), critical: _('Critical')};
            const b = v => (v === null || v === undefined ? null : F.bytes(v, loc));
            return {primary: m.total ? p(m.used / m.total) : '–', secondary: names[m.pressure] ?? '–', apps: m.apps,
                rows: [[_('Memory'), m.total ? `${b(m.used)} / ${b(m.total)}` : '–'], [_('Pressure'), names[m.pressure] ?? '–'],
                    [_('Compressed'), b(m.compressed)], [_('Cached files'), b(m.cached)], [_('Swap used'), b(m.swap_used)]]
                    .filter(([, v]) => v !== null)};
        }
        case 'network': {
            const n = s('monitor_network');
            const r = v => (v === null || v === undefined ? _('Measuring…') : F.speed(v, this._prefs.speed_unit, loc));
            return {primary: `↓ ${r(n.down)}`, secondary: `↑ ${r(n.up)}`,
                rows: [[_('Download'), r(n.down)], [_('Upload'), r(n.up)],
                    [_('This session'), `↓ ${F.bytes(n.session?.down ?? 0, loc)}  ↑ ${F.bytes(n.session?.up ?? 0, loc)}`]]};
        }
        case 'disk': {
            const v = this._selected();
            const rate = x => (x === null || x === undefined ? _('Measuring…') : F.bytesRate(x, loc));
            return {primary: v ? p(v.used / v.total) : '–', secondary: v?.name ?? '',
                rows: v ? [[v.name, p(v.used / v.total)], [_('Available'), F.diskSize(v.available, false, loc)],
                    [_('Read'), rate(v.read)], [_('Write'), rate(v.write)]] : []};
        }
        case 'battery':
        case 'power': {
            const pw = s('monitor_power');
            const b = pw.battery ?? {};
            if (kind === 'battery') {
                return {primary: p(b.charge), secondary: t(b.temperature),
                    rows: [[_('Battery'), p(b.charge)], [_('Battery temperature'), t(b.temperature)],
                        [_('Battery health'), b.health === null || b.health === undefined ? '–' : p(b.health / 100)],
                        ...(pw.peripherals ?? []).map(x => [x.name, p(x.percent / 100)])]};
            }
            const w = v => (v === null || v === undefined ? '–' : F.watts(Math.abs(v), loc));
            return {primary: w(pw.system_watts), secondary: pw.system_source === 'package' ? _('CPU package only') : '',
                apps: pw.energy_apps,
                rows: [[_('System'), w(pw.system_watts)], [_('Adapter'), w(pw.adapter?.watts)], [_('Battery'), w(b.flow_watts)],
                    [_('Battery time remaining'), b.time_to_empty ? F.remaining(b.time_to_empty, loc) : '…']]};
        }
        case 'connected-devices': {
            const list = s('connected_devices').devices ?? [];
            const n = list.length;
            return {primary: String(n), secondary: ngettext('%d device connected', '%d devices connected', n).replace('%d', () => String(n)),
                rows: n ? list.map(d => [d.vendor ? `${d.name || _('USB Device')} · ${d.vendor}` : d.name || _('USB Device'), ''])
                    : [[_('No external devices connected'), '']]};
        }
        }
        return {primary: '', secondary: '', rows: []};
    }
}
