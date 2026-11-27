// SPDX-License-Identifier: GPL-3.0-or-later
// A tool shown inside the quick panel in place of the grid (spec §7.6). It
// reuses the Tools tab card contract, {actor, update(), onMenuOpen(),
// onMenuClose(), destroy()}, built by the card registry; closeMenu means
// "close the quick panel" here.
import {toolCardFactory} from '../panel/tool-cards.js';

/**
 * Builds the hosted view of `card` and tells it that it is on show.
 *
 * @param {string} card a registered card id ('toggles', 'url')
 * @param {object} p
 * @param {object} p.client dbus/client.js
 * @param {string} p.extensionPath
 * @param {() => Map<string, object>} p.getStates
 * @param {() => void} p.closePanel
 * @returns {object|null} the card's view, or null when no factory is registered
 */
export function createHosted(card, {client, extensionPath, getStates, closePanel}) {
    const factory = toolCardFactory(card);
    if (!factory)
        return null;
    const view = factory({client, extensionPath, getStates, closeMenu: closePanel});
    view.onMenuOpen();
    return view;
}

/** Back to the grid, or the panel closes: the view is told, then destroyed. */
export function closeHosted(view) {
    if (!view)
        return;
    try {
        view.onMenuClose();
    } finally {
        view.destroy();
    }
}
