// SPDX-License-Identifier: GPL-3.0-or-later
//! Clipboard history preferences read from settings (§13.1, §13.6).

use crate::catalog::schema_id;
use crate::clipboard::paste_rules::app_key;
use crate::clipboard::{DEFAULT_LIMIT, LIMIT_CHOICES};
use crate::settings::{
    get_bool, get_str_list, get_u32, SettingsBackend, CH_AUTO_CLEAR_DELAY,
    CH_AUTO_CLEAR_DELAY_SECONDS, CH_AUTO_CLEAR_ON_LOCK, CH_AUTO_CLEAR_ON_SCREEN_OFF,
    CH_AUTO_CLEAR_ON_SLEEP, CH_IGNORED_APPS, CH_INCLUDE_IMAGES_FILES, CH_LIMIT, CH_QUICK_PREVIEW,
    CH_SAVE_HISTORY, CH_SHORTCUT, CH_SHORTCUT_ENABLED, CH_SHOW_IN_PANEL, CH_SKIP_SENSITIVE,
    CH_TOPBAR_PREVIEW, CH_TOPBAR_PREVIEW_LENGTH, CH_WINDOW_HEIGHT, CH_WINDOW_WIDTH,
};

pub const DEFAULT_WINDOW: (u32, u32) = (560, 420);
pub const MIN_WINDOW: (u32, u32) = (560, 300);
pub const MAX_WINDOW: u32 = 4096;
pub const MAX_APP_LIST: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoClearPrefs {
    pub delay: bool,
    pub seconds: u32,
    pub sleep: bool,
    pub screen_off: bool,
    pub lock: bool,
}

impl AutoClearPrefs {
    pub fn any(&self) -> bool {
        self.delay || self.sleep || self.screen_off || self.lock
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryPrefs {
    pub save_history: bool,
    pub limit: u32,
    pub skip_sensitive: bool,
    pub include_images_files: bool,
    pub ignored_apps: Vec<String>,
    pub shortcut_enabled: bool,
    pub shortcut: Vec<String>,
    pub quick_preview: bool,
    /// Stored size; 0 means the default (see `effective_window`).
    pub window: (u32, u32),
    pub topbar_preview: bool,
    pub topbar_preview_length: u32,
    pub show_in_panel: bool,
    pub auto_clear: AutoClearPrefs,
}

/// App keys: normalized, non-empty, unique, at most 256 (§13.1).
pub fn clean_app_list(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in raw.iter().map(|a| app_key(a)) {
        if !key.is_empty() && !out.contains(&key) && out.len() < MAX_APP_LIST {
            out.push(key);
        }
    }
    out
}

fn window_side(value: u32, min: u32) -> u32 {
    if value == 0 || (min..=MAX_WINDOW).contains(&value) {
        value
    } else {
        0
    }
}

impl HistoryPrefs {
    /// Phase 2 §5.3: values outside the rules read as defaults; keys are
    /// never rewritten.
    pub fn read(b: &dyn SettingsBackend) -> HistoryPrefs {
        let s = schema_id("clipboard_history");
        let flag = |key: &str, default: bool| get_bool(b, &s, key).unwrap_or(default);
        let number = |key: &str, default: u32| get_u32(b, &s, key).unwrap_or(default);
        let limit = number(CH_LIMIT, DEFAULT_LIMIT);
        HistoryPrefs {
            save_history: flag(CH_SAVE_HISTORY, true),
            limit: if LIMIT_CHOICES.contains(&limit) {
                limit
            } else {
                DEFAULT_LIMIT
            },
            skip_sensitive: flag(CH_SKIP_SENSITIVE, true),
            include_images_files: flag(CH_INCLUDE_IMAGES_FILES, true),
            ignored_apps: clean_app_list(&get_str_list(b, &s, CH_IGNORED_APPS).unwrap_or_default()),
            shortcut_enabled: flag(CH_SHORTCUT_ENABLED, true),
            shortcut: get_str_list(b, &s, CH_SHORTCUT).unwrap_or_else(|| vec!["<Super>v".into()]),
            quick_preview: flag(CH_QUICK_PREVIEW, false),
            window: (
                window_side(number(CH_WINDOW_WIDTH, 0), MIN_WINDOW.0),
                window_side(number(CH_WINDOW_HEIGHT, 0), MIN_WINDOW.1),
            ),
            topbar_preview: flag(CH_TOPBAR_PREVIEW, false),
            topbar_preview_length: number(CH_TOPBAR_PREVIEW_LENGTH, 20).clamp(5, 50),
            show_in_panel: flag(CH_SHOW_IN_PANEL, true),
            auto_clear: AutoClearPrefs {
                delay: flag(CH_AUTO_CLEAR_DELAY, false),
                seconds: number(CH_AUTO_CLEAR_DELAY_SECONDS, 20).clamp(5, 3600),
                sleep: flag(CH_AUTO_CLEAR_ON_SLEEP, false),
                screen_off: flag(CH_AUTO_CLEAR_ON_SCREEN_OFF, false),
                lock: flag(CH_AUTO_CLEAR_ON_LOCK, false),
            },
        }
    }

    /// The quick window size in logical pixels (0 → 560 × 420).
    pub fn effective_window(&self) -> (u32, u32) {
        (
            if self.window.0 == 0 {
                DEFAULT_WINDOW.0
            } else {
                self.window.0
            },
            if self.window.1 == 0 {
                DEFAULT_WINDOW.1
            } else {
                self.window.1
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MemoryBackend, SettingValue, SettingsBackend};

    fn set(b: &mut MemoryBackend, key: &str, value: SettingValue) {
        b.set(&schema_id("clipboard_history"), key, value).unwrap();
    }

    #[test]
    fn defaults_follow_the_spec() {
        let p = HistoryPrefs::read(&MemoryBackend::with_defaults());
        assert!(p.save_history && p.skip_sensitive && p.include_images_files);
        assert_eq!(p.limit, 50);
        assert!(p.ignored_apps.is_empty());
        assert!(p.shortcut_enabled);
        assert_eq!(p.shortcut, vec!["<Super>v"]);
        assert!(!p.quick_preview);
        assert_eq!(p.window, (0, 0));
        assert_eq!(p.effective_window(), (560, 420));
        assert!(!p.topbar_preview);
        assert_eq!(p.topbar_preview_length, 20);
        assert!(p.show_in_panel);
        assert_eq!(
            p.auto_clear,
            AutoClearPrefs {
                delay: false,
                seconds: 20,
                sleep: false,
                screen_off: false,
                lock: false
            }
        );
    }

    #[test]
    fn values_outside_the_rules_fall_back() {
        let mut b = MemoryBackend::with_defaults();
        set(&mut b, CH_LIMIT, SettingValue::U32(7));
        set(&mut b, CH_WINDOW_WIDTH, SettingValue::U32(400));
        set(&mut b, CH_WINDOW_HEIGHT, SettingValue::U32(5000));
        set(&mut b, CH_TOPBAR_PREVIEW_LENGTH, SettingValue::U32(80));
        set(&mut b, CH_AUTO_CLEAR_DELAY_SECONDS, SettingValue::U32(1));
        let p = HistoryPrefs::read(&b);
        assert_eq!(p.limit, 50);
        assert_eq!(p.window, (0, 0));
        assert_eq!(p.topbar_preview_length, 50);
        assert_eq!(p.auto_clear.seconds, 5);
        set(&mut b, CH_LIMIT, SettingValue::U32(0));
        set(&mut b, CH_WINDOW_WIDTH, SettingValue::U32(800));
        set(&mut b, CH_WINDOW_HEIGHT, SettingValue::U32(300));
        let p = HistoryPrefs::read(&b);
        assert_eq!(p.limit, 0);
        assert_eq!(p.window, (800, 300));
        assert_eq!(p.effective_window(), (800, 300));
    }

    #[test]
    fn ignored_apps_are_cleaned() {
        let mut b = MemoryBackend::with_defaults();
        let mut raw: Vec<String> = vec![
            " Org.KeePassXC.KeePassXC.desktop ".into(),
            "org.keepassxc.keepassxc".into(),
            "".into(),
        ];
        raw.extend((0..300).map(|i| format!("app{i}")));
        set(&mut b, CH_IGNORED_APPS, SettingValue::StrList(raw));
        let p = HistoryPrefs::read(&b);
        assert_eq!(p.ignored_apps[0], "org.keepassxc.keepassxc");
        assert_eq!(p.ignored_apps.len(), 256);
        assert_eq!(p.ignored_apps[1], "app0");
    }
}
