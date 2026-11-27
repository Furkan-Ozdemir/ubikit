// SPDX-License-Identifier: GPL-3.0-or-later
//! Cleaning mode (`cleaning_mode`, Phase 6 spec §9) constants shared with the
//! extension.
//!
//! The prototype gate results (spec §4.1 G1, §4.2 G2) are mirrored here from
//! `extension/ubikit@furkan.github.io/cleaning/capabilities.js`; the two must
//! hold the same values.

use crate::catalog;
use crate::settings::{
    get_bool, get_u32, SettingsBackend, CM_AUTO_UNLOCK_MINUTES, CM_KEEP_SCREEN_VISIBLE,
    CM_SHOW_IN_PANEL,
};

/// G1: the modal grab with `Shell.ActionMode.NONE` also stops the volume,
/// brightness and media keys, so no "media keys still work" note is shown.
pub const MEDIA_KEYS_BLOCKED: bool = true;

/// G2 (spec §4.2): the overlay also blocks clicks while the screen stays
/// visible, so the "keep the screen visible" option is offered.
pub const VISIBLE_MODE: bool = true;

/// Escape presses that unlock the keyboard (spec §9.4).
pub const UNLOCK_PRESSES: u32 = 5;
/// Longest gap between two counted Escape presses (spec §9.4).
pub const PRESS_WINDOW_MS: u64 = 6000;
/// Longest wait for held mouse buttons to be released (spec §9.2).
pub const RELEASE_WAIT_MS: u64 = 5000;
/// Allowed `auto-unlock-minutes` values (spec §11.3, D13).
pub const AUTO_UNLOCK_RANGE: std::ops::RangeInclusive<u32> = 1..=60;
/// `auto-unlock-minutes` used when the stored value is out of range.
pub const AUTO_UNLOCK_DEFAULT: u32 = 5;
/// Every reason the extension may report for the end of a lock (§13.3).
pub const END_REASONS: [&str; 7] = [
    "button",
    "escape",
    "timeout",
    "locked",
    "session",
    "disabled",
    "grab_failed",
];

/// The cleaning mode preferences as the extension should apply them.
#[derive(Clone, Debug, PartialEq)]
pub struct CleaningPrefs {
    /// Only true when the G2 gate passed (`VISIBLE_MODE`).
    pub keep_screen_visible: bool,
    pub auto_unlock_minutes: u32,
    pub show_in_panel: bool,
}

impl CleaningPrefs {
    /// Reads the keys; an out-of-range `auto-unlock-minutes` reads as
    /// `AUTO_UNLOCK_DEFAULT` and is not rewritten (spec §11.5).
    pub fn read(b: &dyn SettingsBackend) -> CleaningPrefs {
        let id = catalog::schema_id("cleaning_mode");
        let keep = get_bool(b, &id, CM_KEEP_SCREEN_VISIBLE).unwrap_or(false);
        let minutes = get_u32(b, &id, CM_AUTO_UNLOCK_MINUTES)
            .filter(|m| AUTO_UNLOCK_RANGE.contains(m))
            .unwrap_or(AUTO_UNLOCK_DEFAULT);
        CleaningPrefs {
            keep_screen_visible: VISIBLE_MODE && keep,
            auto_unlock_minutes: minutes,
            show_in_panel: get_bool(b, &id, CM_SHOW_IN_PANEL).unwrap_or(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MemoryBackend, SettingValue};

    #[derive(serde::Deserialize)]
    struct Vector {
        constants: serde_json::Value,
        capabilities: serde_json::Value,
    }

    #[test]
    fn constants_match_the_shared_vector() {
        let v: Vector = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/cleaning-unlock.json"
        )))
        .unwrap();
        assert_eq!(v.constants["UNLOCK_PRESSES"], UNLOCK_PRESSES);
        assert_eq!(v.constants["PRESS_WINDOW_MS"], PRESS_WINDOW_MS);
        assert_eq!(v.constants["RELEASE_WAIT_MS"], RELEASE_WAIT_MS);
        assert_eq!(v.constants["AUTO_UNLOCK_MIN"], *AUTO_UNLOCK_RANGE.start());
        assert_eq!(v.constants["AUTO_UNLOCK_MAX"], *AUTO_UNLOCK_RANGE.end());
        assert_eq!(v.constants["AUTO_UNLOCK_DEFAULT"], AUTO_UNLOCK_DEFAULT);
        assert_eq!(v.capabilities["MEDIA_KEYS_BLOCKED"], MEDIA_KEYS_BLOCKED);
        assert_eq!(v.capabilities["VISIBLE_MODE"], VISIBLE_MODE);
    }

    #[test]
    fn prefs_clamp_minutes_and_follow_the_g2_result() {
        let mut b = MemoryBackend::with_defaults();
        let id = catalog::schema_id("cleaning_mode");
        assert_eq!(CleaningPrefs::read(&b).auto_unlock_minutes, 5);
        for raw in [0, 99] {
            b.set(&id, CM_AUTO_UNLOCK_MINUTES, SettingValue::U32(raw))
                .unwrap();
            assert_eq!(CleaningPrefs::read(&b).auto_unlock_minutes, 5, "{raw}");
        }
        b.set(&id, CM_AUTO_UNLOCK_MINUTES, SettingValue::U32(60))
            .unwrap();
        b.set(&id, CM_KEEP_SCREEN_VISIBLE, SettingValue::Bool(true))
            .unwrap();
        let p = CleaningPrefs::read(&b);
        assert_eq!(
            (p.auto_unlock_minutes, p.keep_screen_visible),
            (60, VISIBLE_MODE)
        );
    }
}
