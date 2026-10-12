// SPDX-License-Identifier: GPL-3.0-or-later
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {UbikitIndicator} from './panel/indicator.js';

export default class UbikitExtension extends Extension {
    enable() {
        this.initTranslations('ubikit');
        this._indicator = new UbikitIndicator(this);
        Main.panel.addToStatusArea(this.uuid, this._indicator);
    }

    disable() {
        this._indicator?.destroy();
        this._indicator = null;
    }
}
