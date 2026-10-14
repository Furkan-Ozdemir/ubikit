// SPDX-License-Identifier: GPL-3.0-or-later
//! Number formats of the monitor (§4.4, R§1.4). The panel's JS twin
//! (panel/monitor-format.js) reads the same vectors, so both stay identical.
//! Translated patterns come in through `Locale`; this module never calls
//! gettext.

use super::prefs::{SpeedUnit, TemperatureUnit};
use super::round1;

/// The region's decimal separator and the translated `{}` patterns.
#[derive(Clone, Debug, PartialEq)]
pub struct Locale {
    pub radix: char,
    /// `"{}%"`; Turkish `"%{}"`.
    pub percent: String,
    /// `"{}d {}h"`.
    pub days_hours: String,
    /// `"{}h {}min"`.
    pub hours_minutes: String,
    /// `"{}min"`.
    pub minutes: String,
    /// Battery time left, `"{}h {}m"`.
    pub remaining: String,
}

impl Locale {
    pub fn english(radix: char) -> Locale {
        Locale {
            radix,
            percent: "{}%".into(),
            days_hours: "{}d {}h".into(),
            hours_minutes: "{}h {}min".into(),
            minutes: "{}min".into(),
            remaining: "{}h {}m".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CeilingKind {
    Percent,
    ByteRate,
    Watts,
}

const BYTE_UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "PB"];
const COMPACT_UNITS: &[&str] = &["B", "K", "M", "G", "T", "P"];
const BIT_UNITS: &[&str] = &["bps", "Kbps", "Mbps", "Gbps", "Tbps"];
const COMPACT_BIT_UNITS: &[&str] = &["b", "Kb", "Mb", "Gb", "Tb"];
const CEILING_STEPS: [f64; 9] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];

fn fill(pattern: &str, args: &[&str]) -> String {
    let mut args = args.iter();
    let mut out = String::new();
    for (i, part) in pattern.split("{}").enumerate() {
        if i > 0 {
            out.push_str(args.next().copied().unwrap_or("{}"));
        }
        out.push_str(part);
    }
    out
}

fn radix(text: String, loc: &Locale) -> String {
    if loc.radix == '.' {
        text
    } else {
        text.replace('.', &loc.radix.to_string())
    }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

/// Round half-away-from-zero: ties always round away from zero.
/// For positive: Math.round behavior. For negative: -(round(abs(v))).
fn round_half_away_zero(v: f64) -> f64 {
    if v >= 0.0 {
        (v + 0.5).floor()
    } else {
        (v - 0.5).ceil()
    }
}

/// One decimal under 10, none from 10; the unit is promoted on the
/// *rounded* number (1023.6 B → "1.0 KB", never "1024 B"). The first unit is
/// always whole when `first_whole`.
fn scale(
    value: f64,
    base: f64,
    units: &'static [&'static str],
    first_whole: bool,
) -> (String, &'static str) {
    let mut v = finite(value);
    let mut i = 0;
    loop {
        let whole = (i == 0 && first_whole) || round1(v) >= 10.0;
        let shown = if whole { v.round() } else { round1(v) };
        if shown >= base && i + 1 < units.len() {
            v /= base;
            i += 1;
            continue;
        }
        let text = if whole {
            format!("{}", shown as u64)
        } else {
            format!("{shown:.1}")
        };
        return (text, units[i]);
    }
}

pub fn bytes(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(v, 1024.0, BYTE_UNITS, true);
    radix(format!("{n} {unit}"), loc)
}

pub fn bytes_rate(v: f64, loc: &Locale) -> String {
    format!("{}/s", bytes(v, loc))
}

/// Base 1000 ("245 GB"); `precise` shows two decimals in TB and PB.
pub fn disk_size(v: f64, precise: bool, loc: &Locale) -> String {
    let (n, unit) = scale(v, 1000.0, BYTE_UNITS, true);
    if precise && (unit == "TB" || unit == "PB") {
        let power = if unit == "TB" { 4 } else { 5 };
        let exact = finite(v) / 1000f64.powi(power);
        // Round to 2 decimals using half-away-from-zero, then format
        let rounded = round_half_away_zero(exact * 100.0) / 100.0;
        return radix(format!("{rounded:.2} {unit}"), loc);
    }
    radix(format!("{n} {unit}"), loc)
}

pub fn compact_rate(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(v, 1024.0, COMPACT_UNITS, true);
    radix(format!("{n}{unit}"), loc)
}

pub fn bits_rate(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(finite(v) * 8.0, 1000.0, BIT_UNITS, true);
    radix(format!("{n} {unit}"), loc)
}

pub fn compact_bits(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(finite(v) * 8.0, 1000.0, COMPACT_BIT_UNITS, true);
    radix(format!("{n}{unit}"), loc)
}

pub fn speed(v: f64, unit: SpeedUnit, loc: &Locale) -> String {
    match unit {
        SpeedUnit::Bytes => bytes_rate(v, loc),
        SpeedUnit::Bits => bits_rate(v, loc),
    }
}

pub fn compact_speed(v: f64, unit: SpeedUnit, loc: &Locale) -> String {
    match unit {
        SpeedUnit::Bytes => compact_rate(v, loc),
        SpeedUnit::Bits => compact_bits(v, loc),
    }
}

pub fn percent(f: f64, loc: &Locale) -> String {
    let f = if f.is_finite() {
        f.clamp(0.0, 1.0)
    } else {
        0.0
    };
    fill(&loc.percent, &[&((f * 100.0).round() as u32).to_string()])
}

pub fn watts(w: f64, loc: &Locale) -> String {
    let w = finite(w);
    let text = if round1(w) >= 10.0 {
        format!("{} W", w.round() as u64)
    } else {
        format!("{:.1} W", round1(w))
    };
    radix(text, loc)
}

pub fn compact_watts(w: f64) -> String {
    format!("{}W", finite(w).round() as u64)
}

fn degrees(c: f64, unit: TemperatureUnit) -> f64 {
    match unit {
        TemperatureUnit::Celsius => c,
        TemperatureUnit::Fahrenheit => c * 9.0 / 5.0 + 32.0,
    }
}

pub fn temperature(c: f64, unit: TemperatureUnit) -> String {
    let symbol = match unit {
        TemperatureUnit::Celsius => "°C",
        TemperatureUnit::Fahrenheit => "°F",
    };
    let deg = degrees(c, unit);
    if !deg.is_finite() {
        return format!("0 {symbol}");
    }
    let rounded = round_half_away_zero(deg) as i64;
    format!("{rounded} {symbol}")
}

pub fn compact_temperature(c: f64, unit: TemperatureUnit) -> String {
    let deg = degrees(c, unit);
    if !deg.is_finite() {
        return "0°".to_string();
    }
    let rounded = round_half_away_zero(deg) as i64;
    format!("{rounded}°")
}

pub fn uptime(secs: f64, loc: &Locale) -> String {
    let s = finite(secs) as u64;
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    if d >= 1 {
        fill(&loc.days_hours, &[&d.to_string(), &h.to_string()])
    } else if h >= 1 {
        fill(&loc.hours_minutes, &[&h.to_string(), &m.to_string()])
    } else {
        fill(&loc.minutes, &[&m.to_string()])
    }
}

/// `Int(secs / 60)`, at least one minute; hours are not zero-padded.
pub fn remaining(secs: f64, loc: &Locale) -> String {
    let minutes = ((finite(secs) / 60.0) as u64).max(1);
    fill(
        &loc.remaining,
        &[&(minutes / 60).to_string(), &(minutes % 60).to_string()],
    )
}

pub fn mbps(v: f64, loc: &Locale) -> String {
    let v = finite(v);
    if v < 100.0 {
        radix(format!("{:.1}", round1(v)), loc)
    } else {
        format!("{}", v.round() as u64)
    }
}

/// The peak rounded up to 1, 2, 5, 10, 20, 50, 100, 200, 500 × step^k.
pub fn graph_ceiling(peak: f64, step: f64) -> f64 {
    let peak = finite(peak);
    let step = step.max(2.0); // Guard against infinite loops with step <= 1
    let mut scale = 1.0;
    loop {
        for m in CEILING_STEPS {
            if m * scale >= peak {
                return m * scale;
            }
        }
        scale *= step;
        if !scale.is_finite() {
            return peak;
        }
    }
}

/// In bits mode the ceiling is rounded in bits but plotted in bytes.
pub fn network_ceiling(peak_bytes: f64, unit: SpeedUnit) -> f64 {
    match unit {
        SpeedUnit::Bytes => graph_ceiling(peak_bytes, 1024.0),
        SpeedUnit::Bits => graph_ceiling(finite(peak_bytes) * 8.0, 1000.0) / 8.0,
    }
}

pub fn ceiling_label(kind: CeilingKind, ceiling: f64, unit: SpeedUnit, loc: &Locale) -> String {
    match kind {
        CeilingKind::Percent => percent(1.0, loc),
        CeilingKind::ByteRate => speed(ceiling, unit, loc),
        CeilingKind::Watts => watts(ceiling, loc),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn locale(v: &Value) -> Locale {
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        Locale {
            radix: s("radix").chars().next().unwrap(),
            percent: s("percent"),
            days_hours: s("days_hours"),
            hours_minutes: s("hours_minutes"),
            minutes: s("minutes"),
            remaining: s("remaining"),
        }
    }

    fn speed_unit(s: &str) -> SpeedUnit {
        SpeedUnit::parse(s)
    }

    fn call(f: &str, a: &[Value], loc: &Locale) -> Value {
        let n = |i: usize| a[i].as_f64().unwrap();
        let s = |i: usize| a[i].as_str().unwrap();
        let t = |i: usize| TemperatureUnit::parse(s(i));
        let text = |x: String| Value::from(x);
        match f {
            "bytes" => text(bytes(n(0), loc)),
            "bytesRate" => text(bytes_rate(n(0), loc)),
            "diskSize" => text(disk_size(n(0), a[1].as_bool().unwrap(), loc)),
            "compactRate" => text(compact_rate(n(0), loc)),
            "bitsRate" => text(bits_rate(n(0), loc)),
            "compactBits" => text(compact_bits(n(0), loc)),
            "speed" => text(speed(n(0), speed_unit(s(1)), loc)),
            "compactSpeed" => text(compact_speed(n(0), speed_unit(s(1)), loc)),
            "percent" => text(percent(n(0), loc)),
            "watts" => text(watts(n(0), loc)),
            "compactWatts" => text(compact_watts(n(0))),
            "temperature" => text(temperature(n(0), t(1))),
            "compactTemperature" => text(compact_temperature(n(0), t(1))),
            "uptime" => text(uptime(n(0), loc)),
            "remaining" => text(remaining(n(0), loc)),
            "mbps" => text(mbps(n(0), loc)),
            "graphCeiling" => Value::from(graph_ceiling(n(0), n(1))),
            "networkCeiling" => Value::from(network_ceiling(n(0), speed_unit(s(1)))),
            "ceilingLabel" => {
                let kind = match s(0) {
                    "percent" => CeilingKind::Percent,
                    "byte_rate" => CeilingKind::ByteRate,
                    _ => CeilingKind::Watts,
                };
                text(ceiling_label(kind, n(1), speed_unit(s(2)), loc))
            }
            other => panic!("unknown vector function {other}"),
        }
    }

    #[test]
    fn shared_vectors() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/monitor-format.json"
        );
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let cases = doc["cases"].as_array().unwrap();
        assert!(cases.len() >= 70);
        for case in cases {
            let loc = locale(&doc["locales"][case["loc"].as_str().unwrap()]);
            let f = case["fn"].as_str().unwrap();
            let got = call(f, case["args"].as_array().unwrap(), &loc);
            let want = &case["out"];
            match (got.as_f64(), want.as_f64()) {
                (Some(g), Some(w)) => assert!((g - w).abs() < 1e-6, "{f} {case}: got {g}"),
                _ => assert_eq!(&got, want, "{f} {case}"),
            }
        }
    }

    #[test]
    fn compact_rates_never_exceed_five_characters() {
        let loc = Locale::english('.');
        let mut v = 0.1;
        while v < 1e14 {
            assert!(
                compact_rate(v, &loc).chars().count() <= 5,
                "{v}: {}",
                compact_rate(v, &loc)
            );
            assert!(
                compact_bits(v, &loc).chars().count() <= 5,
                "{v}: {}",
                compact_bits(v, &loc)
            );
            v *= 1.37;
        }
    }

    #[test]
    fn non_finite_values_never_panic() {
        let loc = Locale::english('.');
        assert_eq!(bits_rate(f64::NAN, &loc), "0 bps");
        assert_eq!(bytes(f64::INFINITY, &loc), "0 B");
        assert_eq!(percent(f64::NAN, &loc), "0%");
        assert_eq!(compact_rate(-5.0, &loc), "0B");
    }
}
