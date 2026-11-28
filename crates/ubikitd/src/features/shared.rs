// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app management features share (D51): a small read-only state one
//! feature writes and others read, and the dependencies every one of them
//! takes.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use super::blocking::Blocking;
use crate::desktop::Desktop;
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
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
#[derive(Clone)]
pub struct MgmtDeps {
    pub desktop: Rc<Desktop>,
    pub hub: Rc<MetricsHub>,
    pub facts: Rc<SharedFacts>,
    pub blocking: Rc<dyn Blocking>,
    pub spawner: Rc<dyn Spawner>,
    pub home: PathBuf,
    /// `${XDG_STATE_HOME:-~/.local/state}/ubikit`; `None` without a home.
    pub state_dir: Option<PathBuf>,
    pub own_pid: u32,
    pub own_uid: u32,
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
}
