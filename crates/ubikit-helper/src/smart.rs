// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk health through smartctl (§9.3): fixed arguments, no shell, a 10 s
//! limit, a 5-minute cache per disk, and only the summary fields leave the
//! helper (never the serial number or the model).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const CACHE: Duration = Duration::from_secs(300);
/// smartctl's JSON is a few dozen KiB; more than this is refused.
pub const MAX_OUTPUT: u64 = 1 << 20;
/// The exit status smartctl is told to use when it skips a disk in standby
/// (`-n standby,3`) instead of spinning it up. Bit 0 means a command line
/// error, which the fixed arguments never cause, so an awake disk cannot
/// exit with 3.
pub const ASLEEP_EXIT: i32 = 3;

/// `sd[a-z]+`, `nvme[0-9]+n[0-9]+`, `vd[a-z]+` or `hd[a-z]+`.
pub fn valid_disk(name: &str) -> bool {
    let letters = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("nvme") {
        return rest
            .split_once('n')
            .is_some_and(|(c, n)| digits(c) && digits(n));
    }
    ["sd", "vd", "hd"]
        .iter()
        .any(|p| name.strip_prefix(p).is_some_and(letters))
}

/// The SMART summary ubikitd shows (same field names as its `SmartView`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Summary {
    pub status: &'static str,
    pub temperature: Option<f64>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub health: Option<u32>,
    pub total_read: Option<u64>,
    pub total_written: Option<u64>,
}

fn u(v: &Value) -> Option<u64> {
    v.as_u64()
}

/// Summarises `smartctl --json=c -i -H -A`; NVMe data units are 512 000 B,
/// ATA totals only when the attribute counts LBAs of a known size.
pub fn summarize(j: &Value) -> Summary {
    let status = match j["smart_status"]["passed"].as_bool() {
        Some(true) => "verified",
        Some(false) => "failing",
        None => "unknown",
    };
    let temperature = j["temperature"]["current"]
        .as_f64()
        .filter(|c| *c > 0.0 && *c < 125.0);
    let mut s = Summary {
        status,
        temperature,
        power_on_hours: u(&j["power_on_time"]["hours"]),
        power_cycles: u(&j["power_cycle_count"]),
        ..Default::default()
    };
    let nvme = &j["nvme_smart_health_information_log"];
    if nvme.is_object() {
        s.health = u(&nvme["percentage_used"]).map(|p| 100u64.saturating_sub(p).min(100) as u32);
        s.total_read = u(&nvme["data_units_read"]).map(|n| n.saturating_mul(512_000));
        s.total_written = u(&nvme["data_units_written"]).map(|n| n.saturating_mul(512_000));
        s.power_cycles = s.power_cycles.or_else(|| u(&nvme["power_cycles"]));
        s.power_on_hours = s.power_on_hours.or_else(|| u(&nvme["power_on_hours"]));
    } else if let Some(table) = j["ata_smart_attributes"]["table"].as_array() {
        let block = u(&j["logical_block_size"]).unwrap_or(0);
        let raw = |name: &str| {
            table
                .iter()
                .find(|a| a["name"] == name)
                .and_then(|a| u(&a["raw"]["value"]))
        };
        if block > 0 {
            s.total_read = raw("Total_LBAs_Read").map(|n| n.saturating_mul(block));
            s.total_written = raw("Total_LBAs_Written").map(|n| n.saturating_mul(block));
        }
    }
    s
}

/// Runs smartctl with fixed arguments and a time limit. A disk in standby
/// is not woken: its reading is `null`, which summarises as status unknown.
pub fn run(smartctl: &Path, disk: &str) -> Result<Value, String> {
    let mut child = Command::new(smartctl)
        .args(["--json=c", "-n"])
        .arg(format!("standby,{ASLEEP_EXIT}"))
        .args(["-i", "-H", "-A"])
        .arg(format!("/dev/{disk}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    // Drained while it runs: a reply larger than the pipe buffer would
    // otherwise block smartctl until the time limit.
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        (&mut stdout)
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut out)
            .map(|_| out)
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("smartctl timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let out = reader
        .join()
        .map_err(|_| "cannot read the output".to_string())?
        .map_err(|e| e.to_string())?;
    if out.len() as u64 > MAX_OUTPUT {
        return Err("smartctl output is too large".into());
    }
    if status.code() == Some(ASLEEP_EXIT) {
        return Ok(Value::Null);
    }
    // smartctl sets status bits for warnings; valid JSON is what matters.
    serde_json::from_slice(&out).map_err(|e| e.to_string())
}

/// Failures are cached too: a disk whose smartctl hangs must not block the
/// helper for 10 s on every call (smartctl runs at most every 300 s a disk).
#[derive(Debug, Default)]
pub struct SmartCache {
    entries: BTreeMap<String, (Instant, Result<Summary, String>)>,
}

impl SmartCache {
    pub fn get(&mut self, smartctl: &Path, disk: &str) -> Result<Summary, String> {
        if let Some((at, r)) = self.entries.get(disk) {
            if at.elapsed() < CACHE {
                return r.clone();
            }
        }
        let r = run(smartctl, disk).map(|j| summarize(&j));
        self.entries
            .insert(disk.to_string(), (Instant::now(), r.clone()));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Held by every test that writes or runs a fake smartctl: a script
    /// written while another test forks can fail to run with ETXTBSY.
    static SCRIPTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn scripts() -> std::sync::MutexGuard<'static, ()> {
        SCRIPTS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A fake smartctl that logs each run and prints `body`.
    fn fake(name: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ubikit-smart-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("smartctl");
        std::fs::write(
            &script,
            format!("#!/bin/sh\necho run >> \"$(dirname \"$0\")/runs\"\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[test]
    fn failures_are_cached_like_results() {
        let _scripts = scripts();
        let script = fake("fail", "echo 'not json'");
        let mut cache = SmartCache::default();
        assert!(cache.get(&script, "sda").is_err());
        assert!(cache.get(&script, "sda").is_err());
        let dir = script.parent().unwrap().to_path_buf();
        assert_eq!(
            std::fs::read_to_string(dir.join("runs"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_sleeping_disk_is_not_woken_and_reads_as_unknown() {
        let _scripts = scripts();
        let script = fake(
            "standby",
            "echo \"$@\" > \"$(dirname \"$0\")/args\"\necho 'Device is in STANDBY mode, exit(3)'\nexit 3",
        );
        let dir = script.parent().unwrap().to_path_buf();
        let mut cache = SmartCache::default();
        let s = cache.get(&script, "sda").unwrap();
        assert_eq!(
            s,
            Summary {
                status: "unknown",
                ..Default::default()
            }
        );
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.contains("-n standby,3"), "{args}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn oversized_output_is_refused() {
        let _scripts = scripts();
        let script = fake("big", "head -c 2000000 /dev/zero | tr '\\0' ' '");
        assert_eq!(
            run(&script, "sda").unwrap_err(),
            "smartctl output is too large"
        );
        std::fs::remove_dir_all(script.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_plain_disk_names_pass() {
        for ok in ["sda", "sdab", "nvme0n1", "nvme12n3", "vda", "hdc"] {
            assert!(valid_disk(ok), "{ok}");
        }
        for bad in [
            "../sda",
            "sda1",
            "sd",
            "nvme0",
            "nvme0n1p2",
            "SDA",
            "loop0",
            "sda/../x",
            "",
        ] {
            assert!(!valid_disk(bad), "{bad}");
        }
    }

    #[test]
    fn nvme_summary_and_no_identity() {
        let j = json!({
            "model_name": "SECRET MODEL", "serial_number": "SERIAL123",
            "smart_status": {"passed": true}, "temperature": {"current": 41},
            "power_on_time": {"hours": 2785}, "power_cycle_count": 912,
            "nvme_smart_health_information_log": {"percentage_used": 7, "data_units_read": 3, "data_units_written": 2}
        });
        let s = summarize(&j);
        assert_eq!(
            s,
            Summary {
                status: "verified",
                temperature: Some(41.0),
                power_on_hours: Some(2785),
                power_cycles: Some(912),
                health: Some(93),
                total_read: Some(1_536_000),
                total_written: Some(1_024_000)
            }
        );
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("SERIAL") && !text.contains("SECRET"));
    }

    #[test]
    fn ata_totals_need_a_block_size() {
        let j = json!({
            "smart_status": {"passed": false}, "logical_block_size": 512,
            "ata_smart_attributes": {"table": [{"name": "Total_LBAs_Written", "raw": {"value": 10}}]}
        });
        let s = summarize(&j);
        assert_eq!(
            (s.status, s.total_written, s.total_read, s.health),
            ("failing", Some(5120), None, None)
        );
        let no_size = json!({"ata_smart_attributes": {"table": [{"name": "Total_LBAs_Written", "raw": {"value": 10}}]}});
        assert_eq!(summarize(&no_size).total_written, None);
    }
}
