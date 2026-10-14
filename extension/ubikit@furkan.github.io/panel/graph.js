// SPDX-License-Identifier: GPL-3.0-or-later
// Sparklines and the per-core matrix (spec §8.5), drawn with cairo in
// St.DrawingArea. Geometry comes from graph-model.js; colors come from the
// theme (`-ubikit-graph-primary`/`-secondary` on the series' style class),
// or from the accent color the view passes for accent series.
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {coreLayout, drawable, fillPolygon, points, ROW_HEIGHT} from './graph-model.js';

// A plain object, not Clutter.Color (removed in GNOME 47): source() only reads
// the four channels, which Clutter.Color (46) and Cogl.Color (47+) also have.
const FALLBACK_ACCENT = Object.freeze({red: 0x35, green: 0x84, blue: 0xe4, alpha: 255});

function source(cr, color, alpha = 1) {
    cr.setSourceRGBA(color.red / 255, color.green / 255, color.blue / 255, (color.alpha / 255) * alpha);
}

function lookup(node, property, fallback) {
    const [found, color] = node.lookup_color(property, false);
    return found ? color : fallback;
}

/**
 * The theme's accent (GNOME 46 has no -st-accent-color): the slider fill
 * color of a hidden probe placed in `parent` (it must be on the stage).
 */
export function readAccent(parent) {
    const probe = new St.Widget({style_class: 'slider', visible: false});
    parent.add_child(probe);
    let color = FALLBACK_ACCENT;
    try {
        color = lookup(probe.get_theme_node(), '-barlevel-active-background-color', FALLBACK_ACCENT);
    } catch (e) {
        logError(e, 'Ubikit: cannot read the accent color');
    }
    probe.destroy();
    return color;
}

export const Sparkline = GObject.registerClass(
class UbikitSparkline extends St.DrawingArea {
    /**
     * @param {object} params
     * @param {string} params.series style class suffix (`cpu`, `net`, `disk`, …)
     * @param {number} params.height 30 in cards, 38 in the detail view
     */
    _init({series, height = 30}) {
        super._init({style_class: `ubikit-graph ubikit-graph-${series}`, x_expand: true, height});
        this._primary = [];
        this._secondary = [];
        this._ceiling = 1;
        this._scale = false;
        this._accent = FALLBACK_ACCENT;
    }

    /** Values oldest first; the secondary series is a line only. */
    setData(primary, secondary, ceiling, scale, accent) {
        this._primary = primary ?? [];
        this._secondary = secondary ?? [];
        this._ceiling = ceiling;
        this._scale = scale;
        if (accent)
            this._accent = accent;
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [width, height] = this.get_surface_size();
        const node = this.get_theme_node();
        const primary = lookup(node, '-ubikit-graph-primary', this._accent);
        const secondary = lookup(node, '-ubikit-graph-secondary', primary);
        cr.setLineWidth(1.5);
        if (drawable(this._primary)) {
            const pts = points(this._primary, width, height, this._ceiling);
            const area = fillPolygon(pts, height);
            cr.moveTo(area[0].x, area[0].y);
            for (const p of area.slice(1))
                cr.lineTo(p.x, p.y);
            cr.closePath();
            source(cr, primary, 0.25);
            cr.fill();
            cr.moveTo(pts[0].x, pts[0].y);
            for (const p of pts.slice(1))
                cr.lineTo(p.x, p.y);
            source(cr, primary);
            cr.stroke();
        }
        if (drawable(this._secondary)) {
            const pts = points(this._secondary, width, height, this._ceiling);
            cr.moveTo(pts[0].x, pts[0].y);
            for (const p of pts.slice(1))
                cr.lineTo(p.x, p.y);
            source(cr, secondary);
            cr.stroke();
        }
        if (this._scale) {
            cr.setLineWidth(1);
            cr.setDash([3, 3], 0);
            source(cr, node.get_foreground_color(), 0.35);
            cr.moveTo(0, 0.5);
            cr.lineTo(width, 0.5);
            cr.stroke();
            cr.setDash([], 0);
        }
        cr.$dispose();
    }
});

/** A sparkline with its scale label in the top-left corner (an St.Label, like the Shell's own overlays). */
export const GraphBox = GObject.registerClass(
class UbikitGraphBox extends St.Widget {
    _init({series, height = 30}) {
        super._init({layout_manager: new Clutter.BinLayout(), x_expand: true, style_class: 'ubikit-graph-box'});
        this.graph = new Sparkline({series, height});
        this._label = new St.Label({style_class: 'ubikit-graph-scale', x_align: Clutter.ActorAlign.START,
            y_align: Clutter.ActorAlign.START, visible: false});
        this.add_child(this.graph);
        this.add_child(this._label);
    }

    /** `scaleText` null hides the scale (setting off). */
    setData(primary, secondary, ceiling, scaleText, accent) {
        const drawn = drawable(primary) || drawable(secondary);
        this.visible = drawn;
        this._label.visible = drawn && scaleText !== null;
        if (scaleText !== null)
            this._label.text = scaleText;
        this.graph.setData(primary, secondary, ceiling, scaleText !== null, accent);
    }
});

export const CoreMatrix = GObject.registerClass(
class UbikitCoreMatrix extends St.DrawingArea {
    _init() {
        super._init({style_class: 'ubikit-core-matrix', x_align: Clutter.ActorAlign.START});
        this._layout = coreLayout([]);
        this._usage = [];
        this._accent = FALLBACK_ACCENT;
    }

    /** `usage` is ordered group by group, like the service sends it; null = no change counted. */
    setCores(groups, usage, accent) {
        this._layout = coreLayout(groups);
        this._usage = usage ?? [];
        if (accent)
            this._accent = accent;
        this.set_size(this._layout.width, this._layout.height);
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const fg = this.get_theme_node().get_foreground_color();
        this._layout.bars.forEach((b, i) => {
            const u = this._usage[i];
            source(cr, fg, 0.12);
            cr.rectangle(b.x, b.y, b.width, ROW_HEIGHT);
            cr.fill();
            if (u === null || u === undefined) {
                cr.setLineWidth(1);
                cr.setDash([2, 2], 0);
                source(cr, fg, 0.5);
                cr.moveTo(b.x, b.y + ROW_HEIGHT / 2 + 0.5);
                cr.lineTo(b.x + b.width, b.y + ROW_HEIGHT / 2 + 0.5);
                cr.stroke();
                cr.setDash([], 0);
                return;
            }
            const h = Math.round(Math.min(Math.max(u, 0), 1) * ROW_HEIGHT);
            source(cr, this._accent);
            cr.rectangle(b.x, b.y + ROW_HEIGHT - h, b.width, h);
            cr.fill();
        });
        cr.$dispose();
    }
});
