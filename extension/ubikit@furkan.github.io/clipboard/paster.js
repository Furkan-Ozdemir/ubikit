// SPDX-License-Identifier: GPL-3.0-or-later
/* global TextDecoder */
// Pastes into the app in front (spec §6.4): remembers the target window,
// waits until the user lets go of the shortcut's modifiers, then types
// Shift+Insert (Ctrl+Shift+Insert in terminals) on a virtual keyboard.
// Paste as Plain Text (spec §8.3) builds on it. Everything GNOME-specific
// comes in through `shell` (core.js builds the real one), so gjs tests
// drive it with fakes.
import GLib from 'gi://GLib';

import {classifyMimes, X11_META_TARGETS} from './classify.js';
import {appKey, isMediaMime, keyvalOf, MODIFIER_KEYVALS, mediaTextIsFallback, modifiersHeld, parseAccelerator,
    PASTE_SEQUENCES, pasteKey, resolveRule, sameAccelerator, htmlToText} from './paste-model.js';

export const MODIFIER_POLL_MS = 15;
export const MODIFIER_POLL_LIMIT = 100;
export const FOCUS_SETTLE_MS = 120;
export const PASTE_PLAIN_KEY = 'ubikit-paste-plain-shortcut';
export const NATIVE_REBIND_MS = 150;
export const RESTORE_DELAY_MS = 500;
const SUSPEND_WHILE_WAITING_MS = 5000;
const TEXT_LIMIT = 4 << 20;
const SNAPSHOT_LIMIT = 64 << 20;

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
        this._plainBusy = false;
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

    async _readText(mime) {
        const r = await this._shell.read(mime, TEXT_LIMIT);
        if (!(r instanceof Uint8Array))
            return null;
        const latin1 = mime === 'STRING' || mime === 'TEXT';
        return new TextDecoder(latin1 ? 'latin1' : 'utf-8').decode(r);
    }

    /** Every MIME except X11 meta targets, ≤ 64 MiB in all; null if any read fails. */
    async _snapshot(mimes) {
        const entries = [];
        let total = 0;
        for (const mime of mimes) {
            if (X11_META_TARGETS.includes(mime))
                continue;
            const left = SNAPSHOT_LIMIT - total;
            if (left <= 0)
                return null;
            const r = await this._shell.read(mime, left);
            if (this._destroyed || !(r instanceof Uint8Array))
                return null;
            total += r.length;
            entries.push({mime, bytes: new GLib.Bytes(r)});
        }
        return entries;
    }

    async _pasteNative(target, accel) {
        const bound = this._shell.pastePlainShortcut();
        const suspend = bound !== null && sameAccelerator(bound, accel);
        if (suspend)
            this._shell.suspend(PASTE_PLAIN_KEY, SUSPEND_WHILE_WAITING_MS);
        await this.waitForModifiersReleased();
        if (!this._destroyed) {
            // Typed only into the window the shortcut was pressed in (as pasteToTarget).
            if (this._focusWindow() === target && this._isAlive(target))
                this.sendAccelerator(accel);
            else
                this._shell.bell();
        }
        // Re-added 150 ms after the keys went out (spec §8.3).
        if (suspend)
            this._shell.suspend(PASTE_PLAIN_KEY, NATIVE_REBIND_MS);
    }

    async _pasteGeneric(target) {
        const mimes = this._shell.mimes();
        const c = classifyMimes(mimes);
        if (c.concealed || c.files) {
            await this.pasteToTarget(target);
            return;
        }
        const original = c.text ? await this._readText(c.text) : null;
        if (this._destroyed)
            return;
        let plain = original;
        if (plain === null && c.html) {
            const html = await this._readText('text/html');
            plain = html === null ? null : htmlToText(html);
        }
        if (this._destroyed)
            return;
        const media = mimes.some(isMediaMime);
        if (media && !c.html && (plain === null || mediaTextIsFallback(plain)))
            plain = null;
        if (!plain) {
            await this.pasteToTarget(target);
            return;
        }
        let restore;
        if (this._shell.multiMime) {
            const entries = await this._snapshot(mimes);
            if (this._destroyed)
                return;
            if (!entries) {
                this._shell.bell();
                return;
            }
            restore = {kind: 'snapshot', entries};
        } else {
            // G1 F path: only the original text comes back.
            restore = {kind: 'text', text: original ?? plain};
        }
        if (!(await this._shell.write({kind: 'text', text: plain}))) {
            this._shell.bell();
            return;
        }
        const temporary = this._shell.owner();
        // Typed only while the temporary plain text is still on the clipboard.
        await this.pasteToTarget(target, {expectOwner: temporary});
        await this._clock.sleep(RESTORE_DELAY_MS);
        if (this._destroyed || this._shell.owner() !== temporary)
            return;
        await this._shell.write(restore);
    }

    /**
     * Ctrl+Shift+V (spec §8.3). One at a time: a press while a paste and
     * its restore are still running is ignored.
     */
    async pastePlain(rules) {
        if (this._plainBusy || this._destroyed)
            return;
        this._plainBusy = true;
        try {
            const target = this.rememberTarget();
            if (!this._isAlive(target)) {
                this._shell.bell();
                return;
            }
            const rule = resolveRule(rules, appKey(this._shell.appIdOf(target) ?? ''));
            if (rule.mode === 'native')
                await this._pasteNative(target, rule.accel);
            else
                await this._pasteGeneric(target);
        } finally {
            this._plainBusy = false;
        }
    }

    destroy() {
        this._destroyed = true;
        // The virtual device goes with its last reference (at the next GC);
        // every sequence is a full press/release, so no key stays down.
        this._keyboard = null;
    }
}
