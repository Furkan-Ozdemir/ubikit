// SPDX-License-Identifier: GPL-3.0-or-later
//! Clipboard history rules (Phase 5 spec §7): limits, storage, search,
//! sensitive-text heuristic, previews, batches, auto-clear and the Super+V
//! takeover. Pure except `persist`.

pub mod autoclear;
pub mod batch;
pub mod keybinding;
pub mod paste_rules;
pub mod persist;
pub mod prefs;
pub mod preview;
pub mod search;
pub mod sensitive;
pub mod store;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Text,
    Image,
    Files,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemKind::Text => "text",
            ItemKind::Image => "image",
            ItemKind::Files => "files",
        }
    }

    pub fn parse(s: &str) -> Option<ItemKind> {
        [ItemKind::Text, ItemKind::Image, ItemKind::Files]
            .into_iter()
            .find(|k| k.as_str() == s)
    }
}

/// Vorssaint `clipboardHistoryLimit` choices; 0 = unlimited (R§2.2).
pub const LIMIT_CHOICES: [u32; 8] = [0, 20, 50, 100, 250, 500, 1000, 10000];
pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_TEXT_CHARS: usize = 1_000_000;
pub const MAX_FILES: usize = 100;
pub const MAX_RAW_IMAGE: u64 = 64 << 20;
pub const MAX_PNG: usize = 16 << 20;
/// UTF-8 bytes of every text item together.
pub const TEXT_BUDGET: usize = 64 << 20;
/// Estimated size of history.json.
pub const STORE_CAP: usize = 96 << 20;

/// Why a copy was not saved (`record` → `{outcome: "skipped", reason}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Concealed,
    IgnoredApp,
    Paused,
    Empty,
    TooLarge,
    Unsupported,
    Timeout,
    Sensitive,
}

impl SkipReason {
    pub const ALL: [SkipReason; 8] = [
        SkipReason::Concealed,
        SkipReason::IgnoredApp,
        SkipReason::Paused,
        SkipReason::Empty,
        SkipReason::TooLarge,
        SkipReason::Unsupported,
        SkipReason::Timeout,
        SkipReason::Sensitive,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::Concealed => "concealed",
            SkipReason::IgnoredApp => "ignored_app",
            SkipReason::Paused => "paused",
            SkipReason::Empty => "empty",
            SkipReason::TooLarge => "too_large",
            SkipReason::Unsupported => "unsupported",
            SkipReason::Timeout => "timeout",
            SkipReason::Sensitive => "sensitive",
        }
    }

    pub fn parse(s: &str) -> Option<SkipReason> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_reasons_round_trip() {
        for k in [ItemKind::Text, ItemKind::Image, ItemKind::Files] {
            assert_eq!(ItemKind::parse(k.as_str()), Some(k));
        }
        for r in SkipReason::ALL {
            assert_eq!(SkipReason::parse(r.as_str()), Some(r));
        }
        assert_eq!(SkipReason::parse("nope"), None);
        assert_eq!(serde_json::to_value(ItemKind::Files).unwrap(), "files");
    }

    #[test]
    fn limits_match_the_spec() {
        assert_eq!(MAX_RAW_IMAGE, 67_108_864);
        assert_eq!(MAX_PNG, 16_777_216);
        assert_eq!(TEXT_BUDGET, 67_108_864);
        assert_eq!(STORE_CAP, 100_663_296);
        assert!(LIMIT_CHOICES.contains(&DEFAULT_LIMIT));
    }
}
