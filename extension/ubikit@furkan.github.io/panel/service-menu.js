// SPDX-License-Identifier: GPL-3.0-or-later
// The top bar icon's right-click menu (spec §28): "Quit Ubikit" while the
// service runs, "Start Ubikit" while it does not. Pure: no GNOME imports.

import {_} from '../i18n/gettext.js';

/** How long a finger rests on the icon before the menu opens instead of the panel. */
export const LONG_PRESS_MS = 500;

/**
 * The one item of the menu.
 *
 * @param {{loading: boolean, serviceDown: boolean}} health the client's
 * @returns {{action: 'quit'|'start', label: string}}
 */
export function serviceMenuItem(health) {
    if (!health.loading && !health.serviceDown)
        return {action: 'quit', label: _('Quit Ubikit')};
    return {action: 'start', label: _('Start Ubikit')};
}

/**
 * Sorts presses on the icon: a right click or a long press opens the menu;
 * a left click stays with PanelMenu.Button (the panel); a tap opens the
 * panel when the finger lifts, so a long press can open the menu instead.
 */
export class PressRouter {
    /**
     * @param {object} p
     * @param {function(number, function): number} p.timeout
     * @param {function(number): void} p.clearTimeout
     * @param {function(): void} p.openPanel
     * @param {function(): void} p.openContext
     */
    constructor({timeout, clearTimeout, openPanel, openContext}) {
        this._timeout = timeout;
        this._clearTimeout = clearTimeout;
        this._openPanel = openPanel;
        this._openContext = openContext;
        this._timerId = null;
        this._touching = false;
    }

    /**
     * @param {{type: string, button?: number}} event 'button-press' |
     *     'touch-begin' | 'touch-end' | 'touch-cancel' | anything else
     * @returns {boolean} true when handled here; false leaves it to the button
     */
    handle({type, button}) {
        switch (type) {
        case 'button-press':
            if (button !== 3)
                return false;
            this._openContext();
            return true;
        case 'touch-begin':
            this._cancel();
            this._touching = true;
            this._timerId = this._timeout(LONG_PRESS_MS, () => {
                this._timerId = null;
                this._openContext();
            });
            return true;
        case 'touch-end': {
            if (!this._touching)
                return false;
            const tap = this._timerId !== null;
            this._cancel();
            this._touching = false;
            if (tap)
                this._openPanel();
            return true;
        }
        case 'touch-cancel':
            this._cancel();
            this._touching = false;
            return true;
        default:
            return false;
        }
    }

    destroy() {
        this._cancel();
    }

    _cancel() {
        if (this._timerId !== null) {
            this._clearTimeout(this._timerId);
            this._timerId = null;
        }
    }
}
