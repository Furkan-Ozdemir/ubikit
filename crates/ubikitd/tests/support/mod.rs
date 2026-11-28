// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared harness of the D-Bus tests: a real ubikitd on a private session
//! bus (`make test` runs them through tests/tools/isolated-bus.sh).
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
    fn restart(&self) -> zbus::Result<()>;
    fn quit(&self) -> zbus::Result<()>;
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

impl Daemon {
    /// Waits up to `limit` for the daemon to exit on its own.
    pub fn wait_exit(&mut self, limit: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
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

/// Why a daemon must not be started here even on a private bus, or `None`.
/// A bus from a bare `dbus-run-session` still sees the real HOME and XDG
/// folders, so it can activate the user's installed ubikitd (the Phase 6
/// incident); only tests/tools/isolated-bus.sh points HOME at a throwaway
/// `/tmp/ubk-bus.*` folder before the bus starts. Without a test bus the
/// tests are skipped by `skip_reason`.
pub fn isolation_problem(home: &str, test_bus: Option<&str>) -> Option<String> {
    match test_bus {
        None | Some("") => None,
        Some(_) if home.starts_with("/tmp/ubk-bus.") => None,
        Some(_) => {
            Some("run D-Bus tests through tests/tools/isolated-bus.sh (make test)".to_string())
        }
    }
}

/// Panics unless this test runs inside tests/tools/isolated-bus.sh.
fn assert_isolated() {
    let home = std::env::var("HOME").unwrap_or_default();
    let test_bus = std::env::var("UBIKIT_TEST_BUS").ok();
    if let Some(problem) = isolation_problem(&home, test_bus.as_deref()) {
        panic!("{problem}");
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
    assert_isolated();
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
        .env("GIO_USE_VFS", "local")
        .env("XDG_STATE_HOME", state_dir);
    // The Phase 5 features read HOME and the other XDG folders (data,
    // Downloads, the spool in the runtime folder): keep them off the user's.
    let mut name = state_dir.file_name().unwrap_or_default().to_os_string();
    name.push("-xdg");
    let xdg = state_dir.with_file_name(name);
    for (key, sub) in [
        ("HOME", "home"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_RUNTIME_DIR", "runtime"),
    ] {
        std::fs::create_dir_all(xdg.join(sub)).unwrap();
        command.env(key, xdg.join(sub));
    }
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(xdg.join("runtime"), std::fs::Permissions::from_mode(0o700))
            .unwrap();
    }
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
    let conn = wait_ready(&mut daemon);
    (daemon, conn)
}

/// Waits until the daemon owns its bus name; panics if it exits first or if
/// the name stays with another process. Nothing is asked about the name
/// before name_has_owner reports an owner (that call never activates
/// anything). Right after a daemon restart the bus may still list the old
/// owner for a moment, so a foreign pid is only fatal at the deadline.
fn wait_ready(daemon: &mut Daemon) -> zbus::blocking::Connection {
    let conn = zbus::blocking::Connection::session().expect("session bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let ours = daemon.child.id();
    let mut foreign = None;
    loop {
        let name = || "io.github.furkan.Ubikit1".try_into().unwrap();
        if dbus.name_has_owner(name()).unwrap() {
            // NameHasNoOwner here means the old owner just left: poll again.
            match dbus.get_connection_unix_process_id(name()) {
                Ok(owner) if owner == ours => return conn,
                Ok(owner) => foreign = Some(owner),
                Err(_) => {}
            }
        }
        if let Some(status) = daemon.child.try_wait().expect("poll ubikitd") {
            panic!("ubikitd exited early with {status}");
        }
        if Instant::now() >= deadline {
            match foreign {
                Some(owner) => panic!(
                    "io.github.furkan.Ubikit1 belongs to pid {owner}, not the test daemon {ours}"
                ),
                None => panic!("ubikitd did not appear on the bus"),
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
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

/// Throwaway HOME and XDG folders for one desktop-fake daemon, with a
/// Downloads folder named in user-dirs.dirs.
pub struct FakeHome {
    pub root: std::path::PathBuf,
}

impl FakeHome {
    pub fn new(name: &str) -> FakeHome {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_state(&format!("desktop-{name}"));
        for dir in [
            "home/Downloads",
            "data",
            "state",
            "config",
            "cache",
            "runtime",
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::set_permissions(root.join("runtime"), std::fs::Permissions::from_mode(0o700))
            .unwrap();
        std::fs::write(
            root.join("config/user-dirs.dirs"),
            format!(
                "XDG_DOWNLOAD_DIR=\"{}\"\n",
                root.join("home/Downloads").display()
            ),
        )
        .unwrap();
        FakeHome { root }
    }

    pub fn path(&self, sub: &str) -> std::path::PathBuf {
        self.root.join(sub)
    }

    pub fn env(&self) -> Vec<(String, String)> {
        [
            ("HOME", "home"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_RUNTIME_DIR", "runtime"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), self.root.join(v).display().to_string()))
        .collect()
    }
}

impl Drop for FakeHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// ubikitd with `UBIKIT_DESKTOP_FAKE=1` (spec §15.8), memory GSettings and
/// the given extra environment (usually `FakeHome::env`).
pub fn spawn_daemon_with_desktop_fake(
    env: &[(&str, &str)],
) -> (Daemon, zbus::blocking::Connection) {
    assert_isolated();
    // The Phase 5 features write under HOME and XDG: never the user's.
    for key in [
        "HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        assert!(
            env.iter().any(|(k, _)| *k == key),
            "{key} must point at a temporary folder (FakeHome::env)"
        );
    }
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
        .env("UBIKIT_DESKTOP_FAKE", "1")
        // Plain local files: no gvfsd is activated on the test bus.
        .env("GIO_USE_VFS", "local")
        .env_remove("UBIKIT_AUDIO_BACKEND")
        .env_remove("UBIKIT_AUDIO_FAKE_FIXTURE")
        .env_remove("UBIKIT_SYSTEM_SOURCE")
        .env_remove("UBIKIT_SYSTEM_FAKE_FIXTURE");
    for (key, value) in env {
        command.env(key, value);
    }
    let child = command.spawn().expect("spawn ubikitd");
    let mut daemon = Daemon { child };
    let conn = wait_ready(&mut daemon);
    // The bus name comes before the Testing object is exported.
    wait_until("the Testing object", || {
        conn.call_method(
            Some("io.github.furkan.Ubikit1"),
            "/io/github/furkan/Ubikit/Testing",
            Some("org.freedesktop.DBus.Peer"),
            "Ping",
            &(),
        )
        .is_ok()
    });
    (daemon, conn)
}

/// `FakeHome::env` as the borrowed pairs `spawn_daemon_with_desktop_fake` takes.
pub fn pairs(env: &[(String, String)]) -> Vec<(&str, &str)> {
    env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}
