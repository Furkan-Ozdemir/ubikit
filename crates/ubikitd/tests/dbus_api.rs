// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests against a real ubikitd on a private session bus.
//! Run them with `make test` (wraps them in dbus-run-session); a plain
//! `cargo test` skips them so it never touches the desktop session.

use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

static SERIAL: Mutex<()> = Mutex::new(());

const ERR: &str = "io.github.furkan.Ubikit1.Error";

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit"
)]
trait Ubikit {
    fn get_catalog(&self) -> zbus::Result<String>;
    fn set_installed(&self, id: &str, installed: bool) -> zbus::Result<()>;
    fn apply_preset(&self, preset: &str) -> zbus::Result<()>;
    fn invoke(&self, feature: &str, action: &str, args_json: &str) -> zbus::Result<String>;
    fn get_state(&self, feature: &str) -> zbus::Result<String>;
    fn open_settings(&self, page: &str) -> zbus::Result<()>;
    fn export_settings(&self) -> zbus::Result<String>;
    fn import_settings(&self, json: &str) -> zbus::Result<String>;
    #[zbus(signal)]
    fn feature_state_changed(&self, feature: String, state: String) -> zbus::Result<()>;
    #[zbus(signal)]
    fn catalog_changed(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn api_version(&self) -> zbus::Result<u32>;
}

struct Daemon {
    child: Child,
}

impl Daemon {
    /// Sends SIGTERM and waits for a clean exit.
    fn terminate(&mut self) -> ExitStatus {
        let status = Command::new("kill")
            .arg("-TERM")
            .arg(self.child.id().to_string())
            .status()
            .unwrap();
        assert!(status.success());
        self.child.wait().unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Why these tests must not run, or `None` on a private bus. The Makefile
/// exports the address of the bus it created in `UBIKIT_TEST_BUS`; running
/// against any other session bus (the desktop's) could start or replace the
/// user's real service.
fn skip_reason(test_bus: Option<&str>, session_bus: Option<&str>) -> Option<&'static str> {
    match (test_bus, session_bus) {
        (None | Some(""), _) => Some("UBIKIT_TEST_BUS is not set; run through `make test`"),
        (_, None | Some("")) => Some("DBUS_SESSION_BUS_ADDRESS is not set"),
        (Some(a), Some(b)) if a != b => {
            Some("UBIKIT_TEST_BUS differs from DBUS_SESSION_BUS_ADDRESS, so this is not the private test bus")
        }
        _ => None,
    }
}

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

macro_rules! guard {
    () => {
        let test_bus = std::env::var("UBIKIT_TEST_BUS").ok();
        let session_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        if let Some(reason) = skip_reason(test_bus.as_deref(), session_bus.as_deref()) {
            eprintln!("skipped: {reason}");
            return;
        }
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    };
}

const FIXTURE: &str = r#"{
  "sinks": [
    {"id": "builtin", "description": "Built-in Audio", "card_props": {"device.form_factor": "internal"}},
    {"id": "spk", "description": "Ubikit Test Speakers"}
  ],
  "sources": [
    {"id": "builtin-mic", "description": "Built-in Mic", "muted": true},
    {"id": "usb-mic", "description": "USB Mic"}
  ],
  "streams": [
    {"id": 11, "props": {"application.id": "ubikit.test.a", "application.name": "Ubikit A"}, "sink": "builtin"}
  ],
  "default_sink": "builtin",
  "default_source": "usb-mic"
}"#;

fn temp_state(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ubikit-dbus-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start() -> (Daemon, zbus::blocking::Connection) {
    start_in(&temp_state("default"))
}

/// Starts ubikitd on the fake sound backend (tests never touch real audio).
fn start_in(state_dir: &Path) -> (Daemon, zbus::blocking::Connection) {
    start_with(state_dir, true)
}

/// `fake_audio = false` leaves the real backend selected; that is safe here
/// only because no sound feature is installed, so Pulse never connects.
fn start_with(state_dir: &Path, fake_audio: bool) -> (Daemon, zbus::blocking::Connection) {
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
    assert!(
        schemas.join("gschemas.compiled").exists(),
        "run `make schemas` first"
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_ubikitd"));
    command
        .env("GSETTINGS_SCHEMA_DIR", &schemas)
        .env("GSETTINGS_BACKEND", "memory")
        .env("UBIKIT_NO_WIZARD", "1")
        .env("UBIKIT_LOG", "debug")
        .env("XDG_STATE_HOME", state_dir);
    if fake_audio {
        command
            .env("UBIKIT_AUDIO_BACKEND", "fake")
            .env("UBIKIT_AUDIO_FAKE_FIXTURE", FIXTURE);
    } else {
        command
            .env_remove("UBIKIT_AUDIO_BACKEND")
            .env_remove("UBIKIT_AUDIO_FAKE_FIXTURE");
    }
    let child = command.spawn().expect("spawn ubikitd");
    // Dropping `daemon` kills the child, including on the panics below.
    let mut daemon = Daemon { child };
    let conn = zbus::blocking::Connection::session().expect("session bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus
        .name_has_owner("io.github.furkan.Ubikit1".try_into().unwrap())
        .unwrap()
    {
        if let Some(status) = daemon.child.try_wait().expect("poll ubikitd") {
            panic!("ubikitd exited early with {status}");
        }
        assert!(
            Instant::now() < deadline,
            "ubikitd did not appear on the bus"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, conn)
}

fn proxy(conn: &zbus::blocking::Connection) -> UbikitProxyBlocking<'static> {
    UbikitProxyBlocking::new(conn).unwrap()
}

fn error_name(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        other => panic!("unexpected error {other:?}"),
    }
}

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

fn catalog(p: &UbikitProxyBlocking) -> Value {
    parse(p.get_catalog().unwrap())
}

fn feature(c: &Value, id: &str) -> Value {
    c["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == id)
        .unwrap()
        .clone()
}

fn state(p: &UbikitProxyBlocking, id: &str) -> Value {
    parse(p.get_state(id).unwrap())
}

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1.Testing",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit/Testing"
)]
trait Testing {
    fn apply(&self, ops_json: &str) -> zbus::Result<String>;
    fn calls(&self) -> zbus::Result<String>;
}

fn testing(conn: &zbus::blocking::Connection) -> TestingProxyBlocking<'static> {
    TestingProxyBlocking::new(conn).unwrap()
}

fn apply(t: &TestingProxyBlocking, ops: Value) -> Value {
    parse(t.apply(&ops.to_string()).unwrap())
}

/// Polls Calls() until one matches; returns everything seen so far.
fn wait_call(t: &TestingProxyBlocking, what: &str, ok: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut seen = Vec::new();
    wait_until(what, || {
        seen.extend(
            parse(t.calls().unwrap())
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        seen.iter().any(&ok)
    });
    seen
}

fn invoke(p: &UbikitProxyBlocking, feature: &str, action: &str, args: Value) -> Value {
    parse(p.invoke(feature, action, &args.to_string()).unwrap())
}

fn install(p: &UbikitProxyBlocking, id: &str) {
    p.set_installed(id, true).unwrap();
    wait_until(&format!("{id} running"), || {
        state(p, id)["status"] == "running"
    });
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
        ubikit_core::catalog::CATALOG.len()
    );
    assert_eq!(c["groups"].as_array().unwrap().len(), 8);
    assert_eq!(c["presets"].as_array().unwrap().len(), 3);
    assert_eq!(feature(&c, "mixer")["implemented"], true);
    assert_eq!(feature(&c, "switcher")["implemented"], false);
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
    assert_eq!(report["applied"], 84);
    assert_eq!(report["skipped"], json!([]));

    let again = parse(p.export_settings().unwrap());
    assert_eq!(
        again["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"],
        90
    );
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

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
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
