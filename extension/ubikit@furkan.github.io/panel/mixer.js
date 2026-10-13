// SPDX-License-Identifier: GPL-3.0-or-later
// The Mixer tab: output and microphone blocks, app rows and the options.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {mixerModel, mixerSections, structureKey} from './mixer-model.js';
import {buildPrioritySection} from './priority.js';
import {buildSwitcherSection} from './switcher.js';
import {
    AppRow, Collapsible, closeOpenPicker, closeOpenStrip, InlinePicker, noteRow, StayItem, StaySwitchItem, VolumeRow, warningRow,
} from './sound-widgets.js';

const RETRY_MS = 300;
const VOLUME_STEP = 5;

export class MixerView {
    constructor({client, extension, section}) {
        this._client = client;
        this._extension = extension;
        this._section = section;
        this._section.actor.add_style_class_name('ubikit-mixer');
        this._key = null;
        this._lastOk = null;
        this._args = null;
        this._retryId = 0;
        this._clear();
    }

    // Everything built by _rebuild(); dropped with the menu items.
    _clear() {
        this._ui = {};
        this._apps = new Map();
        this._switcherJson = null;
        this._priorityJson = null;
    }

    _mixer(action, args = {}) {
        return this._client.invoke('mixer', action, args);
    }

    /**
     * @param {Map<string, object>} states live feature states
     * @param {Set<string>} installed ids of installed, implemented features
     * @param {Map<string, string>} [names] feature names, for rows of stopped features
     */
    update(states, installed, names = new Map()) {
        this._args = [states, installed, names];
        const sections = mixerSections(installed);

        let model = null;
        let reconnecting = false;
        let mixerOff = false;
        if (sections.mixer) {
            const state = states.get('mixer');
            mixerOff = state?.status !== 'running' && state?.status !== 'error';
            if (!mixerOff) {
                model = mixerModel(state);
                if (model.kind === 'reconnecting') {
                    reconnecting = true;
                    model = this._lastOk ?? model;
                } else if (model.kind === 'ok') {
                    this._lastOk = model;
                }
            }
        }
        // The state to show, false when the feature is stopped, null when absent.
        const stateOf = (place, id) => {
            if (!place)
                return null;
            const state = states.get(id);
            return state?.status === 'running' || state?.status === 'error' ? state : false;
        };
        // Without a working Mixer the switcher and priority get their own layout.
        if (sections.mixer && model?.kind !== 'ok') {
            sections.switcher &&= 'standalone';
            sections.priority &&= 'standalone';
        }
        const ctx = {
            sections, model, reconnecting, mixerOff, names,
            switcher: stateOf(sections.switcher, 'sound_output_switcher'),
            priority: stateOf(sections.priority, 'audio_priority'),
        };

        const key = JSON.stringify([
            sections, reconnecting, mixerOff,
            model ? structureKey(model) : null, model?.kind === 'error' ? model.message : null,
            ctx.switcher === false ? 'off' : ctx.switcher ? 'on' : null,
            ctx.priority === false ? 'off' : ctx.priority ? 'on' : null,
        ]);
        if (key !== this._key) {
            // A rebuild would pull the slider from under the user's hand.
            if (this._busy()) {
                this._scheduleRetry();
                return;
            }
            this._key = key;
            this._rebuild(ctx);
        }
        this._refresh(ctx);
    }

    _busy() {
        return (this._ui.outputRow?.busy || this._ui.inputRow?.busy ||
            [...this._apps.values()].some(row => row.busy)) === true;
    }

    _scheduleRetry() {
        if (this._retryId)
            return;
        this._retryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, RETRY_MS, () => {
            this._retryId = 0;
            if (this._args)
                this.update(...this._args);
            return GLib.SOURCE_REMOVE;
        });
    }

    _rebuild(ctx) {
        this._section.removeAll();
        this._clear();
        const {sections, model} = ctx;

        const mixerShown = sections.mixer && !ctx.mixerOff && model.kind === 'ok';
        if (sections.mixer) {
            if (ctx.mixerOff)
                this._addSettingsRow(this._section, 'mixer', ctx);
            else if (model.kind === 'error')
                this._addError(model.message, () => this._mixer('retry'));
            else if (model.kind === 'reconnecting')
                this._section.addMenuItem(noteRow(_('Reconnecting to the sound server…')));
            else
                this._buildMixer(ctx);
        }
        if (!mixerShown) {
            if (sections.mixer && (sections.switcher || sections.priority))
                this._section.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
            if (sections.switcher === 'standalone')
                this._buildSwitcher(this._section, ctx);
            if (sections.priority === 'standalone') {
                if (sections.switcher === 'standalone')
                    this._section.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
                this._buildPriority(this._section, ctx, true);
            }
        }
    }

    // A stopped feature: its name opens its settings page.
    _addSettingsRow(parent, id, ctx) {
        parent.addMenuItem(new StayItem(ctx.names.get(id) ?? id, () => this._client.openSettings(id)));
    }

    _addError(message, retry) {
        this._section.addMenuItem(warningRow(message));
        this._section.addMenuItem(new StayItem(_('Try again'), retry));
    }

    _buildSwitcher(parent, ctx) {
        if (ctx.switcher === false) {
            this._addSettingsRow(parent, 'sound_output_switcher', ctx);
            return;
        }
        this._ui.switcher = new PopupMenu.PopupMenuSection();
        parent.addMenuItem(this._ui.switcher);
    }

    _buildPriority(parent, ctx, showTitle) {
        if (ctx.priority === false) {
            this._addSettingsRow(parent, 'audio_priority', ctx);
            return;
        }
        this._ui.priority = new PopupMenu.PopupMenuSection();
        this._ui.priorityTitle = showTitle;
        parent.addMenuItem(this._ui.priority);
    }

    _buildMixer(ctx) {
        const section = this._section;
        const ui = this._ui;
        const {model} = ctx;

        // Output.
        ui.output = new InlinePicker({
            id: 'output', iconName: 'audio-speakers-symbolic', title: _('Output'),
            unavailableLabel: _('Output unavailable'), emptyLabel: _('No outputs found'),
            onSelect: id => this._mixer('set_output', {id}),
        });
        section.addMenuItem(ui.output);
        section.addMenuItem(ui.output.options);
        ui.outputRow = new VolumeRow({
            iconName: 'audio-volume-high-symbolic', mutedIconName: 'audio-volume-muted-symbolic', max: 1,
            onChange: volume => this._mixer('set_output_volume', {volume}),
        });
        section.addMenuItem(ui.outputRow);
        ui.outputError = warningRow('');
        section.addMenuItem(ui.outputError);

        // Microphone.
        ui.input = new InlinePicker({
            id: 'input', iconName: 'audio-input-microphone-symbolic', title: _('Microphone'),
            unavailableLabel: _('Microphone unavailable'), emptyLabel: _('No microphones found'),
            onSelect: id => this._mixer('set_input', {id}),
        });
        section.addMenuItem(ui.input);
        section.addMenuItem(ui.input.options);
        ui.inputNote = noteRow(_('Using default until this microphone returns.'));
        section.addMenuItem(ui.inputNote);
        ui.inputRow = new VolumeRow({
            iconName: 'audio-input-microphone-symbolic', mutedIconName: 'microphone-disabled-symbolic', max: 1,
            onChange: volume => this._mixer('set_input_volume', {volume}),
        });
        section.addMenuItem(ui.inputRow);
        ui.inputError = warningRow('');
        section.addMenuItem(ui.inputError);

        // Apps.
        section.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        if (ctx.reconnecting) {
            section.addMenuItem(noteRow(_('Reconnecting to the sound server…')));
        } else if (model.empty) {
            section.addMenuItem(noteRow(_('Apps that use audio show up here')));
        } else {
            const handlers = {
                onVolume: (key, volume) => this._mixer('set_app_volume', {key, volume}),
                onMute: key => this._mixer('toggle_app_mute', {key}),
                onReset: key => this._mixer('reset_app_volume', {key}),
                onOutput: (key, id) => this._mixer('set_app_output', {key, id}),
                onPin: (key, pinned) => this._mixer('set_app_pinned', {key, pinned}),
                onMove: (key, delta) => this._mixer('move_app', {key, delta}),
                onHide: key => {
                    closeOpenStrip(); // a hidden app must not reopen its strip when it returns
                    this._mixer('set_app_hidden', {key, hidden: true});
                },
            };
            const apps = model.apps;
            apps.forEach((app, i) => {
                const row = new AppRow({
                    extension: this._extension, model: app, handlers,
                    isFirst: i === 0 || apps[i - 1].pinned !== app.pinned,
                    isLast: i === apps.length - 1 || apps[i + 1].pinned !== app.pinned,
                });
                this._apps.set(app.key, row);
                section.addMenuItem(row.section);
            });
        }

        // Options.
        section.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        const options = new Collapsible({id: 'options', title: _('Options')});
        section.addMenuItem(options);
        section.addMenuItem(options.body);
        this._buildOptions(options.body, ctx);
    }

    _buildOptions(body, ctx) {
        const ui = this._ui;
        const {model, sections} = ctx;

        ui.hideInactive = new StaySwitchItem(_('Hide inactive apps'), false);
        ui.hideInactive.connect('toggled', (_item, value) =>
            this._mixer('set_option', {name: 'hide_inactive_apps', value}));
        body.addMenuItem(ui.hideInactive);

        ui.lower = new StaySwitchItem(_('Lower volume when headphones disconnect'), false);
        ui.lower.connect('toggled', (_item, value) =>
            this._mixer('set_option', {name: 'lower_volume_on_headphones_disconnect', value}));
        body.addMenuItem(ui.lower);
        body.addMenuItem(noteRow(_('Sets the output volume when wired or Bluetooth headphones disconnect.')));
        if (model.options.lower_volume_on_headphones_disconnect === true)
            body.addMenuItem(this._buildDisconnectVolume());

        if (sections.switcher === 'embedded')
            this._buildSwitcher(body, ctx);
        if (sections.priority === 'embedded') {
            if (ctx.priority === false) {
                this._addSettingsRow(body, 'audio_priority', ctx);
            } else {
                const priority = new Collapsible({id: 'priority', title: _('Audio priority')});
                body.addMenuItem(priority);
                body.addMenuItem(priority.body);
                this._buildPriority(priority.body, ctx, false);
            }
        }

        ui.appList = new Collapsible({id: 'app-list', title: _('Apps in the list')});
        body.addMenuItem(ui.appList);
        body.addMenuItem(ui.appList.body);
        for (const row of model.appList.rows) {
            const item = new StayItem(row.name, () =>
                this._mixer('set_app_hidden', {key: row.key, hidden: !row.hidden}));
            item.setOrnament(row.hidden ? PopupMenu.Ornament.NONE : PopupMenu.Ornament.CHECK);
            ui.appList.body.addMenuItem(item);
        }
    }

    _buildDisconnectVolume() {
        const ui = this._ui;
        const item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false,
            style_class: 'ubikit-indent'});
        item.add_child(new St.Label({text: _('Volume after disconnect'), y_align: Clutter.ActorAlign.CENTER}));
        item.add_child(new St.Widget({x_expand: true}));
        const step = delta => {
            const percent = Math.min(100, Math.max(10, ui.headphonesPercent + delta));
            this._mixer('set_option', {name: 'headphones_disconnect_volume_percent', value: percent});
        };
        const button = (iconName, delta, accessibleName) => {
            const b = new St.Button({style_class: 'icon-button ubikit-icon-button', can_focus: true,
                y_align: Clutter.ActorAlign.CENTER, accessible_name: accessibleName,
                child: new St.Icon({icon_name: iconName, style_class: 'popup-menu-icon'})});
            b.connect('clicked', () => step(delta));
            return b;
        };
        item.add_child(button('list-remove-symbolic', -VOLUME_STEP, _('Decrease')));
        ui.headphonesLabel = new St.Label({style_class: 'ubikit-percent', y_align: Clutter.ActorAlign.CENTER,
            x_align: Clutter.ActorAlign.END, style: 'width: 3.2em; text-align: right;'});
        item.add_child(ui.headphonesLabel);
        item.add_child(button('list-add-symbolic', VOLUME_STEP, _('Increase')));
        ui.headphonesPercent = 25;
        return item;
    }

    // Values only, in place.
    _refresh(ctx) {
        const ui = this._ui;
        const {model, reconnecting} = ctx;

        // The model is not "ok" while the mixer is off, failing or reconnecting
        // for the first time; those views have no values to refresh.
        if (ui.output && model?.kind === 'ok') {
            ui.output.setState(model.output.button, model.output.options, model.output.empty);
            ui.output.setEnabled(!reconnecting);
            ui.outputRow.setValue(model.outputVolume, model.outputMuted);
            ui.outputRow.setEnabled(model.outputHasVolume && !reconnecting);
            this._setWarning(ui.outputError, model.outputError);

            ui.input.setState(model.input.button, model.input.options, model.input.empty);
            ui.input.setEnabled(!reconnecting);
            ui.inputNote.visible = model.input.unavailable;
            ui.inputRow.setValue(model.input.volume ?? 0, model.input.muted);
            ui.inputRow.setEnabled(model.input.volume !== null && !model.input.locked && !reconnecting);
            this._setWarning(ui.inputError, model.input.error);

            for (const app of model.apps) {
                this._apps.get(app.key)?.update(app);
            }
            for (const row of this._apps.values())
                row.setEnabled(!reconnecting);

            ui.hideInactive.setToggleState(model.options.hide_inactive_apps === true);
            ui.lower.setToggleState(model.options.lower_volume_on_headphones_disconnect === true);
            if (ui.headphonesLabel) {
                ui.headphonesPercent = model.options.headphones_disconnect_volume_percent ?? 25;
                ui.headphonesLabel.text = _('{}%').replace('{}', () => String(ui.headphonesPercent));
            }
            const summary = model.appList.summary;
            ui.appList.status.text = summary.kind === 'all'
                ? _('All') : _('Hidden: %d').replace('%d', () => String(summary.count));
        }

        // The sections without sliders are cheap: refill them when they change.
        if (ui.switcher && ctx.switcher) {
            const json = JSON.stringify(ctx.switcher);
            if (json !== this._switcherJson) {
                this._switcherJson = json;
                buildSwitcherSection(ui.switcher, ctx.switcher, this._client, {onFailed: () => this._redraw('switcher')});
            }
        }
        if (ui.priority && ctx.priority) {
            const json = JSON.stringify(ctx.priority);
            if (json !== this._priorityJson) {
                this._priorityJson = json;
                buildPrioritySection(ui.priority, ctx.priority, this._client, {
                    showTitle: ui.priorityTitle === true,
                    onFailed: () => this._redraw('priority'),
                });
            }
        }
    }

    // Forgets what a section last drew, so the next update redraws it from the state.
    _redraw(which) {
        if (which === 'switcher')
            this._switcherJson = null;
        else
            this._priorityJson = null;
        if (this._args)
            this.update(...this._args);
    }

    _setWarning(row, text) {
        row.visible = text !== null && text !== undefined && text !== '';
        if (row.visible)
            row.setText(text);
    }

    destroy() {
        if (this._retryId) {
            GLib.source_remove(this._retryId);
            this._retryId = 0;
        }
        closeOpenPicker();
        closeOpenStrip();
        this._args = null;
        this._section.removeAll();
        this._clear();
    }
}
