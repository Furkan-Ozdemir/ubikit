// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 8 end-to-end tests (spec §19.3): a real ubikitd on a private bus.
//! `make test` runs them through tests/tools/isolated-bus.sh; a plain
//! `cargo test` skips them.

#[macro_use]
mod support;

use support::*;

#[test]
fn catalog_entries_match_phase_eight() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let c = catalog(&p);
    let features = c["features"].as_array().unwrap();
    assert_eq!(features.len(), 37);
    let expected = [
        ("cleaner", "both", "partial", "idle", "tools"),
        ("uninstaller", "both", "partial", "idle", "tools"),
        ("package_manager", "both", "full", "idle", "tools"),
        ("app_updates", "both", "full", "idle", "tools"),
        ("kill_process", "daemon", "partial", "idle", ""),
        ("port_manager", "both", "full", "idle", "tools"),
    ];
    for (id, side, support, energy, tab) in expected {
        let f = features.iter().find(|f| f["id"] == id).unwrap();
        assert_eq!(f["side"], side, "{id}");
        assert_eq!(f["support"], support, "{id}");
        assert_eq!(f["energy"], energy, "{id}");
        assert_eq!(f["panel_tab"].as_str().unwrap_or(""), tab, "{id}");
    }
}
