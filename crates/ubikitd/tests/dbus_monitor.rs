// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests of the system monitor (spec §14.3): a real ubikitd on a
//! private bus with UBIKIT_SYSTEM_SOURCE=fake, driven by the Testing object
//! (`sys_set`, `sys_advance`, `sys_tick`, `speed_script`, `helper`, …).

#[macro_use]
mod support;

use std::sync::mpsc::Receiver;

use serde_json::{json, Value};
use support::*;

const MONITORS: [&str; 7] = [
    "monitor_cpu",
    "monitor_gpu",
    "monitor_memory",
    "monitor_network",
    "monitor_disk",
    "monitor_power",
    "connected_devices",
];

const MEMINFO: &str = "MemTotal: 16213997 kB\nMemFree: 1048576 kB\nMemAvailable: 7326281 kB\nBuffers: 400000 kB\nCached: 4000000 kB\nAnonPages: 6017580 kB\nShmem: 600000 kB\nSReclaimable: 118306 kB\nSwapTotal: 4194300 kB\nSwapFree: 2411700 kB\n";

fn stat(busy: u64, idle: u64) -> String {
    format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
}

fn psi(some: f64) -> String {
    format!("some avg10={some:.2} avg60=0.00 avg300=0.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=1\n")
}

/// This machine, roughly: one SSD, a USB stick, Wi-Fi, the Logitech receiver,
/// a charging battery and no helper.
fn fixture() -> Value {
    json!({
        "proc_stat": stat(100, 100), "uptime": 273600.0,
        "meminfo": MEMINFO, "psi_memory": psi(0.0),
        "hwmons": [{"name": "coretemp", "temps": [{"label": "Core 0", "celsius": 67.0}]}],
        "gpus": [{"pci": "0000:00:02.0", "card": "card1", "driver": "i915", "boot_vga": true, "name": "UHD Graphics 630"}],
        "net_dev": "Inter-|\n face |\nwlp0s20f3: 1000 0 0 0 0 0 0 0 500 0 0 0 0 0 0 0\n",
        "interfaces": [{"name": "wlp0s20f3", "physical": true, "kind": "wifi", "up_running": true, "ipv4": ["192.168.0.19"]}],
        "mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/STICK rw - vfat /dev/sdc1 rw\n",
        "statvfs": {
            "/": {"blocks": 60984407, "bfree": 21923288, "bavail": 18807244, "frsize": 4096},
            "/media/u/STICK": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096}
        },
        "block_devices": [
            {"name": "sdb", "dev": "8:16"}, {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
            {"name": "sdc", "dev": "8:32", "removable": true, "usb": true},
            {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "STICK"}
        ],
        "diskstats": "8 16 sdb 0 0 0 0 0 0 0 0 0 0 0\n",
        "usb": [{"sysname": "1-2", "vendor": 1133, "product": 50475, "name": "USB Receiver", "manufacturer": "Logitech",
                 "removable": "removable", "connect_type": "hotplug", "busnum": 1, "devpath": "2"}],
        "upower": {"available": true, "devices": [
            {"kind": 1, "power_supply": true, "online": true},
            {"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
             "is_present": true, "state": 1, "percentage": 23.0, "capacity": 2.71, "charge_cycles": -1}]},
        "udisks": {"available": true},
        "rapl_present": true
    })
}

fn start_monitor(name: &str, fx: &Value) -> (Daemon, zbus::blocking::Connection) {
    start_opts(&temp_state(name), false, Some(&fx.to_string()))
}

fn install_all(p: &UbikitProxyBlocking) {
    for id in MONITORS {
        install(p, id);
    }
}

/// Applies ops and one sampling tick.
fn tick(t: &TestingProxyBlocking, mut ops: Vec<Value>) {
    ops.push(json!({"op": "sys_tick"}));
    apply(t, Value::Array(ops));
}

fn notifications(t: &TestingProxyBlocking) -> Vec<Value> {
    parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["op"] == "notify")
        .map(|c| c["detail"].clone())
        .collect()
}

fn import(p: &UbikitProxyBlocking, keys: Value) -> Result<Value, zbus::Error> {
    let text = json!({"format": "ubikit-settings", "version": 1, "keys": keys}).to_string();
    p.import_settings(&text).map(parse)
}

fn signal_channel(p: &UbikitProxyBlocking<'static>) -> Receiver<(String, Value)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let signals = p.receive_feature_state_changed().unwrap();
    std::thread::spawn(move || {
        for signal in signals {
            let args = signal.args().unwrap();
            if tx
                .send((args.feature().to_string(), parse(args.state().clone())))
                .is_err()
            {
                break;
            }
        }
    });
    rx
}

#[test]
fn seven_monitors_install_idle_with_their_fields() {
    guard!();
    let (_daemon, conn) = start_monitor("idle", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install_all(&p);
    for id in MONITORS {
        assert_eq!(state(&p, id)["sampling"], "idle", "{id}");
    }
    let cpu = state(&p, "monitor_cpu");
    assert!(cpu.get("usage").is_some() && cpu.get("seq").is_some() && cpu.get("point").is_some());
    let net = state(&p, "monitor_network");
    assert_eq!(net["speed_test"]["phase"], "idle");
    assert_eq!(net["access"]["network_apps"]["reason"], "not_supported");
    wait_until("helper status", || {
        state(&p, "monitor_power")["helper"] == "missing"
    });
    assert_eq!(
        state(&p, "monitor_power")["access"]["system_power"]["state"],
        "needs_permission"
    );
    assert_eq!(
        state(&p, "monitor_disk")["access"]["disk_health"]["reason"],
        "missing_tool"
    );
    assert_eq!(state(&p, "connected_devices")["count"], Value::Null);
    // Nothing was read and nothing connected (zero idle cost).
    let ops: Vec<Value> = parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["op"].clone())
        .collect();
    assert!(
        !ops.iter()
            .any(|o| o == "upower_connect" || o == "connect" || o == "smart"),
        "{ops:?}"
    );
}

#[test]
fn a_panel_watch_samples_and_history_is_capped() {
    guard!();
    let (_daemon, conn) = start_monitor("history", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_cpu");
    invoke(
        &p,
        "monitor_cpu",
        "watch",
        json!({"client": "panel", "needs": ["usage", "uptime"]}),
    );
    assert_eq!(state(&p, "monitor_cpu")["sampling"], "foreground");
    for i in 1..=125u64 {
        if i % 5 == 0 {
            // The panel renews its 15 s lease every 5 s.
            invoke(
                &p,
                "monitor_cpu",
                "watch",
                json!({"client": "panel", "needs": ["usage", "uptime"]}),
            );
        }
        tick(
            &t,
            vec![
                json!({"op": "sys_set", "patch": {"proc_stat": stat(100 + 100 * i, 100 + 100 * i)}}),
                json!({"op": "sys_advance", "ms": 2000}),
            ],
        );
    }
    wait_until("125 samples", || state(&p, "monitor_cpu")["seq"] == 125);
    let s = state(&p, "monitor_cpu");
    assert_eq!(s["usage"], 0.5);
    assert_eq!(s["uptime"], 273600);
    let h = invoke(&p, "monitor_cpu", "history", json!({}));
    assert_eq!(h["seq"], 125);
    assert_eq!(h["interval"], 2);
    assert_eq!(h["series"]["cpu"].as_array().unwrap().len(), 120);
}

#[test]
fn unwatch_and_lease_expiry_go_idle() {
    guard!();
    let (_daemon, conn) = start_monitor("leases", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_memory");
    invoke(
        &p,
        "monitor_memory",
        "watch",
        json!({"client": "topbar", "needs": ["usage"]}),
    );
    assert_eq!(state(&p, "monitor_memory")["sampling"], "background");
    invoke(&p, "monitor_memory", "unwatch", json!({"client": "topbar"}));
    assert_eq!(state(&p, "monitor_memory")["sampling"], "idle");
    invoke(
        &p,
        "monitor_memory",
        "watch",
        json!({"client": "panel", "needs": ["usage"]}),
    );
    tick(&t, vec![json!({"op": "sys_advance", "ms": 16000})]);
    wait_until("lease expiry", || {
        state(&p, "monitor_memory")["sampling"] == "idle"
    });
}

#[test]
fn high_cpu_alerts_once_and_alert_only_sampling_sends_no_signals() {
    guard!();
    let (_daemon, conn) = start_monitor("cpu-alert", &json!({"proc_stat": stat(0, 0)}));
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_cpu");
    import(
        &p,
        json!({
            "io.github.furkan.Ubikit.monitor-cpu/alert-usage": true,
            "io.github.furkan.Ubikit.monitor-cpu/alert-usage-threshold": 50,
            "io.github.furkan.Ubikit.monitor/alert-cooldown-minutes": 2
        }),
    )
    .unwrap();
    wait_until("background sampling", || {
        state(&p, "monitor_cpu")["sampling"] == "background"
    });
    let signals = signal_channel(&p);
    let mut busy = 0;
    for _ in 0..5 {
        busy += 396;
        tick(
            &t,
            vec![
                json!({"op": "sys_set", "patch": {"proc_stat": stat(busy, busy / 99)}}),
                json!({"op": "sys_advance", "ms": 4000}),
            ],
        );
    }
    let seen = wait_call(&t, "a notification", |c| c["op"] == "notify");
    let notes: Vec<&Value> = seen
        .iter()
        .filter(|c| c["op"] == "notify")
        .map(|c| &c["detail"])
        .collect();
    assert_eq!(
        notes,
        [&json!({"title": "High CPU", "body": "CPU stayed above 50% for a few seconds."})]
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    let cpu_signals = signals
        .try_iter()
        .filter(|(f, _)| f == "monitor_cpu")
        .count();
    assert_eq!(cpu_signals, 0);
}

#[test]
fn disk_memory_and_battery_alerts() {
    guard!();
    let mut fx = fixture();
    fx["statvfs"]["/"]["bavail"] = json!(1_000_000); // 1.6 % free
    fx["psi_memory"] = json!(psi(45.0));
    fx["upower"]["devices"] = json!([
        {"kind": 1, "power_supply": true, "online": false},
        {"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
         "is_present": true, "state": 2, "percentage": 10.0, "temperature": 45.0}
    ]);
    let (_daemon, conn) = start_monitor("alerts", &fx);
    let p = proxy(&conn);
    let t = testing(&conn);
    for id in ["monitor_disk", "monitor_memory", "monitor_power"] {
        install(&p, id);
    }
    import(
        &p,
        json!({
            "io.github.furkan.Ubikit.monitor-disk/alert-low-space": true,
            "io.github.furkan.Ubikit.monitor-memory/alert-critical-pressure": true,
            "io.github.furkan.Ubikit.monitor-power/alert-low-battery": true,
            "io.github.furkan.Ubikit.monitor-power/alert-battery-temperature": true
        }),
    )
    .unwrap();
    for _ in 0..3 {
        tick(&t, vec![json!({"op": "sys_advance", "ms": 16000})]);
    }
    let mut titles: Vec<String> = Vec::new();
    wait_until("four alerts", || {
        titles.extend(
            notifications(&t)
                .iter()
                .map(|n| n["title"].as_str().unwrap().to_string()),
        );
        titles.len() >= 4
    });
    titles.sort();
    assert_eq!(
        titles,
        [
            "Critical memory",
            "Hot battery",
            "Low battery",
            "Low disk space"
        ]
    );
}

#[test]
fn the_speed_test_connects_only_on_request() {
    guard!();
    let (_daemon, conn) = start_monitor("speed", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_network");
    let steps: Vec<Value> = (0..5)
        .map(|_| json!({"path": "/__down?bytes=0", "ms": 12}))
        .chain([
            json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}),
            json!({"path": "/__up", "ms": 10_000}),
        ])
        .collect();
    apply(&t, json!([{"op": "speed_script", "steps": steps}]));
    assert!(!parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["op"] == "connect"));
    invoke(&p, "monitor_network", "speed_test", json!({}));
    wait_until("speed test done", || {
        state(&p, "monitor_network")["speed_test"]["phase"] == "done"
    });
    let s = state(&p, "monitor_network")["speed_test"].clone();
    assert_eq!(s["latency_ms"], 12);
    assert!(s["down_mbps"].as_f64().unwrap() > 100.0 && s["up_mbps"].as_f64().unwrap() > 50.0);

    apply(
        &t,
        json!([{"op": "speed_script", "steps": [{"path": "/__down?bytes=0", "status": 503}]}]),
    );
    invoke(&p, "monitor_network", "speed_test", json!({}));
    wait_until("speed test failed", || {
        state(&p, "monitor_network")["speed_test"]["phase"] == "failed"
    });
    assert_eq!(
        state(&p, "monitor_network")["speed_test"]["down_mbps"],
        Value::Null
    );

    apply(
        &t,
        json!([{"op": "speed_script", "steps": [{"path": "/__down?bytes=0", "error": "timeout"}]}]),
    );
    invoke(&p, "monitor_network", "speed_test", json!({}));
    wait_until("timeout fails", || {
        state(&p, "monitor_network")["speed_test"]["phase"] == "failed"
    });
    let s = invoke(&p, "monitor_network", "cancel_speed_test", json!({}));
    assert_eq!(s["speed_test"]["phase"], "idle");
}

#[test]
fn eject_respects_ejectability_and_exclusions() {
    guard!();
    let (_daemon, conn) = start_monitor("eject", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_disk");
    invoke(
        &p,
        "monitor_disk",
        "watch",
        json!({"client": "panel", "needs": ["usage"]}),
    );
    let err = p
        .invoke("monitor_disk", "eject", r#"{"id": "/dev/sdb2"}"#)
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    import(
        &p,
        json!({"io.github.furkan.Ubikit.monitor-disk/eject-excluded": ["stick"]}),
    )
    .unwrap();
    wait_until("excluded", || {
        state(&p, "monitor_disk")["volumes"][1]["excluded"] == true
    });
    invoke(&p, "monitor_disk", "eject_all", json!({}));
    assert!(!parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["op"] == "eject"));
    // Final review R2: an excluded volume (or any volume of its drive) is not
    // ejected one by one either; the refusal carries a translated reason.
    let err = p
        .invoke("monitor_disk", "eject", r#"{"id": "/dev/sdc1"}"#)
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.Failed"));
    assert!(!parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["op"] == "eject"));
    import(
        &p,
        json!({"io.github.furkan.Ubikit.monitor-disk/eject-excluded": []}),
    )
    .unwrap();
    wait_until("not excluded", || {
        state(&p, "monitor_disk")["volumes"][1]["excluded"] == false
    });
    invoke(&p, "monitor_disk", "eject", json!({"id": "/dev/sdc1"}));
    wait_until("ejected", || {
        state(&p, "monitor_disk")["eject"]["last"]["outcome"] == "ejected"
    });
    wait_until("volume gone", || {
        state(&p, "monitor_disk")["volumes"]
            .as_array()
            .unwrap()
            .len()
            == 1
    });
}

#[test]
fn system_power_access_flow() {
    guard!();
    let (_daemon, conn) = start_monitor("access", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_power");
    wait_until("helper status", || {
        state(&p, "monitor_power")["helper"] == "missing"
    });
    let err = p
        .invoke(
            "monitor_power",
            "grant_access",
            r#"{"capability": "system_power"}"#,
        )
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.Failed"));
    apply(
        &t,
        json!([
            {"op": "helper", "state": {"installed": true, "caps": {"system_power": {"supported": true, "granted": false}}},
             "grant_result": "ok"},
            {"op": "sys_set", "patch": {"helper_power": {"psys": 18.4}}}
        ]),
    );
    invoke(
        &p,
        "monitor_power",
        "refresh_access",
        json!({"capability": "system_power"}),
    );
    wait_until("installed", || {
        state(&p, "monitor_power")["helper"] == "installed"
    });
    invoke(
        &p,
        "monitor_power",
        "watch",
        json!({"client": "panel", "needs": ["battery", "power"]}),
    );
    invoke(
        &p,
        "monitor_power",
        "grant_access",
        json!({"capability": "system_power"}),
    );
    wait_until("granted", || {
        state(&p, "monitor_power")["access"]["system_power"]["state"] == "granted"
    });
    tick(&t, vec![json!({"op": "sys_advance", "ms": 2000})]);
    wait_until("system watts", || {
        state(&p, "monitor_power")["system_watts"] == 18.4
    });
    assert_eq!(state(&p, "monitor_power")["system_source"], "psys");
    invoke(
        &p,
        "monitor_power",
        "revoke_access",
        json!({"capability": "system_power"}),
    );
    wait_until("revoked", || {
        state(&p, "monitor_power")["access"]["system_power"]["state"] == "needs_permission"
    });
}

#[test]
fn internal_actions_bad_needs_and_settings_files() {
    guard!();
    let (_daemon, conn) = start_monitor("errors", &fixture());
    let p = proxy(&conn);
    install(&p, "monitor_cpu");
    let err = p
        .invoke("monitor_cpu", "_metrics", r#"{"fresh": [], "plan": true}"#)
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    let err = p
        .invoke(
            "monitor_cpu",
            "watch",
            r#"{"client": "panel", "needs": ["rates"]}"#,
        )
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    let exported = parse(p.export_settings().unwrap());
    assert_eq!(
        exported["keys"]["io.github.furkan.Ubikit.monitor/interval-seconds"],
        2
    );
    let err = import(
        &p,
        json!({"io.github.furkan.Ubikit.monitor/temperature-unit": "kelvin"}),
    )
    .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidImport"));
}
