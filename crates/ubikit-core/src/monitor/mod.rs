// SPDX-License-Identifier: GPL-3.0-or-later
//! System monitor rules (spec §4): pure functions over raw text and small
//! structs. Nothing here touches files, D-Bus or GLib, so every rule is
//! unit-tested with text captured on the target machine.

pub mod access;
pub mod alerts;
pub mod cpu;
pub mod disk;
pub mod format;
pub mod gpu;
pub mod history;
pub mod http;
pub mod memory;
pub mod network;
pub mod plan;
pub mod power;
pub mod prefs;
pub mod procs;
pub mod readouts;
pub mod smooth;
pub mod speedtest;
pub mod thermal;
pub mod usb;

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Monotonic time since an arbitrary origin. CLOCK_MONOTONIC stops during
/// suspend, so a resume reads as a gap, never as a spike (§4.2).
pub type Mono = Duration;

/// One per monitor feature (§4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Cpu,
    Gpu,
    Memory,
    Network,
    Disk,
    Power,
    Usb,
}

impl Family {
    pub const ALL: [Family; 7] = [
        Family::Cpu,
        Family::Gpu,
        Family::Memory,
        Family::Network,
        Family::Disk,
        Family::Power,
        Family::Usb,
    ];

    pub fn feature_id(self) -> &'static str {
        match self {
            Family::Cpu => "monitor_cpu",
            Family::Gpu => "monitor_gpu",
            Family::Memory => "monitor_memory",
            Family::Network => "monitor_network",
            Family::Disk => "monitor_disk",
            Family::Power => "monitor_power",
            Family::Usb => "connected_devices",
        }
    }

    pub fn from_feature(id: &str) -> Option<Family> {
        Family::ALL.into_iter().find(|f| f.feature_id() == id)
    }
}

/// What one sampling step reads (§4.1 table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Cpu,
    Cores,
    CpuTemp,
    Gpu,
    GpuTemp,
    Memory,
    Network,
    Addresses,
    DiskUsage,
    DiskIo,
    Power,
    SystemPower,
    Peripherals,
    Usb,
    ProcsCpu,
    ProcsGpu,
    ProcsMem,
    Smart,
}

impl Kind {
    pub const ALL: [Kind; 18] = [
        Kind::Cpu,
        Kind::Cores,
        Kind::CpuTemp,
        Kind::Gpu,
        Kind::GpuTemp,
        Kind::Memory,
        Kind::Network,
        Kind::Addresses,
        Kind::DiskUsage,
        Kind::DiskIo,
        Kind::Power,
        Kind::SystemPower,
        Kind::Peripherals,
        Kind::Usb,
        Kind::ProcsCpu,
        Kind::ProcsGpu,
        Kind::ProcsMem,
        Kind::Smart,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Cpu => "cpu",
            Kind::Cores => "cores",
            Kind::CpuTemp => "cpu_temp",
            Kind::Gpu => "gpu",
            Kind::GpuTemp => "gpu_temp",
            Kind::Memory => "memory",
            Kind::Network => "network",
            Kind::Addresses => "addresses",
            Kind::DiskUsage => "disk_usage",
            Kind::DiskIo => "disk_io",
            Kind::Power => "power",
            Kind::SystemPower => "system_power",
            Kind::Peripherals => "peripherals",
            Kind::Usb => "usb",
            Kind::ProcsCpu => "procs_cpu",
            Kind::ProcsGpu => "procs_gpu",
            Kind::ProcsMem => "procs_mem",
            Kind::Smart => "smart",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Target seconds (foreground, background); `None` = never read in the
    /// background (§4.1).
    pub fn targets(self) -> (u32, Option<u32>) {
        match self {
            Kind::Cpu | Kind::Memory | Kind::Network | Kind::SystemPower => (1, Some(1)),
            Kind::Cores | Kind::Addresses | Kind::ProcsCpu | Kind::ProcsGpu => (1, None),
            Kind::CpuTemp | Kind::GpuTemp | Kind::Power => (1, Some(15)),
            Kind::Gpu | Kind::DiskUsage | Kind::DiskIo => (1, Some(10)),
            Kind::Peripherals => (15, Some(60)),
            Kind::Usb => (2, Some(10)),
            Kind::ProcsMem => (8, None),
            Kind::Smart => (300, None),
        }
    }
}

/// Who holds a lease (§6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Client {
    Panel,
    Detail,
    Settings,
    Topbar,
}

impl Client {
    pub fn parse(s: &str) -> Option<Client> {
        match s {
            "panel" => Some(Client::Panel),
            "detail" => Some(Client::Detail),
            "settings" => Some(Client::Settings),
            "topbar" => Some(Client::Topbar),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Client::Panel => "panel",
            Client::Detail => "detail",
            Client::Settings => "settings",
            Client::Topbar => "topbar",
        }
    }

    /// Panel, detail view and settings page are full monitoring surfaces.
    pub fn is_foreground(self) -> bool {
        self != Client::Topbar
    }

    pub fn ttl(self) -> Duration {
        Duration::from_secs(if self == Client::Topbar { 60 } else { 15 })
    }
}

/// One entry of the `needs` vocabulary (§6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Need {
    Usage,
    Temperature,
    Cores,
    Apps,
    Uptime,
    Rates,
    Addresses,
    Activity,
    Smart,
    Battery,
    Power,
    Peripherals,
    EnergyApps,
    Devices,
}

impl Need {
    pub fn as_str(self) -> &'static str {
        match self {
            Need::Usage => "usage",
            Need::Temperature => "temperature",
            Need::Cores => "cores",
            Need::Apps => "apps",
            Need::Uptime => "uptime",
            Need::Rates => "rates",
            Need::Addresses => "addresses",
            Need::Activity => "activity",
            Need::Smart => "smart",
            Need::Battery => "battery",
            Need::Power => "power",
            Need::Peripherals => "peripherals",
            Need::EnergyApps => "energy_apps",
            Need::Devices => "devices",
        }
    }

    pub fn allowed(f: Family) -> &'static [Need] {
        match f {
            Family::Cpu => &[
                Need::Usage,
                Need::Temperature,
                Need::Cores,
                Need::Apps,
                Need::Uptime,
            ],
            Family::Gpu => &[Need::Usage, Need::Temperature, Need::Apps],
            Family::Memory => &[Need::Usage, Need::Apps],
            Family::Network => &[Need::Rates, Need::Addresses],
            Family::Disk => &[Need::Usage, Need::Activity, Need::Smart],
            Family::Power => &[
                Need::Battery,
                Need::Power,
                Need::Peripherals,
                Need::EnergyApps,
            ],
            Family::Usb => &[Need::Devices],
        }
    }

    pub fn parse(f: Family, s: &str) -> Option<Need> {
        Need::allowed(f).iter().copied().find(|n| n.as_str() == s)
    }
}

pub type Needs = BTreeSet<Need>;

/// Parses a `needs` list; the error is the first unknown item.
pub fn parse_needs(f: Family, items: &[String]) -> Result<Needs, String> {
    items
        .iter()
        .map(|s| Need::parse(f, s).ok_or_else(|| s.clone()))
        .collect()
}

/// `sampling` field of every monitor state (§7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sampling {
    #[default]
    Idle,
    Background,
    Foreground,
}

impl Sampling {
    pub fn as_str(self) -> &'static str {
        match self {
            Sampling::Idle => "idle",
            Sampling::Background => "background",
            Sampling::Foreground => "foreground",
        }
    }
}

/// A consumer's declaration of what it shows (§6.5). Expiry lives in the
/// daemon's lease table.
#[derive(Clone, Debug, PartialEq)]
pub struct Lease {
    pub family: Family,
    pub client: Client,
    pub needs: Needs,
}

pub fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Fractions in states: three decimals, `null` when unknown (§7).
pub fn num3(v: Option<f64>) -> Value {
    v.filter(|v| v.is_finite())
        .map_or(Value::Null, |v| Value::from(round3(v)))
}

/// Temperatures and watts: one decimal.
pub fn num1(v: Option<f64>) -> Value {
    v.filter(|v| v.is_finite())
        .map_or(Value::Null, |v| Value::from(round1(v)))
}

/// Bytes and byte rates: whole, never negative.
pub fn int(v: Option<f64>) -> Value {
    v.filter(|v| v.is_finite())
        .map_or(Value::Null, |v| Value::from(v.max(0.0).round() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn families_map_to_catalog_ids() {
        for f in Family::ALL {
            assert_eq!(Family::from_feature(f.feature_id()), Some(f));
            assert!(crate::catalog::find(f.feature_id()).is_some(), "{f:?}");
        }
        assert_eq!(Family::Usb.feature_id(), "connected_devices");
        assert_eq!(Family::from_feature("fan_control"), None);
    }

    #[test]
    fn kinds_round_trip_and_have_spec_targets() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.as_str()), Some(k));
        }
        assert_eq!(Kind::CpuTemp.as_str(), "cpu_temp");
        assert_eq!(Kind::Peripherals.targets(), (15, Some(60)));
        assert_eq!(Kind::Usb.targets(), (2, Some(10)));
        assert_eq!(Kind::Cores.targets(), (1, None));
        assert_eq!(Kind::Smart.targets(), (300, None));
        assert_eq!(Kind::ProcsMem.targets(), (8, None));
        assert_eq!(Kind::DiskIo.targets(), (1, Some(10)));
    }

    #[test]
    fn needs_are_validated_per_family() {
        let ok = parse_needs(
            Family::Cpu,
            &["usage".into(), "cores".into(), "usage".into()],
        );
        assert_eq!(ok, Ok(Needs::from([Need::Usage, Need::Cores])));
        assert_eq!(
            parse_needs(Family::Gpu, &["cores".into()]),
            Err("cores".to_string())
        );
        assert_eq!(
            Need::parse(Family::Power, "energy_apps"),
            Some(Need::EnergyApps)
        );
        assert_eq!(Need::parse(Family::Usb, "devices"), Some(Need::Devices));
        assert_eq!(Need::parse(Family::Network, "apps"), None);
    }

    #[test]
    fn clients_have_ttls() {
        assert_eq!(Client::parse("topbar"), Some(Client::Topbar));
        assert_eq!(Client::Topbar.ttl(), std::time::Duration::from_secs(60));
        assert_eq!(Client::Panel.ttl(), std::time::Duration::from_secs(15));
        assert!(Client::Settings.is_foreground());
        assert!(!Client::Topbar.is_foreground());
        assert_eq!(Client::parse("island"), None);
    }

    #[test]
    fn json_numbers_are_rounded() {
        assert_eq!(num3(Some(0.23149)), json!(0.231));
        assert_eq!(num1(Some(67.04)), json!(67.0));
        assert_eq!(int(Some(1023.6)), json!(1024));
        assert_eq!(num3(None), json!(null));
        assert_eq!(num3(Some(f64::NAN)), json!(null));
        assert_eq!(int(Some(-3.0)), json!(0));
    }
}
