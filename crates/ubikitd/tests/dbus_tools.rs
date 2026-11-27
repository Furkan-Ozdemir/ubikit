// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 6 end-to-end tests (spec §19.3): a real ubikitd on a private bus
//! with UBIKIT_DESKTOP_FAKE=1, fake system sources and throwaway XDG
//! folders. `make test` runs them; a plain `cargo test` skips them.

#[macro_use]
mod support;

use serde_json::json;
use support::*;

/// Starts ubikitd with the fake desktop, `home`'s folders and the fake
/// system sources fed `system_fixture`.
fn start_tools(home: &FakeHome, system_fixture: &str) -> (Daemon, zbus::blocking::Connection) {
    let mut env = home.env();
    env.push(("UBIKIT_SYSTEM_SOURCE".into(), "fake".into()));
    env.push(("UBIKIT_SYSTEM_FAKE_FIXTURE".into(), system_fixture.into()));
    spawn_daemon_with_desktop_fake(&pairs(&env))
}

#[test]
fn catalog_hides_reserved_entries_and_imports_skip_them() {
    guard!();
    let home = FakeHome::new("tools-catalog");
    let (_daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    let c = catalog(&p);
    let ids: Vec<&str> = c["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 37);
    for e in ubikit_core::catalog::CATALOG
        .iter()
        .filter(|e| !e.visible())
    {
        assert!(!ids.contains(&e.id), "{}", e.id);
    }
    let groups: Vec<&str> = c["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        groups,
        [
            "clipboard_files",
            "sound",
            "energy_display",
            "tools",
            "monitor"
        ]
    );
    let presets: Vec<&str> = c["presets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(presets, ["essential", "battery"]);
    assert_eq!(
        error_name(p.set_installed("window_layout", true).unwrap_err()),
        format!("{ERR}.NotImplemented")
    );
    // A retired id (the Dynamic Island) is an unknown feature now.
    assert_eq!(
        error_name(p.set_installed("island", true).unwrap_err()),
        format!("{ERR}.UnknownFeature")
    );
    let report: serde_json::Value = serde_json::from_str(
        &p.import_settings(
            &serde_json::json!({
        "format": "ubikit-settings", "version": 1,
        "keys": {"io.github.furkan.Ubikit/installed-features": ["window_layout", "island"]}})
            .to_string(),
        )
        .unwrap(),
    )
    .unwrap();
    let skipped = report["skipped"].as_array().unwrap();
    for id in ["window_layout", "island"] {
        assert!(
            skipped
                .iter()
                .any(|s| s == &format!("io.github.furkan.Ubikit/installed-features:{id}")),
            "{id}"
        );
    }
}

#[test]
fn cleaning_mode_requests_and_reports_over_dbus() {
    guard!();
    let home = FakeHome::new("tools-cleaning");
    let (_daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    assert_eq!(feature(&catalog(&p), "cleaning_mode")["implemented"], true);
    p.set_installed("cleaning_mode", true).unwrap();
    let s = invoke(&p, "cleaning_mode", "lock", json!({}));
    assert_eq!(s["lock_seq"], 1);
    for key in [
        "keep_screen_visible",
        "auto_unlock_minutes",
        "show_in_panel",
        "active",
        "since",
        "last_end",
    ] {
        assert!(s.get(key).is_some(), "{key}");
    }
    invoke(
        &p,
        "cleaning_mode",
        "report_active",
        json!({"active": true}),
    );
    let s = invoke(
        &p,
        "cleaning_mode",
        "report_active",
        json!({"active": false, "reason": "button"}),
    );
    assert_eq!(s["last_end"]["reason"], "button");
    assert_eq!(
        error_name(
            p.invoke("cleaning_mode", "report_active", "{}")
                .unwrap_err()
        ),
        format!("{ERR}.InvalidArgs")
    );
}
