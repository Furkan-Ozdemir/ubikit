// SPDX-License-Identifier: GPL-3.0-or-later
//! RAPL power without the side channel (§9.3, D32): raw `energy_uj` never
//! leaves this process. Each caller gets the average over at least one
//! second, rounded to 0.1 W; earlier calls get the cached result.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

pub const MIN_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq)]
pub struct Domain {
    /// `psys` or `package-N`.
    pub name: String,
    pub energy: PathBuf,
    pub max_range: u64,
}

/// Top-level `intel-rapl:N` zones named `psys` or `package-*`; subzones
/// (`intel-rapl:0:0`) and the `intel-rapl-mmio` copies are skipped.
pub fn discover(powercap: &Path) -> Vec<Domain> {
    let Ok(dir) = fs::read_dir(powercap) else {
        return Vec::new();
    };
    let mut out: Vec<Domain> = dir
        .filter_map(Result::ok)
        .filter_map(|e| {
            let zone = e.file_name().to_string_lossy().into_owned();
            let index = zone.strip_prefix("intel-rapl:")?;
            if index.contains(':') {
                return None;
            }
            let path = e.path();
            let name = fs::read_to_string(path.join("name"))
                .ok()?
                .trim()
                .to_string();
            if name != "psys" && !name.starts_with("package-") {
                return None;
            }
            let max_range = fs::read_to_string(path.join("max_energy_range_uj"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            Some(Domain {
                name,
                energy: path.join("energy_uj"),
                max_range,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[derive(Clone, Debug)]
struct Sample {
    at: Duration,
    energy: BTreeMap<String, u64>,
    result: Vec<(String, Option<f64>)>,
}

/// One baseline per caller uid.
#[derive(Debug, Default)]
pub struct PowerMeter {
    last: BTreeMap<u32, Sample>,
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

impl PowerMeter {
    /// `now` is monotonic; `read` returns a domain's energy counter (µJ).
    pub fn read(
        &mut self,
        uid: u32,
        domains: &[Domain],
        now: Duration,
        read: &dyn Fn(&Path) -> Option<u64>,
    ) -> Vec<(String, Option<f64>)> {
        if let Some(last) = self.last.get(&uid) {
            if now.saturating_sub(last.at) < MIN_WINDOW {
                return last.result.clone();
            }
        }
        let energy: BTreeMap<String, u64> = domains
            .iter()
            .filter_map(|d| Some((d.name.clone(), read(&d.energy)?)))
            .collect();
        let prev = self.last.get(&uid);
        let result = domains
            .iter()
            .map(|d| {
                let watts = (|| {
                    let p = prev?;
                    let (before, after) = (*p.energy.get(&d.name)?, *energy.get(&d.name)?);
                    let delta = if after >= before {
                        after - before
                    } else {
                        after + d.max_range.saturating_sub(before)
                    };
                    let secs = now.saturating_sub(p.at).as_secs_f64();
                    (secs > 0.0).then(|| round1(delta as f64 / 1e6 / secs))
                })();
                (d.name.clone(), watts)
            })
            .collect::<Vec<_>>();
        self.last.insert(
            uid,
            Sample {
                at: now,
                energy,
                result: result.clone(),
            },
        );
        result
    }
}

/// `ReadPower()` reply.
pub fn reply(result: &[(String, Option<f64>)]) -> Value {
    let domains: Vec<Value> = result
        .iter()
        .map(|(n, w)| json!({"name": n, "watts": w}))
        .collect();
    json!({"domains": domains, "window_ms": MIN_WINDOW.as_millis() as u64})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn domains() -> Vec<Domain> {
        vec![Domain {
            name: "psys".into(),
            energy: "/x".into(),
            max_range: 1_000_000_000,
        }]
    }

    #[test]
    fn averages_over_a_second_and_never_returns_raw_counters() {
        let mut m = PowerMeter::default();
        let counter = Cell::new(5_000_000u64);
        let read = |_: &Path| Some(counter.get());
        let s = Duration::from_millis;
        assert_eq!(
            m.read(1000, &domains(), s(0), &read),
            [("psys".to_string(), None)]
        );
        counter.set(5_000_000 + 18_440_000); // 18.44 J
                                             // Too early: the cached (empty) result, no new sample.
        assert_eq!(
            m.read(1000, &domains(), s(500), &read),
            [("psys".to_string(), None)]
        );
        assert_eq!(
            m.read(1000, &domains(), s(1000), &read),
            [("psys".to_string(), Some(18.4))]
        );
        // Another uid has its own baseline.
        assert_eq!(
            m.read(1001, &domains(), s(1000), &read),
            [("psys".to_string(), None)]
        );
        assert_eq!(
            m.read(1000, &domains(), s(1500), &read),
            [("psys".to_string(), Some(18.4))]
        );
        let text = reply(&m.read(1000, &domains(), s(1600), &read)).to_string();
        assert!(!text.contains("23440000") && !text.contains("energy"));
    }

    #[test]
    fn counter_wraps_use_the_range() {
        let mut m = PowerMeter::default();
        let counter = Cell::new(999_000_000u64);
        let read = |_: &Path| Some(counter.get());
        m.read(1, &domains(), Duration::ZERO, &read);
        counter.set(9_000_000); // wrapped: 1 J + 9 J in 2 s
        assert_eq!(
            m.read(1, &domains(), Duration::from_secs(2), &read)[0].1,
            Some(5.0)
        );
    }

    #[test]
    fn discovery_keeps_top_level_package_and_psys() {
        let root = std::env::temp_dir().join(format!("ubikit-rapl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (zone, name) in [
            ("intel-rapl:0", "package-0"),
            ("intel-rapl:0:0", "core"),
            ("intel-rapl:1", "psys"),
            ("intel-rapl-mmio:0", "package-0"),
        ] {
            fs::create_dir_all(root.join(zone)).unwrap();
            fs::write(root.join(zone).join("name"), format!("{name}\n")).unwrap();
            fs::write(
                root.join(zone).join("max_energy_range_uj"),
                "262143328850\n",
            )
            .unwrap();
        }
        let d = discover(&root);
        assert_eq!(
            d.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["package-0", "psys"]
        );
        assert_eq!(d[0].max_range, 262143328850);
        fs::remove_dir_all(&root).unwrap();
    }
}
