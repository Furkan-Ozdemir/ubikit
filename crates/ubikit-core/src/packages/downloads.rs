// SPDX-License-Identifier: GPL-3.0-or-later
//! Which new files in Downloads to ask about, and when they are complete (spec §12.2).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::kind_for_name;

/// Browser and download manager temporary suffixes. `kind_for_name` already
/// refuses these names; what really guards a partial file is `size > 0` plus
/// the 2 s `Stability` wait. The list documents the names we expect.
const PARTIAL_SUFFIXES: [&str; 5] = [".crdownload", ".part", ".partial", ".download", ".tmp"];
/// A changed file is looked at again after this long (§12.2)…
pub const STEP_MS: u64 = 2000;
/// …for at most this long.
pub const LIMIT_MS: u64 = 600_000;

pub fn is_candidate(name: &str, size: u64, is_regular: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    is_regular
        && size > 0
        && !name.starts_with('.')
        && !PARTIAL_SUFFIXES.iter().any(|s| lower.ends_with(s))
        && kind_for_name(name).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StabilityVerdict {
    Stable,
    /// Look again after this many milliseconds.
    Wait(u64),
    GiveUp,
}

/// A download is complete when its size and mtime stay the same for 2 s.
#[derive(Clone, Debug)]
pub struct Stability {
    size: u64,
    mtime: i64,
    since_ms: u64,
    start_ms: u64,
}

impl Stability {
    pub fn new(size: u64, mtime: i64, now_ms: u64) -> Stability {
        Stability {
            size,
            mtime,
            since_ms: now_ms,
            start_ms: now_ms,
        }
    }

    pub fn observe(&mut self, size: u64, mtime: i64, now_ms: u64) -> StabilityVerdict {
        let unchanged = size == self.size && mtime == self.mtime;
        let quiet = now_ms.saturating_sub(self.since_ms);
        if unchanged && quiet >= STEP_MS {
            return StabilityVerdict::Stable;
        }
        if now_ms.saturating_sub(self.start_ms) >= LIMIT_MS {
            return StabilityVerdict::GiveUp;
        }
        if !unchanged {
            self.size = size;
            self.mtime = mtime;
            self.since_ms = now_ms;
            return StabilityVerdict::Wait(STEP_MS);
        }
        StabilityVerdict::Wait(STEP_MS - quiet)
    }
}

/// `(path, size, mtime)` already asked about in this session.
#[derive(Default, Debug)]
pub struct Seen(HashSet<(PathBuf, u64, i64)>);

impl Seen {
    pub fn first_time(&mut self, path: &Path, size: u64, mtime: i64) -> bool {
        self.0.insert((path.to_path_buf(), size, mtime))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn candidates_are_finished_packages() {
        assert!(is_candidate("x_1.0_amd64.deb", 10, true));
        assert!(is_candidate("Tool.AppImage", 10, true));
        assert!(!is_candidate("x.deb", 0, true));
        assert!(!is_candidate("x.deb", 10, false));
        assert!(!is_candidate(".x.deb", 10, true));
        assert!(!is_candidate("x.deb.crdownload", 10, true));
        assert!(!is_candidate("x.deb.part", 10, true));
        assert!(!is_candidate("x.AppImage.partial", 10, true));
        assert!(!is_candidate("x.deb.download", 10, true));
        assert!(!is_candidate("x.deb.tmp", 10, true));
        assert!(!is_candidate("x.zip", 10, true));
    }

    #[test]
    fn stable_after_two_unchanged_seconds() {
        let mut s = Stability::new(100, 1, 0);
        assert_eq!(s.observe(100, 1, 500), StabilityVerdict::Wait(1500));
        assert_eq!(s.observe(100, 1, 2000), StabilityVerdict::Stable);
    }

    #[test]
    fn growth_restarts_the_wait() {
        let mut s = Stability::new(100, 1, 0);
        assert_eq!(s.observe(200, 2, 2000), StabilityVerdict::Wait(2000));
        assert_eq!(s.observe(300, 3, 4000), StabilityVerdict::Wait(2000));
        assert_eq!(s.observe(300, 3, 6000), StabilityVerdict::Stable);
    }

    #[test]
    fn gives_up_after_ten_minutes() {
        let mut s = Stability::new(1, 1, 0);
        let mut now = 0;
        let mut size = 1;
        loop {
            now += 2000;
            size += 1;
            match s.observe(size, size as i64, now) {
                StabilityVerdict::Wait(_) => assert!(now < 600_000),
                StabilityVerdict::GiveUp => break,
                StabilityVerdict::Stable => panic!("a growing file is never stable"),
            }
        }
        assert_eq!(now, 600_000);
    }

    #[test]
    fn each_version_of_a_file_is_asked_once() {
        let mut seen = Seen::default();
        assert!(seen.first_time(Path::new("/d/x.deb"), 10, 1));
        assert!(!seen.first_time(Path::new("/d/x.deb"), 10, 1));
        assert!(seen.first_time(Path::new("/d/x.deb"), 11, 2));
        assert!(seen.first_time(Path::new("/d/y.deb"), 10, 1));
    }
}
