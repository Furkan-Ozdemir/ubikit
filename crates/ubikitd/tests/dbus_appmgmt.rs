// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 8 end-to-end tests (spec §19.3): a real ubikitd on a private bus.
//! `make test` runs them through tests/tools/isolated-bus.sh; a plain
//! `cargo test` skips them.

#[macro_use]
mod support;

use serde_json::{json, Value};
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

/// ubikitd with the fake desktop and the fake system sources (`system_fixture`
/// is the fake system's starting snapshot); the Phase 8 D-Bus tests share it.
fn start_mgmt(home: &FakeHome, system_fixture: &str) -> (Daemon, zbus::blocking::Connection) {
    let mut env = home.env();
    env.push(("UBIKIT_SYSTEM_SOURCE".into(), "fake".into()));
    env.push(("UBIKIT_SYSTEM_FAKE_FIXTURE".into(), system_fixture.into()));
    spawn_daemon_with_desktop_fake(&pairs(&env))
}

/// One /proc/net row: `local` and `remote` in the kernel's hex.
fn net_line(local: &str, remote: &str, st: &str, uid: u32, inode: u64) -> String {
    format!(
        "   0: {local} {remote} {st} 00000000:00000000 00:00000000 00000000 {uid:>5}        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
    )
}

#[test]
fn port_manager_over_dbus() {
    guard!();
    let home = FakeHome::new("port-manager");
    let (_daemon, conn) = start_mgmt(&home, "{}");
    let p = proxy(&conn);
    let t = testing(&conn);
    assert_eq!(feature(&catalog(&p), "port_manager")["implemented"], true);
    let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
    let tcp = format!(
        "{head}{}{}",
        net_line("00000000:223D", "00000000:0000", "0A", 1000, 777),
        net_line("0100007F:0277", "00000000:0000", "0A", 0, 600),
    );
    apply(
        &t,
        json!([
            {"op": "desk_procs", "rows": [{"pid": 4242, "start": 900, "uid": 1000, "comm": "python3"}]},
            {"op": "desk_sockets", "tcp": tcp, "tcp6": head, "own": {"777": [4242, 900, "python3"]}},
            {"op": "desk_sysfiles", "files": {"passwd": "root:x:0:0::/root:/bin/sh\n"}},
            {"op": "desk_units", "system": [{"unit": "cups.socket"}, {"unit": "cups.service"}],
             "sockets": [{"id": "cups.socket", "listen": [["Stream", "127.0.0.1:631"]],
                          "triggers": ["cups.service"]}]},
        ]),
    );
    install(&p, "port_manager");
    let s = state(&p, "port_manager");
    for key in [
        "status",
        "show_udp",
        "show_in_panel",
        "env",
        "count",
        "own",
        "rev",
        "busy",
        "last",
    ] {
        assert!(s.get(key).is_some(), "{key} in {s}");
    }
    assert_eq!(s["show_udp"], false);
    assert_eq!(s["busy"], false);
    let rev = s["rev"].as_u64().unwrap();
    let out = invoke(&p, "port_manager", "list", json!({}));
    let rows = out["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{out}");
    assert_eq!(rows[0]["port"], 631);
    assert_eq!(rows[1]["port"], 8765);
    assert_eq!(rows[1]["own"], true);
    assert_eq!(rows[1]["name"], "python3");
    assert_eq!(
        (out["count"].clone(), out["own"].clone()),
        (json!(2), json!(1))
    );
    // The socket units arrive and the next list names the unit.
    wait_until("the socket units", || {
        state(&p, "port_manager")["rev"].as_u64() > Some(rev)
    });
    let out = invoke(&p, "port_manager", "list", json!({}));
    let (rows, rev) = (out["rows"].clone(), out["rev"].clone());
    assert_eq!(rows[0]["unit"], "cups.socket");
    assert_eq!(rows[0]["service"], "cups.service");
    // Destructive actions need `confirmed`.
    assert_eq!(
        error_name(p.invoke("port_manager", "kill", "{}").unwrap_err()),
        format!("{ERR}.InvalidArgs")
    );
    // A confirmation names the list it was given (D17): an old `rev` fails.
    let args = |rev: &Value| {
        json!({"rev": rev, "pid": 4242, "start": 900, "inode": 777, "signal": "kill",
               "confirmed": true})
    };
    let old = json!(rev.as_u64().unwrap() - 1);
    assert_eq!(
        error_name(
            p.invoke("port_manager", "kill", &args(&old).to_string())
                .unwrap_err()
        ),
        format!("{ERR}.Failed")
    );
    invoke(&p, "port_manager", "kill", args(&rev));
    // Only the fake desktop's record: no real signal is sent.
    wait_call(&t, "the signal", |c| {
        c["call"] == "signal" && c["pid"] == 4242 && c["start"] == 900 && c["sig"] == "KILL"
    });
    wait_until("the kill result", || {
        state(&p, "port_manager")["last"]["outcome"] == "done"
    });
    // The result moved `rev`: list again before the next confirmation.
    let rev = invoke(&p, "port_manager", "list", json!({}))["rev"].clone();
    invoke(
        &p,
        "port_manager",
        "stop_service",
        json!({"rev": rev, "unit": "cups.socket", "confirmed": true}),
    );
    let calls = wait_call(&t, "the socket stop", |c| {
        c["call"] == "stop_unit" && c["unit"] == "cups.socket"
    });
    let stops: Vec<&Value> = calls.iter().filter(|c| c["call"] == "stop_unit").collect();
    assert_eq!(stops.len(), 2);
    assert_eq!(stops[0]["unit"], "cups.service");
    assert!(stops
        .iter()
        .all(|c| c["interactive"] == true && c["bus"] == "system"));
    // Internal actions are not callable from outside.
    assert_eq!(
        error_name(
            p.invoke("port_manager", "_killed", r#"{"gen": 1, "token": 1}"#)
                .unwrap_err()
        ),
        format!("{ERR}.InvalidArgs")
    );
}
