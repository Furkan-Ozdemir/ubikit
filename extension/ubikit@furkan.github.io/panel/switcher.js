// SPDX-License-Identifier: GPL-3.0-or-later
// The "switch outputs with a shortcut" section of the Mixer tab.
import Clutter from 'gi://Clutter';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {formatAccelerator} from './model.js';
import {noteRow, StayItem, StaySwitchItem, warningRow} from './sound-widgets.js';

const FEATURE = 'sound_output_switcher';

/** Fills `section` from scratch; it holds no sliders, so a rebuild is cheap. */
export function buildSwitcherSection(section, state, client, {onFailed = () => {}} = {}) {
    // A refused call leaves the state unchanged, so nothing would redraw the toggle.
    const call = async (action, args) => {
        if (await client.invoke(FEATURE, action, args) === null)
            onFailed();
    };
    section.removeAll();
    if (state.status === 'error') {
        section.addMenuItem(warningRow(state.message ?? ''));
        section.addMenuItem(new StayItem(_('Try again'), () => call('retry')));
        return;
    }

    const toggle = new StaySwitchItem(_('Switch outputs with shortcut'), state.shortcut_enabled === true);
    toggle.connect('toggled', (_item, enabled) => call('set_shortcut_enabled', {enabled}));
    section.addMenuItem(toggle);
    section.addMenuItem(noteRow(_('Choose outputs; the shortcut moves to the next available one.')));
    if (state.shortcut_enabled !== true)
        return;

    const settings = new StayItem(_('Settings…'), () => client.openSettings(FEATURE));
    const accelerator = formatAccelerator(state.shortcut?.[0]);
    if (accelerator) {
        settings.add_child(new St.Label({text: accelerator, style_class: 'ubikit-secondary', x_expand: true,
            x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.CENTER}));
    }
    section.addMenuItem(settings);
    if (state.shortcut_error)
        section.addMenuItem(warningRow(state.shortcut_error));

    section.addMenuItem(noteRow(_('Outputs in cycle')));
    const devices = state.devices ?? [];
    for (const device of devices) {
        const text = device.current ? _('%s (current)').replace('%s', () => device.name) : device.name;
        const item = new StayItem(text, () =>
            call('set_selected', {id: device.id, selected: !device.selected}));
        item.setOrnament(device.selected ? PopupMenu.Ornament.CHECK : PopupMenu.Ornament.NONE);
        section.addMenuItem(item);
    }
    if (devices.length === 0)
        section.addMenuItem(new PopupMenu.PopupMenuItem(_('No outputs found'), {reactive: false}));
    if (state.error)
        section.addMenuItem(warningRow(state.error));
}
