// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking CPU and GPU temperatures from hwmon (§4.6). The source reads
//! hwmon by name (numbers change between boots) and never opens the files
//! of a runtime-suspended GPU (`asleep`), so reading cannot wake it (D14).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TempInput {
    pub label: Option<String>,
    pub celsius: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HwmonReading {
    /// The hwmon `name` file (`coretemp`, `nouveau`, `acpitz_0` …).
    pub name: String,
    /// PCI address of the hwmon's device, when it is a PCI device.
    pub device: Option<String>,
    pub temps: Vec<TempInput>,
    /// A runtime-suspended GPU: temps were not read.
    pub asleep: bool,
}

pub const GPU_HWMON: &[&str] = &["amdgpu", "nouveau", "i915", "xe", "radeon"];
const NOT_CPU_PREFIXES: &[&str] = &["acpitz", "pch_", "iwlwifi", "nvme", "BAT"];

pub fn is_not_cpu(name: &str) -> bool {
    NOT_CPU_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn labelled<'a>(
    h: &'a HwmonReading,
    pred: impl Fn(&str) -> bool + 'a,
) -> impl Iterator<Item = f64> + 'a {
    h.temps
        .iter()
        .filter(move |t| t.label.as_deref().is_some_and(&pred))
        .map(|t| t.celsius)
}

fn max(values: impl Iterator<Item = f64>) -> Option<f64> {
    values
        .filter(|v| v.is_finite())
        .fold(None, |m, v| Some(m.map_or(v, |m: f64| m.max(v))))
}

/// coretemp: hottest `Core N`, else `Package id 0`; k10temp: Tdie, else
/// Tctl; zenpower: Tdie; cpu_thermal (ARM): hottest input; last resort the
/// `x86_pkg_temp` thermal zone. Validity is checked by the caller.
fn named<'a>(
    hwmons: &'a [HwmonReading],
    name: &'a str,
) -> impl Iterator<Item = &'a HwmonReading> + 'a {
    hwmons
        .iter()
        .filter(move |h| h.name == name && !is_not_cpu(&h.name))
}

pub fn cpu_temperature(hwmons: &[HwmonReading], zones: &[(String, f64)]) -> Option<f64> {
    let by_label = |driver: &'static str, label: &'static str| {
        max(named(hwmons, driver).flat_map(move |h| labelled(h, move |l| l == label)))
    };
    let cores =
        max(named(hwmons, "coretemp").flat_map(|h| labelled(h, |l| l.starts_with("Core "))));
    cores
        .or_else(|| by_label("coretemp", "Package id 0"))
        .or_else(|| by_label("k10temp", "Tdie"))
        .or_else(|| by_label("k10temp", "Tctl"))
        .or_else(|| by_label("zenpower", "Tdie"))
        .or_else(|| {
            max(named(hwmons, "cpu_thermal").flat_map(|h| h.temps.iter().map(|t| t.celsius)))
        })
        .or_else(|| {
            max(zones
                .iter()
                .filter(|(ty, _)| ty == "x86_pkg_temp")
                .map(|(_, c)| *c))
        })
}

/// The hottest input of one GPU hwmon (Vorssaint's largest `Tg*`).
pub fn gpu_temperature(h: &HwmonReading) -> Option<f64> {
    if h.asleep {
        return None;
    }
    max(h.temps.iter().map(|t| t.celsius))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(name: &str, temps: &[(Option<&str>, f64)]) -> HwmonReading {
        HwmonReading {
            name: name.into(),
            device: None,
            temps: temps
                .iter()
                .map(|(l, c)| TempInput {
                    label: l.map(str::to_string),
                    celsius: *c,
                })
                .collect(),
            asleep: false,
        }
    }

    fn dell() -> Vec<HwmonReading> {
        vec![
            hw("acpitz_0", &[(None, 25.0)]),
            hw("pch_cannonlake_1", &[(None, 56.0)]),
            hw(
                "coretemp",
                &[
                    (Some("Package id 0"), 92.0),
                    (Some("Core 0"), 88.0),
                    (Some("Core 1"), 91.0),
                    (Some("Core 2"), 85.0),
                    (Some("Core 3"), 86.0),
                    (Some("Core 4"), 87.0),
                    (Some("Core 5"), 84.0),
                ],
            ),
            hw("iwlwifi_1_8", &[(None, 51.0)]),
            hw("nouveau", &[(None, 68.0)]),
        ]
    }

    #[test]
    fn the_hottest_core_wins_on_this_machine() {
        assert_eq!(cpu_temperature(&dell(), &[]), Some(91.0));
    }

    #[test]
    fn package_and_amd_fallbacks() {
        let pkg = [hw("coretemp", &[(Some("Package id 0"), 70.0)])];
        assert_eq!(cpu_temperature(&pkg, &[]), Some(70.0));
        let amd = [hw("k10temp", &[(Some("Tctl"), 70.0), (Some("Tdie"), 60.0)])];
        assert_eq!(cpu_temperature(&amd, &[]), Some(60.0));
        let tctl = [hw("k10temp", &[(Some("Tctl"), 70.0)])];
        assert_eq!(cpu_temperature(&tctl, &[]), Some(70.0));
        let zone = [("x86_pkg_temp".to_string(), 55.0), ("acpitz".into(), 99.0)];
        assert_eq!(cpu_temperature(&[], &zone), Some(55.0));
    }

    #[test]
    fn board_sensors_never_count_as_cpu() {
        let only_board = [
            hw("acpitz_0", &[(None, 25.0)]),
            hw("nvme", &[(Some("Composite"), 40.0)]),
        ];
        assert_eq!(cpu_temperature(&only_board, &[]), None);
    }

    #[test]
    fn a_sleeping_gpu_has_no_temperature() {
        let mut n = hw("nouveau", &[(None, 68.0), (None, 70.0)]);
        assert_eq!(gpu_temperature(&n), Some(70.0));
        n.asleep = true;
        n.temps.clear();
        assert_eq!(gpu_temperature(&n), None);
    }
}
