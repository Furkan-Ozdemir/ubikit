// SPDX-License-Identifier: GPL-3.0-or-later
// The quick panel registers itself here, so the shortcuts and the Tools tab
// card reach it without an import cycle (the shortcuts.js clipboard-core slot).
let activePanel = null;

export function setActiveLauncher(panel) {
    activePanel = panel;
}

export function activeLauncherPanel() {
    return activePanel;
}
