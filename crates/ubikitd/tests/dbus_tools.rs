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

/// Unit-test system (quick_toggles.rs): a fixed root, a USB drive with two
/// volumes and a second USB drive whose eject fails.
const TOGGLES_SYSTEM: &str = r#"{
    "mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/USB rw - vfat /dev/sdc1 rw\n91 33 8:34 / /media/u/USB2 rw - vfat /dev/sdc2 rw\n92 33 8:49 / /media/u/C rw - vfat /dev/sdd1 rw\n",
    "statvfs": {
        "/": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096},
        "/media/u/USB": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096},
        "/media/u/USB2": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096},
        "/media/u/C": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096}
    },
    "block_devices": [
        {"name": "sdb", "dev": "8:16", "removable": false, "usb": false},
        {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
        {"name": "sdc", "dev": "8:32", "usb": true},
        {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "USB"},
        {"name": "sdc2", "dev": "8:34", "parent": "sdc", "label": "USB2"},
        {"name": "sdd", "dev": "8:48", "usb": true},
        {"name": "sdd1", "dev": "8:49", "parent": "sdd", "label": "C"}
    ],
    "udisks": {"available": true, "eject_fail": {"/dev/sdd1": "Device is busy"}}
}"#;

#[test]
fn quick_toggles_empty_eject_and_hidden_files_over_dbus() {
    guard!();
    let home = FakeHome::new("tools-toggles");
    let (_daemon, conn) = start_tools(&home, TOGGLES_SYSTEM);
    let p = proxy(&conn);
    let t = testing(&conn);
    assert_eq!(feature(&catalog(&p), "quick_toggles")["implemented"], true);
    install(&p, "quick_toggles");
    apply(&t, json!([{"op": "desk_trash", "count": 3}]));
    invoke(&p, "quick_toggles", "refresh", json!({}));
    wait_until("the counts", || {
        let s = state(&p, "quick_toggles");
        s["trash"]["count"] == 3 && s["eject"]["candidates"] == 3
    });
    // An excluded partition keeps its whole drive (USB and USB2) out.
    let excluded = |list: serde_json::Value| {
        let keys = json!({"io.github.furkan.Ubikit.monitor-disk/eject-excluded": list});
        p.import_settings(
            &json!({"format": "ubikit-settings", "version": 1, "keys": keys}).to_string(),
        )
        .unwrap();
    };
    excluded(json!(["usb2"]));
    wait_until("the exclusion", || {
        invoke(&p, "quick_toggles", "refresh", json!({}));
        state(&p, "quick_toggles")["eject"]["names"] == json!(["C"])
    });
    excluded(json!([]));
    wait_until("the exclusion cleared", || {
        invoke(&p, "quick_toggles", "refresh", json!({}));
        state(&p, "quick_toggles")["eject"]["candidates"] == 3
    });

    assert_eq!(
        error_name(p.invoke("quick_toggles", "empty_trash", "{}").unwrap_err()),
        format!("{ERR}.InvalidArgs")
    );
    invoke(
        &p,
        "quick_toggles",
        "empty_trash",
        json!({"confirmed": true}),
    );
    let seen = wait_call(&t, "the Trash emptied", |c| c["call"] == "trash_empty");
    let empty = seen.iter().find(|c| c["call"] == "trash_empty").unwrap();
    assert_eq!(empty["removed"], json!(["item-1", "item-2", "item-3"]));

    invoke(&p, "quick_toggles", "eject_all", json!({}));
    wait_until("the eject result", || {
        state(&p, "quick_toggles")["eject"]["last"]["outcome"] == "failed"
    });
    let mut ejected: Vec<String> = parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .chain(seen.iter())
        .filter(|c| c["op"] == "eject")
        .map(|c| c["detail"]["device"].as_str().unwrap().to_string())
        .collect();
    ejected.sort();
    assert_eq!(ejected, ["/dev/sdc1", "/dev/sdd1"]);
    assert_eq!(
        state(&p, "quick_toggles")["eject"]["last"]["message"],
        "Device is busy"
    );

    let s = invoke(
        &p,
        "quick_toggles",
        "set_hidden_files",
        json!({"value": true}),
    );
    assert_eq!(s["hidden_files"], true);
    let writes: Vec<serde_json::Value> = parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["call"] == "show_hidden_write")
        .cloned()
        .collect();
    assert_eq!(writes.len(), 2);

    for action in ["_count", "_trash", "_eject", "_hidden"] {
        assert_eq!(
            error_name(
                p.invoke("quick_toggles", action, r#"{"gen": 1, "token": 1}"#)
                    .unwrap_err()
            ),
            format!("{ERR}.InvalidArgs"),
            "{action}"
        );
    }
}
