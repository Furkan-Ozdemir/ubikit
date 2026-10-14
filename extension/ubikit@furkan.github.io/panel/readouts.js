// SPDX-License-Identifier: GPL-3.0-or-later
// Top bar readouts (spec §8.7): a strip left of the Ubikit icon, or one
// panel button per block (separate mode). What the blocks say comes from
// readout-model.js; this file only draws and keeps the `topbar` lease.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';

import {computeLeases} from './lease-model.js';
import * as F from './monitor-format.js';
import {digitCount, holdBlocks, paddedTemplate, readoutBlocks, readoutValues} from './readout-model.js';
import {runningMonitors} from './system-model.js';

// The detail view a separate readout opens (§8.6).
const DETAIL_OF = {
    'cpu': 'cpu', 'cpu-temperature': 'cpu', 'gpu': 'gpu', 'gpu-temperature': 'gpu', 'memory': 'memory',
    'battery': 'battery', 'battery-time': 'battery', 'battery-temperature': 'battery', 'peripheral-battery': 'battery',
    'network': 'network', 'disk-usage': 'disk', 'disk-activity': 'disk', 'connected-devices': 'connected-devices',
    'power': 'power',
};
const LEVELS = ['normal', 'elevated', 'critical'];

/** The accessible name of a separate readout: the settings app's title for it. */
function readoutName(id) {
    switch (id) {
    case 'cpu': return _('CPU usage');
    case 'cpu-temperature': return _('CPU temperature');
    case 'gpu': return _('GPU usage');
    case 'gpu-temperature': return _('GPU temperature');
    case 'memory': return _('Memory');
    case 'battery': return _('Battery');
    case 'battery-time': return _('Battery time remaining');
    case 'battery-temperature': return _('Battery temperature');
    case 'peripheral-battery': return _('Peripheral battery');
    case 'network': return _('Network speed');
    case 'disk-usage': return _('Disk usage');
    case 'disk-activity': return _('Disk activity');
    case 'connected-devices': return _('Connected Devices');
    case 'power': return _('System power');
    default: return id;
    }
}
// One sampling tick arrives as up to seven back-to-back state signals
// (§6.6); they are rendered once, so a "refresh" is a tick, not a signal.
const BURST_MS = 150;

function rgb(hex) {
    const n = parseInt(hex.slice(1), 16);
    return [(n >> 16 & 255) / 255, (n >> 8 & 255) / 255, (n & 255) / 255];
}

/** A 10×20 px vertical gauge with 17 fill steps; null draws a dashed midline. */
const ReadoutGauge = GObject.registerClass(
class UbikitReadoutGauge extends St.DrawingArea {
    _init() {
        super._init({style_class: 'ubikit-readout-gauge', width: 10, height: 20, y_align: Clutter.ActorAlign.CENTER});
        this._filled = null;
        this._color = '#FFFFFF';
    }

    setBar(filled, color) {
        if (filled === this._filled && color === this._color)
            return;
        this._filled = filled;
        this._color = color;
        // Unmapped (fullscreen app): this only marks the gauge dirty.
        this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [w, h] = this.get_surface_size();
        const fg = this.get_theme_node().get_foreground_color();
        cr.setLineWidth(1);
        cr.setSourceRGBA(fg.red / 255, fg.green / 255, fg.blue / 255, 0.5);
        cr.rectangle(0.5, 0.5, w - 1, h - 1);
        cr.stroke();
        if (this._filled === null) {
            cr.setDash([2, 2], 0);
            cr.moveTo(2, Math.round(h / 2) + 0.5);
            cr.lineTo(w - 2, Math.round(h / 2) + 0.5);
            cr.stroke();
            cr.setDash([], 0);
        } else if (this._filled > 0) {
            const [r, g, b] = rgb(this._color);
            const px = this._filled * (h - 3) / 17;
            cr.setSourceRGBA(r, g, b, 1);
            cr.rectangle(1.5, h - 1.5 - px, w - 3, px);
            cr.fill();
        }
        cr.$dispose();
    }
});

/**
 * A label in a bin whose minimum width is the width of a template text, so
 * values do not make the top bar jump; the text is centered in it. Measured
 * with the label's own font, again when its style (font) changes.
 */
class SizedLabel {
    constructor(styleClass) {
        this._label = new St.Label({style_class: styleClass, y_align: Clutter.ActorAlign.CENTER,
            x_align: Clutter.ActorAlign.CENTER});
        this.actor = new St.Bin({child: this._label, y_align: Clutter.ActorAlign.CENTER});
        this._template = null;
        this._label.connect('style-changed', () => this._measure());
    }

    set(text, template) {
        if (this._label.text !== text)
            this._label.text = text;
        if (template !== this._template) {
            this._template = template;
            this._measure();
        }
    }

    _measure() {
        if (!this._template) {
            this.actor.style = null;
            return;
        }
        const real = this._label.text;
        this._label.text = this._template;
        const [width] = this._label.clutter_text.get_layout().get_pixel_size();
        this._label.text = real;
        // CSS min-width, not the min_width property: St raises the natural
        // width with it, Clutter aborts when natural < minimum.
        this.actor.style = `min-width: ${width}px;`;
    }
}

/** One block: [letters gauge dot] or [icon] + label over value line(s). */
class ReadoutBlock {
    constructor(block) {
        this.actor = new St.BoxLayout({style_class: 'ubikit-readout', y_align: Clutter.ActorAlign.CENTER});
        this._gauge = null;
        this._dot = null;
        this._icon = null;
        this._label = null;
        this._lines = [];
        if (block.bar) {
            this.actor.add_child(new St.Label({text: block.bar.letters.split('').join('\n'),
                style_class: 'ubikit-readout-letters', y_align: Clutter.ActorAlign.CENTER}));
            this._gauge = new ReadoutGauge();
            this.actor.add_child(this._gauge);
        }
        if (block.icon) {
            this._icon = new St.Icon({icon_name: block.icon, style_class: 'ubikit-readout-icon'});
            this.actor.add_child(this._icon);
        }
        const column = new St.BoxLayout({vertical: true, style_class: 'ubikit-readout-column',
            y_align: Clutter.ActorAlign.CENTER});
        if (block.label !== null && !block.bar) {
            this._label = new St.Label({style_class: 'ubikit-readout-label', x_align: Clutter.ActorAlign.CENTER});
            column.add_child(this._label);
        }
        const valueRow = new St.BoxLayout({x_align: Clutter.ActorAlign.CENTER});
        if (block.dot !== null) {
            this._dot = new St.Widget({y_align: Clutter.ActorAlign.CENTER});
            (block.bar ? this.actor : valueRow).add_child(this._dot);
        }
        const two = block.lines.length > 1;
        for (let i = 0; i < block.lines.length; i++) {
            const line = new SizedLabel(two ? 'ubikit-readout-line' : 'ubikit-readout-value');
            this._lines.push(line);
            (two ? column : valueRow).add_child(line.actor);
        }
        if (!two)
            column.add_child(valueRow);
        if (this._label || this._lines.length > 0 || (this._dot && !block.bar))
            this.actor.add_child(column);
    }

    update(block, templates, colors) {
        if (this._label)
            this._label.text = block.label;
        if (this._icon)
            this._icon.icon_name = block.icon;
        if (this._gauge)
            this._gauge.setBar(block.bar.filled, colors[LEVELS.indexOf(block.bar.level)] ?? colors[0]);
        if (this._dot)
            this._dot.style_class = `ubikit-readout-dot ubikit-readout-dot-${block.dot}`;
        block.lines.forEach((text, i) => this._lines[i]?.set(text, templates[i]));
    }
}

/** Separate mode: a panel button without a menu; a click opens the detail view. */
const ReadoutButton = GObject.registerClass(
class UbikitReadoutButton extends PanelMenu.Button {
    _init(name, onActivate) {
        super._init(0.5, name, true);
        this._onActivate = onActivate;
    }

    vfunc_event(event) {
        const type = event.type();
        if (type === Clutter.EventType.BUTTON_RELEASE || type === Clutter.EventType.TOUCH_END) {
            this._onActivate();
            return Clutter.EVENT_STOP;
        }
        return Clutter.EVENT_PROPAGATE;
    }

    vfunc_key_release_event(event) {
        const symbol = event.get_key_symbol();
        if (symbol === Clutter.KEY_Return || symbol === Clutter.KEY_space) {
            this._onActivate();
            return Clutter.EVENT_STOP;
        }
        return Clutter.EVENT_PROPAGATE;
    }
});

function shapeOf(b) {
    return [b.id, b.label, Boolean(b.icon), b.lines.length, b.bar?.letters ?? null, b.dot !== null];
}

export class ReadoutView {
    /**
     * @param {object} params
     * @param {object} params.indicator the Ubikit PanelMenu.Button
     * @param {object} params.box the indicator's icon box (its only child)
     * @param {object} params.icon the Ubikit icon inside `box`
     * @param {string} params.uuid extension uuid (status area roles)
     * @param {object} params.leases LeaseManager
     * @param {Function} params.onDetail opens the menu on a detail view kind
     */
    constructor({indicator, box, icon, uuid, leases, onDetail}) {
        this._indicator = indicator;
        this._box = box;
        this._icon = icon;
        this._uuid = uuid;
        this._leases = leases;
        this._onDetail = onDetail;
        this._prefs = null;
        this._states = new Map();
        this._strip = new St.BoxLayout({style_class: 'ubikit-readouts', y_align: Clutter.ActorAlign.CENTER, visible: false});
        this._box.insert_child_at_index(this._strip, 0);
        this._widgets = new Map();   // id → ReadoutBlock
        this._buttons = new Map();   // id → ReadoutButton (separate mode)
        this._shape = null;
        this._shown = [];
        this._misses = {};
        this._last = new Map();        // id → last block (a held block keeps it)
        this._highWater = new Map();   // `${id}:${line}` → digits seen this session
        this._updateId = 0;
        this._silenceId = 0;
    }

    setPrefs(prefs) {
        this._prefs = prefs;
        this._shape = null;
        this._highWater.clear();
        // A changed preference is the user's choice, not a vanished value:
        // nothing is held across it (§8.7 holds only vanished values).
        this._dropHolds();
        this._render();
    }

    update(states) {
        this._states = states;
        if (this._updateId)
            return;
        // A timeout, not an idle: each D-Bus signal is its own dispatch at
        // default priority, so an idle could run between two of them.
        this._updateId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, BURST_MS, () => {
            this._updateId = 0;
            this._render();
            return GLib.SOURCE_REMOVE;
        });
    }

    /** Service gone: nothing would expire held blocks, so drop them now. */
    reset() {
        this._states = new Map();
        this._dropHolds();
        this._render();
    }

    destroy() {
        if (this._updateId) {
            GLib.source_remove(this._updateId);
            this._updateId = 0;
        }
        this._stopSilence();
        this._leases?.set('topbar', {});
        this._leases = null;
        this._clear();
        this._strip.destroy();
        this._icon.visible = true;
    }

    _dropHolds() {
        this._shown = [];
        this._misses = {};
    }

    _stopSilence() {
        if (this._silenceId) {
            GLib.source_remove(this._silenceId);
            this._silenceId = 0;
        }
    }

    // The last running monitor stopped: no more signals will come, so a
    // silent interval (+1 s) counts as an empty refresh for held blocks.
    _armSilence() {
        this._stopSilence();
        if (Object.keys(this._misses).length === 0)
            return;
        this._silenceId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, this._prefs.interval + 1, () => {
            this._silenceId = 0;
            this._render();
            return GLib.SOURCE_REMOVE;
        });
    }

    _clear() {
        for (const button of this._buttons.values())
            button.destroy();
        this._buttons.clear();
        this._strip.destroy_all_children();
        this._widgets.clear();
    }

    _templates(block) {
        if (this._prefs.spacing === 'standard')
            return block.templates;
        return block.lines.map((text, i) => {
            const key = `${block.id}:${i}`;
            const digits = Math.max(this._highWater.get(key) ?? 0, digitCount(text), 2);
            this._highWater.set(key, digits);
            return paddedTemplate(text, digits);
        });
    }

    _render() {
        if (!this._prefs)
            return;
        const running = runningMonitors(this._states);
        const topbar = computeLeases({running, prefs: this._prefs, section: null, expanded: {}, detail: null,
            readouts: this._prefs.readouts}).topbar;
        this._leases?.set('topbar', topbar);

        const blocks = readoutBlocks(this._prefs, readoutValues(this._states, this._prefs), this._locale());
        const byId = new Map(blocks.map(b => [b.id, b]));
        const separate = this._prefs.separate;
        let ids = blocks.map(b => b.id);
        if (separate) {
            const held = holdBlocks(this._shown, ids, this._misses, this._prefs.readout_order);
            ids = held.ids;
            this._misses = held.misses;
        } else {
            this._misses = {};
        }
        // A held block keeps its last shape and text until it returns or expires.
        for (const b of blocks)
            this._last.set(b.id, b);
        for (const id of [...this._last.keys()]) {
            if (!ids.includes(id))
                this._last.delete(id);
        }
        const shape = JSON.stringify([separate, this._prefs.appearance, ids.map(id => shapeOf(this._last.get(id)))]);
        if (shape !== this._shape) {
            this._shape = shape;
            this._rebuild(ids, separate);
        }
        this._shown = ids;
        for (const [id, widget] of this._widgets) {
            const block = byId.get(id);
            if (block)
                widget.update(block, this._templates(block), this._prefs.bar_colors);
        }
        const any = ids.length > 0;
        this._strip.visible = !separate && any;
        this._icon.visible = separate || !(this._prefs.hide_icon && any);
        this._armSilence();
    }

    _rebuild(ids, separate) {
        this._clear();
        const container = this._indicator.container;
        const parent = container.get_parent();
        let position = parent ? parent.get_children().indexOf(container) : 0;
        for (const id of ids) {
            const block = this._last.get(id);
            const widget = new ReadoutBlock(block);
            widget.update(block, this._templates(block), this._prefs.bar_colors);
            this._widgets.set(id, widget);
            if (separate) {
                const button = new ReadoutButton(readoutName(id), () => this._onDetail(DETAIL_OF[id] ?? 'cpu'));
                button.add_child(widget.actor);
                Main.panel.addToStatusArea(`${this._uuid}-readout-${id}`, button, Math.max(position, 0), 'right');
                position++;
                this._buttons.set(id, button);
            } else {
                this._strip.add_child(widget.actor);
            }
        }
    }

    // Same patterns as the System tab (SystemView.loc).
    _locale() {
        return {radix: F.regionRadix(), percent: _('{}%'), days_hours: _('{}d {}h'), hours_minutes: _('{}h {}min'),
            minutes: _('{}min'), remaining: _('{}h {}m')};
    }
}
