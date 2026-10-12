// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests against a real ubikitd on a private session bus.
//! Run them with `make test` (wraps them in dbus-run-session); a plain
//! `cargo test` skips them so it never touches the desktop session.

use std::path::Path;
use std::process::{Child, Command};
use std::sync::Mutex;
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

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

macro_rules! guard {
    () => {
        if std::env::var_os("UBIKIT_TEST_BUS").is_none() {
            eprintln!("skipped: run through `make test`");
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
    let daemon = Daemon { child };
    let conn = zbus::blocking::Connection::session().expect("session bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus
        .name_has_owner("io.github.furkan.Ubikit1".try_into().unwrap())
        .unwrap()
    {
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
    assert_eq!(report["applied"], 7);
    assert_eq!(report["skipped"], json!([]));

    let again = parse(p.export_settings().unwrap());
    assert_eq!(
        again["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"],
        90
    );
}
