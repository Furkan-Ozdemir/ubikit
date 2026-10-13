// SPDX-License-Identifier: GPL-3.0-or-later
//! The helper on a private bus with a fake polkit, a fixture /sys and a fake
//! smartctl. Run with `make test` (dbus-run-session); a plain `cargo test`
//! skips these so it never touches a real bus.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use zbus::zvariant::OwnedValue;

const BUS: &str = "io.github.furkan.UbikitHelper1";
const PATH: &str = "/io/github/furkan/UbikitHelper";
const ERR: &str = "io.github.furkan.UbikitHelper1.Error";

static SERIAL: Mutex<()> = Mutex::new(());

/// What the fake polkit answers: (authorized, details).
#[derive(Clone, Default)]
struct Answer(Arc<Mutex<(bool, HashMap<String, String>)>>);

/// The last request the fake polkit saw: (subject kind, subject name,
/// action id, flags).
type Request = (String, String, String, u32);

#[derive(Clone, Default)]
struct Requests(Arc<Mutex<Option<Request>>>);

impl Requests {
    fn take(&self) -> Option<Request> {
        self.0.lock().unwrap().take()
    }
}

struct FakeAuthority(Answer, Requests);

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl FakeAuthority {
    fn check_authorization(
        &self,
        subject: (String, HashMap<String, OwnedValue>),
        action_id: String,
        _details: HashMap<String, String>,
        flags: u32,
        _cancellation_id: String,
    ) -> (bool, bool, HashMap<String, String>) {
        let name = subject
            .1
            .get("name")
            .and_then(|v| String::try_from(v.clone()).ok())
            .unwrap_or_default();
        *self.1 .0.lock().unwrap() = Some((subject.0, name, action_id, flags));
        let (ok, details) = self.0 .0.lock().unwrap().clone();
        (ok, false, details)
    }
}

struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn bus() -> Option<String> {
    let test = std::env::var("UBIKIT_TEST_BUS")
        .ok()
        .filter(|v| !v.is_empty())?;
    (std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref() == Some(test.as_str()))
        .then_some(test)
}

fn tree(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ubikit-helper-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let rapl = dir.join("root/sys/class/powercap/intel-rapl:1");
    fs::create_dir_all(&rapl).unwrap();
    fs::write(rapl.join("name"), "psys\n").unwrap();
    fs::write(rapl.join("max_energy_range_uj"), "262143328850\n").unwrap();
    fs::write(rapl.join("energy_uj"), "5000000\n").unwrap();
    fs::create_dir_all(dir.join("root/sys/block/sda")).unwrap();
    let smartctl = dir.join("smartctl");
    fs::write(
        &smartctl,
        "#!/bin/sh\necho '{\"serial_number\":\"SERIAL123\",\"model_name\":\"MODEL\",\"smart_status\":{\"passed\":true},\"power_cycle_count\":912,\"nvme_smart_health_information_log\":{\"percentage_used\":7,\"data_units_read\":3,\"data_units_written\":2}}'\n",
    )
    .unwrap();
    fs::set_permissions(&smartctl, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn start(address: &str, dir: &Path) -> (Helper, zbus::blocking::Connection) {
    let child = Command::new(env!("CARGO_BIN_EXE_ubikit-privileged-helper"))
        .env("UBIKIT_HELPER_BUS", address)
        .env("UBIKIT_HELPER_ROOT", dir.join("root"))
        .env("UBIKIT_HELPER_STATE", dir.join("state"))
        .env("UBIKIT_HELPER_SMARTCTL", dir.join("smartctl"))
        .spawn()
        .unwrap();
    let helper = Helper(child);
    let conn = zbus::blocking::connection::Builder::address(address)
        .unwrap()
        .build()
        .unwrap();
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus.name_has_owner(BUS.try_into().unwrap()).unwrap() {
        assert!(Instant::now() < deadline, "helper did not appear");
        std::thread::sleep(Duration::from_millis(50));
    }
    (helper, conn)
}

fn call(
    conn: &zbus::blocking::Connection,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> Result<String, String> {
    let proxy = zbus::blocking::Proxy::new(conn, BUS, PATH, BUS).unwrap();
    proxy
        .call::<_, _, String>(method, body)
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => panic!("unexpected {other:?}"),
        })
}

/// `Grant` as ubikitd sends it: with the interactive-authorization flag.
fn grant_interactive(conn: &zbus::blocking::Connection, cap: &str) -> Result<(), String> {
    let proxy = zbus::blocking::Proxy::new(conn, BUS, PATH, BUS).unwrap();
    proxy
        .call_with_flags::<_, _, ()>(
            "Grant",
            zbus::proxy::MethodFlags::AllowInteractiveAuth.into(),
            &(cap,),
        )
        .map(|_| ())
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => panic!("unexpected {other:?}"),
        })
}

fn call_unit(conn: &zbus::blocking::Connection, method: &str, cap: &str) -> Result<(), String> {
    let proxy = zbus::blocking::Proxy::new(conn, BUS, PATH, BUS).unwrap();
    proxy
        .call::<_, _, ()>(method, &(cap,))
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => panic!("unexpected {other:?}"),
        })
}

#[test]
fn grants_reads_and_revokes_for_the_calling_user() {
    let Some(address) = bus() else {
        eprintln!("skipped: run through `make test`");
        return;
    };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let answer = Answer::default();
    let requests = Requests::default();
    let _polkit = zbus::blocking::connection::Builder::address(address.as_str())
        .unwrap()
        .name("org.freedesktop.PolicyKit1")
        .unwrap()
        .serve_at(
            "/org/freedesktop/PolicyKit1/Authority",
            FakeAuthority(answer.clone(), requests.clone()),
        )
        .unwrap()
        .build()
        .unwrap();
    let dir = tree("grants");
    let (_helper, conn) = start(&address, &dir);

    let status: Value = serde_json::from_str(&call(&conn, "GetStatus", &()).unwrap()).unwrap();
    assert_eq!(status["version"], 1);
    assert_eq!(
        status["caps"]["system_power"],
        json!({"supported": true, "granted": false, "reason": null})
    );
    assert_eq!(status["caps"]["disk_health"]["supported"], true);
    assert_eq!(
        call(&conn, "ReadPower", &()),
        Err(format!("{ERR}.NotAuthorized"))
    );

    *answer.0.lock().unwrap() = (false, HashMap::new());
    assert_eq!(
        call_unit(&conn, "Grant", "system_power"),
        Err(format!("{ERR}.NotAuthorized"))
    );
    // polkit judges the caller's own bus name; no interaction unless asked.
    let me = conn.unique_name().unwrap().to_string();
    assert_eq!(
        requests.take(),
        Some((
            "system-bus-name".to_string(),
            me.clone(),
            "io.github.furkan.Ubikit.grant-power-readings".to_string(),
            0
        ))
    );
    *answer.0.lock().unwrap() = (
        false,
        HashMap::from([("polkit.dismissed".to_string(), "true".to_string())]),
    );
    assert_eq!(
        call_unit(&conn, "Grant", "system_power"),
        Err(format!("{ERR}.Cancelled"))
    );
    *answer.0.lock().unwrap() = (true, HashMap::new());
    assert_eq!(grant_interactive(&conn, "system_power"), Ok(()));
    assert_eq!(
        requests.take(),
        Some((
            "system-bus-name".to_string(),
            me.clone(),
            "io.github.furkan.Ubikit.grant-power-readings".to_string(),
            1
        ))
    );
    assert_eq!(
        call_unit(&conn, "Grant", "everything"),
        Err(format!("{ERR}.InvalidArgs"))
    );
    assert_eq!(requests.take(), None);

    let grants = fs::read_to_string(dir.join("state/grants.json")).unwrap();
    assert!(grants.contains("system_power"));
    assert_eq!(
        fs::metadata(dir.join("state/grants.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    // First call: a baseline. Within a second: the same answer. Later: watts.
    let first: Value = serde_json::from_str(&call(&conn, "ReadPower", &()).unwrap()).unwrap();
    assert_eq!(first["domains"], json!([{"name": "psys", "watts": null}]));
    fs::write(
        dir.join("root/sys/class/powercap/intel-rapl:1/energy_uj"),
        "23440000\n",
    )
    .unwrap();
    assert_eq!(call(&conn, "ReadPower", &()).unwrap(), first.to_string());
    std::thread::sleep(Duration::from_millis(1100));
    let later: Value = serde_json::from_str(&call(&conn, "ReadPower", &()).unwrap()).unwrap();
    let watts = later["domains"][0]["watts"].as_f64().unwrap();
    assert!(watts > 0.0 && (watts * 10.0).fract() == 0.0, "{watts}");
    assert!(!later.to_string().contains("23440000"));

    assert_eq!(
        call(&conn, "ReadDiskHealth", &("../sda",)),
        Err(format!("{ERR}.InvalidArgs"))
    );
    assert_eq!(
        call(&conn, "ReadDiskHealth", &("sdz",)),
        Err(format!("{ERR}.InvalidArgs"))
    );
    assert_eq!(
        call(&conn, "ReadDiskHealth", &("sda",)),
        Err(format!("{ERR}.NotAuthorized"))
    );
    grant_interactive(&conn, "disk_health").unwrap();
    assert_eq!(
        requests.take().map(|r| (r.2, r.3)),
        Some(("io.github.furkan.Ubikit.grant-disk-health".to_string(), 1))
    );
    let smart = call(&conn, "ReadDiskHealth", &("sda",)).unwrap();
    let v: Value = serde_json::from_str(&smart).unwrap();
    assert_eq!(
        (
            v["status"].clone(),
            v["health"].clone(),
            v["power_cycles"].clone()
        ),
        (json!("verified"), json!(93), json!(912))
    );
    assert!(!smart.contains("SERIAL") && !smart.contains("MODEL"));

    call_unit(&conn, "Revoke", "system_power").unwrap();
    assert_eq!(
        call(&conn, "ReadPower", &()),
        Err(format!("{ERR}.NotAuthorized"))
    );
    let proxy = zbus::blocking::Proxy::new(&conn, BUS, PATH, BUS).unwrap();
    assert_eq!(proxy.get_property::<u32>("Version").unwrap(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsupported_capabilities_are_reported_and_refused() {
    let Some(address) = bus() else { return };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tree("unsupported");
    fs::remove_file(dir.join("smartctl")).unwrap();
    fs::remove_dir_all(dir.join("root/sys/class/powercap")).unwrap();
    let (_helper, conn) = start(&address, &dir);
    let status: Value = serde_json::from_str(&call(&conn, "GetStatus", &()).unwrap()).unwrap();
    assert_eq!(
        status["caps"]["system_power"],
        json!({"supported": false, "granted": false, "reason": "hardware"})
    );
    assert_eq!(status["caps"]["disk_health"]["reason"], "missing_tool");
    assert_eq!(
        call_unit(&conn, "Grant", "disk_health"),
        Err(format!("{ERR}.Unsupported"))
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dry_run_lists_every_file() {
    let out = Command::new(env!("CARGO_BIN_EXE_ubikit-privileged-helper"))
        .args(["--self-install", "--dry-run"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "/usr/local/libexec/ubikit/ubikit-privileged-helper",
            "/usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service",
            "/etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf",
            "/usr/local/lib/systemd/system/ubikit-helper.service",
            "/usr/local/share/polkit-1/actions/io.github.furkan.Ubikit.policy",
            "/var/lib/ubikit-helper/grants.json",
        ]
    );
}
