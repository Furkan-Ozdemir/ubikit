// SPDX-License-Identifier: GPL-3.0-or-later
// The "audio priority" section of the Mixer tab.
import Clutter from 'gi://Clutter';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {noteRow, StayItem, StaySwitchItem, verticalBox, warningRow} from './sound-widgets.js';

const FEATURE = 'audio_priority';

function arrow(iconName, accessibleName, enabled, callback) {
    const button = new St.Button({
        style_class: 'icon-button ubikit-icon-button', can_focus: enabled, reactive: enabled,
        accessible_name: accessibleName, y_align: Clutter.ActorAlign.CENTER,
        child: new St.Icon({icon_name: iconName, style_class: 'popup-menu-icon'}),
    });
    button.opacity = enabled ? 255 : 80;
    if (enabled)
        button.connect('clicked', callback);
    return button;
}

function deviceRow(kind, device, isFirst, isLast, call) {
    const item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
    if (device.current)
        item.add_style_class_name('ubikit-current');

    const text = new verticalBox({x_expand: true, y_align: Clutter.ActorAlign.CENTER});
    text.add_child(new St.Label({text: _('%d. %s').replace('%d', () => String(device.rank)).replace('%s', () => device.name),
        style_class: device.available ? '' : 'ubikit-secondary'}));
    if (!device.available)
        text.add_child(new St.Label({text: _('Unavailable'), style_class: 'ubikit-warning-text'}));
    item.add_child(text);

    if (device.current) {
        item.add_child(new St.Label({text: _('Current'), style_class: 'ubikit-badge',
            y_align: Clutter.ActorAlign.CENTER}));
    }
    item.add_child(arrow('go-up-symbolic', _('Move Up'), !isFirst, () =>
        call('move', {kind, id: device.id, index: device.rank - 2})));
    item.add_child(arrow('go-down-symbolic', _('Move Down'), !isLast, () =>
        call('move', {kind, id: device.id, index: device.rank})));
    return item;
}

function addList(section, kind, list, labels, call) {
    section.addMenuItem(noteRow(labels.title));
    const toggle = new StaySwitchItem(labels.toggle, list?.enabled === true);
    toggle.connect('toggled', (_item, enabled) => call('set_enabled', {kind, enabled}));
    section.addMenuItem(toggle);
    const devices = list?.devices ?? [];
    devices.forEach((device, i) =>
        section.addMenuItem(deviceRow(kind, device, i === 0, i === devices.length - 1, call)));
    if (devices.length === 0)
        section.addMenuItem(new PopupMenu.PopupMenuItem(labels.empty, {reactive: false}));
}

/**
 * Fills `section` from scratch. `showTitle` is false when a collapsible
 * header already carries the title.
 */
export function buildPrioritySection(section, state, client, {showTitle = true, onFailed = () => {}} = {}) {
    section.removeAll();
    // A refused call leaves the state unchanged, so nothing would redraw the toggle.
    const call = async (action, args) => {
        if (await client.invoke(FEATURE, action, args) === null)
            onFailed();
    };
    if (state.status === 'error') {
        section.addMenuItem(warningRow(state.message ?? ''));
        section.addMenuItem(new StayItem(_('Try again'), () => call('retry')));
        return;
    }

    if (showTitle) {
        const header = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        header.add_child(new St.Icon({icon_name: 'view-list-ordered-symbolic', style_class: 'popup-menu-icon'}));
        header.add_child(new St.Label({text: _('Audio priority'), y_align: Clutter.ActorAlign.CENTER}));
        section.addMenuItem(header);
    }
    section.addMenuItem(noteRow(_('Devices are chosen in priority order. A higher-priority device takes over when it connects. When the active device disconnects, the next available one takes over.')));

    addList(section, 'output', state.output, {
        title: _('Output priority'),
        toggle: _('Switch to the highest-priority output automatically'),
        empty: _('No outputs found'),
    }, call);
    section.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
    addList(section, 'input', state.input, {
        title: _('Microphone priority'),
        toggle: _('Switch to the highest-priority microphone automatically'),
        empty: _('No microphones found'),
    }, call);
}
