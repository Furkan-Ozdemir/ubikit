// SPDX-License-Identifier: GPL-3.0-or-later
//! Shelf preferences (spec §13.4), cleaned like the other list settings.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::catalog::schema_id;
use crate::clipboard::paste_rules::app_key;
use crate::settings::{
    get_bool, get_str, get_str_list, str_choices, SettingsBackend, SH_CLEAR_ON_CLOSE,
    SH_CLOSE_AFTER_DROP, SH_DROP_ZONE, SH_DROP_ZONE_PLACEMENT, SH_EXCLUDED_APPS,
    SH_REMOVE_AFTER_DROP, SH_SHAKE_TO_OPEN, SH_SHORTCUT, SH_SHORTCUT_ENABLED,
};

pub const MAX_EXCLUDED: usize = 256;
const DEFAULT_PLACEMENT: &str = "indicator";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfPrefs {
    pub shortcut_enabled: bool,
    pub shortcut: Vec<String>,
    pub shake_to_open: bool,
    pub drop_zone: bool,
    pub drop_zone_placement: String,
    pub excluded_apps: Vec<String>,
    pub remove_after_drop: bool,
    pub close_after_drop: bool,
    pub clear_on_close: bool,
}

/// App keys: normalized, non-empty, unique, at most 256 (the `ignored-apps` rule).
pub fn clean_apps(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in raw.iter().map(|r| app_key(r)) {
        if out.len() == MAX_EXCLUDED {
            break;
        }
        if !key.is_empty() && !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

static WARNED: AtomicBool = AtomicBool::new(false);

impl ShelfPrefs {
    /// Values outside the allowed set fall back to the default; the key is
    /// not rewritten; one warning per process (Aşama 2 §5.3).
    pub fn read(b: &dyn SettingsBackend) -> ShelfPrefs {
        let s = schema_id("shelf");
        let flag = |key: &str, default: bool| get_bool(b, &s, key).unwrap_or(default);
        let raw_placement = get_str(b, &s, SH_DROP_ZONE_PLACEMENT).unwrap_or_default();
        let allowed = str_choices(&s, SH_DROP_ZONE_PLACEMENT).unwrap_or(&[]);
        let placement = if allowed.contains(&raw_placement.as_str()) {
            raw_placement
        } else {
            if !WARNED.swap(true, Ordering::Relaxed) {
                tracing::warn!("shelf drop-zone-placement {raw_placement:?} is not allowed; using {DEFAULT_PLACEMENT}");
            }
            DEFAULT_PLACEMENT.to_string()
        };
        ShelfPrefs {
            shortcut_enabled: flag(SH_SHORTCUT_ENABLED, true),
            shortcut: get_str_list(b, &s, SH_SHORTCUT).unwrap_or_default(),
            shake_to_open: flag(SH_SHAKE_TO_OPEN, true),
            drop_zone: flag(SH_DROP_ZONE, true),
            drop_zone_placement: placement,
            excluded_apps: clean_apps(&get_str_list(b, &s, SH_EXCLUDED_APPS).unwrap_or_default()),
            remove_after_drop: flag(SH_REMOVE_AFTER_DROP, true),
            close_after_drop: flag(SH_CLOSE_AFTER_DROP, false),
            clear_on_close: flag(SH_CLEAR_ON_CLOSE, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::schema_id;
    use crate::settings::{MemoryBackend, SettingValue, SettingsBackend};

    #[test]
    fn defaults() {
        let p = ShelfPrefs::read(&MemoryBackend::with_defaults());
        assert_eq!(
            p,
            ShelfPrefs {
                shortcut_enabled: true,
                shortcut: vec!["<Control><Alt><Super>d".into()],
                shake_to_open: true,
                drop_zone: true,
                drop_zone_placement: "indicator".into(),
                excluded_apps: Vec::new(),
                remove_after_drop: true,
                close_after_drop: false,
                clear_on_close: false,
            }
        );
    }

    #[test]
    fn bad_values_fall_back_and_lists_are_cleaned() {
        let mut b = MemoryBackend::with_defaults();
        let s = schema_id("shelf");
        b.set(
            &s,
            SH_DROP_ZONE_PLACEMENT,
            SettingValue::Str("bottom".into()),
        )
        .unwrap();
        b.set(
            &s,
            SH_EXCLUDED_APPS,
            SettingValue::StrList(vec![
                " Org.Gimp.GIMP.desktop".into(),
                "org.gimp.gimp".into(),
                "".into(),
            ]),
        )
        .unwrap();
        let p = ShelfPrefs::read(&b);
        assert_eq!(p.drop_zone_placement, "indicator");
        assert_eq!(p.excluded_apps, vec!["org.gimp.gimp".to_string()]);
        b.set(
            &s,
            SH_DROP_ZONE_PLACEMENT,
            SettingValue::Str("top-center".into()),
        )
        .unwrap();
        assert_eq!(ShelfPrefs::read(&b).drop_zone_placement, "top-center");
        let many: Vec<String> = (0..300).map(|i| format!("app{i}")).collect();
        assert_eq!(clean_apps(&many).len(), 256);
    }
}
