// SPDX-License-Identifier: GPL-3.0-or-later
//! Paths and the bus the helper uses. Test overrides come from the
//! environment only in debug builds: a release binary running as root never
//! takes a path from its environment (Plan decision 7).

use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// A bus address instead of the system bus (tests).
    pub bus: Option<String>,
    /// Prefix for /sys reads (tests use a fixture tree).
    pub root: PathBuf,
    /// Where grants.json lives.
    pub state_dir: PathBuf,
    pub smartctl: PathBuf,
    /// Exit after this long without calls (D-Bus activation restarts it).
    pub idle_exit: Duration,
    /// Self-install target prefix (tests); "/" for real installs.
    pub install_root: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            bus: None,
            root: PathBuf::from("/"),
            state_dir: PathBuf::from("/var/lib/ubikit-helper"),
            smartctl: PathBuf::from("/usr/sbin/smartctl"),
            idle_exit: Duration::from_secs(60),
            install_root: PathBuf::from("/"),
        }
    }
}

impl Config {
    pub fn from_env() -> Config {
        let mut c = Config::default();
        if cfg!(debug_assertions) {
            let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
            c.bus = var("UBIKIT_HELPER_BUS");
            if let Some(v) = var("UBIKIT_HELPER_ROOT") {
                c.root = v.into();
            }
            if let Some(v) = var("UBIKIT_HELPER_STATE") {
                c.state_dir = v.into();
            }
            if let Some(v) = var("UBIKIT_HELPER_SMARTCTL") {
                c.smartctl = v.into();
            }
            if let Some(ms) = var("UBIKIT_HELPER_IDLE_MS").and_then(|v| v.parse().ok()) {
                c.idle_exit = Duration::from_millis(ms);
            }
            if let Some(v) = var("UBIKIT_HELPER_INSTALL_ROOT") {
                c.install_root = v.into();
            }
        }
        c
    }

    /// `root` joined with an absolute system path.
    pub fn sys(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches('/'))
    }
}
