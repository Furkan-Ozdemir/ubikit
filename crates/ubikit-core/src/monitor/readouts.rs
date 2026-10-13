// SPDX-License-Identifier: GPL-3.0-or-later
//! Top bar readouts (spec §3.10, §8.7) for the settings app's live preview.
//! Same rules as the panel's readout-model.js; both read
//! tests/vectors/monitor-readouts.json.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::format::{self, Locale};
use super::prefs::{MonitorPrefs, SpeedUnit, TemperatureUnit};

/// The preferences readouts use, with the stored texts (snake_case keys, as
/// in the vectors).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadoutPrefs {
    pub readouts: Vec<String>,
    pub appearance: String,
    pub combine: bool,
    pub memory_style: String,
    pub disk_style: String,
    pub upload_first: bool,
    pub temperature_unit: String,
    pub speed_unit: String,
    pub memory_metric: String,
    pub medium: u32,
    pub high: u32,
}

impl ReadoutPrefs {
    pub fn from_prefs(p: &MonitorPrefs) -> ReadoutPrefs {
        ReadoutPrefs {
            readouts: p.readouts.clone(),
            appearance: p.appearance.as_str().into(),
            combine: p.combine_temperatures,
            memory_style: p.memory_style.as_str().into(),
            disk_style: p.disk_style.as_str().into(),
            upload_first: p.upload_first,
            temperature_unit: p.temperature_unit.as_str().into(),
            speed_unit: p.speed_unit.as_str().into(),
            memory_metric: p.memory_metric.as_str().into(),
            medium: p.bar_medium,
            high: p.bar_high,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// 0–17 pixels, `None` = unknown (dashed line).
    pub filled: Option<u32>,
    /// `normal`, `elevated` or `critical`.
    pub level: String,
    pub letters: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub label: Option<String>,
    pub icon: Option<String>,
    pub lines: Vec<String>,
    /// Width reservations, one per line (standard spacing).
    pub templates: Vec<String>,
    pub bar: Option<Bar>,
    /// Pressure dot: `normal`, `caution`, `critical` or `unknown`.
    pub dot: Option<String>,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// Feature states → the values readouts need (`null` = not running).
pub fn readout_values(states: &BTreeMap<String, Value>, prefs: &ReadoutPrefs) -> Value {
    let running = |id: &str| states.get(id).filter(|s| s["status"] == "running");
    let cpu = running("monitor_cpu");
    let gpu = running("monitor_gpu");
    let mem = running("monitor_memory");
    let net = running("monitor_network");
    let disk = running("monitor_disk");
    let power = running("monitor_power");
    let usb = running("connected_devices");
    let chip = |s: Option<&Value>| {
        s.map_or(
            Value::Null,
            |s| json!({"usage": opt(num(&s["usage"])), "temperature": opt(num(&s["temperature"]))}),
        )
    };
    let memory = mem.map_or(Value::Null, |m| {
        let total = num(&m["total"]).filter(|t| *t > 0.0);
        let used = if prefs.memory_metric == "app" {
            num(&m["app"])
        } else {
            num(&m["used"])
        };
        let fraction = match (total, used) {
            (Some(t), Some(u)) => Some(u / t),
            _ => None,
        };
        json!({"fraction": opt(fraction), "pressure": m["pressure"].clone()})
    });
    let battery = power.map_or(Value::Null, |p| {
        let b = &p["battery"];
        json!({
            "present": b["present"] == true,
            "charge": opt(num(&b["charge"])),
            "state": b["state"].as_str().unwrap_or("unknown"),
            "time_to_empty": opt(num(&b["time_to_empty"])),
            "calculating": b["calculating"] == true,
            "temperature": opt(num(&b["temperature"])),
        })
    });
    let disk_v = disk.map_or(Value::Null, |d| {
        let v = &d["volumes"][0];
        let fraction = match (num(&v["total"]).filter(|t| *t > 0.0), num(&v["used"])) {
            (Some(t), Some(u)) => Some(u / t),
            _ => None,
        };
        json!({
            "used_fraction": opt(fraction), "available": opt(num(&v["available"])), "used": opt(num(&v["used"])),
            "read": opt(num(&d["read"])), "write": opt(num(&d["write"])),
        })
    });
    json!({
        "cpu": chip(cpu),
        "gpu": chip(gpu),
        "memory": memory,
        "battery": battery,
        "peripherals": power.map_or(Value::Null, |p| if p["peripherals"].is_null() { Value::Null } else { p["peripherals"].clone() }),
        "network": net.map_or(Value::Null, |n| json!({"down": opt(num(&n["down"])), "up": opt(num(&n["up"]))})),
        "disk": disk_v,
        "usb": usb.map_or(Value::Null, |u| json!({"count": opt(num(&u["count"]))})),
        "power": power.map_or(Value::Null, |p| json!({"watts": opt(num(&p["system_watts"]))})),
    })
}

pub fn bar_level(fraction: f64, medium: u32, high: u32) -> &'static str {
    let p = fraction * 100.0;
    if p >= f64::from(high) {
        "critical"
    } else if p >= f64::from(medium) {
        "elevated"
    } else {
        "normal"
    }
}

pub fn quantize(fraction: Option<f64>) -> Option<u32> {
    fraction
        .filter(|f| f.is_finite())
        .map(|f| (f.clamp(0.0, 1.0) * 17.0).round() as u32)
}

pub fn battery_icon(percent: u32, charging: bool) -> String {
    let tier = super::power::glyph_tier(percent);
    if charging && tier == 100 {
        return "battery-level-100-charged-symbolic".into();
    }
    format!(
        "battery-level-{tier}{}-symbolic",
        if charging { "-charging" } else { "" }
    )
}

fn block(id: &str, label: Option<String>, lines: Vec<String>, templates: Vec<String>) -> Block {
    Block {
        id: id.into(),
        label,
        icon: None,
        lines,
        templates,
        bar: None,
        dot: None,
    }
}

fn short_kind(kind: &str) -> &'static str {
    match kind {
        "keyboard" => "KBD",
        "mouse" => "MOU",
        "trackpad" => "TRK",
        "audio" => "AUD",
        _ => "PER",
    }
}

pub fn readout_blocks(prefs: &ReadoutPrefs, values: &Value, loc: &Locale) -> Vec<Block> {
    let on: BTreeSet<&str> = prefs.readouts.iter().map(String::as_str).collect();
    let bars = prefs.appearance == "bars";
    let unit = TemperatureUnit::parse(&prefs.temperature_unit);
    let speed = SpeedUnit::parse(&prefs.speed_unit);
    let t_unit = if unit == TemperatureUnit::Fahrenheit {
        "°F"
    } else {
        "°C"
    };
    let pct = |f: f64| format::percent(f, loc);
    let full = pct(1.0);
    let temp = |c: f64| format::compact_temperature(c, unit);
    let combine = !bars && prefs.combine;
    let mut out: Vec<Block> = Vec::new();
    let usage_block = |out: &mut Vec<Block>,
                       id: &str,
                       letters: &str,
                       fraction: Option<f64>,
                       dot: Option<String>| {
        if bars {
            let level = fraction.map_or("normal", |f| bar_level(f, prefs.medium, prefs.high));
            let mut b = block(id, None, vec![], vec![]);
            b.bar = Some(Bar {
                filled: quantize(fraction),
                level: level.into(),
                letters: letters.into(),
            });
            b.dot = dot;
            out.push(b);
        } else if let Some(f) = fraction {
            let mut b = block(id, Some(letters.into()), vec![pct(f)], vec![full.clone()]);
            b.dot = dot;
            out.push(b);
        }
    };
    for id in &prefs.readouts {
        let v = values;
        match id.as_str() {
            "cpu" | "gpu" => {
                let chip = &v[id.as_str()];
                if chip.is_null() {
                    continue;
                }
                let label = id.to_uppercase();
                let (usage, t) = (num(&chip["usage"]), num(&chip["temperature"]));
                if combine && on.contains(format!("{id}-temperature").as_str()) {
                    if let Some(t) = t {
                        out.push(match usage {
                            Some(u) => block(
                                id,
                                Some(label),
                                vec![format!("{} {}", pct(u), temp(t))],
                                vec![format!("{full} 999°")],
                            ),
                            None => block(
                                id,
                                Some(format!("{label}{t_unit}")),
                                vec![temp(t)],
                                vec!["999°".into()],
                            ),
                        });
                        continue;
                    }
                }
                usage_block(&mut out, id, &label, usage, None);
            }
            "cpu-temperature" | "gpu-temperature" => {
                let key = &id[..3];
                let chip = &v[key];
                let t = num(&chip["temperature"]);
                let merged = combine && on.contains(key) && !chip.is_null() && t.is_some();
                if let (Some(t), false) = (t, merged) {
                    out.push(block(
                        id,
                        Some(format!("{}{t_unit}", key.to_uppercase())),
                        vec![temp(t)],
                        vec!["999°".into()],
                    ));
                }
            }
            "memory" => {
                let m = &v["memory"];
                if m.is_null() {
                    continue;
                }
                let fraction = num(&m["fraction"]);
                let dot = (prefs.memory_style != "percent")
                    .then(|| m["pressure"].as_str().unwrap_or("unknown").to_string());
                if bars {
                    usage_block(&mut out, "memory", "RAM", fraction, dot);
                    continue;
                }
                let dot_only = prefs.memory_style == "dot";
                let lines = if dot_only {
                    vec![]
                } else {
                    vec![fraction.map_or("--%".into(), pct)]
                };
                let templates = if dot_only { vec![] } else { vec![full.clone()] };
                let mut b = block("memory", Some("RAM".into()), lines, templates);
                b.dot = dot;
                out.push(b);
            }
            "battery" => {
                let b = &v["battery"];
                let Some(charge) = num(&b["charge"]).filter(|_| b["present"] == true) else {
                    continue;
                };
                let state = b["state"].as_str().unwrap_or("unknown");
                let mut x = block("battery", None, vec![pct(charge)], vec![full.clone()]);
                x.icon = Some(battery_icon(
                    (charge * 100.0).round() as u32,
                    state == "charging" || state == "external",
                ));
                out.push(x);
            }
            "battery-time" => {
                let b = &v["battery"];
                if b["present"] != true || b["state"] != "battery" {
                    continue;
                }
                let calculating = b["calculating"] == true;
                let text = match (num(&b["time_to_empty"]), calculating) {
                    (_, true) => "…".to_string(),
                    (Some(t), false) => format::remaining(t, loc),
                    (None, false) => continue,
                };
                out.push(block(
                    id,
                    Some("BAT".into()),
                    vec![text],
                    vec![format::remaining(f64::from(99 * 3600 + 59 * 60), loc)],
                ));
            }
            "battery-temperature" => {
                let b = &v["battery"];
                if let Some(t) = num(&b["temperature"]).filter(|_| b["present"] == true) {
                    out.push(block(
                        id,
                        Some(format!("BAT{t_unit}")),
                        vec![temp(t)],
                        vec!["999°".into()],
                    ));
                }
            }
            "peripheral-battery" => {
                let list = v["peripherals"].as_array().cloned().unwrap_or_default();
                let Some(low) = list
                    .iter()
                    .min_by_key(|p| p["percent"].as_u64().unwrap_or(u64::MAX))
                else {
                    continue;
                };
                let others = (list.len() - 1).min(9);
                let p = low["percent"].as_f64().unwrap_or(0.0) / 100.0;
                let text = if others > 0 {
                    format!("{}+{others}", pct(p))
                } else {
                    pct(p)
                };
                let label = short_kind(low["kind"].as_str().unwrap_or_default());
                out.push(block(
                    id,
                    Some(label.into()),
                    vec![text],
                    vec![format!("{full}+9")],
                ));
            }
            "network" => {
                let n = &v["network"];
                let (Some(down), Some(up)) = (num(&n["down"]), num(&n["up"])) else {
                    continue;
                };
                let d = format!("↓{}", format::compact_speed(down, speed, loc));
                let u = format!("↑{}", format::compact_speed(up, speed, loc));
                let (lines, templates) = if prefs.upload_first {
                    (vec![u, d], vec!["↑0000K".into(), "↓0000K".into()])
                } else {
                    (vec![d, u], vec!["↓0000K".into(), "↑0000K".into()])
                };
                out.push(block(id, None, lines, templates));
            }
            "disk-usage" => {
                let d = &v["disk"];
                let Some(fraction) = num(&d["used_fraction"]) else {
                    continue;
                };
                if prefs.disk_style == "percent" {
                    usage_block(&mut out, id, "DSK", Some(fraction), None);
                } else {
                    let key = if prefs.disk_style == "free" {
                        "available"
                    } else {
                        "used"
                    };
                    if let Some(bytes) = num(&d[key]) {
                        out.push(block(
                            id,
                            Some("DSK".into()),
                            vec![format::disk_size(bytes, false, loc)],
                            vec!["1000 GB".into()],
                        ));
                    }
                }
            }
            "disk-activity" => {
                let d = &v["disk"];
                let (Some(r), Some(w)) = (num(&d["read"]), num(&d["write"])) else {
                    continue;
                };
                out.push(block(
                    id,
                    None,
                    vec![
                        format!("R{}", format::compact_rate(r, loc)),
                        format!("W{}", format::compact_rate(w, loc)),
                    ],
                    vec!["R0000K".into(), "W0000K".into()],
                ));
            }
            "connected-devices" => {
                if let Some(c) = num(&v["usb"]["count"]) {
                    out.push(block(
                        id,
                        Some("USB".into()),
                        vec![format!("{}", c as u64)],
                        vec!["99".into()],
                    ));
                }
            }
            "power" => {
                if let Some(w) = num(&v["power"]["watts"]) {
                    out.push(block(
                        id,
                        Some("PWR".into()),
                        vec![format::compact_watts(w)],
                        vec!["99W".into()],
                    ));
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Numbers as f64, so `31` from JS equals `31.0` from Rust.
    fn norm(v: &Value) -> Value {
        match v {
            Value::Number(n) => json!(n.as_f64().unwrap()),
            Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
            Value::Object(o) => {
                Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect())
            }
            other => other.clone(),
        }
    }

    #[test]
    fn shared_vectors() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/monitor-readouts.json"
        );
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in doc["cases"].as_array().unwrap() {
            let prefs: ReadoutPrefs = serde_json::from_value(case["prefs"].clone()).unwrap();
            let states: BTreeMap<String, Value> =
                serde_json::from_value(case["states"].clone()).unwrap();
            let values = readout_values(&states, &prefs);
            assert_eq!(
                norm(&values),
                norm(&case["values"]),
                "values of {}",
                case["name"]
            );
            let loc = locale(&doc["locales"][case["loc"].as_str().unwrap()]);
            let blocks: Vec<Block> = serde_json::from_value(case["blocks"].clone()).unwrap();
            assert_eq!(
                readout_blocks(&prefs, &values, &loc),
                blocks,
                "blocks of {}",
                case["name"]
            );
        }
    }

    #[test]
    fn levels_quantizing_and_icons() {
        assert_eq!(bar_level(0.69, 70, 90), "normal");
        assert_eq!(bar_level(0.70, 70, 90), "elevated");
        assert_eq!(bar_level(0.95, 70, 90), "critical");
        assert_eq!(quantize(Some(0.5)), Some(9));
        assert_eq!(quantize(None), None);
        assert_eq!(
            battery_icon(100, true),
            "battery-level-100-charged-symbolic"
        );
        assert_eq!(battery_icon(42, false), "battery-level-50-symbolic");
        assert_eq!(battery_icon(5, true), "battery-level-0-charging-symbolic");
    }

    #[test]
    fn prefs_come_from_monitor_prefs() {
        let p = ReadoutPrefs::from_prefs(&MonitorPrefs::default());
        assert_eq!(
            (p.appearance.as_str(), p.medium, p.high, p.combine),
            ("values", 70, 90, true)
        );
    }
}
