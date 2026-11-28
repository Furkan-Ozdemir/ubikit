// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests against a real ubikitd on a private session bus.
//! Run them with `make test` (wraps them in dbus-run-session); a plain
//! `cargo test` skips them so it never touches the desktop session.

#[macro_use]
mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use support::*;

#[test]
fn only_a_private_bus_is_accepted() {
    assert!(skip_reason(None, Some("unix:path=/run/user/1000/bus")).is_some());
    assert!(skip_reason(Some("1"), Some("unix:path=/run/user/1000/bus")).is_some());
    assert!(skip_reason(Some("unix:abstract=a"), None).is_some());
    assert!(skip_reason(Some("unix:abstract=a"), Some("unix:abstract=b")).is_some());
    assert_eq!(
        skip_reason(Some("unix:abstract=a"), Some("unix:abstract=a")),
        None
    );
}

#[test]
fn isolation_rules() {
    assert_eq!(
        support::isolation_problem("/tmp/ubk-bus.Ab12Cd/home", Some("unix:path=/tmp/x")),
        None
    );
    assert!(support::isolation_problem("/home/furkan", Some("unix:path=/tmp/x")).is_some());
    assert!(support::isolation_problem("/tmp/other/home", Some("unix:path=/tmp/x")).is_some());
    assert_eq!(support::isolation_problem("/home/furkan", None), None); // skip_reason handles it
}

/// tests/tools/isolated-bus.sh runs the bus on a config with one empty
/// service folder: nothing (no Ubikit, no portal, no file manager) can be
/// activated from it.
#[test]
fn the_test_bus_activates_nothing() {
    guard!();
    let conn = zbus::blocking::Connection::session().expect("session bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let names: Vec<String> = dbus
        .list_activatable_names()
        .unwrap()
        .iter()
        .map(|n| n.to_string())
        .collect();
    assert_eq!(names, ["org.freedesktop.DBus"]);
}

#[test]
fn catalog_and_api_version() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(p.api_version().unwrap(), 1);
    let c = catalog(&p);
    assert_eq!(
        c["features"].as_array().unwrap().len(),
        ubikit_core::catalog::visible().count()
    );
    assert_eq!(c["groups"].as_array().unwrap().len(), 5);
    assert_eq!(c["presets"].as_array().unwrap().len(), 2);
    // GSETTINGS_BACKEND=memory: the default, "system" (§27).
    assert_eq!(c["language"], "system");
    assert_eq!(feature(&c, "mixer")["implemented"], true);
    assert!(!c["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["id"] == "switcher"));
    assert_eq!(state(&p, "switcher"), json!({"status": "stopped"}));
}

#[test]
fn errors_have_stable_names() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(
        error_name(p.set_installed("nope", true).unwrap_err()),
        format!("{ERR}.UnknownFeature")
    );
    assert_eq!(
        error_name(p.set_installed("switcher", true).unwrap_err()),
        format!("{ERR}.NotImplemented")
    );
    assert_eq!(
        error_name(p.get_state("nope").unwrap_err()),
        format!("{ERR}.UnknownFeature")
    );
    assert_eq!(
        error_name(p.invoke("mixer", "x", "{").unwrap_err()),
        format!("{ERR}.InvalidArgs")
    );
    assert_eq!(
        error_name(p.apply_preset("nope").unwrap_err()),
        format!("{ERR}.InvalidArgs")
    );
    assert_eq!(
        error_name(p.import_settings("{}").unwrap_err()),
        format!("{ERR}.InvalidImport")
    );
    assert_eq!(
        error_name(p.open_settings("--wizard").unwrap_err()),
        format!("{ERR}.Failed")
    );
}

#[test]
fn export_import_round_trip() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let exported = parse(p.export_settings().unwrap());
    assert_eq!(exported["format"], "ubikit-settings");

    let mut edited = exported.clone();
    edited["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"] = json!(90);
    let report = parse(p.import_settings(&edited.to_string()).unwrap());
    assert_eq!(report["applied"], 148);
    assert_eq!(report["skipped"], json!([]));

    let again = parse(p.export_settings().unwrap());
    assert_eq!(
        again["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"],
        90
    );
}

#[test]
fn restart_leaves_cleanly_when_no_app_runs() {
    guard!();
    let (mut daemon, conn) = start();
    proxy(&conn).restart().unwrap();
    let status = daemon
        .wait_exit(Duration::from_secs(10))
        .expect("ubikitd left");
    assert!(status.success(), "{status}");
}

/// A stand-in for ubikit-scratchpad: owns its bus name and reports the
/// GApplication actions it is asked to run.
struct FakeApp {
    actions: std::sync::mpsc::Sender<String>,
}

#[zbus::interface(name = "org.freedesktop.Application")]
impl FakeApp {
    fn activate_action(
        &self,
        action: String,
        _params: Vec<zbus::zvariant::OwnedValue>,
        _platform: std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
    ) {
        let _ = self.actions.send(action);
    }
}

#[test]
fn restart_waits_for_a_running_app_to_quit() {
    guard!();
    let (mut daemon, conn) = start();
    let (tx, actions) = std::sync::mpsc::channel();
    let app = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("io.github.furkan.Ubikit.Scratchpad")
        .unwrap()
        .serve_at(
            "/io/github/furkan/Ubikit/Scratchpad",
            FakeApp { actions: tx },
        )
        .unwrap()
        .build()
        .unwrap();
    let p = proxy(&conn);
    // Restart answers once the apps have quit.
    let restart = in_thread(&conn, |p| p.restart());
    assert_eq!(
        actions.recv_timeout(Duration::from_secs(5)).unwrap(),
        "quit"
    );
    // While the app is still saving, the service keeps serving it.
    std::thread::sleep(Duration::from_millis(500));
    assert!(daemon.child.try_wait().unwrap().is_none(), "left too early");
    assert_eq!(state(&p, "scratchpad"), json!({"status": "stopped"}));
    assert!(!restart.is_finished(), "answered before the app quit");
    drop(app);
    restart.join().unwrap().unwrap();
    let status = daemon
        .wait_exit(Duration::from_secs(10))
        .expect("ubikitd left");
    assert!(status.success(), "{status}");
    assert!(actions.try_recv().is_err());
}

/// Runs a blocking call on its own connection's thread.
fn in_thread<T: Send + 'static>(
    conn: &zbus::blocking::Connection,
    call: impl FnOnce(&UbikitProxyBlocking<'static>) -> zbus::Result<T> + Send + 'static,
) -> std::thread::JoinHandle<zbus::Result<T>> {
    let conn = conn.clone();
    std::thread::spawn(move || call(&proxy(&conn)))
}

#[test]
fn an_app_that_does_not_quit_gives_quit_up() {
    guard!();
    let (mut daemon, conn) = start();
    // Like a scratchpad holding notes disk lacks: asked to quit, it stays.
    let (_app, actions) = fake_scratchpad();
    let started = Instant::now();
    let err = proxy(&conn).quit().unwrap_err();
    assert_eq!(actions.try_recv().unwrap(), "quit");
    assert_eq!(error_name(err.clone()), format!("{ERR}.Failed"));
    assert!(
        err.to_string().contains("The scratchpad has unsaved notes"),
        "{err}"
    );
    assert!(started.elapsed() >= Duration::from_secs(4));
    // The service runs on, and a later Quit or Restart is not "under way".
    std::thread::sleep(Duration::from_millis(300));
    assert!(daemon.child.try_wait().unwrap().is_none());
    assert_eq!(state(&proxy(&conn), "keep_awake")["status"], "stopped");
    drop(_app);
    proxy(&conn).restart().unwrap();
    assert!(daemon
        .wait_exit(Duration::from_secs(10))
        .expect("ubikitd left")
        .success());
}

/// Serves a FakeApp as ubikit-scratchpad on the private bus.
fn fake_scratchpad() -> (
    zbus::blocking::Connection,
    std::sync::mpsc::Receiver<String>,
) {
    let (tx, actions) = std::sync::mpsc::channel();
    let app = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("io.github.furkan.Ubikit.Scratchpad")
        .unwrap()
        .serve_at(
            "/io/github/furkan/Ubikit/Scratchpad",
            FakeApp { actions: tx },
        )
        .unwrap()
        .build()
        .unwrap();
    (app, actions)
}

#[test]
fn quit_without_systemd_leaves_after_the_apps() {
    guard!();
    let (mut daemon, conn) = start();
    let (app, actions) = fake_scratchpad();
    let quit = in_thread(&conn, |p| p.quit());
    assert_eq!(
        actions.recv_timeout(Duration::from_secs(5)).unwrap(),
        "quit"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(daemon.child.try_wait().unwrap().is_none(), "left too early");
    drop(app);
    quit.join().unwrap().unwrap();
    let status = daemon
        .wait_exit(Duration::from_secs(10))
        .expect("ubikitd left");
    assert!(status.success(), "{status}");
}

const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit/ubikitd_2eservice";

/// A stand-in for the systemd user manager: ubikitd's pid runs as
/// ubikitd.service, and StopUnit calls are reported.
struct FakeManager {
    pid: u32,
    stops: std::sync::mpsc::Sender<(String, String)>,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl FakeManager {
    #[zbus(name = "GetUnitByPID")]
    fn get_unit_by_pid(&self, pid: u32) -> zbus::fdo::Result<zbus::zvariant::OwnedObjectPath> {
        if pid != self.pid {
            return Err(zbus::fdo::Error::Failed(format!("no unit for {pid}")));
        }
        Ok(zbus::zvariant::OwnedObjectPath::try_from(UNIT_PATH).unwrap())
    }

    fn stop_unit(&self, name: String, mode: String) -> zbus::zvariant::OwnedObjectPath {
        let _ = self.stops.send((name, mode));
        zbus::zvariant::OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/1").unwrap()
    }
}

struct FakeUnit;

#[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
impl FakeUnit {
    #[zbus(property)]
    fn id(&self) -> String {
        "ubikitd.service".to_string()
    }
}

#[test]
fn quit_has_systemd_stop_the_unit() {
    guard!();
    let (mut daemon, conn) = start();
    let (stops_tx, stops) = std::sync::mpsc::channel();
    let _systemd = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("org.freedesktop.systemd1")
        .unwrap()
        .serve_at(
            "/org/freedesktop/systemd1",
            FakeManager {
                pid: daemon.child.id(),
                stops: stops_tx,
            },
        )
        .unwrap()
        .serve_at(UNIT_PATH, FakeUnit)
        .unwrap()
        .build()
        .unwrap();
    proxy(&conn).quit().unwrap();
    assert_eq!(
        stops.recv_timeout(Duration::from_secs(5)).unwrap(),
        ("ubikitd.service".to_string(), "replace".to_string())
    );
    // The service waits for systemd's SIGTERM instead of leaving (and being
    // restarted by Restart=always).
    std::thread::sleep(Duration::from_millis(500));
    assert!(daemon.child.try_wait().unwrap().is_none(), "left by itself");
    assert!(daemon.terminate().success());
}

/// Records calls a fake org.gnome.SessionManager receives.
struct FakeSessionManager {
    log: Arc<Mutex<Vec<String>>>,
    next: u32,
}

#[zbus::interface(name = "org.gnome.SessionManager")]
impl FakeSessionManager {
    fn inhibit(&mut self, app_id: String, _toplevel_xid: u32, _reason: String, flags: u32) -> u32 {
        self.next += 1;
        self.log
            .lock()
            .unwrap()
            .push(format!("inhibit {app_id} {flags}"));
        self.next
    }

    fn uninhibit(&self, cookie: u32) {
        self.log.lock().unwrap().push(format!("uninhibit {cookie}"));
    }
}

fn fake_session_manager() -> (zbus::blocking::Connection, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let conn = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("org.gnome.SessionManager")
        .unwrap()
        .serve_at(
            "/org/gnome/SessionManager",
            FakeSessionManager {
                log: log.clone(),
                next: 0,
            },
        )
        .unwrap()
        .build()
        .unwrap();
    (conn, log)
}

fn log_of(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[test]
fn keep_awake_inhibits_and_expires() {
    guard!();
    let (_sm, log) = fake_session_manager();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(feature(&catalog(&p), "keep_awake")["implemented"], true);

    p.set_installed("keep_awake", true).unwrap();
    assert_eq!(
        state(&p, "keep_awake"),
        json!({"status": "running", "active": false, "until": null})
    );

    let result = parse(
        p.invoke("keep_awake", "activate", r#"{"seconds": 1}"#)
            .unwrap(),
    );
    assert_eq!(result["active"], true);
    assert!(result["until"].as_u64().is_some());
    assert_eq!(log_of(&log), vec!["inhibit io.github.furkan.Ubikit 12"]);

    wait_until("expiry", || state(&p, "keep_awake")["active"] == false);
    assert_eq!(
        log_of(&log),
        vec!["inhibit io.github.furkan.Ubikit 12", "uninhibit 1"]
    );
}

#[test]
fn keep_awake_needs_install_and_signals_state() {
    guard!();
    let (_sm, _log) = fake_session_manager();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(
        error_name(p.invoke("keep_awake", "toggle", "{}").unwrap_err()),
        format!("{ERR}.NotRunning")
    );

    p.set_installed("keep_awake", true).unwrap();
    let mut signals = p.receive_feature_state_changed().unwrap();
    p.invoke("keep_awake", "toggle", "{}").unwrap();
    let signal = signals.next().expect("a FeatureStateChanged signal");
    let args = signal.args().unwrap();
    assert_eq!(args.feature(), "keep_awake");
    assert_eq!(parse(args.state().clone())["active"], true);
}

#[test]
fn uninstall_and_shutdown_release_the_inhibitor() {
    guard!();
    let (_sm, log) = fake_session_manager();
    let (mut daemon, conn) = start();
    let p = proxy(&conn);
    p.set_installed("keep_awake", true).unwrap();
    p.invoke("keep_awake", "toggle", "{}").unwrap();
    p.set_installed("keep_awake", false).unwrap();
    assert_eq!(log_of(&log).last().unwrap(), "uninhibit 1");

    p.set_installed("keep_awake", true).unwrap();
    p.invoke("keep_awake", "toggle", "{}").unwrap();
    assert!(
        daemon.terminate().success(),
        "ubikitd must exit cleanly on SIGTERM"
    );
    assert_eq!(log_of(&log).last().unwrap(), "uninhibit 2");
}

#[test]
fn mixer_state_and_app_volume() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    let s = state(&p, "mixer");
    for key in ["server", "output", "input", "apps", "app_list", "options"] {
        assert!(s.get(key).is_some(), "{key}");
    }
    assert_eq!(s["output"]["current"], "builtin");
    assert_eq!(s["apps"][0]["key"], "ubikit.test.a");
    t.calls().unwrap();

    invoke(
        &p,
        "mixer",
        "set_app_volume",
        json!({"key": "ubikit.test.a", "volume": 0.5}),
    );
    wait_call(&t, "the gain write", |c| {
        c["op"] == "set_stream_gain" && c["id"] == "11" && c["value"] == 0.5
    });
    wait_until("app-volumes saved", || {
        let e = parse(p.export_settings().unwrap());
        e["keys"]["io.github.furkan.Ubikit.mixer/app-volumes"] == r#"{"ubikit.test.a":0.5}"#
    });
    invoke(
        &p,
        "mixer",
        "reset_app_volume",
        json!({"key": "ubikit.test.a"}),
    );
    wait_until("app-volumes cleared", || {
        let e = parse(p.export_settings().unwrap());
        e["keys"]["io.github.furkan.Ubikit.mixer/app-volumes"] == "{}"
    });
}

#[test]
fn switching_the_output_clears_routes_or_reports_failure() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    invoke(
        &p,
        "mixer",
        "set_app_output",
        json!({"key": "ubikit.test.a", "id": "spk"}),
    );
    apply(
        &t,
        json!([{"op": "fail", "method": "set_default", "times": 1}]),
    );
    let s = invoke(&p, "mixer", "set_output", json!({"id": "spk"}));
    assert!(s["output"]["error"]
        .as_str()
        .unwrap()
        .starts_with("Could not switch: "));
    assert_eq!(s["apps"][0]["output"], "spk");
    t.calls().unwrap();
    let s = invoke(&p, "mixer", "set_output", json!({"id": "spk"}));
    assert_eq!(s["output"]["error"], json!(null));
    assert_eq!(s["apps"][0]["output"], "");
    wait_call(&t, "the target to be cleared", |c| {
        c["op"] == "clear_stream_target" && c["id"] == "11"
    });
}

#[test]
fn output_switcher_cycles_and_fails_without_outputs() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "sound_output_switcher");
    invoke(
        &p,
        "sound_output_switcher",
        "set_selected",
        json!({"id": "spk", "selected": true}),
    );
    invoke(
        &p,
        "sound_output_switcher",
        "set_selected",
        json!({"id": "builtin", "selected": true}),
    );
    let r = invoke(&p, "sound_output_switcher", "cycle", json!({}));
    assert_eq!(r["outcome"]["device"]["id"], "spk");
    let r = invoke(&p, "sound_output_switcher", "cycle", json!({}));
    assert_eq!(r["outcome"]["device"]["id"], "builtin");
    apply(
        &t,
        json!([{"op": "remove_sink", "id": "spk"}, {"op": "remove_sink", "id": "builtin"}]),
    );
    let r = invoke(&p, "sound_output_switcher", "cycle", json!({}));
    assert_eq!(r["outcome"]["failed"], true);
    assert_eq!(r["error"], "Select at least one available output.");
}

#[test]
fn priority_switches_on_connect_but_not_on_manual_choice() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "audio_priority");
    // Seeded: builtin (current) first. Put a new device on top.
    apply(
        &t,
        json!([{"op": "add_sink", "device": {"id": "usb", "description": "USB Headset", "card_props": {"device.bus": "usb"}}}]),
    );
    wait_until("usb placed", || {
        state(&p, "audio_priority")["output"]["devices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "usb")
    });
    t.calls().unwrap();
    invoke(
        &p,
        "audio_priority",
        "move",
        json!({"kind": "output", "id": "usb", "index": 0}),
    );
    wait_call(&t, "switch to usb", |c| {
        c["op"] == "set_default" && c["id"] == "usb"
    });
    apply(
        &t,
        json!([{"op": "set_default", "dir": "output", "id": "builtin"}]),
    );
    std::thread::sleep(Duration::from_millis(600));
    let calls = parse(t.calls().unwrap());
    assert!(
        calls
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["op"] != "set_default"),
        "{calls}"
    );
}

#[test]
fn microphone_mute_survives_a_restart() {
    guard!();
    let dir = temp_state("mic");
    {
        let (mut daemon, conn) = start_in(&dir);
        let p = proxy(&conn);
        let t = testing(&conn);
        install(&p, "mic_mute");
        let r = invoke(&p, "mic_mute", "toggle", json!({}));
        assert_eq!(r["outcome"], "muted");
        let calls = wait_call(&t, "usb-mic muted", |c| {
            c["op"] == "set_mute" && c["id"] == "usb-mic"
        });
        assert!(
            calls.iter().all(|c| c["id"] != "builtin-mic"),
            "already muted mics are not claimed"
        );
        assert!(daemon.terminate().success());
    }
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ubikit/mic-mute.json")).unwrap())
            .unwrap();
    assert_eq!(
        file,
        json!({"version": 1, "muted": true, "claimed": ["usb-mic"]})
    );
    let (_daemon, conn) = start_in(&dir);
    let p = proxy(&conn);
    let t = testing(&conn);
    // The memory GSettings backend forgot the install; the state file did not.
    install(&p, "mic_mute");
    assert_eq!(state(&p, "mic_mute")["muted"], true);
    wait_call(&t, "re-mute after restart", |c| {
        c["op"] == "set_mute" && c["id"] == "usb-mic" && c["value"]["muted"] == true
    });
}

#[test]
fn the_testing_object_exists_only_with_the_fake_backend() {
    guard!();
    let (_daemon, conn) = start_with(&temp_state("real-audio"), false);
    // The daemon is up and answers on its normal object ...
    assert_eq!(proxy(&conn).api_version().unwrap(), 1);
    // ... but exposes no Testing object.
    let err = testing(&conn).calls().unwrap_err();
    let name = error_name(err);
    assert!(
        name.ends_with("UnknownObject") || name.ends_with("UnknownMethod"),
        "unexpected error {name}"
    );
}

#[test]
fn internal_actions_are_rejected_from_outside() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    install(&p, "mixer");
    let err = p.invoke("mixer", "_audio", "{}").unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
}

#[test]
fn keep_awake_expiry_cannot_be_forced_from_outside() {
    guard!();
    let (_sm, _log) = fake_session_manager();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    install(&p, "keep_awake");
    p.invoke("keep_awake", "activate", r#"{"seconds": 60}"#)
        .unwrap();
    let err = p
        .invoke("keep_awake", "_expire", r#"{"token": 1}"#)
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    assert_eq!(state(&p, "keep_awake")["active"], true);
}

#[test]
fn a_lost_sound_server_shows_reconnecting() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    apply(&t, json!([{"op": "disconnect"}]));
    wait_until("reconnecting", || {
        state(&p, "mixer")["server"] == "reconnecting"
    });
    assert_eq!(
        error_name(
            p.invoke("mixer", "set_output", r#"{"id":"spk"}"#)
                .unwrap_err()
        ),
        format!("{ERR}.Failed")
    );
    apply(&t, json!([{"op": "reconnect"}]));
    wait_until("connected", || state(&p, "mixer")["server"] == "connected");
}

/// Forwards every FeatureStateChanged signal to a channel so a test can
/// wait for one with a deadline (the blocking iterator has no timeout).
fn signal_channel(p: &UbikitProxyBlocking<'static>) -> std::sync::mpsc::Receiver<(String, Value)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let signals = p.receive_feature_state_changed().unwrap();
    std::thread::spawn(move || {
        for signal in signals {
            let args = signal.args().unwrap();
            let sent = tx.send((args.feature().to_string(), parse(args.state().clone())));
            if sent.is_err() {
                break;
            }
        }
    });
    rx
}

/// Collects signals until each of `features` has reported `server == want`
/// (in any order) or `within` runs out; returns the features still missing.
fn missing_server_signals(
    rx: &std::sync::mpsc::Receiver<(String, Value)>,
    features: &[&str],
    want: &str,
    within: Duration,
) -> Vec<String> {
    let mut missing: Vec<String> = features.iter().map(|f| f.to_string()).collect();
    let deadline = Instant::now() + within;
    while !missing.is_empty() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match rx.recv_timeout(left) {
            Ok((f, state)) if state["server"] == want => missing.retain(|m| *m != f),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    missing
}

#[test]
fn a_connection_change_is_signalled_to_clients() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    install(&p, "mic_mute");
    let rx = signal_channel(&p);
    let features = ["mixer", "mic_mute"];

    apply(&t, json!([{"op": "disconnect"}]));
    let missing = missing_server_signals(&rx, &features, "reconnecting", Duration::from_secs(2));
    assert!(
        missing.is_empty(),
        "no server=reconnecting signal for {missing:?}"
    );

    apply(&t, json!([{"op": "reconnect"}]));
    let missing = missing_server_signals(&rx, &features, "connected", Duration::from_secs(2));
    assert!(
        missing.is_empty(),
        "no server=connected signal for {missing:?}"
    );
}
