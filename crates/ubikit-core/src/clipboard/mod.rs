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
