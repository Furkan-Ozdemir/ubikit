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

    /// The snapd error kind a snap write (`Snaps::post`) ends with before
    /// any request is sent: `not-supported` when Ubikit leaves snap writes
    /// to App Center (D50), `None` when it may send them.
    pub fn write_refusal(self) -> Option<&'static str> {
        match self {
            SnapWrites::Interactive => None,
            SnapWrites::AppCenter => Some("not-supported"),
        }
    }
}

/// Set by gate G3 (Task 22); the safe default until then (D50).
pub const SNAP_WRITES: SnapWrites = SnapWrites::AppCenter;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_writes_wire_names() {
        assert_eq!(SnapWrites::AppCenter.as_str(), "app_center");
        assert_eq!(SnapWrites::Interactive.as_str(), "interactive");
    }

    /// F-36: a snap write ends with `not-supported` before any request iff
    /// the gate left writes to App Center.
    #[test]
    fn g3_selected_path() {
        for mode in [SnapWrites::Interactive, SnapWrites::AppCenter] {
            assert_eq!(
                mode.write_refusal() == Some("not-supported"),
                mode == SnapWrites::AppCenter
            );
            assert_eq!(
                mode.write_refusal().is_none(),
                mode == SnapWrites::Interactive
            );
        }
        assert_eq!(
            SNAP_WRITES.write_refusal().is_some(),
            SNAP_WRITES.as_str() == "app_center"
        );
    }
}
