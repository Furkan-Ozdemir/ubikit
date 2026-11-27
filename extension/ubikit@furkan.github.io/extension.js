// SPDX-License-Identifier: GPL-3.0-or-later
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {activeCleaningMode, CleaningMode} from './cleaning/cleaning-mode.js';
import {shellCleaningEnv} from './cleaning/shell-env.js';
import {ClipboardCore} from './clipboard/core.js';
import {LauncherPanel} from './launcher/launcher-panel.js';
import {UbikitIndicator} from './panel/indicator.js';
import {ScratchpadShell} from './scratchpad/scratchpad-shell.js';
import {shellScratchpadEnv} from './scratchpad/shell-env.js';
import {ShelfShell} from './shelf/shelf-shell.js';
import {clipboardCore} from './shortcuts.js';

export default class UbikitExtension extends Extension {
    enable() {
        this.initTranslations('ubikit');
        this._indicator = new UbikitIndicator(this);
        Main.panel.addToStatusArea(this.uuid, this._indicator);
        const client = this._indicator.client;
        this._clipboard = new ClipboardCore(client);
        this._statesListener = client.addStatesListener(states => this._clipboard?.onStatesChanged(states));
        this._shelfStates = new Map();
        this._shelfListener = client.addStatesListener(states => {
            this._shelfStates = states;
        });
        this._shelfShell = new ShelfShell({
            client,
            getStates: () => this._shelfStates,
            indicatorAnchor: () => this._indicator?.anchorPoint() ?? {x: 0, y: 0},
        });
        this._shelfShell.enable();
        // The lock is local to this Shell (D33): a new CleaningMode never carries one.
        this._cleaning = new CleaningMode({
            client,
            env: shellCleaningEnv({closeMenu: () => this._indicator?.menu.close()}),
        });
        this._cleaningListener = client.addStatesListener(states => this._cleaning?.onStates(states));
        // Places the scratchpad window from the frame the daemon keeps (D36).
        this._scratchpadStates = new Map();
        this._scratchpadListener = client.addStatesListener(states => {
            this._scratchpadStates = states;
        });
        this._scratchpad = new ScratchpadShell({
            client,
            getStates: () => this._scratchpadStates,
            env: shellScratchpadEnv(),
        });
        this._scratchpad.enable();
        // The quick panel (spec §7): the shortcut, the Tools card and the settings page open it.
        this._launcherStates = new Map();
        this._launcher = new LauncherPanel({
            client,
            extensionPath: this.path,
            getStates: () => this._launcherStates,
            // The indicator keeps the catalog with only the entries the user may see.
            getCatalog: () => this._indicator?._catalog ?? null,
            openers: {
                quickWindow: () => clipboardCore()?.quickWindow?.open(),
                cleaning: source => activeCleaningMode()?.start(source),
            },
        });
        this._launcherListener = client.addStatesListener(states => {
            this._launcherStates = states;
            this._launcher?.onStates(states);
        });
    }

    disable() {
        // First: a running lock ends synchronously, before anything else goes (spec §9.2).
        this._cleaning?.destroy();
        this._cleaning = null;
        this._indicator?.client?.removeStatesListener(this._cleaningListener);
        this._cleaningListener = 0;
        // Leaves an open scratchpad window above and sticky where it is (§10.2).
        this._scratchpad?.disable();
        this._scratchpad = null;
        this._indicator?.client?.removeStatesListener(this._scratchpadListener);
        this._scratchpadListener = 0;
        this._scratchpadStates = null;
        this._indicator?.client?.removeStatesListener(this._launcherListener);
        this._launcherListener = 0;
        this._launcher?.destroy();
        this._launcher = null;
        this._launcherStates = null;
        this._shelfShell?.disable();
        this._shelfShell = null;
        this._indicator?.client?.removeStatesListener(this._shelfListener);
        this._shelfListener = 0;
        this._shelfStates = null;
        this._indicator?.client?.removeStatesListener(this._statesListener);
        this._statesListener = 0;
        this._clipboard?.destroy();
        this._clipboard = null;
        this._indicator?.destroy();
        this._indicator = null;
    }
}
