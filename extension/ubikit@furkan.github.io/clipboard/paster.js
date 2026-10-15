// SPDX-License-Identifier: GPL-3.0-or-later
// Pastes into the app in front (spec §6.4): remembers the target window,
// waits until the user lets go of the shortcut's modifiers, then types
// Shift+Insert (Ctrl+Shift+Insert in terminals) on a virtual keyboard.
// Everything GNOME-specific comes in through `shell` (core.js builds the
// real one), so gjs tests drive it with fakes.
import {appKey, keyvalOf, MODIFIER_KEYVALS, modifiersHeld, parseAccelerator, PASTE_SEQUENCES, pasteKey}
    from './paste-model.js';

export const MODIFIER_POLL_MS = 15;
export const MODIFIER_POLL_LIMIT = 100;
export const FOCUS_SETTLE_MS = 120;

export class Paster {
    /**
     * @param {object} params
     * @param {{createKeyboard(): {press(number), release(number)}}} params.seat
     * @param {{now(): number, sleep(ms: number): Promise<void>}} params.clock
     * @param {() => object|null} params.focusWindow
     * @param {object} params.shell see core.js shellPasterEnv()
     */
    constructor({seat, clock, focusWindow, shell}) {
        this._seat = seat;
        this._clock = clock;
        this._focusWindow = focusWindow;
        this._shell = shell;
        this._keyboard = null;
        this._destroyed = false;
    }

    /** The window a later paste goes to: the focused one, now. */
    rememberTarget() {
        return this._focusWindow() ?? null;
    }

    _keys() {
        if (!this._keyboard)
            this._keyboard = this._seat.createKeyboard();
        return this._keyboard;
    }

    /** True when released in time; after 100 × 15 ms the caller types anyway. */
    async waitForModifiersReleased() {
        for (let i = 0; i < MODIFIER_POLL_LIMIT; i++) {
            if (this._destroyed)
                return false;
            if (!modifiersHeld(this._shell.pointerMask()))
                return true;
            await this._clock.sleep(MODIFIER_POLL_MS);
        }
        return !this._destroyed && !modifiersHeld(this._shell.pointerMask());
    }

    _sendSequence(mods, key) {
        const keyval = keyvalOf(key);
        if (this._destroyed || keyval === null)
            return false;
        const keys = this._keys();
        const modKeyvals = mods.map(m => MODIFIER_KEYVALS[m]);
        for (const k of modKeyvals)
            keys.press(k);
        keys.press(keyval);
        keys.release(keyval);
        for (const k of [...modKeyvals].reverse())
            keys.release(k);
        return true;
    }

    /** Types `accel` ('<Control><Shift>v'); false when it cannot be typed. */
    sendAccelerator(accel) {
        const parsed = parseAccelerator(accel);
        if (!parsed)
            return false;
        return this._sendSequence(parsed.mods, parsed.key);
    }

    _isAlive(target) {
        try {
            return target !== null && target !== undefined && this._shell.isAlive(target);
        } catch {
            return false;
        }
    }

    /**
     * Focuses `target` if needed and types the paste keys. The keys go out
     * only if, right before typing, `target` is still alive and focused and,
     * with `expectOwner`, that source still owns CLIPBOARD; otherwise the
     * bell rings and the content stays on the clipboard (spec §6.4).
     */
    async pasteToTarget(target, {expectOwner} = {}) {
        if (this._destroyed)
            return false;
        if (!this._isAlive(target)) {
            this._shell.bell();
            return false;
        }
        if (this._focusWindow() !== target) {
            this._shell.activate(target);
            await this._clock.sleep(FOCUS_SETTLE_MS);
            if (this._destroyed)
                return false;
        }
        await this.waitForModifiersReleased();
        if (this._destroyed)
            return false;
        if (this._focusWindow() !== target || !this._isAlive(target) ||
            (expectOwner !== undefined && this._shell.owner() !== expectOwner)) {
            this._shell.bell();
            return false;
        }
        const which = pasteKey(this._shell.terminalPurpose(), appKey(this._shell.appIdOf(target) ?? ''));
        const {mods, key} = PASTE_SEQUENCES[which];
        return this._sendSequence(mods, key);
    }

    /**
     * Quick window flow (spec §6.4 "Zamanlama"): the window is already hidden
     * and the modal popped; write the payload, give the target 120 ms, paste.
     * Without a target the content stays on the clipboard and the bell rings.
     */
    async pasteFromHistory(target, payload) {
        if (this._destroyed)
            return false;
        const written = await this._shell.write(payload);
        if (this._destroyed)
            return false;
        if (!written || !this._isAlive(target)) {
            this._shell.bell();
            return false;
        }
        // Typed only while what we wrote is still on the clipboard.
        const mine = this._shell.owner();
        await this._clock.sleep(FOCUS_SETTLE_MS);
        return this.pasteToTarget(target, {expectOwner: mine});
    }

    destroy() {
        this._destroyed = true;
        // The virtual device goes with its last reference (at the next GC);
        // every sequence is a full press/release, so no key stays down.
        this._keyboard = null;
    }
}
