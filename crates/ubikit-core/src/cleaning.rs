// SPDX-License-Identifier: GPL-3.0-or-later
//! Cleaning mode (`cleaning_mode`, Phase 6 spec §9) constants shared with the
//! extension.
//!
//! The prototype gate results (spec §4.1 G1, §4.2 G2) are mirrored here from
//! `extension/ubikit@furkan.github.io/cleaning/capabilities.js`; the two must
//! hold the same values.

/// G1: the modal grab with `Shell.ActionMode.NONE` also stops the volume,
/// brightness and media keys, so no "media keys still work" note is shown.
pub const MEDIA_KEYS_BLOCKED: bool = true;

/// G2 (spec §4.2): the overlay also blocks clicks while the screen stays
/// visible, so the "keep the screen visible" option is offered.
pub const VISIBLE_MODE: bool = true;
