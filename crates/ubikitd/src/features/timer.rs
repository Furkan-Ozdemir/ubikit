// SPDX-License-Identifier: GPL-3.0-or-later
//! Timers that report back to a feature through the daemon's message loop.

use std::time::Duration;

use serde_json::json;

use crate::app::Msg;

/// Delivers `action {"token": token}` back to one feature after `after`.
/// Features ignore stale tokens (Keep Awake pattern).
pub trait Scheduler {
    fn schedule(&self, after: Duration, action: &'static str, token: u64);
}

pub struct GlibScheduler {
    tx: async_channel::Sender<Msg>,
    feature: &'static str,
}

impl GlibScheduler {
    pub fn new(tx: async_channel::Sender<Msg>, feature: &'static str) -> Self {
        GlibScheduler { tx, feature }
    }
}

impl Scheduler for GlibScheduler {
    fn schedule(&self, after: Duration, action: &'static str, token: u64) {
        let tx = self.tx.clone();
        let feature = self.feature;
        glib::spawn_future_local(async move {
            glib::timeout_future(after).await;
            let _ = tx
                .send(Msg::Internal {
                    feature,
                    action,
                    args: json!({ "token": token }),
                })
                .await;
        });
    }
}

/// A one-shot callback timer (the audio hub's coalescing delay).
pub trait Timer {
    fn after(&self, delay: Duration, f: Box<dyn FnOnce()>);
}

#[allow(dead_code)] // constructed in Task 11
pub struct GlibTimer;

impl Timer for GlibTimer {
    fn after(&self, delay: Duration, f: Box<dyn FnOnce()>) {
        glib::timeout_add_local_once(delay, f);
    }
}

/// Collects callbacks; tests fire them by hand (no GLib main loop needed).
#[cfg(test)]
#[derive(Default)]
pub struct ManualTimer {
    pending: std::cell::RefCell<Vec<Box<dyn FnOnce()>>>,
}

#[cfg(test)]
impl ManualTimer {
    pub fn fire_all(&self) {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for f in pending {
            f();
        }
    }

    pub fn armed(&self) -> usize {
        self.pending.borrow().len()
    }
}

#[cfg(test)]
impl Timer for ManualTimer {
    fn after(&self, _delay: Duration, f: Box<dyn FnOnce()>) {
        self.pending.borrow_mut().push(f);
    }
}
