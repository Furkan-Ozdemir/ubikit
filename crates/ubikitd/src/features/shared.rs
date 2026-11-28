// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app management features share (D51): a small read-only state one
//! feature writes and others read, and the dependencies every one of them
//! takes.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use serde::Serialize;
use serde_json::{json, Value};
use ubikit_core::packages::snapd::{SnapWrites, SNAP_WRITES};

use super::app_index::AppIndex;
use super::blocking::Blocking;
use crate::desktop::{Desktop, Post};
use crate::metrics::hub::MetricsHub;
use crate::metrics::Spawner;

/// The last update check's targets (`app_updates` writes them,
/// `package_manager` reads them instead of asking the stores again) and a
/// counter every feature that changed packages bumps, so the others refresh
/// their caches.
#[derive(Default)]
pub struct SharedFacts {
    /// Package ref → the version an update would bring.
    updates: RefCell<BTreeMap<String, String>>,
    packages_changed: Cell<u64>,
}

impl SharedFacts {
    /// Replaces the targets with those of the latest check.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    pub fn set_updates(&self, by_ref: BTreeMap<String, String>) {
        *self.updates.borrow_mut() = by_ref;
    }

    #[cfg_attr(not(test), allow(dead_code))] // used by Task 29
    pub fn update_for(&self, r: &str) -> Option<String> {
        self.updates.borrow().get(r).cloned()
    }

    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    pub fn bump_packages(&self) {
        self.packages_changed
            .set(self.packages_changed.get().wrapping_add(1));
    }

    #[cfg_attr(not(test), allow(dead_code))] // used by Task 29
    pub fn packages_changed(&self) -> u64 {
        self.packages_changed.get()
    }
}

/// The ports and context of the app management features.
#[derive(Clone)]
pub struct MgmtDeps {
    pub desktop: Rc<Desktop>,
    pub hub: Rc<MetricsHub>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    pub facts: Rc<SharedFacts>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 29
    pub blocking: Rc<dyn Blocking>,
    pub spawner: Rc<dyn Spawner>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 32
    pub home: PathBuf,
    /// `${XDG_STATE_HOME:-~/.local/state}/ubikit`; `None` without a home.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    pub state_dir: Option<PathBuf>,
    pub own_pid: u32,
    pub own_uid: u32,
    /// The desktop app index (§6.4), one for every feature.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    pub apps: Rc<AppIndex>,
}

/// Which backends this machine has (§15.1 `env`); a missing one is hidden
/// on every surface (D19).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Env {
    pub packagekit: bool,
    pub snapd: bool,
    pub flatpak: bool,
    pub system_monitor: bool,
    pub snap_writes: &'static str,
}

impl Env {
    /// What can be known without waiting: the System Monitor binary and
    /// the snap write mode (the package backends come with `probe_env`).
    pub fn quick(desktop: &Desktop) -> Env {
        Env {
            system_monitor: desktop.env.system_monitor(),
            snap_writes: SNAP_WRITES.as_str(),
            ..Env::default()
        }
    }

    /// The `env` of an `_env {gen, env}` post.
    pub fn from_json(v: &Value) -> Env {
        let flag = |k: &str| v[k].as_bool().unwrap_or(false);
        let interactive = SnapWrites::Interactive.as_str();
        Env {
            packagekit: flag("packagekit"),
            snapd: flag("snapd"),
            flatpak: flag("flatpak"),
            system_monitor: flag("system_monitor"),
            snap_writes: if v["snap_writes"] == interactive {
                interactive
            } else {
                SnapWrites::AppCenter.as_str()
            },
        }
    }
}

/// Asks every backend whether it is there.
pub async fn probe_env(desktop: &Desktop) -> Env {
    Env {
        packagekit: desktop.apt.available().await,
        snapd: desktop.snaps.available().await,
        flatpak: desktop.flatpaks.probe(),
        system_monitor: desktop.env.system_monitor(),
        snap_writes: SNAP_WRITES.as_str(),
    }
}

/// Probes the backends on `deps.spawner` and posts `_env {gen, env}`.
pub fn spawn_env_probe(deps: &MgmtDeps, post: Rc<dyn Post>, gen: u64) {
    let desktop = deps.desktop.clone();
    deps.spawner.spawn(Box::pin(async move {
        let env = probe_env(&desktop).await;
        post.post("_env", json!({"gen": gen, "env": env}));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_keep_update_targets_and_count_package_changes() {
        let facts = SharedFacts::default();
        assert_eq!(facts.update_for("apt:firefox"), None);
        assert_eq!(facts.packages_changed(), 0);
        facts.set_updates(BTreeMap::from([(
            "apt:firefox".to_string(),
            "133.0".to_string(),
        )]));
        assert_eq!(facts.update_for("apt:firefox"), Some("133.0".to_string()));
        facts.set_updates(BTreeMap::from([(
            "snap:code".to_string(),
            "1.95".to_string(),
        )]));
        assert_eq!(
            facts.update_for("apt:firefox"),
            None,
            "a new check replaces the old"
        );
        facts.bump_packages();
        facts.bump_packages();
        assert_eq!(facts.packages_changed(), 2);
    }

    #[test]
    fn env_probes_every_backend_and_round_trips() {
        use crate::desktop::fake::FakeDesktop;
        use futures_executor::block_on;
        let fake = FakeDesktop::new();
        let desktop = Desktop::fake(&fake);
        // The acceptance machine: apt and snapd, no Flatpak, System Monitor.
        let env = block_on(probe_env(&desktop));
        assert_eq!(
            env,
            Env {
                packagekit: true,
                snapd: true,
                flatpak: false,
                system_monitor: true,
                snap_writes: "app_center",
            }
        );
        let v = serde_json::to_value(&env).unwrap();
        assert_eq!(
            v,
            json!({"packagekit": true, "snapd": true, "flatpak": false,
                   "system_monitor": true, "snap_writes": "app_center"})
        );
        assert_eq!(Env::from_json(&v), env);
        assert_eq!(Env::from_json(&json!({})).snap_writes, "app_center");
        fake.apply(&json!({"op": "desk_env", "system_monitor": false}))
            .unwrap();
        let quick = Env::quick(&desktop);
        assert!(!quick.system_monitor && !quick.packagekit);
        assert_eq!(quick.snap_writes, "app_center");
    }
}
