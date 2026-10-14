// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared harness of the D-Bus tests: a real ubikitd on a private session
//! bus (`make test` wraps the tests in dbus-run-session).
#![allow(dead_code)]

use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

pub static SERIAL: Mutex<()> = Mutex::new(());

pub const ERR: &str = "io.github.furkan.Ubikit1.Error";

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit"
)]
pub trait Ubikit {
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

pub struct Daemon {
    pub child: Child,
}

impl Daemon {
    /// Sends SIGTERM and waits for a clean exit.
    pub fn terminate(&mut self) -> ExitStatus {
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
pub fn skip_reason(test_bus: Option<&str>, session_bus: Option<&str>) -> Option<&'static str> {
    match (test_bus, session_bus) {
        (None | Some(""), _) => Some("UBIKIT_TEST_BUS is not set; run through `make test`"),
        (_, None | Some("")) => Some("DBUS_SESSION_BUS_ADDRESS is not set"),
        (Some(a), Some(b)) if a != b => {
            Some("UBIKIT_TEST_BUS differs from DBUS_SESSION_BUS_ADDRESS, so this is not the private test bus")
        }
        _ => None,
    }
}

#[macro_export]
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

pub const FIXTURE: &str = r#"{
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

pub fn temp_state(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ubikit-dbus-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn start() -> (Daemon, zbus::blocking::Connection) {
    start_in(&temp_state("default"))
}

/// Starts ubikitd on the fake sound backend (tests never touch real audio).
pub fn start_in(state_dir: &Path) -> (Daemon, zbus::blocking::Connection) {
    start_with(state_dir, true)
}

/// `fake_audio = false` leaves the real backend selected; that is safe here
/// only because no sound feature is installed, so Pulse never connects.
pub fn start_with(state_dir: &Path, fake_audio: bool) -> (Daemon, zbus::blocking::Connection) {
    start_opts(state_dir, fake_audio, None)
}

/// `system`: run the monitor on the fake system sources with this fixture
/// (JSON `FakeSnapshot`); `None` keeps the real sources, which is safe only
/// while no monitor feature is installed.
pub fn start_opts(
    state_dir: &Path,
    fake_audio: bool,
    system: Option<&str>,
) -> (Daemon, zbus::blocking::Connection) {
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
    match system {
        Some(fixture) => {
            command
                .env("UBIKIT_SYSTEM_SOURCE", "fake")
                .env("UBIKIT_SYSTEM_FAKE_FIXTURE", fixture);
        }
        None => {
            command
                .env_remove("UBIKIT_SYSTEM_SOURCE")
                .env_remove("UBIKIT_SYSTEM_FAKE_FIXTURE");
        }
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

pub fn proxy(conn: &zbus::blocking::Connection) -> UbikitProxyBlocking<'static> {
    UbikitProxyBlocking::new(conn).unwrap()
}

pub fn error_name(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        other => panic!("unexpected error {other:?}"),
    }
}

pub fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

pub fn catalog(p: &UbikitProxyBlocking) -> Value {
    parse(p.get_catalog().unwrap())
}

pub fn feature(c: &Value, id: &str) -> Value {
    c["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == id)
        .unwrap()
        .clone()
}

pub fn state(p: &UbikitProxyBlocking, id: &str) -> Value {
    parse(p.get_state(id).unwrap())
}

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1.Testing",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit/Testing"
)]
pub trait Testing {
    fn apply(&self, ops_json: &str) -> zbus::Result<String>;
    fn calls(&self) -> zbus::Result<String>;
}

pub fn testing(conn: &zbus::blocking::Connection) -> TestingProxyBlocking<'static> {
    TestingProxyBlocking::new(conn).unwrap()
}

pub fn apply(t: &TestingProxyBlocking, ops: Value) -> Value {
    parse(t.apply(&ops.to_string()).unwrap())
}

/// Polls Calls() until one matches; returns everything seen so far.
pub fn wait_call(t: &TestingProxyBlocking, what: &str, ok: impl Fn(&Value) -> bool) -> Vec<Value> {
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

pub fn invoke(p: &UbikitProxyBlocking, feature: &str, action: &str, args: Value) -> Value {
    parse(p.invoke(feature, action, &args.to_string()).unwrap())
}

pub fn install(p: &UbikitProxyBlocking, id: &str) {
    p.set_installed(id, true).unwrap();
    wait_until(&format!("{id} running"), || {
        state(p, id)["status"] == "running"
    });
}

pub fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}
