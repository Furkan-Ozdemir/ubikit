// SPDX-License-Identifier: GPL-3.0-or-later
// The Tools tab card registry (spec §14.3, Phase 5 §16.3–16.5). The indicator
// creates a card while the tab shows it; ids without a factory stay hidden.
import {CleaningCard} from './cleaning-card.js';
import {ClipboardCard} from './clipboard-card.js';
import {LauncherCard} from './launcher-card.js';
import {PortsCard} from './ports-card.js';
import {ScratchpadCard} from './scratchpad-card.js';
import {ShelfCard} from './shelf-card.js';
import {TogglesView} from '../toggles/toggles-view.js';
import {UpdatesCard} from './updates-card.js';
import {UrlCard} from './url-card.js';

// factory({client, extensionPath, getStates, closeMenu}) → {actor, update(), onMenuOpen(), onMenuClose(), destroy()}
const TOOL_FACTORIES = new Map();

export function registerToolCard(id, factory) {
    TOOL_FACTORIES.set(id, factory);
}

/** The factory registered for `id`, or null. */
export function toolCardFactory(id) {
    return TOOL_FACTORIES.get(id) ?? null;
}

export function hasToolCard(id) {
    return TOOL_FACTORIES.has(id);
}

registerToolCard('clipboard', ({client, extensionPath, getStates}) =>
    new ClipboardCard({client, extensionPath, getState: () => getStates().get('clipboard_history') ?? null}));
registerToolCard('url', ({client, extensionPath, getStates}) =>
    new UrlCard({client, extensionPath, getState: () => getStates().get('url_cleaner') ?? null}));
registerToolCard('shelf', ({client, extensionPath, getStates, closeMenu}) =>
    new ShelfCard({client, extensionPath, closeMenu, getState: () => getStates().get('shelf') ?? null}));
registerToolCard('scratchpad', ({client, extensionPath, getStates, closeMenu}) =>
    new ScratchpadCard({client, extensionPath, closeMenu, getState: () => getStates().get('scratchpad') ?? null}));
registerToolCard('cleaning', ({extensionPath, getStates, closeMenu}) =>
    new CleaningCard({extensionPath, closeMenu, getState: () => getStates().get('cleaning_mode') ?? null}));
registerToolCard('launcher', ({extensionPath, getStates, closeMenu}) =>
    new LauncherCard({extensionPath, closeMenu, getState: () => getStates().get('quick_launcher') ?? null}));
registerToolCard('updates', ({client, extensionPath, getStates, closeMenu}) =>
    new UpdatesCard({client, extensionPath, closeMenu, getState: () => getStates().get('app_updates') ?? null}));
registerToolCard('ports', ({client, extensionPath, getStates, closeMenu}) =>
    new PortsCard({client, extensionPath, closeMenu, getState: () => getStates().get('port_manager') ?? null}));
// Not a Tools tab card (not in TOOL_CARDS): the Controls tab and the quick
// panel host the quick toggles view through this registry.
registerToolCard('toggles', ({client, extensionPath, getStates, closeMenu}) =>
    new TogglesView({client, extensionPath, getStates, closeMenu}));
