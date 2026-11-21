// SPDX-License-Identifier: GPL-3.0-or-later
// G1/G2 prototype (Phase 6 spec §4.1, §4.2). Not installed by `make install`.
// Drive it with:
//   gdbus call --session --dest io.github.furkan.UbikitProbe \
//     --object-path /io/github/furkan/UbikitProbe \
//     --method io.github.furkan.UbikitProbe.<Method> ...
// It logs key names (test data, prototype only) as "Ubikit G6 probe: ..." lines.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';

const BUS_NAME = 'io.github.furkan.UbikitProbe';
const PATH = '/io/github/furkan/UbikitProbe';
const MAX_SECONDS = 60;
const MAX_EVENTS = 4000;
const HUD_WIDTH = 280;

const IFACE = `<node><interface name="io.github.furkan.UbikitProbe">
  <method name="Lock">
    <arg type="s" name="mode" direction="in"/>
    <arg type="u" name="seconds" direction="in"/>
    <arg type="b" name="keyboard" direction="out"/>
    <arg type="u" name="seat_state" direction="out"/>
  </method>
  <method name="Unlock"/>
  <method name="Events"><arg type="s" direction="out"/></method>
  <method name="Clear"/>
  <method name="Cycle">
    <arg type="u" name="n" direction="in"/>
    <arg type="u" direction="out"/>
  </method>
  <method name="SetSuppressAccelerators"><arg type="b" name="on" direction="in"/></method>
  <method name="SetSwipes"><arg type="b" name="on" direction="in"/></method>
  <method name="Screenshot">
    <arg type="s" name="path" direction="in"/>
    <arg type="b" direction="out"/>
  </method>
</interface></node>`;

const say = msg => console.log(`Ubikit G6 probe: ${msg}`);

function windowLabel(win) {
    if (!win)
        return 'none';
    return `${win.get_wm_class() ?? win.get_gtk_application_id() ?? '?'} title=${JSON.stringify(win.get_title())}`;
}

class Probe {
    constructor() {
        this._events = [];
        this._lock = null;
        this._signals = [];
        this._injection = new InjectionManager();
        this._suppress = false;
        this._savedSwipes = null;

        this._watch(Main.overview, 'showing', () => say(`overview showing locked=${this._locked}`));
        this._watch(Main.screenshotUI, 'notify::visible', () => {
            if (Main.screenshotUI.visible)
                say(`screenshot ui shown locked=${this._locked}`);
        });
        if (Main.screenShield)
            this._watch(Main.screenShield, 'active-changed', () => say(`screen shield active=${Main.screenShield.active} locked=${this._locked}`));
        this._watch(global.display, 'accelerator-activated', (_d, action) =>
            say(`accelerator-activated action=${action} locked=${this._locked}`));
        this._watch(global.display, 'notify::focus-window', () => {
            if (this._locked)
                say(`focus window changed while locked: ${windowLabel(global.display.focus_window)}`);
        });
        this._watch(global.stage, 'notify::key-focus', () => {
            if (this._locked && global.stage.key_focus !== this._lock.actor)
                say(`stage key focus left the lock actor: ${global.stage.key_focus}`);
        });

        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this);
        this._dbus.export(Gio.DBus.session, PATH);
        this._nameId = Gio.bus_own_name_on_connection(Gio.DBus.session, BUS_NAME,
            Gio.BusNameOwnerFlags.NONE, null, () => say('bus name lost'));
    }

    get _locked() {
        return this._lock !== null;
    }

    _watch(obj, signal, fn) {
        this._signals.push([obj, obj.connect(signal, fn)]);
    }

    _record(type, event, extra = {}) {
        if (!this._locked || this._events.length >= MAX_EVENTS)
            return;
        const entry = {
            t_ms: event.get_time(),
            type,
            key: null,
            repeated: false,
            ...extra,
        };
        this._events.push(entry);
        say(`event ${JSON.stringify(entry)}`);
    }

    _onKey(_actor, event) {
        this._record('key', event, {
            key: Clutter.keyval_name(event.get_key_symbol()),
            repeated: (event.get_flags() & Clutter.EventFlags.FLAG_REPEATED) !== 0,
        });
        return Clutter.EVENT_STOP;
    }

    _onPointer(type, event) {
        const [x, y] = event.get_coords();
        const extra = {x: Math.round(x), y: Math.round(y)};
        if (type === 'button')
            extra.button = event.get_button();
        else if (type === 'scroll')
            extra.direction = event.get_scroll_direction();
        this._record(type, event, extra);
        return Clutter.EVENT_STOP;
    }

    _buildActor(mode) {
        const actor = new St.Widget({
            reactive: true,
            can_focus: true,
            track_hover: true,
            x: 0,
            y: 0,
            width: global.stage.width,
            height: global.stage.height,
            style: mode === 'visible'
                ? 'background-color: rgba(0,0,0,0.01);'
                : 'background-color: #000;',
        });
        actor.connect('key-press-event', this._onKey.bind(this));
        actor.connect('key-release-event', () => Clutter.EVENT_STOP);
        actor.connect('button-press-event', (_a, e) => this._onPointer('button', e));
        actor.connect('button-release-event', () => Clutter.EVENT_STOP);
        actor.connect('scroll-event', (_a, e) => this._onPointer('scroll', e));
        actor.connect('touch-event', (_a, e) => {
            if (e.type() === Clutter.EventType.TOUCH_BEGIN)
                this._onPointer('touch', e);
            return Clutter.EVENT_STOP;
        });

        if (mode === 'visible') {
            const hud = new St.BoxLayout({
                vertical: true,
                reactive: true,
                width: HUD_WIDTH,
                x: global.stage.width - HUD_WIDTH - 16,
                y: 16,
                style: 'background-color: rgba(0,0,0,0.8); border-radius: 12px; padding: 12px; spacing: 8px; color: #fff;',
            });
            hud.add_child(new St.Label({text: 'Temizleme modu (prototip)'}));
            const button = new St.Button({
                label: 'Kilidi aç',
                can_focus: true,
                style: 'background-color: rgba(255,255,255,0.2); border-radius: 8px; padding: 6px 12px; color: #fff;',
            });
            button.connect('clicked', () => {
                say('hud unlock clicked');
                this.Unlock();
            });
            hud.add_child(button);
            actor.add_child(hud);
        }
        return actor;
    }

    Lock(mode, seconds) {
        if (this._locked)
            this.Unlock();
        mode = mode === 'visible' ? 'visible' : 'black';
        seconds = Math.max(1, Math.min(MAX_SECONDS, seconds));

        const actor = this._buildActor(mode);
        Main.uiGroup.add_child(actor);
        Main.uiGroup.set_child_above_sibling(actor, null);
        const focusBefore = global.display.focus_window;
        const grab = Main.pushModal(actor, {actionMode: Shell.ActionMode.NONE});
        const seat = grab.get_seat_state();
        const timeoutId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, seconds, () => {
            say('timeout');
            this._lock.timeoutId = 0;
            this.Unlock();
            return GLib.SOURCE_REMOVE;
        });
        this._lock = {actor, grab, timeoutId};
        const keyboard = (seat & Clutter.GrabState.KEYBOARD) !== 0;
        say(`lock mode=${mode} seconds=${seconds} seat_state=${seat} keyboard=${keyboard} action_mode=${Main.actionMode} focus-window=${windowLabel(focusBefore)}`);
        return [keyboard, seat];
    }

    Unlock() {
        if (!this._lock)
            return;
        const {actor, grab, timeoutId} = this._lock;
        this._lock = null;
        if (timeoutId)
            GLib.source_remove(timeoutId);
        Main.popModal(grab);
        actor.destroy();
        say(`unlock focus-window=${windowLabel(global.display.focus_window)} key-focus=${global.stage.key_focus} action_mode=${Main.actionMode}`);
    }

    Events() {
        return JSON.stringify(this._events);
    }

    Clear() {
        this._events = [];
    }

    Cycle(n) {
        if (this._locked)
            return 0;
        n = Math.min(n, 1000);
        let keyboard = 0;
        for (let i = 0; i < n; i++) {
            const actor = new St.Widget({reactive: true, can_focus: true, width: 1, height: 1});
            Main.uiGroup.add_child(actor);
            const grab = Main.pushModal(actor, {actionMode: Shell.ActionMode.NONE});
            if (grab.get_seat_state() & Clutter.GrabState.KEYBOARD)
                keyboard++;
            Main.popModal(grab);
            actor.destroy();
        }
        say(`cycle n=${n} keyboard=${keyboard}`);
        return keyboard;
    }

    SetSuppressAccelerators(on) {
        const service = Main.shellDBusService;
        if (on && !this._suppress) {
            const probe = this;
            this._injection.overrideMethod(service, '_emitAcceleratorActivated', original => function (action, ...rest) {
                if (probe._locked) {
                    say(`accelerator dropped action=${action}`);
                    return;
                }
                original.call(this, action, ...rest);
            });
            this._suppress = true;
        } else if (!on && this._suppress) {
            this._injection.restoreMethod(service, '_emitAcceleratorActivated');
            this._suppress = false;
        }
        say(`suppress accelerators=${this._suppress}`);
    }

    _swipeTrackers() {
        return [Main.wm._workspaceAnimation?._swipeTracker, Main.overview._swipeTracker].filter(t => t);
    }

    SetSwipes(on) {
        const trackers = this._swipeTrackers();
        if (!on && this._savedSwipes === null) {
            this._savedSwipes = trackers.map(t => [t, t.enabled]);
            trackers.forEach(t => (t.enabled = false));
        } else if (on && this._savedSwipes !== null) {
            this._savedSwipes.forEach(([t, enabled]) => (t.enabled = enabled));
            this._savedSwipes = null;
        }
        say(`swipes on=${on} trackers=${trackers.length} enabled=${JSON.stringify(trackers.map(t => t.enabled))}`);
    }

    async ScreenshotAsync([path], invocation) {
        const work = GLib.getenv('UBK_PROTO_WORK');
        const target = GLib.canonicalize_filename(path, null);
        if (!work || !target.startsWith(`${GLib.canonicalize_filename(work, null)}/`)) {
            say('screenshot refused (outside UBK_PROTO_WORK)');
            invocation.return_value(new GLib.Variant('(b)', [false]));
            return;
        }
        try {
            const stream = Gio.File.new_for_path(target).replace(null, false,
                Gio.FileCreateFlags.NONE, null);
            const shooter = new Shell.Screenshot();
            await new Promise((resolve, reject) => {
                shooter.screenshot(false, stream, (obj, res) => {
                    try {
                        obj.screenshot_finish(res);
                        resolve();
                    } catch (e) {
                        reject(e);
                    }
                });
            });
            stream.close(null);
            say(`screenshot ${target}`);
            invocation.return_value(new GLib.Variant('(b)', [true]));
        } catch (e) {
            say(`screenshot failed: ${e.message}`);
            invocation.return_value(new GLib.Variant('(b)', [false]));
        }
    }

    destroy() {
        this.Unlock();
        if (this._suppress)
            this.SetSuppressAccelerators(false);
        if (this._savedSwipes !== null)
            this.SetSwipes(true);
        this._injection.clear();
        this._signals.forEach(([obj, id]) => obj.disconnect(id));
        this._signals = [];
        Gio.bus_unown_name(this._nameId);
        this._dbus.unexport();
    }
}

export default class CleaningGrabProbe extends Extension {
    enable() {
        this._probe = new Probe();
        say('enabled');
    }

    disable() {
        this._probe?.destroy();
        this._probe = null;
        say('disabled');
    }
}
