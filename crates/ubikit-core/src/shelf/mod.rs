// SPDX-License-Identifier: GPL-3.0-or-later
//! The shelf store (Phase 5 spec §10.6): a tree of up to 200 leaves.

pub mod persist;
pub mod prefs;

/// G2 (spec §4.2, §26): can a GTK4 window mapped during a drag receive the
/// drop on GNOME 46? Measured once; the state publishes it as `dnd`.
pub const DND_SUPPORTED: bool = false;

#[cfg(test)]
mod g2_gate {
    /// spec §26 holds exactly one "G2 sonucu" line, and the constant says the same.
    #[test]
    fn dnd_supported_matches_the_recorded_g2_result() {
        let spec = include_str!(
            "../../../../docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md"
        );
        let ok = spec.contains("- G2 sonucu: başarılı");
        let failed = spec.contains("- G2 sonucu: başarısız");
        assert!(ok != failed, "spec §26 must record exactly one G2 result");
        assert_eq!(super::DND_SUPPORTED, ok);
    }
}
