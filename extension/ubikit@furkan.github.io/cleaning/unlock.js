// SPDX-License-Identifier: GPL-3.0-or-later
// The Escape counter that unlocks cleaning mode (spec §9.4; Vorssaint
// CleaningUnlockCounter). Pure: no gi:// or resource:/// imports. The
// constants are shared with ubikit_core::cleaning (tests/vectors/cleaning-unlock.json).

/** Escape presses that unlock. */
export const UNLOCK_PRESSES = 5;
/** Longest gap between two Escape presses of one sequence. */
export const PRESS_WINDOW_MS = 6000;
/** Longest wait for the mouse buttons to be released, when locking and unlocking. */
export const RELEASE_WAIT_MS = 5000;
/** How often the mouse buttons are checked while waiting. */
export const RELEASE_POLL_MS = 15;
/** The safety timer's range and default, in minutes (auto-unlock-minutes). */
export const AUTO_UNLOCK_MIN = 1;
export const AUTO_UNLOCK_MAX = 60;
export const AUTO_UNLOCK_DEFAULT = 5;

export class UnlockCounter {
    constructor() {
        this._count = 0;
        this._lastMs = 0;
    }

    /**
     * One key press. Auto-repeat changes nothing; any other key starts over;
     * an Escape more than PRESS_WINDOW_MS after the previous one starts a new
     * sequence.
     *
     * @param {{isEscape: boolean, repeated: boolean, timeMs: number}} press
     * @returns {{count: number, unlocked: boolean}}
     */
    press({isEscape, repeated, timeMs}) {
        if (!repeated) {
            if (!isEscape) {
                this._count = 0;
            } else {
                const fresh = this._count === 0 || timeMs - this._lastMs > PRESS_WINDOW_MS;
                this._count = fresh ? 1 : this._count + 1;
                this._lastMs = timeMs;
            }
        }
        return {count: this._count, unlocked: this._count >= UNLOCK_PRESSES};
    }

    reset() {
        this._count = 0;
        this._lastMs = 0;
    }
}
