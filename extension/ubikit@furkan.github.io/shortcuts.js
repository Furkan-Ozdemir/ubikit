// SPDX-License-Identifier: GPL-3.0-or-later
// Global shortcuts of the sound features and their on-screen feedback.
// Wayland gives no app-level key grabs, so the shell registers them.
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {wantedKeybindings} from './panel/model.js';

/** GNOME 46: show(monitorIndex, icon, label, level, maxLevel); -1 = every monitor. */
export function showOsd(iconName, label) {
    Main.osdWindowManager.show(-1, Gio.ThemedIcon.new(iconName), label);
}

export function showMicOutcome(outcome) {
    switch (outcome) {
    case 'muted':
        showOsd('microphone-disabled-symbolic', _('Microphone muted'));
        break;
    case 'unmuted':
        showOsd('audio-input-microphone-symbolic', _('Microphone on'));
        break;
    case 'partial_mute':
        showOsd('dialog-warning-symbolic', _('Some microphones could not be muted'));
        break;
    case 'partial_unmute':
        showOsd('dialog-warning-symbolic', _('Some microphones are still muted'));
        break;
    }
}

/** `result` is the cycle action's return value (state + outcome). */
export function showSwitchOutcome(result) {
    const outcome = result?.outcome;
    if (!outcome)
        return;
    if (outcome.switched && outcome.device) {
        showOsd(outcome.device.headphones ? 'audio-headphones-symbolic' : 'audio-speakers-symbolic',
            outcome.device.name);
    } else if (outcome.failed) {
        showOsd('dialog-warning-symbolic', result.error ?? _('Select at least one available output.'));
    }
}

export class ShortcutManager {
    constructor(extension, client) {
        this._extension = extension;
        this._client = client;
        this._bound = new Map();     // key → entry
        this._failed = new Set();    // keys Mutter refused; retried when the setting changes
        this._settings = new Map();  // schema id → {settings, ids: []}
        this._missing = new Set();   // schemas that are not installed (warned about once)
        this._states = new Map();
    }

    _settingsFor(entry) {
        let slot = this._settings.get(entry.schema);
        if (!slot) {
            if (this._missing.has(entry.schema))
                return null;
            try {
                slot = {settings: this._extension.getSettings(entry.schema), ids: []};
            } catch (e) {
                this._missing.add(entry.schema);
                console.warn(`Ubikit: ${entry.schema} is not installed: ${e.message}`);
                return null;
            }
            this._settings.set(entry.schema, slot);
        }
        if (!slot.ids.some(([key]) => key === entry.key)) {
            const id = slot.settings.connect(`changed::${entry.key}`, () => {
                this._failed.delete(entry.key);
                this.update(this._states);
            });
            slot.ids.push([entry.key, id]);
        }
        return slot.settings;
    }

    /** Adds and removes keybindings so they match the running features. */
    update(states) {
        this._states = states;
        const wanted = new Map(wantedKeybindings(states).map(entry => [entry.key, entry]));
        for (const key of [...this._bound.keys()]) {
            if (!wanted.has(key)) {
                Main.wm.removeKeybinding(key);
                this._bound.delete(key);
            }
        }
        for (const key of [...this._failed]) {
            if (!wanted.has(key))
                this._failed.delete(key);
        }
        for (const [key, entry] of wanted) {
            if (this._bound.has(key) || this._failed.has(key))
                continue;
            const settings = this._settingsFor(entry);
            if (!settings)
                continue;
            const action = Main.wm.addKeybinding(key, settings, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
                Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP,
                () => this._activate(entry.feature));
            const ok = action !== Meta.KeyBindingAction.NONE;
            if (ok)
                this._bound.set(key, entry);
            else
                this._failed.add(key);
            const reportedOk = (states.get(entry.feature)?.shortcut_error ?? null) === null;
            if (reportedOk !== ok)
                this._client.invoke(entry.feature, 'shortcut_status', {ok});
        }
    }

    async _activate(feature) {
        if (feature === 'mic_mute') {
            const result = await this._client.invoke('mic_mute', 'toggle');
            if (result)
                showMicOutcome(result.outcome);
        } else {
            const result = await this._client.invoke('sound_output_switcher', 'cycle');
            if (result)
                showSwitchOutcome(result);
        }
    }

    /**
     * Service gone: drop every binding. The remembered states go too, so a
     * settings change cannot bring a binding back before fresh state arrives.
     */
    removeAll() {
        this._states = new Map();
        for (const key of this._bound.keys())
            Main.wm.removeKeybinding(key);
        this._bound.clear();
        this._failed.clear();
    }

    destroy() {
        this.removeAll();
        for (const {settings, ids} of this._settings.values()) {
            for (const [, id] of ids)
                settings.disconnect(id);
        }
        this._settings.clear();
    }
}
