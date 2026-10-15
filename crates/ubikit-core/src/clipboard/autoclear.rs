// SPDX-License-Identifier: GPL-3.0-or-later
//! Auto-clear state machine on the wall clock (§7.7).

use crate::clipboard::prefs::AutoClearPrefs;

/// Vorssaint `ClipboardAutoClearService` on the wall clock (§7.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoClear {
    /// UNIX seconds of the last clipboard change (any record, skips too).
    pub last_change: f64,
    pub last_clear: Option<f64>,
    pub changed_since_clear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Delay,
    Sleep,
    ScreenOff,
    Lock,
    Resume,
}

impl AutoClear {
    /// What is on the clipboard at start gets a full delay; an immediate
    /// trigger may clear it (it was never cleared).
    pub fn new(now: f64) -> Self {
        AutoClear {
            last_change: now,
            last_clear: None,
            changed_since_clear: true,
        }
    }

    pub fn on_change(&mut self, now: f64) {
        self.last_change = now;
        self.changed_since_clear = true;
    }

    /// When the one-shot delay timer should fire, if it should run.
    pub fn deadline(&self, prefs: &AutoClearPrefs) -> Option<f64> {
        (prefs.delay && self.changed_since_clear)
            .then(|| self.last_change + f64::from(prefs.seconds))
    }

    /// Whether `t` at `now` clears the clipboard. Waking up re-checks the
    /// delay against the wall clock; nothing repeats without a new copy.
    pub fn on_trigger(&mut self, t: Trigger, now: f64, prefs: &AutoClearPrefs) -> bool {
        if !self.changed_since_clear {
            return false;
        }
        match t {
            Trigger::Delay | Trigger::Resume => self.deadline(prefs).is_some_and(|d| now >= d),
            Trigger::Sleep => prefs.sleep,
            Trigger::ScreenOff => prefs.screen_off,
            Trigger::Lock => prefs.lock,
        }
    }

    pub fn cleared(&mut self, now: f64) {
        self.last_clear = Some(now);
        self.changed_since_clear = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs(delay: bool, sleep: bool, screen_off: bool, lock: bool) -> AutoClearPrefs {
        AutoClearPrefs {
            delay,
            seconds: 20,
            sleep,
            screen_off,
            lock,
        }
    }

    #[test]
    fn the_delay_runs_on_the_wall_clock_from_the_last_change() {
        let p = prefs(true, false, false, false);
        let mut a = AutoClear::new(100.0);
        assert_eq!(
            a.deadline(&p),
            Some(120.0),
            "content at start gets a full delay"
        );
        a.on_change(110.0);
        assert_eq!(a.deadline(&p), Some(130.0));
        assert!(!a.on_trigger(Trigger::Delay, 129.9, &p));
        assert!(a.on_trigger(Trigger::Delay, 130.0, &p));
        a.cleared(130.0);
        assert_eq!(a.last_clear, Some(130.0));
        assert_eq!(a.deadline(&p), None, "nothing new to clear");
        assert!(!a.on_trigger(Trigger::Delay, 500.0, &p));
        assert_eq!(a.deadline(&prefs(false, false, false, false)), None);
    }

    #[test]
    fn waking_up_after_the_deadline_clears_at_once() {
        let p = prefs(true, false, false, false);
        let mut a = AutoClear::new(0.0);
        a.on_change(10.0);
        // Slept from 15 to 3600: the timer never fired.
        assert!(a.on_trigger(Trigger::Resume, 3600.0, &p));
        let mut b = AutoClear::new(0.0);
        b.on_change(10.0);
        assert!(!b.on_trigger(Trigger::Resume, 25.0, &p), "not due yet");
    }

    #[test]
    fn immediate_triggers_need_their_switch_and_a_new_copy() {
        let p = prefs(false, true, true, true);
        let mut a = AutoClear::new(0.0);
        for t in [Trigger::Sleep, Trigger::ScreenOff, Trigger::Lock] {
            assert!(a.on_trigger(t, 1.0, &p), "{t:?}");
        }
        a.cleared(1.0);
        assert!(
            !a.on_trigger(Trigger::Lock, 2.0, &p),
            "no copy since the last clear"
        );
        a.on_change(3.0);
        assert!(a.on_trigger(Trigger::Lock, 4.0, &p));
        let off = prefs(false, false, false, false);
        assert!(!a.on_trigger(Trigger::Sleep, 5.0, &off));
        assert!(!a.on_trigger(Trigger::ScreenOff, 5.0, &off));
        assert!(!a.on_trigger(Trigger::Lock, 5.0, &off));
        assert!(!a.on_trigger(Trigger::Resume, 5.0, &off));
    }
}
