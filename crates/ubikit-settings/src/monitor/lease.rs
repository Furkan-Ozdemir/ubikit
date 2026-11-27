// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings app's sampling lease: while the page is on screen, every
//! installed monitor whose readout is on is told to keep sampling
//! (`watch {client: "settings"}`, renewed every 5 s; the service stops after
//! 15 s without a renewal). The page needs live values for its preview.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gtk::prelude::*;
use serde_json::json;

use super::Ctx;
use crate::live;

/// Readout id → the feature and the need it keeps alive; the Rust twin of
/// `READOUT_NEEDS` in the extension's lease-model.js.
pub const READOUT_NEEDS: &[(&str, &str, &str)] = &[
    ("cpu", "monitor_cpu", "usage"),
    ("cpu-temperature", "monitor_cpu", "temperature"),
    ("gpu", "monitor_gpu", "usage"),
    ("gpu-temperature", "monitor_gpu", "temperature"),
    ("memory", "monitor_memory", "usage"),
    ("battery", "monitor_power", "battery"),
    ("battery-time", "monitor_power", "battery"),
    ("battery-temperature", "monitor_power", "battery"),
    ("peripheral-battery", "monitor_power", "peripherals"),
    ("network", "monitor_network", "rates"),
    ("disk-usage", "monitor_disk", "usage"),
    ("disk-activity", "monitor_disk", "activity"),
    ("connected-devices", "connected_devices", "devices"),
    ("power", "monitor_power", "power"),
];

/// The feature a readout needs, if the table knows the readout.
pub fn feature_of(readout: &str) -> Option<&'static str> {
    READOUT_NEEDS
        .iter()
        .find(|(id, _, _)| *id == readout)
        .map(|(_, feature, _)| *feature)
}

/// feature → sorted needs for the enabled readouts of installed features.
pub fn needs(
    readouts: &[String],
    installed: &BTreeSet<String>,
) -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut sets: BTreeMap<&'static str, BTreeSet<&'static str>> = BTreeMap::new();
    for readout in readouts {
        for (id, feature, need) in READOUT_NEEDS {
            if id == readout && installed.contains(*feature) {
                sets.entry(feature).or_default().insert(need);
            }
        }
    }
    sets.into_iter()
        .map(|(feature, set)| (feature, set.into_iter().collect()))
        .collect()
}

struct Lease {
    ctx: Rc<Ctx>,
    timer: RefCell<Option<glib::SourceId>>,
    /// Features that hold a lease of ours.
    held: RefCell<BTreeSet<&'static str>>,
}

/// Best effort: a failure only means the preview shows older values. A
/// timer sends these, so they never start a service the user quit (§28).
fn call(ctx: &Ctx, feature: &'static str, action: &'static str, args: serde_json::Value) {
    let proxy = ctx.proxy.clone();
    glib::spawn_future_local(async move {
        let _ = live::invoke_if_running(&proxy, feature, action, args).await;
    });
}

impl Lease {
    fn start(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        self.renew();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(5, move || match weak.upgrade() {
            Some(lease) => {
                lease.renew();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        *self.timer.borrow_mut() = Some(id);
    }

    fn renew(&self) {
        let wanted = needs(&self.ctx.prefs().readouts, &self.ctx.installed.borrow());
        let mut held = self.held.borrow_mut();
        for (feature, needs) in &wanted {
            call(
                &self.ctx,
                feature,
                "watch",
                json!({"client": "settings", "needs": needs}),
            );
        }
        for feature in held.iter().filter(|f| !wanted.contains_key(*f)) {
            call(&self.ctx, feature, "unwatch", json!({"client": "settings"}));
        }
        *held = wanted.keys().copied().collect();
    }

    fn stop(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        for feature in std::mem::take(&mut *self.held.borrow_mut()) {
            call(&self.ctx, feature, "unwatch", json!({"client": "settings"}));
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}

/// Keeps the lease while `root` is on screen.
pub fn attach(root: &impl IsA<gtk::Widget>, ctx: &Rc<Ctx>) {
    let lease = Rc::new(Lease {
        ctx: ctx.clone(),
        timer: RefCell::new(None),
        held: RefCell::new(BTreeSet::new()),
    });
    let on_map = lease.clone();
    root.connect_map(move |_| on_map.start());
    let on_unmap = lease.clone();
    root.connect_unmap(move |_| on_unmap.stop());
    let on_destroy = lease.clone();
    root.connect_destroy(move |_| on_destroy.stop());
    if root.is_mapped() {
        lease.start();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lease_never_starts_the_service() {
        // Spelled apart so this test does not match itself.
        let source = include_str!("lease.rs");
        assert!(!source.contains(concat!("live::", "invoke(")));
        assert!(source.contains(concat!("live::", "invoke_if_running(")));
    }

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn needs_cover_enabled_readouts_of_installed_features() {
        let readouts = ["cpu", "cpu-temperature", "power"].map(String::from);
        let wanted = needs(&readouts, &set(&["monitor_cpu"]));
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted["monitor_cpu"], ["temperature", "usage"]);
    }

    #[test]
    fn readouts_share_a_need_and_unknown_ones_are_ignored() {
        let readouts = ["battery", "battery-time", "fan-speed", "power"].map(String::from);
        let wanted = needs(&readouts, &set(&["monitor_power", "connected_devices"]));
        assert_eq!(wanted["monitor_power"], ["battery", "power"]);
        assert!(!wanted.contains_key("connected_devices"));
        assert!(needs(&[], &set(&["monitor_power"])).is_empty());
    }

    #[test]
    fn every_readout_has_a_feature() {
        for id in ubikit_core::monitor::prefs::READOUTS {
            assert!(feature_of(id).is_some(), "{id}");
        }
        assert_eq!(
            READOUT_NEEDS.len(),
            ubikit_core::monitor::prefs::READOUTS.len()
        );
    }
}
