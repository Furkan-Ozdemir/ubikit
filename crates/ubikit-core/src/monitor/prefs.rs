// SPDX-License-Identifier: GPL-3.0-or-later
//! Monitor preferences read from GSettings and cleaned (§5.3): values the
//! schema allows but the spec does not (interval 3, cooldown 7, a bad
//! color) fall back to the default instead of being clamped. Cleaning never
//! writes the key back; the next user change fixes it.

use std::collections::{BTreeMap, BTreeSet};

use crate::catalog::schema_id;
use crate::settings::{
    get_bool, get_str, get_str_list, get_u32, MemoryBackend, SettingsBackend,
    ALERT_BATTERY_PERCENT, ALERT_BATTERY_TEMPERATURE, ALERT_BATTERY_TEMPERATURE_THRESHOLD,
    ALERT_CRITICAL_PRESSURE, ALERT_FREE_PERCENT, ALERT_LOW_BATTERY, ALERT_LOW_SPACE,
    ALERT_TEMPERATURE, ALERT_TEMPERATURE_THRESHOLD, ALERT_USAGE, ALERT_USAGE_THRESHOLD,
    MONITOR_SCHEMA, MON_APPEARANCE, MON_BAR_CRITICAL, MON_BAR_ELEVATED, MON_BAR_HIGH,
    MON_BAR_MEDIUM, MON_BAR_NORMAL, MON_COMBINE_TEMPS, MON_COOLDOWN, MON_DISK_ORDER,
    MON_DISK_STYLE, MON_GRAPH_KEYS, MON_GRAPH_SCALE, MON_HIDDEN, MON_HIDE_ICON, MON_INTERVAL,
    MON_MEMORY_METRIC, MON_MEMORY_STYLE, MON_NETWORK_ORDER, MON_POWER_ORDER, MON_READOUTS,
    MON_READOUT_ORDER, MON_SECTION_ORDER, MON_SEPARATE, MON_SPACING, MON_SPEED_UNIT,
    MON_SYSTEM_ORDER, MON_TEMPERATURE_UNIT, MON_UPLOAD_FIRST,
};

pub const SECTIONS: &[&str] = &["system", "network", "disk", "power"];
pub const SYSTEM_BLOCKS: &[&str] = &["temps", "usage", "memory", "uptime", "connected-devices"];
pub const NETWORK_BLOCKS: &[&str] = &["speed", "totals", "addresses", "test"];
pub const DISK_BLOCKS: &[&str] = &["usage", "activity", "smart", "protection", "tools"];
pub const POWER_BLOCKS: &[&str] = &[
    "charge",
    "temperature",
    "system",
    "adapter",
    "battery",
    "remaining",
    "health",
    "peripherals",
];
/// Rows of the usage block that can be hidden as `system:<row>`.
pub const SYSTEM_ROWS: &[&str] = &["cpu", "gpu", "cpu-cores"];
pub const READOUTS: &[&str] = &[
    "cpu",
    "cpu-temperature",
    "gpu",
    "gpu-temperature",
    "memory",
    "battery",
    "battery-time",
    "battery-temperature",
    "peripheral-battery",
    "network",
    "disk-usage",
    "disk-activity",
    "connected-devices",
    "power",
];
pub const INTERVALS: &[u32] = &[1, 2, 5];
pub const COOLDOWNS: &[u32] = &[2, 5, 15, 30, 60];
pub const DEFAULT_COLORS: [&str; 3] = ["#64D2FF", "#FFD60A", "#FF453A"];
pub const MAX_EXCLUDED: usize = 64;

pub fn blocks_of(section: &str) -> &'static [&'static str] {
    match section {
        "system" => SYSTEM_BLOCKS,
        "network" => NETWORK_BLOCKS,
        "disk" => DISK_BLOCKS,
        "power" => POWER_BLOCKS,
        _ => &[],
    }
}

/// Every choice key maps to one of these; `parse` never fails (unknown →
/// default), `as_str` gives the stored text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TemperatureUnit {
    #[default]
    Celsius,
    Fahrenheit,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SpeedUnit {
    #[default]
    Bytes,
    Bits,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MemoryMetric {
    #[default]
    Used,
    App,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    Values,
    Bars,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Spacing {
    #[default]
    Compact,
    Standard,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MemoryStyle {
    #[default]
    Percent,
    Dot,
    Both,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DiskStyle {
    #[default]
    Percent,
    Free,
    Used,
}

macro_rules! texts {
    ($name:ident: $($variant:ident = $text:literal),+) => {
        impl $name {
            pub fn parse(s: &str) -> $name {
                match s {
                    $($text => $name::$variant,)+
                    _ => $name::default(),
                }
            }
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }
        }
    };
}

texts!(TemperatureUnit: Celsius = "celsius", Fahrenheit = "fahrenheit");
texts!(SpeedUnit: Bytes = "bytes", Bits = "bits");
texts!(MemoryMetric: Used = "used", App = "app");
texts!(Appearance: Values = "values", Bars = "bars");
texts!(Spacing: Compact = "compact", Standard = "standard");
texts!(MemoryStyle: Percent = "percent", Dot = "dot", Both = "both");
texts!(DiskStyle: Percent = "percent", Free = "free", Used = "used");

#[derive(Clone, Debug, PartialEq)]
pub struct Graphs {
    pub cpu: bool,
    pub gpu: bool,
    pub memory: bool,
    pub network: bool,
    pub disk: bool,
    pub power: bool,
    pub battery: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorPrefs {
    pub interval: u32,
    pub temperature_unit: TemperatureUnit,
    pub speed_unit: SpeedUnit,
    pub memory_metric: MemoryMetric,
    pub graph_scale: bool,
    pub graphs: Graphs,
    pub section_order: Vec<String>,
    /// Section id → cleaned block order.
    pub block_orders: BTreeMap<String, Vec<String>>,
    pub hidden: BTreeSet<String>,
    pub readout_order: Vec<String>,
    /// Enabled readouts, in `readout_order` order.
    pub readouts: Vec<String>,
    pub appearance: Appearance,
    /// Normal, elevated, critical; `#RRGGBB` upper case.
    pub bar_colors: [String; 3],
    pub bar_medium: u32,
    pub bar_high: u32,
    pub combine_temperatures: bool,
    pub separate: bool,
    pub spacing: Spacing,
    pub hide_icon: bool,
    pub memory_style: MemoryStyle,
    pub disk_style: DiskStyle,
    pub upload_first: bool,
    pub cooldown_minutes: u32,
}

impl Default for MonitorPrefs {
    fn default() -> Self {
        MonitorPrefs::read(&MemoryBackend::with_defaults())
    }
}

impl MonitorPrefs {
    pub fn read(b: &dyn SettingsBackend) -> MonitorPrefs {
        let m = MONITOR_SCHEMA;
        let flag = |key: &str, default: bool| get_bool(b, m, key).unwrap_or(default);
        let text = |key: &str| get_str(b, m, key).unwrap_or_default();
        let list = |key: &str| get_str_list(b, m, key).unwrap_or_default();
        let graph = |i: usize| flag(MON_GRAPH_KEYS[i], true);
        let mut block_orders = BTreeMap::new();
        for (section, key) in [
            ("system", MON_SYSTEM_ORDER),
            ("network", MON_NETWORK_ORDER),
            ("disk", MON_DISK_ORDER),
            ("power", MON_POWER_ORDER),
        ] {
            block_orders.insert(
                section.to_string(),
                clean_order(&list(key), blocks_of(section)),
            );
        }
        let readout_order = clean_order(&list(MON_READOUT_ORDER), READOUTS);
        let enabled: BTreeSet<String> = list(MON_READOUTS).into_iter().collect();
        let readouts = readout_order
            .iter()
            .filter(|id| enabled.contains(*id))
            .cloned()
            .collect();
        let (bar_medium, bar_high) = clean_thresholds(
            get_u32(b, m, MON_BAR_MEDIUM).unwrap_or(70),
            get_u32(b, m, MON_BAR_HIGH).unwrap_or(90),
        );
        MonitorPrefs {
            interval: clean_choice(get_u32(b, m, MON_INTERVAL).unwrap_or(2), INTERVALS, 2),
            temperature_unit: TemperatureUnit::parse(&text(MON_TEMPERATURE_UNIT)),
            speed_unit: SpeedUnit::parse(&text(MON_SPEED_UNIT)),
            memory_metric: MemoryMetric::parse(&text(MON_MEMORY_METRIC)),
            graph_scale: flag(MON_GRAPH_SCALE, true),
            graphs: Graphs {
                cpu: graph(0),
                gpu: graph(1),
                memory: graph(2),
                network: graph(3),
                disk: graph(4),
                power: graph(5),
                battery: graph(6),
            },
            section_order: clean_order(&list(MON_SECTION_ORDER), SECTIONS),
            block_orders,
            hidden: clean_hidden(&list(MON_HIDDEN)),
            readout_order,
            readouts,
            appearance: Appearance::parse(&text(MON_APPEARANCE)),
            bar_colors: [
                clean_color(&text(MON_BAR_NORMAL), DEFAULT_COLORS[0]),
                clean_color(&text(MON_BAR_ELEVATED), DEFAULT_COLORS[1]),
                clean_color(&text(MON_BAR_CRITICAL), DEFAULT_COLORS[2]),
            ],
            bar_medium,
            bar_high,
            combine_temperatures: flag(MON_COMBINE_TEMPS, true),
            separate: flag(MON_SEPARATE, false),
            spacing: Spacing::parse(&text(MON_SPACING)),
            hide_icon: flag(MON_HIDE_ICON, false),
            memory_style: MemoryStyle::parse(&text(MON_MEMORY_STYLE)),
            disk_style: DiskStyle::parse(&text(MON_DISK_STYLE)),
            upload_first: flag(MON_UPLOAD_FIRST, false),
            cooldown_minutes: clean_choice(
                get_u32(b, m, MON_COOLDOWN).unwrap_or(15),
                COOLDOWNS,
                15,
            ),
        }
    }

    pub fn block_order(&self, section: &str) -> Vec<String> {
        self.block_orders.get(section).cloned().unwrap_or_default()
    }
}

/// Known ids in stored order, without repeats, then the missing ones in
/// canonical order.
pub fn clean_order(stored: &[String], canonical: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in stored {
        if canonical.contains(&id.as_str()) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    for id in canonical {
        if !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    }
    out
}

pub fn clean_choice(value: u32, allowed: &[u32], default: u32) -> u32 {
    if allowed.contains(&value) {
        value
    } else {
        default
    }
}

/// `#RRGGBB`, upper-cased; anything else is the default.
pub fn clean_color(stored: &str, default: &str) -> String {
    let valid = stored.len() == 7
        && stored.starts_with('#')
        && stored[1..].chars().all(|c| c.is_ascii_hexdigit());
    if valid {
        stored.to_ascii_uppercase()
    } else {
        default.to_string()
    }
}

/// Medium 1–99, high 2–100 and high ≥ medium + 1; otherwise both default.
pub fn clean_thresholds(medium: u32, high: u32) -> (u32, u32) {
    if (1..=99).contains(&medium) && (2..=100).contains(&high) && high > medium {
        (medium, high)
    } else {
        (70, 90)
    }
}

fn known_hidden(item: &str) -> bool {
    match item.split_once(':') {
        Some(("section", id)) => SECTIONS.contains(&id),
        Some(("system", id)) => SYSTEM_BLOCKS.contains(&id) || SYSTEM_ROWS.contains(&id),
        Some((section, id)) => blocks_of(section).contains(&id),
        None => false,
    }
}

pub fn clean_hidden(stored: &[String]) -> BTreeSet<String> {
    stored.iter().filter(|i| known_hidden(i)).cloned().collect()
}

/// `eject-excluded`: trimmed, case-insensitively unique, at most 64.
pub fn clean_excluded(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let item = item.trim();
        if item.is_empty() || out.iter().any(|o| o.eq_ignore_ascii_case(item)) {
            continue;
        }
        out.push(item.to_string());
        if out.len() == MAX_EXCLUDED {
            break;
        }
    }
    out
}

/// Each alert: `Some(threshold)` when switched on (§3.11).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlertPrefs {
    pub cpu_usage: Option<u32>,
    pub cpu_temperature: Option<u32>,
    pub memory_critical: bool,
    pub disk_free: Option<u32>,
    pub battery_low: Option<u32>,
    pub battery_temperature: Option<u32>,
}

impl AlertPrefs {
    pub fn read(b: &dyn SettingsBackend) -> AlertPrefs {
        let on = |feature: &str, key: &str| get_bool(b, &schema_id(feature), key).unwrap_or(false);
        let limit = |feature: &str, key: &str, range: (u32, u32), default: u32| {
            let v = get_u32(b, &schema_id(feature), key).unwrap_or(default);
            if (range.0..=range.1).contains(&v) {
                v
            } else {
                default
            }
        };
        let alert = |feature: &str, switch: &str, key: &str, range, default| {
            on(feature, switch).then(|| limit(feature, key, range, default))
        };
        AlertPrefs {
            cpu_usage: alert(
                "monitor_cpu",
                ALERT_USAGE,
                ALERT_USAGE_THRESHOLD,
                (50, 100),
                90,
            ),
            cpu_temperature: alert(
                "monitor_cpu",
                ALERT_TEMPERATURE,
                ALERT_TEMPERATURE_THRESHOLD,
                (70, 105),
                90,
            ),
            memory_critical: on("monitor_memory", ALERT_CRITICAL_PRESSURE),
            disk_free: alert(
                "monitor_disk",
                ALERT_LOW_SPACE,
                ALERT_FREE_PERCENT,
                (5, 30),
                10,
            ),
            battery_low: alert(
                "monitor_power",
                ALERT_LOW_BATTERY,
                ALERT_BATTERY_PERCENT,
                (5, 50),
                15,
            ),
            battery_temperature: alert(
                "monitor_power",
                ALERT_BATTERY_TEMPERATURE,
                ALERT_BATTERY_TEMPERATURE_THRESHOLD,
                (30, 50),
                40,
            ),
        }
    }

    pub fn any(&self) -> bool {
        self.cpu_usage.is_some()
            || self.cpu_temperature.is_some()
            || self.memory_critical
            || self.disk_free.is_some()
            || self.battery_low.is_some()
            || self.battery_temperature.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::schema_id;
    use crate::settings::{MemoryBackend, SettingValue, SettingsBackend};

    fn set(b: &mut MemoryBackend, schema: &str, key: &str, v: SettingValue) {
        b.set(schema, key, v).unwrap();
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn defaults_read_back_unchanged() {
        let p = MonitorPrefs::read(&MemoryBackend::with_defaults());
        assert_eq!(p.interval, 2);
        assert_eq!(p.temperature_unit, TemperatureUnit::Celsius);
        assert_eq!(p.speed_unit, SpeedUnit::Bytes);
        assert_eq!(p.section_order, strs(SECTIONS));
        assert_eq!(p.block_order("power"), strs(POWER_BLOCKS));
        assert_eq!(p.readout_order, strs(READOUTS));
        assert!(p.readouts.is_empty());
        assert_eq!(
            p.bar_colors,
            ["#64D2FF".to_string(), "#FFD60A".into(), "#FF453A".into()]
        );
        assert_eq!((p.bar_medium, p.bar_high), (70, 90));
        assert_eq!(p.cooldown_minutes, 15);
        assert_eq!(p, MonitorPrefs::default());
    }

    #[test]
    fn values_outside_the_allowed_set_fall_back_to_defaults() {
        let mut b = MemoryBackend::with_defaults();
        set(&mut b, MONITOR_SCHEMA, MON_INTERVAL, SettingValue::U32(3));
        set(&mut b, MONITOR_SCHEMA, MON_COOLDOWN, SettingValue::U32(7));
        set(
            &mut b,
            MONITOR_SCHEMA,
            MON_BAR_NORMAL,
            SettingValue::Str("#12ab3c".into()),
        );
        set(
            &mut b,
            MONITOR_SCHEMA,
            MON_BAR_ELEVATED,
            SettingValue::Str("red".into()),
        );
        let p = MonitorPrefs::read(&b);
        assert_eq!(p.interval, 2);
        assert_eq!(p.cooldown_minutes, 15);
        assert_eq!(p.bar_colors[0], "#12AB3C");
        assert_eq!(p.bar_colors[1], "#FFD60A");
        // Reading never writes back (§5.3).
        assert_eq!(
            b.get(MONITOR_SCHEMA, MON_INTERVAL),
            Some(SettingValue::U32(3))
        );
    }

    #[test]
    fn thresholds_keep_high_above_medium() {
        assert_eq!(clean_thresholds(70, 90), (70, 90));
        assert_eq!(clean_thresholds(50, 51), (50, 51));
        assert_eq!(clean_thresholds(80, 80), (70, 90));
        assert_eq!(clean_thresholds(0, 90), (70, 90));
        assert_eq!(clean_thresholds(70, 101), (70, 90));
    }

    #[test]
    fn orders_drop_unknown_and_duplicates_and_append_missing() {
        let stored = strs(&["power", "bogus", "disk", "power"]);
        assert_eq!(
            clean_order(&stored, SECTIONS),
            strs(&["power", "disk", "system", "network"])
        );
        assert_eq!(clean_order(&[], SECTIONS), strs(SECTIONS));
    }

    #[test]
    fn hidden_and_readouts_ignore_unknown_items() {
        let mut b = MemoryBackend::with_defaults();
        set(
            &mut b,
            MONITOR_SCHEMA,
            MON_HIDDEN,
            SettingValue::StrList(strs(&[
                "section:disk",
                "system:cpu-cores",
                "power:fan",
                "x",
            ])),
        );
        set(
            &mut b,
            MONITOR_SCHEMA,
            MON_READOUTS,
            SettingValue::StrList(strs(&["power", "fan-speed", "cpu"])),
        );
        let p = MonitorPrefs::read(&b);
        assert_eq!(
            p.hidden.iter().cloned().collect::<Vec<_>>(),
            strs(&["section:disk", "system:cpu-cores"])
        );
        // Readouts follow readout-order, not the stored order.
        assert_eq!(p.readouts, strs(&["cpu", "power"]));
    }

    #[test]
    fn alert_prefs_need_the_switch_and_a_valid_threshold() {
        let mut b = MemoryBackend::with_defaults();
        assert_eq!(AlertPrefs::read(&b), AlertPrefs::default());
        let cpu = schema_id("monitor_cpu");
        set(&mut b, &cpu, ALERT_USAGE, SettingValue::Bool(true));
        set(&mut b, &cpu, ALERT_USAGE_THRESHOLD, SettingValue::U32(40)); // below 50
        set(&mut b, &cpu, ALERT_TEMPERATURE, SettingValue::Bool(true));
        set(
            &mut b,
            &cpu,
            ALERT_TEMPERATURE_THRESHOLD,
            SettingValue::U32(75),
        );
        let power = schema_id("monitor_power");
        set(&mut b, &power, ALERT_LOW_BATTERY, SettingValue::Bool(true));
        let a = AlertPrefs::read(&b);
        assert_eq!(a.cpu_usage, Some(90));
        assert_eq!(a.cpu_temperature, Some(75));
        assert_eq!(a.battery_low, Some(15));
        assert_eq!(a.disk_free, None);
        assert!(!a.memory_critical);
    }

    #[test]
    fn excluded_drives_are_trimmed_deduplicated_and_capped() {
        let mut list = strs(&["  USB Stick ", "usb stick", "", "/media/x"]);
        list.extend((0..100).map(|i| format!("d{i}")));
        let out = clean_excluded(&list);
        assert_eq!(&out[..2], &strs(&["USB Stick", "/media/x"])[..]);
        assert_eq!(out.len(), 64);
    }

    #[test]
    fn units_parse_with_defaults() {
        assert_eq!(
            TemperatureUnit::parse("fahrenheit"),
            TemperatureUnit::Fahrenheit
        );
        assert_eq!(TemperatureUnit::parse("kelvin"), TemperatureUnit::Celsius);
        assert_eq!(SpeedUnit::parse("bits"), SpeedUnit::Bits);
        assert_eq!(SpeedUnit::parse("Bits"), SpeedUnit::Bytes);
        assert_eq!(DiskStyle::parse("free").as_str(), "free");
    }
}
