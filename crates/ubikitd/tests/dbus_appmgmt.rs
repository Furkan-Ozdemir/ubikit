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

#[test]
fn kill_process_over_dbus() {
    guard!();
    let home = FakeHome::new("kill-process");
    let (_daemon, conn) = start_mgmt(&home, "{}");
    let p = proxy(&conn);
    let t = testing(&conn);
    assert_eq!(feature(&catalog(&p), "kill_process")["implemented"], true);
    let user = "/user.slice/user-1000.slice/user@1000.service/app.slice";
    let tab = |n: &str| format!("vte-spawn-{n}b2c3d4e-0000-1111-2222-333344445555.scope");
    let tab_cgroup = |n: &str| format!("{user}/app-org.example.Term.slice/{}", tab(n));
    apply(
        &t,
        json!([
            {"op": "desk_procs", "rows": [
                {"pid": 1, "start": 1, "uid": 0, "comm": "systemd"},
                {"pid": 600, "start": 50, "ppid": 1, "uid": 0, "comm": "cupsd",
                 "cgroup": "/system.slice/cups.service"},
                {"pid": 4242, "start": 900, "ppid": 1, "uid": 1000, "comm": "python3",
                 "rss": 300, "exe": "/usr/bin/python3.12"},
                {"pid": 5100, "start": 120, "ppid": 1, "uid": 1000, "comm": "bash",
                 "cgroup": tab_cgroup("1")},
                {"pid": 5101, "start": 121, "ppid": 1, "uid": 1000, "comm": "bash",
                 "cgroup": tab_cgroup("2")}]},
            {"op": "desk_sysfiles", "files": {"passwd": "root:x:0:0::/root:/bin/sh\n"}},
            {"op": "desk_units",
             "user": [{"unit": tab("1"), "cgroup": tab_cgroup("1")},
                      {"unit": tab("2"), "cgroup": tab_cgroup("2")}],
             "system": [{"unit": "cups.service"}]},
        ]),
    );
    install(&p, "kill_process");
    let s = state(&p, "kill_process");
    for key in [
        "status",
        "group_related",
        "sort_column",
        "only_mine",
        "env",
        "rev",
        "busy",
        "pending",
        "last",
    ] {
        assert!(s.get(key).is_some(), "{key} in {s}");
    }
    assert_eq!(s["sort_column"], "cpu");
    assert_eq!(s["pending"], 0);
    let out = invoke(&p, "kill_process", "list", json!({}));
    assert_eq!(out["measured"], false);
    assert_eq!(
        (out["count"].clone(), out["truncated"].clone()),
        (json!(5), json!(0))
    );
    let rows = out["rows"].as_array().unwrap();
    let python = rows.iter().find(|r| r["pid"] == 4242).unwrap();
    for key in [
        "pid",
        "start",
        "ppid",
        "uid",
        "user",
        "name",
        "cpu",
        "rss",
        "app_key",
        "app_name",
        "own",
        "ubikit",
        "protected",
        "warn",
        "service",
    ] {
        assert!(python.get(key).is_some(), "{key} in {python}");
    }
    assert_eq!(python["own"], true);
    assert_eq!(out["paths"]["4242"], "/usr/bin/python3.12");
    let cups = rows.iter().find(|r| r["pid"] == 600).unwrap();
    assert_eq!(
        (cups["user"].clone(), cups["service"].clone()),
        (json!("root"), json!("cups.service"))
    );
    assert_eq!(
        rows.iter().find(|r| r["pid"] == 1).unwrap()["protected"],
        true
    );
    let group = &out["groups"][0];
    for key in [
        "key", "name", "cpu", "rss", "count", "pids", "desktop", "scopes",
    ] {
        assert!(group.get(key).is_some(), "{key} in {group}");
    }
    assert_eq!(group["key"], "app:org.example.Term");
    assert_eq!(group["count"], 2);
    let rev = out["rev"].clone();
    // Destructive actions need `confirmed`.
    assert_eq!(
        error_name(p.invoke("kill_process", "kill", "{}").unwrap_err()),
        format!("{ERR}.InvalidArgs")
    );
    invoke(
        &p,
        "kill_process",
        "kill",
        json!({"rev": rev, "pid": 4242, "start": 900, "signal": "kill", "confirmed": true}),
    );
    // Only the fake desktop's record: no real signal is sent.
    wait_call(&t, "the signal", |c| {
        c["call"] == "signal" && c["pid"] == 4242 && c["start"] == 900 && c["sig"] == "KILL"
    });
    wait_until("the kill result", || {
        state(&p, "kill_process")["last"]["done"] == 1
    });
    // The result moved `rev`: the old confirmation is no longer valid.
    let again = json!({"rev": rev, "app_key": "app:org.example.Term", "confirmed": true});
    assert_eq!(
        error_name(
            p.invoke("kill_process", "kill_app", &again.to_string())
                .unwrap_err()
        ),
        format!("{ERR}.Failed")
    );
    // The user manager's scopes arrive with a list; quit the whole app.
    let rev = invoke(&p, "kill_process", "list", json!({}))["rev"].clone();
    wait_until("the scopes", || {
        // A fresh list (not the 3 s cache) shows them.
        apply(&t, json!([{"op": "sys_advance", "ms": 3000}]));
        invoke(&p, "kill_process", "list", json!({}))["groups"][0]["scopes"] == 2
    });
    invoke(
        &p,
        "kill_process",
        "kill_app",
        json!({"rev": rev, "app_key": "app:org.example.Term", "confirmed": true}),
    );
    let calls = wait_call(&t, "the scope kills", |c| {
        c["call"] == "kill_unit" && c["unit"] == tab("2")
    });
    let kills: Vec<&Value> = calls.iter().filter(|c| c["call"] == "kill_unit").collect();
    assert_eq!(kills.len(), 2);
    assert!(kills
        .iter()
        .all(|c| c["bus"] == "user" && c["signal"] == 15));
    // The scopes went on TERM: after the grace no KILL is needed.
    apply(&t, json!([{"op": "desk_advance", "ms": 5000}]));
    wait_until("the app result", || {
        state(&p, "kill_process")["last"]["action"] == "kill_app"
    });
    let rev = invoke(&p, "kill_process", "list", json!({}))["rev"].clone();
    invoke(
        &p,
        "kill_process",
        "stop_service",
        json!({"rev": rev, "unit": "cups.service", "confirmed": true}),
    );
    let calls = wait_call(&t, "the service stop", |c| c["call"] == "stop_unit");
    let stop = calls.iter().find(|c| c["call"] == "stop_unit").unwrap();
    assert_eq!(
        stop,
        &json!({"call": "stop_unit", "bus": "system", "unit": "cups.service", "interactive": true})
    );
    // The state names no process, unit or path (D16).
    let text = state(&p, "kill_process").to_string();
    for name in ["python3", "bash", "vte-spawn", "cups", "/usr/bin"] {
        assert!(!text.contains(name), "{name} in {text}");
    }
    // Internal actions are not callable from outside.
    assert_eq!(
        error_name(
            p.invoke("kill_process", "_killed", r#"{"gen": 1, "token": 1}"#)
                .unwrap_err()
        ),
        format!("{ERR}.InvalidArgs")
    );
}
