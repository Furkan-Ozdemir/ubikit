// SPDX-License-Identifier: GPL-3.0-or-later
/* global global */
// Global shortcuts and their on-screen feedback. Wayland gives no app-level
// key grabs, so the shell registers them.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {activeLauncherPanel} from './launcher/active.js';
import {actionModeFlags, activationOf, showOnAllMonitors, wantedKeybindings} from './panel/model.js';
import {activeShelfShell} from './shelf/shelf-shell.js';

// The clipboard core (clipboard/core.js) registers itself here, so the
// shortcuts reach its quick window and paster without an import cycle.
let clipboardCoreSlot = null;
let activeManager = null;

export function setClipboardCore(core) {
    clipboardCoreSlot = core;
}

export function clipboardCore() {
    return clipboardCoreSlot;
}

/** Lets a native plain paste type the very accelerator that is bound (spec §8.3). */
export function suspendShortcut(key, ms) {
    activeManager?.suspend(key, ms);
}

export function showOsd(iconName, label) {
    showOnAllMonitors(Main.osdWindowManager, Gio.ThemedIcon.new(iconName), label);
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
        this._suspended = new Map(); // key → GLib source id of the re-add timer
        this._overviewId = 0;
        activeManager = this;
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
            if (this._bound.has(key) || this._failed.has(key) || this._suspended.has(key))
                continue;
            const settings = this._settingsFor(entry);
            if (!settings)
                continue;
            const action = Main.wm.addKeybinding(key, settings, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
                actionModeFlags(entry.modes, Shell.ActionMode), () => this._activate(entry.feature));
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

    /**
     * Removes `key`'s binding for `ms`, then adds it back if still wanted
     * (spec §8.3: the plain paste forwards Ctrl+Shift+V to the app).
     */
    suspend(key, ms) {
        if (this._bound.has(key)) {
            Main.wm.removeKeybinding(key);
            this._bound.delete(key);
        }
        const old = this._suspended.get(key);
        if (old)
            GLib.source_remove(old);
        const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            this._suspended.delete(key);
            this.update(this._states);
            return GLib.SOURCE_REMOVE;
        });
        this._suspended.set(key, id);
    }

    // The overview closes first; the quick window's target is then the
    // window that was focused before it (spec §16.1).
    _afterOverview(fn) {
        if (!Main.overview.visible) {
            fn();
            return;
        }
        if (this._overviewId)
            Main.overview.disconnect(this._overviewId);
        this._overviewId = Main.overview.connect('hidden', () => {
            Main.overview.disconnect(this._overviewId);
            this._overviewId = 0;
            fn();
        });
        Main.overview.hide();
    }

    async _activate(feature) {
        switch (activationOf(feature)) {
        case 'mic': {
            const result = await this._client.invoke('mic_mute', 'toggle');
            if (result)
                showMicOutcome(result.outcome);
            break;
        }
        case 'switcher': {
            const result = await this._client.invoke('sound_output_switcher', 'cycle');
            if (result)
                showSwitchOutcome(result);
            break;
        }
        case 'quick-window':
            this._afterOverview(() => clipboardCoreSlot?.quickWindow?.toggle());
            break;
        case 'paste-plain':
            clipboardCoreSlot?.paster?.pastePlain?.(this._states.get('paste_plain')?.rules ?? []);
            break;
        case 'shelf':
            this._afterOverview(() => {
                const [x, y] = global.get_pointer();
                // Through the shelf shell, so the window opens at the pointer (§10.5).
                const shell = activeShelfShell();
                if (shell)
                    shell.toggle('shortcut', x, y);
                else
                    this._client.invoke('shelf', 'toggle', {reason: 'shortcut', x, y});
            });
            break;
        case 'scratchpad':
            // The daemon shows or hides the window; ScratchpadShell places it.
            this._afterOverview(() => this._client.invoke('scratchpad', 'toggle'));
            break;
        case 'launcher':
            // The overview closes first (spec §14.1); the panel opens on the pointer's monitor.
            this._afterOverview(() => activeLauncherPanel()?.toggle());
            break;
        }
    }

    _clearTimers() {
        for (const id of this._suspended.values())
            GLib.source_remove(id);
        this._suspended.clear();
        if (this._overviewId) {
            Main.overview.disconnect(this._overviewId);
            this._overviewId = 0;
        }
    }

    /**
     * Service gone: drop every binding. The remembered states go too, so a
     * settings change cannot bring a binding back before fresh state arrives.
     */
    removeAll() {
        this._states = new Map();
        this._clearTimers();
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
        if (activeManager === this)
            activeManager = null;
    }
}
