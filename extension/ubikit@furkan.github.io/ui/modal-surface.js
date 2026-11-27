// SPDX-License-Identifier: GPL-3.0-or-later
// The modal skeleton shared by the Shell overlays (spec §6): the Super+V
// quick window, cleaning mode and the quick panel. Every Shell call comes
// from the injected `env` (ui/shell-env.js shellModalEnv(); FakeMain in the
// gjs tests), so this file imports nothing from gi:// or resource:///.
import {insideBox} from './surface-model.js';

export class ModalSurface {
    /**
     * @param {object} p
     * @param {object} p.env shellModalEnv()
     * @param {*} p.actionMode one of env.actionModes
     * @param {((key: object) => boolean)|null} [p.onKey] env.describeKey() of a key press; true takes it
     * @param {(() => void)|null} [p.onOutsideClick] a button press outside the content box
     * @param {((reason: string) => void)|null} [p.onClosed] once per open() that returned true
     * @param {boolean} [p.closeOnOverview] close('overview') when the overview starts showing
     * @param {boolean} [p.closeOnLock] close('locked') when the screen locks
     */
    constructor({env, actionMode, onKey = null, onOutsideClick = null, onClosed = null,
        closeOnOverview = true, closeOnLock = true}) {
        this._env = env;
        this._actionMode = actionMode;
        this._onKey = onKey;
        this._onOutsideClick = onOutsideClick;
        this._onClosed = onClosed;
        this._closeOnOverview = closeOnOverview;
        this._closeOnLock = closeOnLock;
        this._root = null;
        this._content = null;
        this._grab = null;
        this._signals = [];
        this._offs = [];
    }

    get isOpen() {
        return this._root !== null;
    }

    /**
     * Adds `root` to the UI and makes it modal. Without a keyboard grab (another
     * client holds a popup grab, R§11.1) it undoes everything, destroys `root`
     * and returns false; onClosed is not called then.
     *
     * @param {object} root full-stage reactive actor; the surface destroys it
     * @param {object} content the visible box; button presses outside it are "outside"
     * @returns {boolean}
     */
    open(root, content) {
        if (this._root)
            return false;
        const env = this._env;
        env.addToUi(root);
        const grab = env.pushModal(root, this._actionMode);
        if (!env.hasKeyboard(grab)) {
            env.popModal(grab);
            root.destroy();
            return false;
        }
        this._root = root;
        this._content = content;
        this._grab = grab;
        this._signals = [
            root.connect('key-press-event', (_actor, event) => this._onKeyPress(event)),
            root.connect('button-press-event', (_actor, event) => this._onButtonPress(event)),
        ];
        this._offs = [];
        if (this._closeOnOverview)
            this._offs.push(env.onOverviewShowing(() => this.close('overview')));
        if (this._closeOnLock)
            this._offs.push(env.onLocked(() => this.close('locked')));
        return true;
    }

    /**
     * Releases the modal and destroys the root, then calls onClosed(reason).
     * Calling it again (or while closed) does nothing.
     *
     * @param {string} reason
     */
    close(reason) {
        if (!this._root)
            return;
        const root = this._root;
        const grab = this._grab;
        this._root = null;
        this._content = null;
        this._grab = null;
        for (const off of this._offs)
            off();
        this._offs = [];
        for (const id of this._signals)
            root.disconnect(id);
        this._signals = [];
        this._env.popModal(grab);
        root.destroy();
        this._onClosed?.(reason);
    }

    _onKeyPress(event) {
        const env = this._env;
        // While an input method composes, every key belongs to the entry (§6).
        if (env.preedit())
            return env.propagate;
        return this._onKey?.(env.describeKey(event)) === true ? env.stop : env.propagate;
    }

    _onButtonPress(event) {
        const env = this._env;
        const [x, y] = env.eventCoords(event);
        const box = this._content ? env.boxOf(this._content) : null;
        if (!box || !insideBox(box, x, y))
            this._onOutsideClick?.();
        return env.stop;
    }
}
