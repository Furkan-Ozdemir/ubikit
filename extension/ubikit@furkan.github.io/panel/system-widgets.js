// SPDX-License-Identifier: GPL-3.0-or-later
// Small building blocks of the System tab (spec §8.3, §8.4).
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import Shell from 'gi://Shell';
import St from 'gi://St';

const ICON_FALLBACK = 'application-x-executable-symbolic';

/** A single-line label that ellipsizes at the end. */
export function label(text, styleClass, params = {}) {
    const l = new St.Label({text: text ?? '', style_class: styleClass ?? '', y_align: Clutter.ActorAlign.CENTER, ...params});
    l.clutter_text.ellipsize = Pango.EllipsizeMode.END;
    return l;
}

export function hbox(styleClass = '', params = {}) {
    return new St.BoxLayout({style_class: styleClass, x_expand: true, ...params});
}

export function vbox(styleClass = '', params = {}) {
    return new St.BoxLayout({vertical: true, style_class: styleClass, x_expand: true, ...params});
}

export function spacer() {
    return new St.Widget({x_expand: true});
}

/** A rounded usage bar; the fill color comes from `ubikit-bar-<color>`. */
export const CapsuleBar = GObject.registerClass(
class UbikitCapsuleBar extends St.DrawingArea {
    _init(height = 6) {
        super._init({style_class: 'ubikit-capsule', x_expand: true, height, y_align: Clutter.ActorAlign.CENTER});
        this._fraction = 0;
        this._color = 'accent';
        this._accent = null;
    }

    update(fraction, color, accent) {
        const f = Math.min(Math.max(fraction ?? 0, 0), 1);
        if (f === this._fraction && color === this._color && accent === this._accent)
            return;
        if (color !== this._color) {
            this.remove_style_class_name(`ubikit-bar-${this._color}`);
            this.add_style_class_name(`ubikit-bar-${color}`);
        }
        this._fraction = f;
        this._color = color;
        this._accent = accent;
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [w, h] = this.get_surface_size();
        const node = this.get_theme_node();
        const fg = node.get_foreground_color();
        const [found, fill] = node.lookup_color('-ubikit-bar-fill', false);
        const c = found ? fill : this._accent ?? fg;
        const r = h / 2;
        const capsule = width => {
            if (width <= 0)
                return;
            cr.newSubPath();
            cr.arc(r, r, r, Math.PI / 2, Math.PI * 3 / 2);
            cr.arc(Math.max(width - r, r), r, r, -Math.PI / 2, Math.PI / 2);
            cr.closePath();
        };
        cr.setSourceRGBA(fg.red / 255, fg.green / 255, fg.blue / 255, 0.15);
        capsule(w);
        cr.fill();
        cr.setSourceRGBA(c.red / 255, c.green / 255, c.blue / 255, c.alpha / 255);
        capsule(Math.max(Math.round(w * this._fraction), this._fraction > 0 ? h : 0));
        cr.fill();
        cr.$dispose();
    }
});

/** A colored pill: good / warning / critical / unknown. */
export function pill(text, cls) {
    return label(text, `ubikit-pill ubikit-pill-${cls}`);
}

export function setPill(widget, text, cls) {
    widget.text = text;
    widget.style_class = `ubikit-pill ubikit-pill-${cls}`;
}

/** `[chevron] label [bar] value`; clicking toggles the row's list. */
export const UsageRow = GObject.registerClass({
    Signals: {'toggled': {param_types: [GObject.TYPE_BOOLEAN]}},
}, class UbikitUsageRow extends St.Button {
    _init(title) {
        const box = hbox('ubikit-usage-row');
        super._init({child: box, x_expand: true, can_focus: true, style_class: 'ubikit-row-button'});
        this._expanded = false;
        this._chevron = new St.Icon({icon_name: 'pan-end-symbolic', style_class: 'ubikit-chevron'});
        this._title = label(title, 'ubikit-usage-label');
        this.bar = new CapsuleBar();
        this._value = label('', 'ubikit-usage-value', {x_align: Clutter.ActorAlign.END});
        box.add_child(this._chevron);
        box.add_child(this._title);
        box.add_child(this.bar);
        box.add_child(this._value);
        this.connect('clicked', () => this.setExpanded(!this._expanded, true));
    }

    get expanded() {
        return this._expanded;
    }

    setExpanded(on, notify = false) {
        this._expanded = on;
        this._chevron.icon_name = on ? 'pan-down-symbolic' : 'pan-end-symbolic';
        if (notify)
            this.emit('toggled', on);
    }

    /** `fraction` null: an em dash and no bar. */
    update(fraction, text, color, accent) {
        this._value.text = text;
        this.bar.visible = fraction !== null && fraction !== undefined;
        if (this.bar.visible)
            this.bar.update(fraction, color, accent);
    }
});

/** `label …… value` with an optional subtitle under the label. */
export class KeyValueRow {
    constructor(title, styleClass = 'ubikit-kv') {
        this.actor = vbox(styleClass);
        const line = hbox();
        this._title = label(title, 'ubikit-kv-label');
        this._value = label('', 'ubikit-kv-value', {x_align: Clutter.ActorAlign.END, x_expand: true});
        this._subtitle = label('', 'ubikit-secondary ubikit-kv-subtitle', {visible: false});
        line.add_child(this._title);
        line.add_child(this._value);
        this.actor.add_child(line);
        this.actor.add_child(this._subtitle);
    }

    update(value, subtitle = null) {
        this._value.text = value ?? '–';
        this._subtitle.visible = subtitle !== null && subtitle !== '';
        if (this._subtitle.visible)
            this._subtitle.text = subtitle;
    }

    setTitle(text) {
        this._title.text = text;
    }
}

/**
 * An St.Icon from a gicon or an icon name. Only the one given is set:
 * setting `icon_name: null` after `gicon` clears the gicon (and vice versa).
 */
function icon(gicon, iconName, params) {
    return new St.Icon(gicon ? {gicon, ...params} : {icon_name: iconName ?? ICON_FALLBACK, ...params});
}

/** Two equal tiles (CPU / GPU temperatures). */
export class Tile {
    constructor(iconName, gicon, title) {
        this.actor = vbox('ubikit-tile');
        const top = hbox();
        top.add_child(icon(gicon, iconName, {style_class: 'ubikit-tile-icon'}));
        top.add_child(label(title, 'ubikit-tile-label'));
        this._value = label('–', 'ubikit-tile-value');
        this.actor.add_child(top);
        this.actor.add_child(this._value);
    }

    update(text) {
        this._value.text = text;
    }
}

function appIcon(item, kernelGicon) {
    const system = Shell.AppSystem.get_default();
    if (item.key === 'kernel')
        return {gicon: kernelGicon};
    const app = item.app_id
        ? system.lookup_app(`${item.app_id}.desktop`) ?? system.lookup_heuristic_basename(item.app_id)
        : null;
    return app ? {gicon: app.get_icon(), app} : {icon_name: ICON_FALLBACK};
}

/**
 * Apps by usage (§8.4). `format(value)` gives the right-hand text;
 * clicking an app row brings the app forward and closes the menu.
 * `kernelGicon` is the kernel row's icon (a file icon from the extension's
 * `icons/` directory, which is not on the icon theme's search path).
 */
export class AppList {
    constructor({emptyText, measuringText, format, onActivate, kernelGicon}) {
        this.actor = vbox('ubikit-app-list');
        this._emptyText = emptyText;
        this._measuringText = measuringText;
        this._format = format;
        this._onActivate = onActivate;
        this._kernelGicon = kernelGicon ?? null;
        this._key = null;
        this._values = [];
    }

    update(apps) {
        const items = apps?.items ?? [];
        const key = JSON.stringify([apps?.measuring === true, items.map(i => i.key)]);
        if (key !== this._key) {
            this._key = key;
            this._rebuild(apps?.measuring === true, items);
        }
        items.forEach((item, i) => {
            if (this._values[i])
                this._values[i].text = this._format(item.value);
        });
    }

    _rebuild(measuring, items) {
        this.actor.destroy_all_children();
        this._values = [];
        if (measuring || items.length === 0) {
            this.actor.add_child(label(measuring ? this._measuringText : this._emptyText, 'ubikit-secondary'));
            return;
        }
        for (const item of items) {
            const row = hbox('ubikit-app-row');
            const {gicon, icon_name: iconName, app} = appIcon(item, this._kernelGicon);
            row.add_child(icon(gicon, iconName, {icon_size: 16, style_class: 'ubikit-app-icon'}));
            const name = label(item.name, 'ubikit-app-name', {x_expand: true});
            name.clutter_text.ellipsize = Pango.EllipsizeMode.MIDDLE;
            row.add_child(name);
            const value = label(this._format(item.value), 'ubikit-app-value');
            row.add_child(value);
            this._values.push(value);
            if (app) {
                const button = new St.Button({child: row, x_expand: true, style_class: 'ubikit-row-button', can_focus: true});
                button.connect('clicked', () => this._onActivate(app));
                this.actor.add_child(button);
            } else {
                this.actor.add_child(row);
            }
        }
    }
}

/** "Access needed · Settings…" under a value only a grant can give (§9.5). */
export function accessNote(text, onClick) {
    const button = new St.Button({label: text, style_class: 'ubikit-access-note', x_align: Clutter.ActorAlign.START, can_focus: true});
    button.connect('clicked', () => onClick());
    return button;
}

/** A thin separator between blocks. */
export function divider() {
    return new St.Widget({style_class: 'ubikit-divider', x_expand: true});
}
