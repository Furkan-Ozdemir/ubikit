// SPDX-License-Identifier: GPL-3.0-or-later
//! Battery, adapter, system power and peripheral batteries from UPower
//! (§4.12, D21, D22). Implausible readings of a broken gauge are hidden.

use serde::{Deserialize, Serialize};

pub const KIND_LINE_POWER: u32 = 1;
pub const KIND_BATTERY: u32 = 2;
const STATE_CHARGING: u32 = 1;
const STATE_DISCHARGING: u32 = 2;
const LEVEL_NONE: u32 = 1;
const PERIPHERAL_TYPES: &[u32] = &[5, 6, 10, 12, 13, 14, 17, 18, 19, 21, 22, 26, 27, 28];
const WEEK_SECS: i64 = 7 * 86_400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpDevice {
    /// D-Bus object path.
    pub path: String,
    /// UPower `Type`.
    pub kind: u32,
    pub power_supply: bool,
    pub online: bool,
    pub state: u32,
    pub percentage: f64,
    pub battery_level: u32,
    /// W, always positive in UPower.
    pub energy_rate: f64,
    pub time_to_empty: i64,
    /// Energy-full / design, percent.
    pub capacity: f64,
    pub charge_cycles: i32,
    pub temperature: f64,
    pub model: String,
    pub native_path: String,
    pub is_present: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UcsiReading {
    pub name: String,
    pub online: bool,
    /// Volts and amperes (sysfs µV/µA ÷ 1e6).
    pub voltage_now: Option<f64>,
    pub current_now: Option<f64>,
    pub voltage_max: Option<f64>,
    pub current_max: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerView {
    pub devices: Vec<UpDevice>,
    /// UPower's DisplayDevice (combined battery).
    pub display: Option<UpDevice>,
    pub ucsi: Vec<UcsiReading>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    Charging,
    External,
    Battery,
    #[default]
    Unknown,
}

impl BatteryState {
    pub fn as_str(self) -> &'static str {
        match self {
            BatteryState::Charging => "charging",
            BatteryState::External => "external",
            BatteryState::Battery => "battery",
            BatteryState::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BatteryView {
    pub present: bool,
    /// 0..1, from the rounded percentage.
    pub charge: Option<f64>,
    pub state: BatteryState,
    pub external_power: bool,
    /// + charging, − discharging; `None` under 0.5 W.
    pub flow_watts: Option<f64>,
    pub time_to_empty: Option<u64>,
    pub calculating: bool,
    pub health: Option<u32>,
    pub cycles: Option<u32>,
    pub temperature: Option<f64>,
}

pub fn health_is_plausible(capacity: f64) -> bool {
    capacity.is_finite() && (5.0..=150.0).contains(&capacity)
}

fn batteries(p: &PowerView) -> impl Iterator<Item = &UpDevice> {
    p.devices
        .iter()
        .filter(|d| d.kind == KIND_BATTERY && d.power_supply && d.is_present)
}

fn external(p: &PowerView) -> bool {
    p.devices
        .iter()
        .any(|d| d.kind == KIND_LINE_POWER && d.online)
}

pub fn battery_view(p: &PowerView) -> BatteryView {
    let ext = external(p);
    let Some(first) = batteries(p).next() else {
        return BatteryView {
            external_power: ext,
            ..Default::default()
        };
    };
    let src = p
        .display
        .as_ref()
        .filter(|d| d.kind == KIND_BATTERY)
        .unwrap_or(first);
    let state = if src.state == STATE_CHARGING {
        BatteryState::Charging
    } else if ext {
        BatteryState::External
    } else if src.state == STATE_DISCHARGING {
        BatteryState::Battery
    } else {
        BatteryState::Unknown
    };
    let rate = src.energy_rate.abs();
    let flow_watts = if !rate.is_finite() || rate < 0.5 {
        None
    } else {
        match state {
            BatteryState::Charging => Some(rate),
            BatteryState::Battery => Some(-rate),
            _ => None,
        }
    };
    let (time_to_empty, calculating) = if state == BatteryState::Battery {
        if (60..WEEK_SECS).contains(&src.time_to_empty) {
            (Some(src.time_to_empty as u64), false)
        } else {
            (None, true)
        }
    } else {
        (None, false)
    };
    let pct = src.percentage;
    BatteryView {
        present: true,
        charge: (pct.is_finite() && (0.0..=100.0).contains(&pct)).then(|| pct.round() / 100.0),
        state,
        external_power: ext,
        flow_watts,
        time_to_empty,
        calculating,
        health: health_is_plausible(first.capacity)
            .then(|| first.capacity.round().min(100.0) as u32),
        cycles: (first.charge_cycles > 0).then_some(first.charge_cycles as u32),
        temperature: (first.temperature.is_finite() && first.temperature > 0.0)
            .then_some(first.temperature),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AdapterView {
    pub connected: bool,
    pub watts: Option<f64>,
    /// Power class of a USB-C PD source (`voltage_max × current_max`).
    pub max_watts: Option<f64>,
}

pub fn adapter_view(p: &PowerView) -> AdapterView {
    let connected = external(p);
    if !connected {
        return AdapterView::default();
    }
    let product = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) if a * b > 0.0 && (a * b).is_finite() => Some(a * b),
        _ => None,
    };
    let pd = p.ucsi.iter().find(|u| u.online);
    AdapterView {
        connected,
        watts: pd.and_then(|u| product(u.voltage_now, u.current_now)),
        max_watts: pd.and_then(|u| product(u.voltage_max, u.current_max)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerOrigin {
    Psys,
    Package,
    Battery,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerDomains {
    pub psys: Option<f64>,
    /// Sum of the `package-*` domains.
    pub package: Option<f64>,
}

#[derive(Deserialize)]
struct DomainsJson {
    domains: Vec<DomainJson>,
}

#[derive(Deserialize)]
struct DomainJson {
    name: String,
    watts: Option<f64>,
}

/// The helper's `ReadPower()` JSON; `watts` is `null` on the first call.
pub fn parse_power_domains(json: &str) -> Option<PowerDomains> {
    let parsed: DomainsJson = serde_json::from_str(json).ok()?;
    let mut out = PowerDomains::default();
    for d in parsed.domains {
        let Some(w) = d.watts.filter(|w| w.is_finite() && *w >= 0.0) else {
            continue;
        };
        if d.name == "psys" {
            out.psys = Some(w);
        } else if d.name.starts_with("package-") {
            out.package = Some(out.package.unwrap_or(0.0) + w);
        }
    }
    Some(out)
}

/// psys → package → on battery the discharge flow → nothing. Never the
/// adapter input, never battery flow while plugged in (R§8).
pub fn system_watts(
    helper: Option<&PowerDomains>,
    battery: &BatteryView,
) -> (Option<f64>, Option<PowerOrigin>) {
    if let Some(w) = helper.and_then(|h| h.psys) {
        return (Some(w), Some(PowerOrigin::Psys));
    }
    if let Some(w) = helper.and_then(|h| h.package) {
        return (Some(w), Some(PowerOrigin::Package));
    }
    match (battery.state, battery.flow_watts) {
        (BatteryState::Battery, Some(f)) if f < 0.0 => (Some(-f), Some(PowerOrigin::Battery)),
        _ => (None, None),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeripheralKind {
    Keyboard,
    Mouse,
    Trackpad,
    Audio,
    Device,
}

impl PeripheralKind {
    fn from_upower(kind: u32) -> PeripheralKind {
        match kind {
            6 => PeripheralKind::Keyboard,
            5 => PeripheralKind::Mouse,
            10 | 13 | 14 => PeripheralKind::Trackpad,
            17 | 18 | 19 | 21 => PeripheralKind::Audio,
            _ => PeripheralKind::Device,
        }
    }

    /// Top bar label (not translated, like Vorssaint).
    pub fn short(self) -> &'static str {
        match self {
            PeripheralKind::Keyboard => "KBD",
            PeripheralKind::Mouse => "MOU",
            PeripheralKind::Trackpad => "TRK",
            PeripheralKind::Audio => "AUD",
            PeripheralKind::Device => "PER",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Peripheral {
    pub id: String,
    pub name: String,
    pub kind: PeripheralKind,
    pub percent: u32,
}

/// Numeric percentages only (coarse `BatteryLevel` devices are skipped,
/// D22); lowest first, then kind, then name.
pub fn peripherals(p: &PowerView) -> Vec<Peripheral> {
    let mut out: Vec<Peripheral> = Vec::new();
    for d in &p.devices {
        let pct = d.percentage;
        let name = d.model.trim();
        if d.power_supply
            || !PERIPHERAL_TYPES.contains(&d.kind)
            || d.battery_level != LEVEL_NONE
            || !pct.is_finite()
            || !(0.0..=100.0).contains(&pct)
            || name.is_empty()
        {
            continue;
        }
        let kind = PeripheralKind::from_upower(d.kind);
        let id = d.path.rsplit('/').next().unwrap_or(&d.path).to_string();
        if out
            .iter()
            .any(|o| o.id == id || (o.name == name && o.kind == kind))
        {
            continue;
        }
        out.push(Peripheral {
            id,
            name: name.to_string(),
            kind,
            percent: pct.round() as u32,
        });
    }
    out.sort_by(|a, b| {
        a.percent
            .cmp(&b.percent)
            .then(a.kind.cmp(&b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// Battery glyph tier for `battery-level-<tier>[-charging]-symbolic`.
pub fn glyph_tier(percent: u32) -> u32 {
    match percent {
        85.. => 100,
        60..=84 => 70,
        35..=59 => 50,
        10..=34 => 20,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(state: u32, pct: f64, rate: f64) -> UpDevice {
        UpDevice {
            path: "/org/freedesktop/UPower/devices/battery_BAT0".into(),
            kind: KIND_BATTERY,
            power_supply: true,
            is_present: true,
            state,
            percentage: pct,
            energy_rate: rate,
            capacity: 2.71,
            charge_cycles: -1,
            native_path: "BAT0".into(),
            ..Default::default()
        }
    }

    fn ac(online: bool) -> UpDevice {
        UpDevice {
            kind: KIND_LINE_POWER,
            power_supply: true,
            online,
            ..Default::default()
        }
    }

    fn view(devices: Vec<UpDevice>) -> PowerView {
        PowerView {
            devices,
            ..Default::default()
        }
    }

    #[test]
    fn this_machine_hides_every_implausible_row() {
        let v = battery_view(&view(vec![ac(true), bat(1, 23.0, 0.0152)]));
        assert!(v.present);
        assert_eq!(v.charge, Some(0.23));
        assert_eq!(v.state, BatteryState::Charging);
        assert!(v.external_power);
        assert_eq!(
            (v.flow_watts, v.health, v.cycles, v.temperature),
            (None, None, None, None)
        );
        assert_eq!((v.time_to_empty, v.calculating), (None, false));
    }

    #[test]
    fn state_machine() {
        // Full and waiting on the charger: external, lightning, never "on battery".
        assert_eq!(
            battery_view(&view(vec![ac(true), bat(4, 100.0, 0.0)])).state,
            BatteryState::External
        );
        assert_eq!(
            battery_view(&view(vec![ac(true), bat(2, 80.0, 5.0)])).state,
            BatteryState::External
        );
        let on_battery = battery_view(&view(vec![ac(false), bat(2, 80.0, 9.5)]));
        assert_eq!(on_battery.state, BatteryState::Battery);
        assert_eq!(on_battery.flow_watts, Some(-9.5));
        assert!(!battery_view(&view(vec![ac(false)])).present);
    }

    #[test]
    fn time_left_limits() {
        let at = |tte: i64| {
            let mut b = bat(2, 50.0, 8.0);
            b.time_to_empty = tte;
            battery_view(&view(vec![b]))
        };
        assert_eq!((at(0).time_to_empty, at(0).calculating), (None, true));
        assert!(at(59).calculating);
        assert_eq!(at(11100).time_to_empty, Some(11100));
        assert!(at(7 * 86_400).calculating);
    }

    #[test]
    fn health_cycles_and_temperature() {
        let with = |capacity: f64| {
            let mut b = bat(2, 50.0, 8.0);
            b.capacity = capacity;
            b.charge_cycles = 312;
            b.temperature = 31.4;
            battery_view(&view(vec![b]))
        };
        assert_eq!(with(95.2).health, Some(95));
        assert_eq!(with(120.0).health, Some(100));
        assert_eq!(with(2.7).health, None);
        assert_eq!(with(95.0).cycles, Some(312));
        assert_eq!(with(95.0).temperature, Some(31.4));
    }

    #[test]
    fn system_power_priority() {
        let charging = battery_view(&view(vec![ac(true), bat(1, 50.0, 20.0)]));
        let both = PowerDomains {
            psys: Some(18.4),
            package: Some(7.9),
        };
        assert_eq!(
            system_watts(Some(&both), &charging),
            (Some(18.4), Some(PowerOrigin::Psys))
        );
        let pkg = PowerDomains {
            psys: None,
            package: Some(7.9),
        };
        assert_eq!(
            system_watts(Some(&pkg), &charging),
            (Some(7.9), Some(PowerOrigin::Package))
        );
        // Plugged in without the helper: nothing (no adapter mirroring).
        assert_eq!(system_watts(None, &charging), (None, None));
        let on_battery = battery_view(&view(vec![bat(2, 50.0, 9.5)]));
        assert_eq!(
            system_watts(None, &on_battery),
            (Some(9.5), Some(PowerOrigin::Battery))
        );
        let parsed = parse_power_domains(
            r#"{"domains":[{"name":"psys","watts":18.4},{"name":"package-0","watts":7.9}],"window_ms":2000}"#,
        );
        assert_eq!(parsed, Some(both));
        assert_eq!(
            parse_power_domains(r#"{"domains":[{"name":"psys","watts":null}],"window_ms":0}"#),
            Some(PowerDomains::default())
        );
    }

    #[test]
    fn adapter_reads_usb_c_pd_only() {
        let pd = UcsiReading {
            name: "ucsi-source-psy-USBC000:001".into(),
            online: true,
            voltage_now: Some(20.0),
            current_now: Some(1.5),
            voltage_max: Some(20.0),
            current_max: Some(3.25),
        };
        let mut p = view(vec![ac(true)]);
        p.ucsi = vec![pd.clone()];
        assert_eq!(
            adapter_view(&p),
            AdapterView {
                connected: true,
                watts: Some(30.0),
                max_watts: Some(65.0)
            }
        );
        p.ucsi[0].online = false;
        assert_eq!(
            adapter_view(&p),
            AdapterView {
                connected: true,
                watts: None,
                max_watts: None
            }
        );
        assert!(!adapter_view(&view(vec![ac(false)])).connected);
    }

    #[test]
    fn peripherals_filter_and_order() {
        let periph = |path: &str, kind: u32, level: u32, pct: f64, model: &str| UpDevice {
            path: format!("/org/freedesktop/UPower/devices/{path}"),
            kind,
            battery_level: level,
            percentage: pct,
            model: model.into(),
            is_present: true,
            ..Default::default()
        };
        let devices = vec![
            periph("keyboard_dev_X", 6, 1, 100.0, "Pebble K380s"),
            periph("mouse_hidpp_battery_0", 5, 8, 55.0, "MX Anywhere"), // coarse level
            periph("headset_dev_Y", 17, 1, 40.0, "Buds"),
            periph("mouse_dev_Z", 5, 1, 1e308, "Huge"),
            periph("mouse_dev_W", 5, 1, -3.0, "Negative"),
            periph("mouse_dev_V", 5, 1, f64::NAN, "Nan"),
            periph("keyboard_dev_X", 6, 1, 100.0, "Pebble K380s"),
            periph("pen_dev_P", 13, 1, 40.0, "Pen"),
        ];
        let out = peripherals(&view(devices));
        let got: Vec<_> = out
            .iter()
            .map(|p| (p.name.as_str(), p.kind, p.percent))
            .collect();
        assert_eq!(
            got,
            [
                ("Pen", PeripheralKind::Trackpad, 40),
                ("Buds", PeripheralKind::Audio, 40),
                ("Pebble K380s", PeripheralKind::Keyboard, 100),
            ]
        );
        assert_eq!(out[2].id, "keyboard_dev_X");
        assert_eq!(PeripheralKind::Audio.short(), "AUD");
    }

    #[test]
    fn glyph_tiers() {
        assert_eq!(
            [
                glyph_tier(85),
                glyph_tier(84),
                glyph_tier(35),
                glyph_tier(10),
                glyph_tier(9)
            ],
            [100, 70, 50, 20, 0]
        );
    }
}
