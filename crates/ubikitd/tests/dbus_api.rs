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

fn start() -> (Daemon, zbus::blocking::Connection) {
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
    assert!(
        schemas.join("gschemas.compiled").exists(),
        "run `make schemas` first"
    );
    let child = Command::new(env!("CARGO_BIN_EXE_ubikitd"))
        .env("GSETTINGS_SCHEMA_DIR", &schemas)
        .env("GSETTINGS_BACKEND", "memory")
        .env("UBIKIT_NO_WIZARD", "1")
        .env("UBIKIT_LOG", "debug")
        .spawn()
        .expect("spawn ubikitd");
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
    assert_eq!(feature(&c, "mixer")["implemented"], false);
    assert_eq!(state(&p, "mixer"), json!({"status": "stopped"}));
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
        error_name(p.set_installed("mixer", true).unwrap_err()),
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
    assert_eq!(report["applied"], 31);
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
