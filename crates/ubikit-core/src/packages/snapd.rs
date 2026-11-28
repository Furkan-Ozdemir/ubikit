// SPDX-License-Identifier: GPL-3.0-or-later
//! snapd rules (Phase 8 §6.2). For now only the outcome of gate G3 (§4.3):
//! whether Ubikit writes snaps itself or sends the user to App Center.

/// How snap installs, removals and refreshes are made (G3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapWrites {
    /// snapd's own polkit prompt (`X-Allow-Interaction: true`).
    Interactive,
    /// No snap writes; "Open in App Center" instead.
    AppCenter,
}

impl SnapWrites {
    /// The `env.snap_writes` value (§15.1).
    pub fn as_str(self) -> &'static str {
        match self {
            SnapWrites::Interactive => "interactive",
            SnapWrites::AppCenter => "app_center",
        }
    }
}

/// Set by gate G3 (Task 22); the safe default until then (D50).
pub const SNAP_WRITES: SnapWrites = SnapWrites::AppCenter;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_writes_default_to_app_center() {
        assert_eq!(SNAP_WRITES, SnapWrites::AppCenter);
        assert_eq!(SnapWrites::AppCenter.as_str(), "app_center");
        assert_eq!(SnapWrites::Interactive.as_str(), "interactive");
    }
}
