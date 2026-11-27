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

#[test]
fn quick_launcher_layout_and_open_over_dbus() {
    guard!();
    let home = FakeHome::new("tools-launcher");
    let (_daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    assert_eq!(feature(&catalog(&p), "quick_launcher")["implemented"], true);
    install(&p, "quick_launcher");
    let s = state(&p, "quick_launcher");
    for key in [
        "status",
        "shortcut_enabled",
        "shortcut",
        "shortcut_ready",
        "shortcut_error",
        "show_in_panel",
        "open_seq",
        "order",
        "hidden",
    ] {
        assert!(s.get(key).is_some(), "{key}");
    }
    assert_eq!(s["shortcut"], "<Control><Super>v");
    assert_eq!(s["shortcut_ready"], true);
    assert_eq!(s["open_seq"], 0);
    // `keep_awake` after `shelf` keeps `shelf` first (core
    // `unknown_and_repeated_ids_are_dropped`).
    let s = invoke(
        &p,
        "quick_launcher",
        "set_layout",
        json!({"order": ["shelf", "keep_awake", "nope"], "hidden": ["mic_mute", "nope"]}),
    );
    let order = s["order"].as_array().unwrap();
    assert_eq!((order.len(), order[0].as_str()), (17, Some("shelf")));
    assert_eq!(s["hidden"], json!(["mic_mute"]));
    let keys = &parse(p.export_settings().unwrap())["keys"];
    assert_eq!(
        keys["io.github.furkan.Ubikit.quick-launcher/item-order"],
        s["order"]
    );
    assert_eq!(
        keys["io.github.furkan.Ubikit.quick-launcher/hidden-items"],
        json!(["mic_mute"])
    );
    assert_eq!(
        error_name(
            p.invoke(
                "quick_launcher",
                "set_layout",
                r#"{"order": "x", "hidden": []}"#
            )
            .unwrap_err()
        ),
        format!("{ERR}.InvalidArgs")
    );
    let s = invoke(&p, "quick_launcher", "open", json!({}));
    assert_eq!(s["open_seq"], 1);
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

fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Every FeatureStateChanged as (feature, raw state JSON), from now on.
fn signal_channel(p: &UbikitProxyBlocking<'static>) -> std::sync::mpsc::Receiver<(String, String)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let signals = p.receive_feature_state_changed().unwrap();
    std::thread::spawn(move || {
        for signal in signals {
            let args = signal.args().unwrap();
            if tx
                .send((args.feature().to_string(), args.state().to_string()))
                .is_err()
            {
                break;
            }
        }
    });
    rx
}

fn pad_ids(p: &UbikitProxyBlocking) -> Vec<String> {
    invoke(p, "scratchpad", "load", json!({}))["document"]["pads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pad| pad["id"].as_str().unwrap().to_string())
        .collect()
}

/// The pads of pads.json, or none while it is missing or being replaced.
fn pads_on_disk(file: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|d| d["pads"].as_array().cloned())
        .unwrap_or_default()
}

// §19.3/4
#[test]
fn scratchpad_store_over_dbus() {
    guard!();
    let home = FakeHome::new("tools-scratchpad");
    let (mut daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    assert_eq!(feature(&catalog(&p), "scratchpad")["implemented"], true);
    install(&p, "scratchpad");
    let s = invoke(&p, "scratchpad", "load", json!({}));
    assert_eq!(s["writable"], true);
    assert_eq!(s["pad_count"], 1);
    for n in 2..=12 {
        let s = invoke(&p, "scratchpad", "create", json!({}));
        assert_eq!(s["pad_count"], n);
        assert!(s["id"].is_string());
    }
    assert_eq!(
        error_name(p.invoke("scratchpad", "create", "{}").unwrap_err()),
        format!("{ERR}.Failed")
    );
    let ids = pad_ids(&p);
    assert_eq!(ids.len(), 12);
    invoke(
        &p,
        "scratchpad",
        "save",
        json!({"id": ids[0], "text": "milk\neggs"}),
    );
    invoke(
        &p,
        "scratchpad",
        "rename",
        json!({"id": ids[1], "name": "Groceries"}),
    );
    let mut order = ids.clone();
    order.reverse();
    invoke(&p, "scratchpad", "reorder", json!({"ids": order}));
    let s = invoke(&p, "scratchpad", "close", json!({"id": ids[2]}));
    assert_eq!(s["pad_count"], 11);
    let file = home.path("data/ubikit/scratchpad/pads.json");
    wait_until("pads.json", || pads_on_disk(&file).len() == 11);
    let on_disk = pads_on_disk(&file);
    assert_eq!(on_disk[0]["id"], ids[11].as_str());
    assert_eq!(on_disk[10]["text"], "milk\neggs");
    assert_eq!(on_disk[9]["name"], "Groceries");
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&home.path("data/ubikit/scratchpad")), 0o700);
    assert_eq!(mode(&home.path("data/ubikit")), 0o700);
    let document = invoke(&p, "scratchpad", "load", json!({}))["document"].clone();

    // SIGTERM and a new service (memory settings: install again) keep it.
    daemon.terminate();
    let (next, conn) = start_tools(&home, "{}");
    daemon = next;
    let p = proxy(&conn);
    install(&p, "scratchpad");
    assert_eq!(
        invoke(&p, "scratchpad", "load", json!({}))["document"],
        document
    );

    // An unreadable file is never changed, until the user sets it aside.
    daemon.terminate();
    std::fs::write(&file, b"{garbage").unwrap();
    let (next, conn) = start_tools(&home, "{}");
    daemon = next;
    let p = proxy(&conn);
    install(&p, "scratchpad");
    let s = invoke(&p, "scratchpad", "load", json!({}));
    assert_eq!(s["writable"], false);
    assert_eq!(s["document"], serde_json::Value::Null);
    assert_eq!(
        error_name(
            p.invoke(
                "scratchpad",
                "save",
                &json!({"id": ids[0], "text": "x"}).to_string()
            )
            .unwrap_err()
        ),
        format!("{ERR}.Failed")
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"{garbage");
    let s = invoke(&p, "scratchpad", "set_aside", json!({}));
    assert_eq!(s["writable"], true);
    let bad: Vec<std::path::PathBuf> = std::fs::read_dir(home.path("data/ubikit/scratchpad"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("pads.json.bad-")
        })
        .collect();
    assert_eq!(bad.len(), 1);
    assert_eq!(std::fs::read(&bad[0]).unwrap(), b"{garbage");
    drop(daemon);
}

// §19.3/5
#[test]
fn scratchpad_signals_carry_no_text() {
    guard!();
    let home = FakeHome::new("tools-scratchpad-signals");
    let (_daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    let signals = signal_channel(&p);
    install(&p, "scratchpad");
    let id = pad_ids(&p).remove(0);
    invoke(
        &p,
        "scratchpad",
        "save",
        json!({"id": id, "text": "UBIKIT-SECRET-TEXT"}),
    );
    invoke(
        &p,
        "scratchpad",
        "rename",
        json!({"id": id, "name": "UBIKIT-SECRET-NAME"}),
    );
    let file = home.path("data/ubikit/scratchpad/pads.json");
    wait_until("the notes written", || {
        pads_on_disk(&file)
            .first()
            .is_some_and(|pad| pad["name"] == "UBIKIT-SECRET-NAME")
    });
    // Signals of the write result (`_saved`) arrive shortly after.
    let mut seen = Vec::new();
    while let Ok(signal) = signals.recv_timeout(std::time::Duration::from_millis(500)) {
        seen.push(signal);
    }
    assert!(seen.iter().any(|(feature, _)| feature == "scratchpad"));
    for (feature, state) in &seen {
        assert!(!state.contains("UBIKIT-SECRET-TEXT"), "{feature}: {state}");
        assert!(!state.contains("UBIKIT-SECRET-NAME"), "{feature}: {state}");
    }
}

// §19.3/2, 6, 7
#[test]
fn phase_six_states_internal_actions_and_exports() {
    guard!();
    let home = FakeHome::new("tools-phase-six");
    let (_daemon, conn) = start_tools(&home, TOGGLES_SYSTEM);
    let p = proxy(&conn);
    let fields: [(&str, &[&str]); 4] = [
        (
            "quick_launcher",
            &[
                "shortcut_enabled",
                "shortcut",
                "shortcut_ready",
                "shortcut_error",
                "show_in_panel",
                "open_seq",
                "order",
                "hidden",
            ],
        ),
        (
            "quick_toggles",
            &[
                "show_empty_trash",
                "show_eject_disks",
                "show_hidden_files",
                "hidden_files",
                "trash",
                "eject",
            ],
        ),
        (
            "cleaning_mode",
            &[
                "keep_screen_visible",
                "auto_unlock_minutes",
                "show_in_panel",
                "lock_seq",
                "active",
                "since",
                "last_end",
            ],
        ),
        (
            "scratchpad",
            &[
                "rev",
                "pad_count",
                "writable",
                "save_error",
                "message",
                "visible",
                "shortcut_enabled",
                "shortcut",
                "shortcut_ready",
                "shortcut_error",
                "retention",
                "close_on_click_outside",
                "background_opacity",
                "text_size",
                "show_in_panel",
                "geometry",
            ],
        ),
    ];
    for (id, keys) in fields {
        install(&p, id);
        let s = state(&p, id);
        assert_eq!(s["status"], "running", "{id}");
        for key in keys {
            assert!(s.get(*key).is_some(), "{id}.{key}");
        }
    }
    let t = state(&p, "quick_toggles");
    for key in ["available", "count", "busy", "last"] {
        assert!(t["trash"].get(key).is_some(), "trash.{key}");
    }
    for key in ["candidates", "names", "busy", "last"] {
        assert!(t["eject"].get(key).is_some(), "eject.{key}");
    }
    let s = state(&p, "scratchpad");
    assert_eq!(s["shortcut_ready"], true);
    assert_eq!(s["geometry"], serde_json::Value::Null);

    for (id, action) in [
        ("scratchpad", "_saved"),
        ("scratchpad", "_activated"),
        ("quick_toggles", "_count"),
        ("quick_toggles", "_trash"),
        ("quick_toggles", "_eject"),
        ("quick_toggles", "_hidden"),
    ] {
        assert_eq!(
            error_name(
                p.invoke(id, action, r#"{"gen": 1, "token": 1, "ok": true}"#)
                    .unwrap_err()
            ),
            format!("{ERR}.InvalidArgs"),
            "{id}/{action}"
        );
    }

    let id = pad_ids(&p).remove(0);
    invoke(
        &p,
        "scratchpad",
        "save",
        json!({"id": id, "text": "UBIKIT-SECRET-TEXT"}),
    );
    let exported = p.export_settings().unwrap();
    assert!(!exported.contains("UBIKIT-SECRET-TEXT"));
    let keys = &parse(exported.clone())["keys"];
    assert_eq!(
        keys["io.github.furkan.Ubikit.scratchpad/retention"],
        "never"
    );
    for (key, value) in [
        (
            "io.github.furkan.Ubikit.scratchpad/retention",
            json!("yearly"),
        ),
        (
            "io.github.furkan.Ubikit.cleaning-mode/auto-unlock-minutes",
            json!(99),
        ),
    ] {
        let mut bad = parse(exported.clone());
        bad["keys"][key] = value;
        let err = p.import_settings(&bad.to_string()).unwrap_err();
        assert_eq!(error_name(err), format!("{ERR}.InvalidImport"), "{key}");
        assert_eq!(p.export_settings().unwrap(), exported, "{key}");
    }
}

/// The scratchpad signals of `signals` until it has been quiet for 1 s.
fn scratchpad_states(
    signals: &std::sync::mpsc::Receiver<(String, String)>,
) -> Vec<serde_json::Value> {
    let mut seen = Vec::new();
    while let Ok((feature, state)) = signals.recv_timeout(std::time::Duration::from_secs(1)) {
        if feature == "scratchpad" {
            seen.push(parse(state));
        }
    }
    seen
}

/// Makes XDG_DATA_HOME unsearchable (`on`) so no write can land, or not.
fn block_data(home: &FakeHome, on: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if on { 0o000 } else { 0o700 };
    std::fs::set_permissions(home.path("data"), std::fs::Permissions::from_mode(mode)).unwrap();
}

// Follow-up: a failed final write is signalled when the feature stops.
#[test]
fn a_failed_final_write_reaches_the_stopped_state() {
    guard!();
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return; // root writes anywhere
    }
    let home = FakeHome::new("tools-scratchpad-final");
    let (mut daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    let saved = "Your notes could not be saved. Copy them elsewhere before quitting.";
    let file = home.path("data/ubikit/scratchpad/pads.json");
    let accept_unwritable_save = |p: &UbikitProxyBlocking, text: &str| {
        install(p, "scratchpad");
        let id = pad_ids(p).remove(0);
        block_data(&home, true);
        invoke(p, "scratchpad", "save", json!({"id": id, "text": text}));
    };

    // The feature is turned off.
    let signals = signal_channel(&p);
    accept_unwritable_save(&p, "last words");
    p.set_installed("scratchpad", false).unwrap();
    let states = scratchpad_states(&signals);
    block_data(&home, false);
    let last = states.last().expect("scratchpad signals");
    assert_eq!(last["status"], "stopped");
    assert_eq!(last["save_error"], true);
    assert_eq!(last["message"], saved);
    assert!(!file.exists());

    // The service shuts down: the state goes out before the bus closes.
    let signals = signal_channel(&p);
    accept_unwritable_save(&p, "more last words");
    daemon.terminate();
    let states = scratchpad_states(&signals);
    block_data(&home, false);
    let last = states.last().expect("scratchpad signals");
    assert_eq!(last["status"], "stopped");
    assert_eq!(last["save_error"], true);
    assert!(!file.exists());
}
