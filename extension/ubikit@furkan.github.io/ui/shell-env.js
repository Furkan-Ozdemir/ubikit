// SPDX-License-Identifier: GPL-3.0-or-later
// The real `env` of ModalSurface (spec §6): every GNOME Shell 46 call the
// modal surfaces make. tests/extension/harness.js FakeMain has the same shape.
/* global global */
import Clutter from 'gi://Clutter';
import Shell from 'gi://Shell';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const KEY_NAMES = new Map([
    [Clutter.KEY_Up, 'Up'], [Clutter.KEY_Down, 'Down'], [Clutter.KEY_Return, 'Return'],
    [Clutter.KEY_KP_Enter, 'KP_Enter'], [Clutter.KEY_Escape, 'Escape'], [Clutter.KEY_BackSpace, 'BackSpace'],
    [Clutter.KEY_space, 'space'], [Clutter.KEY_Menu, 'Menu'],
]);

const MODIFIER_KEYS = new Set([
    Clutter.KEY_Shift_L, Clutter.KEY_Shift_R, Clutter.KEY_Shift_Lock, Clutter.KEY_Caps_Lock,
    Clutter.KEY_Control_L, Clutter.KEY_Control_R, Clutter.KEY_Alt_L, Clutter.KEY_Alt_R,
    Clutter.KEY_Meta_L, Clutter.KEY_Meta_R, Clutter.KEY_Super_L, Clutter.KEY_Super_R,
    Clutter.KEY_Hyper_L, Clutter.KEY_Hyper_R, Clutter.KEY_ISO_Level3_Shift, Clutter.KEY_ISO_Level5_Shift,
    Clutter.KEY_Mode_switch, Clutter.KEY_Num_Lock,
]);

/** The accelerator-style name of a keyval: "Escape", "Up", "v" (lower-cased characters). */
export function keyName(keyval) {
    const named = KEY_NAMES.get(keyval);
    if (named)
        return named;
    const u = Clutter.keysym_to_unicode(keyval);
    return u ? String.fromCodePoint(u).toLowerCase() : Clutter.keyval_name(keyval) ?? '';
}

/** A key event as an accelerator string, e.g. "<Control><Super>v". */
export function accelOf(event) {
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

/**
 * A key event as plain data for the surfaces' onKey handlers.
 *
 * @returns {{key: string, accel: string, ctrl: boolean, alt: boolean, shift: boolean, super: boolean,
 *     repeated: boolean, isModifier: boolean, timeMs: number}}
 */
export function describeKey(event) {
    const state = event.get_state();
    const keyval = event.get_key_symbol();
    return {
        key: Clutter.keyval_name(keyval) ?? '',
        accel: accelOf(event),
        ctrl: (state & Clutter.ModifierType.CONTROL_MASK) !== 0,
        alt: (state & Clutter.ModifierType.MOD1_MASK) !== 0,
        shift: (state & Clutter.ModifierType.SHIFT_MASK) !== 0,
        super: (state & (Clutter.ModifierType.SUPER_MASK | Clutter.ModifierType.MOD4_MASK)) !== 0,
        repeated: (event.get_flags() & Clutter.EventFlags.FLAG_REPEATED) !== 0,
        isModifier: MODIFIER_KEYS.has(keyval),
        timeMs: event.get_time(),
    };
}

/** Subscribes `fn` to `signal` of `obj`; returns the unsubscribe function. */
function subscribe(obj, signal, fn) {
    const id = obj.connect(signal, fn);
    return () => obj.disconnect(id);
}

export function shellModalEnv() {
    return {
        actionModes: {SYSTEM_MODAL: Shell.ActionMode.SYSTEM_MODAL, NONE: Shell.ActionMode.NONE},
        addToUi: actor => Main.uiGroup.add_child(actor),
        pushModal: (actor, mode) => Main.pushModal(actor, {actionMode: mode}),
        popModal: grab => Main.popModal(grab),
        hasKeyboard: grab => (grab.get_seat_state() & Clutter.GrabState.KEYBOARD) !== 0,
        onOverviewShowing: fn => subscribe(Main.overview, 'showing', () => fn()),
        onLocked: fn => subscribe(Main.sessionMode, 'updated', () => {
            if (Main.sessionMode.isLocked)
                fn();
        }),
        preedit: () => Main.inputMethod?.hasPreedit?.() ?? false,
        describeKey,
        eventCoords: event => event.get_coords(),
        boxOf: actor => {
            const [x, y] = actor.get_transformed_position();
            const [width, height] = actor.get_transformed_size();
            return {x1: x, y1: y, x2: x + width, y2: y + height};
        },
        bell: text => global.display.get_sound_player().play_from_theme('bell', text, null),
        scale: () => St.ThemeContext.get_for_stage(global.stage).scale_factor,
        workAreaAt: monitorIndex => Main.layoutManager.getWorkAreaForMonitor(monitorIndex),
        pointerMonitor: () => global.display.get_current_monitor(),
        propagate: Clutter.EVENT_PROPAGATE,
        stop: Clutter.EVENT_STOP,
    };
}
