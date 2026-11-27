// SPDX-License-Identifier: GPL-3.0-or-later
//! Quick panel (`quick_launcher`, Phase 6 spec §7): its items and the
//! layout cleaning the service applies when it reads the saved order.

use crate::catalog;
use crate::settings::{
    get_bool, get_str_list, SettingsBackend, QL_HIDDEN_ITEMS, QL_ITEM_ORDER, QL_SHORTCUT,
    QL_SHORTCUT_ENABLED, QL_SHOW_IN_PANEL,
};

/// Vorssaint's default order (R§2.1) mapped to Ubikit ids, `shelf` last (D9). Ids of later phases are
/// listed already; the extension's RUN table decides which can show.
pub const ITEMS: [&str; 17] = [
    "keep_awake",
    "cleaner",
    "quick_toggles",
    "mic_mute",
    "screen_ocr",
    "color_picker",
    "clipboard_history",
    "cleaning_mode",
    "package_manager",
    "media_tools",
    "url_cleaner",
    "uninstaller",
    "screenshot",
    "screen_recorder",
    "camera_preview",
    "scratchpad",
    "shelf",
];

/// Longest `item-order` / `hidden-items` list that is read (spec §11.1).
pub const MAX_LIST: usize = 64;

/// How an item runs from the grid (spec §7.2, "Tür").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// Runs in place; the panel stays open.
    Toggle,
    /// Its view shows inside the panel.
    Hosted,
    /// The panel closes and the tool opens.
    Launch,
}

/// The kind of item `id`, or `None` when it is no item.
pub fn kind(id: &str) -> Option<ItemKind> {
    match id {
        "keep_awake" | "mic_mute" => Some(ItemKind::Toggle),
        "cleaner" | "quick_toggles" | "package_manager" | "media_tools" | "url_cleaner"
        | "uninstaller" => Some(ItemKind::Hosted),
        "screen_ocr" | "color_picker" | "clipboard_history" | "cleaning_mode" | "screenshot"
        | "screen_recorder" | "camera_preview" | "scratchpad" | "shelf" => Some(ItemKind::Launch),
        _ => None,
    }
}

/// The grid layout: `order` is always a full permutation of `ITEMS`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
}

/// A cleaned layout; `dropped` tells whether anything was thrown away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cleaned {
    pub layout: Layout,
    pub dropped: bool,
}

/// Cleans a saved layout (spec §7.2, D10): only the first `MAX_LIST` ids
/// of each list count; unknown and repeated ids are dropped; an item missing
/// from `order` goes right after its nearest earlier neighbor in `ITEMS`
/// (first when it has none); `hidden` keeps only `ITEMS` ids, once each.
pub fn clean_layout(order: &[String], hidden: &[String]) -> Cleaned {
    let mut dropped = order.len() > MAX_LIST || hidden.len() > MAX_LIST;
    let mut out: Vec<String> = Vec::new();
    for id in order.iter().take(MAX_LIST) {
        if ITEMS.contains(&id.as_str()) && !out.contains(id) {
            out.push(id.clone())
        } else {
            dropped = true
        }
    }
    for (i, id) in ITEMS.iter().enumerate() {
        if out.iter().any(|o| o == id) {
            continue;
        }
        let at = ITEMS[..i]
            .iter()
            .rev()
            .find_map(|prev| out.iter().position(|o| o == prev))
            .map_or(0, |p| p + 1);
        out.insert(at, id.to_string());
    }
    let mut kept: Vec<String> = Vec::new();
    for id in hidden.iter().take(MAX_LIST) {
        if ITEMS.contains(&id.as_str()) && !kept.contains(id) {
            kept.push(id.clone())
        } else {
            dropped = true
        }
    }
    Cleaned {
        layout: Layout {
            order: out,
            hidden: kept,
        },
        dropped,
    }
}

/// The quick panel preferences as the service reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherPrefs {
    pub shortcut_enabled: bool,
    pub shortcut: Vec<String>,
    pub show_in_panel: bool,
    pub layout: Cleaned,
}

impl LauncherPrefs {
    /// Reads the keys; the layout goes through `clean_layout` and the keys are
    /// not rewritten (spec §11.5).
    pub fn read(b: &dyn SettingsBackend) -> LauncherPrefs {
        let id = catalog::schema_id("quick_launcher");
        let list = |key: &str| get_str_list(b, &id, key).unwrap_or_default();
        LauncherPrefs {
            shortcut_enabled: get_bool(b, &id, QL_SHORTCUT_ENABLED).unwrap_or(true),
            shortcut: get_str_list(b, &id, QL_SHORTCUT)
                .unwrap_or_else(|| vec!["<Control><Super>v".into()]),
            show_in_panel: get_bool(b, &id, QL_SHOW_IN_PANEL).unwrap_or(true),
            layout: clean_layout(&list(QL_ITEM_ORDER), &list(QL_HIDDEN_ITEMS)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MemoryBackend, SettingValue};

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn is_permutation(order: &[String]) -> bool {
        let mut a = order.to_vec();
        let mut b = s(&ITEMS);
        a.sort();
        b.sort();
        a == b
    }

    #[test]
    fn an_empty_layout_is_the_default_order() {
        let c = clean_layout(&[], &[]);
        assert_eq!(
            (c.layout.order, c.layout.hidden, c.dropped),
            (s(&ITEMS), vec![], false)
        );
    }

    #[test]
    fn unknown_and_repeated_ids_are_dropped() {
        // `keep_awake` after `shelf` keeps `shelf` first: alone, every earlier
        // item would go ahead of it (see `lists_stop_at_64`).
        let c = clean_layout(
            &s(&["shelf", "keep_awake", "nope", "shelf", "window_layout"]),
            &s(&["nope", "mic_mute", "mic_mute"]),
        );
        assert!(c.dropped);
        assert_eq!(c.layout.order[0], "shelf");
        assert_eq!(c.layout.hidden, s(&["mic_mute"]));
        assert!(is_permutation(&c.layout.order));
    }

    #[test]
    fn missing_items_follow_their_previous_neighbor() {
        let c = clean_layout(&s(&["shelf", "keep_awake", "scratchpad"]), &[]);
        assert_eq!(
            c.layout.order,
            s(&[
                "shelf",
                "keep_awake",
                "cleaner",
                "quick_toggles",
                "mic_mute",
                "screen_ocr",
                "color_picker",
                "clipboard_history",
                "cleaning_mode",
                "package_manager",
                "media_tools",
                "url_cleaner",
                "uninstaller",
                "screenshot",
                "screen_recorder",
                "camera_preview",
                "scratchpad"
            ])
        );
        assert!(!c.dropped);
    }

    #[test]
    fn lists_stop_at_64() {
        let mut long = vec!["shelf".to_string(); 70];
        long[66] = "keep_awake".into();
        let c = clean_layout(&long, &[]);
        assert!(c.dropped && is_permutation(&c.layout.order));
        assert_eq!(c.layout.order[0], "keep_awake");
    }

    #[test]
    fn items_are_visible_catalog_features() {
        for id in ITEMS {
            assert!(crate::catalog::find(id).unwrap().visible(), "{id}");
        }
        assert!(!ITEMS.contains(&"window_layout"));
        assert_eq!(
            (
                kind("keep_awake"),
                kind("url_cleaner"),
                kind("shelf"),
                kind("nope")
            ),
            (
                Some(ItemKind::Toggle),
                Some(ItemKind::Hosted),
                Some(ItemKind::Launch),
                None
            )
        );
    }

    #[test]
    fn prefs_read_the_defaults_and_clean_the_saved_layout() {
        let mut b = MemoryBackend::with_defaults();
        let p = LauncherPrefs::read(&b);
        assert_eq!(
            (p.shortcut_enabled, p.shortcut, p.show_in_panel),
            (true, s(&["<Control><Super>v"]), true)
        );
        assert_eq!(p.layout, clean_layout(&[], &[]));
        let id = catalog::schema_id("quick_launcher");
        b.set(&id, QL_HIDDEN_ITEMS, SettingValue::StrList(s(&["nope"])))
            .unwrap();
        let p = LauncherPrefs::read(&b);
        assert!(p.layout.dropped && p.layout.layout.hidden.is_empty());
    }
}
