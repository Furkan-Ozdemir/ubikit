// SPDX-License-Identifier: GPL-3.0-or-later
// Cleaning mode (spec §9.2): the keyboard is locked behind a modal overlay
// until Escape is pressed five times, the Unlock button is clicked or the
// safety timer runs out. The lock lives only in the Shell (D33): nothing is
// written anywhere, the daemon only hears report_active.
// Every Shell call comes from the injected `env` (cleaning/shell-env.js
// shellCleaningEnv(); a fake in the gjs tests), so this file imports nothing
// from gi:// or resource:///.
import {ModalSurface} from '../ui/modal-surface.js';
import {followSeq} from '../ui/surface-model.js';
import {AUTO_UNLOCK_DEFAULT, AUTO_UNLOCK_MAX, AUTO_UNLOCK_MIN, RELEASE_POLL_MS, RELEASE_WAIT_MS, UnlockCounter}
    from './unlock.js';
import {GESTURES_BLOCKED, MEDIA_KEYS_BLOCKED, MEDIA_KEYS_VIA_INJECTION, VISIBLE_MODE} from './capabilities.js';

const FEATURE = 'cleaning_mode';
const MINUTE_MS = 60 * 1000;

// Marks a msgid for xgettext; env.osd() translates it.
const _ = msgid => msgid;

let activeMode = null;

/** The CleaningMode of the enabled extension, or null. */
export function activeCleaningMode() {
    return activeMode;
}

/** auto_unlock_minutes of a state; outside 1–60 (or missing) it reads as 5, like the daemon. */
function minutesOf(state) {
    const minutes = state?.auto_unlock_minutes;
    if (!Number.isInteger(minutes) || minutes < AUTO_UNLOCK_MIN || minutes > AUTO_UNLOCK_MAX)
        return AUTO_UNLOCK_DEFAULT;
    return minutes;
}

export class CleaningMode {
    /**
     * @param {object} p
     * @param {object} p.client dbus/client.js (invoke)
     * @param {object} p.env shellCleaningEnv()
     * @param {function(): void} [p.onIdle] called each time a start or lock is over (spec §27)
     */
    constructor({client, env, onIdle = null}) {
        this._client = client;
        this._env = env;
        this._onIdle = onIdle;
        this._destroyed = false;
        // 'idle' → 'waiting' (for the mouse button, before locking) → 'locked' → 'stopping' → 'idle'
        this._phase = 'idle';
        this._pollId = null;
        this._pendingStart = null;
        this._lock = null;
        this._stopReason = null;
        this._closing = false;
        this._prefs = null;
        this._lastLockSeq = null;
        this._hasLocked = false;
        this._corrected = false;
        activeMode = this;
    }

    get active() {
        return this._lock !== null;
    }

    /** From start() until the lock is over (or did not happen). */
    get busy() {
        return this._phase !== 'idle';
    }

    /**
     * Locks the keyboard: closes the Ubikit surfaces, waits (at most 5 s) for
     * the mouse buttons to be released, then shows the overlay modally.
     *
     * @param {string} _source 'panel' | 'launcher' | 'settings'
     * @returns {Promise<boolean>} whether the lock is on; false when it already
     *     was, was being set up, could not grab the keyboard or was cancelled
     */
    start(_source) {
        if (this._destroyed || this._phase !== 'idle')
            return Promise.resolve(false);
        this._phase = 'waiting';
        try {
            this._env.closeUbikitSurfaces();
        } catch (e) {
            console.warn(`Ubikit: cleaning mode could not close the Ubikit surfaces: ${e.message}`);
        }
        return new Promise(resolve => {
            this._pendingStart = resolve;
            this._whenReleased(() => {
                this._pendingStart = null;
                resolve(this._lockNow());
            });
        });
    }

    /**
     * Ends the lock, after the mouse buttons are released (at most 5 s).
     *
     * @param {string} reason 'button' | 'escape' | 'timeout' | 'locked' | 'session'
     */
    stop(reason) {
        if (!this._lock || this._phase !== 'locked')
            return;
        this._phase = 'stopping';
        this._stopReason = reason;
        this._whenReleased(() => this._finish(reason));
    }

    /**
     * Feature states changed: a grown lock_seq (the settings' "Lock keyboard
     * now") locks; an active:true left over from an earlier Shell is reported
     * as ended, once.
     */
    onStates(states) {
        if (this._destroyed)
            return;
        const state = states?.get?.(FEATURE) ?? null;
        if (state?.status === 'running')
            this._prefs = state;
        // Quit (spec §28) or a disable ends the lock; any other service stop
        // (a restart, SIGTERM, a crash) leaves the local lock alone (§18).
        const ended = state?.status === 'stopped' && (state.quit === true || state.disabled === true);
        if (ended && this._lock && this._phase === 'locked')
            this.stop('disabled');
        const {seq, fire} = followSeq(this._lastLockSeq, state, 'lock_seq');
        this._lastLockSeq = seq;
        if (fire)
            this.start('settings');
        // Only before this Shell locked once: later, a late signal of our own
        // report can still say active:true after the unlock.
        if (state?.status === 'running' && state.active === true && this._phase === 'idle' &&
            !this._hasLocked && !this._corrected) {
            this._corrected = true;
            this._report(false, 'disabled');
        }
    }

    /** Synchronous: a pending start is cancelled, a lock ends at once (no wait) as 'disabled'. */
    destroy() {
        if (this._destroyed)
            return;
        this._destroyed = true;
        this._cancelWait();
        if (this._pendingStart) {
            const resolve = this._pendingStart;
            this._pendingStart = null;
            this._phase = 'idle';
            resolve(false);
        }
        this._finish(this._stopReason ?? 'disabled');
        if (activeMode === this)
            activeMode = null;
    }

    /** Calls `done` once no mouse button is held, or after RELEASE_WAIT_MS; no synthetic release. */
    _whenReleased(done) {
        const env = this._env;
        const deadline = env.nowMs() + RELEASE_WAIT_MS;
        const poll = () => {
            this._pollId = null;
            const left = deadline - env.nowMs();
            if (left <= 0 || !env.pointerButtonsHeld()) {
                done();
                return;
            }
            this._pollId = env.timeout(Math.min(RELEASE_POLL_MS, left), poll);
        };
        poll();
    }

    _cancelWait() {
        if (this._pollId !== null) {
            this._env.clearTimeout(this._pollId);
            this._pollId = null;
        }
    }

    /** Never a lock without a way out, and never a mode stuck waiting: a Shell call that throws ends the attempt like a failed grab. */
    _lockNow() {
        let overlay = null;
        let surface = null;
        try {
            return this._lockOrThrow(built => {
                overlay = built.overlay;
                surface = built.surface;
            });
        } catch (e) {
            console.warn(`Ubikit: cleaning mode could not lock the keyboard: ${e.message}`);
            if (this._lock) {
                // Armed already: the usual teardown pops the modal and reports.
                this._finish('grab_failed');
                return false;
            }
            try {
                surface?.close('grab_failed');
            } catch (closeError) {
                console.warn(`Ubikit: cleaning mode could not close its surface: ${closeError.message}`);
            }
            return this._lockFailed(overlay);
        }
    }

    /** No keyboard grab (or no overlay): no lock. `overlay` is destroyed when there is one. */
    _lockFailed(overlay) {
        const env = this._env;
        try {
            overlay?.destroy();
        } catch (e) {
            console.warn(`Ubikit: cleaning mode could not destroy its overlay: ${e.message}`);
        }
        this._phase = 'idle';
        env.bell(_('Could not lock the keyboard'));
        env.osd('dialog-warning-symbolic', _('Could not lock the keyboard'));
        this._report(false, 'grab_failed');
        this._becameIdle();
        return false;
    }

    /** `built` is told about the overlay and surface as soon as each exists, for the cleanup on a throw. */
    _lockOrThrow(built) {
        const env = this._env;
        const minutes = minutesOf(this._prefs);
        const overlay = env.buildOverlay({
            visible: VISIBLE_MODE && this._prefs?.keep_screen_visible === true,
            mediaNote: !MEDIA_KEYS_BLOCKED,
            minutes,
            onUnlock: () => this.stop('button'),
        });
        built({overlay, surface: null});
        const surface = new ModalSurface({
            env,
            actionMode: env.actionModes.NONE,
            onKey: key => this._onKey(key),
            onClosed: reason => this._onSurfaceClosed(reason),
            // Cleaning has its own overview rule: the NONE action mode keeps it shut (preflight F4).
            closeOnOverview: false,
            closeOnLock: true,
        });
        built({overlay, surface});
        if (!surface.open(overlay.root, overlay.content))
            return this._lockFailed(overlay);
        const lock = {surface, overlay, counter: new UnlockCounter(), minutes, elapsed: 0,
            safetyId: null, minuteId: null, offs: [], restores: []};
        this._lock = lock;
        this._phase = 'locked';
        this._hasLocked = true;
        lock.safetyId = env.timeout(minutes * MINUTE_MS, () => {
            lock.safetyId = null;
            this.stop('timeout');
        });
        const tick = () => {
            lock.minuteId = null;
            lock.elapsed++;
            const left = lock.minutes - lock.elapsed;
            if (left < 1)
                return;
            lock.overlay.setRemaining(left);
            lock.minuteId = env.timeout(MINUTE_MS, tick);
        };
        lock.minuteId = env.timeout(MINUTE_MS, tick);
        lock.offs.push(env.onSessionActive(active => {
            if (active === false)
                this.stop('session');
        }));
        lock.offs.push(env.onMonitorsChanged(() => lock.overlay.rebuild()));
        // G1 fallbacks (spec §4.1): both are off with the measured gate results.
        if (MEDIA_KEYS_VIA_INJECTION)
            lock.restores.push(env.suppressAccelerators());
        if (!GESTURES_BLOCKED)
            lock.restores.push(env.disableSwipes());
        this._report(true);
        return true;
    }

    /** Every key stops at the overlay; only the counter sees it. */
    _onKey(key) {
        const lock = this._lock;
        if (!lock || this._phase !== 'locked')
            return true;
        const {count, unlocked} = lock.counter.press({
            isEscape: key.key === 'Escape',
            repeated: key.repeated === true,
            timeMs: key.timeMs,
        });
        lock.overlay.setProgress(count);
        if (unlocked)
            this.stop('escape');
        return true;
    }

    /** The surface closed by itself (the screen locked): the rest of the lock goes too. */
    _onSurfaceClosed(reason) {
        if (this._closing)
            return;
        this._finish(this._stopReason ?? reason);
    }

    _finish(reason) {
        const lock = this._lock;
        if (!lock)
            return;
        const env = this._env;
        this._lock = null;
        this._phase = 'idle';
        this._stopReason = null;
        this._cancelWait();
        if (lock.safetyId !== null)
            env.clearTimeout(lock.safetyId);
        if (lock.minuteId !== null)
            env.clearTimeout(lock.minuteId);
        for (const off of [...lock.offs, ...lock.restores]) {
            try {
                off();
            } catch (e) {
                console.warn(`Ubikit: cleaning mode cleanup failed: ${e.message}`);
            }
        }
        this._closing = true;
        try {
            try {
                lock.surface.close(reason);
            } finally {
                this._closing = false;
            }
            lock.overlay.destroy();
            this._report(false, reason);
            if (reason === 'timeout')
                env.osd('input-keyboard-symbolic', _('Cleaning mode ended on its own'));
        } finally {
            // Even when closing failed: a deferred language change must not wait for the next lock.
            this._becameIdle();
        }
    }

    /** Tells the owner, except while the extension is going away (destroy). */
    _becameIdle() {
        if (this._destroyed || !this._onIdle)
            return;
        try {
            this._onIdle();
        } catch (e) {
            console.warn(`Ubikit: cleaning mode idle handler failed: ${e.message}`);
        }
    }

    /** report_active, best effort: errors are ignored (§18). */
    _report(active, reason) {
        const args = active ? {active: true} : {active: false, reason};
        try {
            this._client?.invoke(FEATURE, 'report_active', args, {quiet: true})?.catch?.(() => {});
        } catch {
            // The lock is local; a daemon that is away changes nothing.
        }
    }
}
