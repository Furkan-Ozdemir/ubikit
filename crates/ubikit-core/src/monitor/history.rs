// SPDX-License-Identifier: GPL-3.0-or-later
//! 120-sample graph history (§4.3). Only fresh samples are pushed; each
//! family counts pushes in `seq` and remembers the values of the last push
//! (`point`) so clients can append without fetching the whole history.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Map, Value};

use super::{round1, round3, Family};

pub const HISTORY_LEN: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Series {
    Cpu,
    Gpu,
    Memory,
    MemoryApp,
    NetDown,
    NetUp,
    DiskRead,
    DiskWrite,
    Power,
    Battery,
}

impl Series {
    pub const ALL: [Series; 10] = [
        Series::Cpu,
        Series::Gpu,
        Series::Memory,
        Series::MemoryApp,
        Series::NetDown,
        Series::NetUp,
        Series::DiskRead,
        Series::DiskWrite,
        Series::Power,
        Series::Battery,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Series::Cpu => "cpu",
            Series::Gpu => "gpu",
            Series::Memory => "memory",
            Series::MemoryApp => "memory_app",
            Series::NetDown => "net_down",
            Series::NetUp => "net_up",
            Series::DiskRead => "disk_read",
            Series::DiskWrite => "disk_write",
            Series::Power => "power",
            Series::Battery => "battery",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Series::Cpu => Family::Cpu,
            Series::Gpu => Family::Gpu,
            Series::Memory | Series::MemoryApp => Family::Memory,
            Series::NetDown | Series::NetUp => Family::Network,
            Series::DiskRead | Series::DiskWrite => Family::Disk,
            Series::Power | Series::Battery => Family::Power,
        }
    }

    /// §7 rounding: fractions 3 decimals, watts 1, byte rates whole.
    pub fn round(self, v: f64) -> f64 {
        match self {
            Series::Cpu | Series::Gpu | Series::Memory | Series::MemoryApp | Series::Battery => {
                round3(v.clamp(0.0, 1.0))
            }
            Series::Power => round1(v.max(0.0)),
            _ => v.max(0.0).round(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ring {
    values: VecDeque<f64>,
}

impl Ring {
    pub fn push(&mut self, v: f64) {
        if self.values.len() == HISTORY_LEN {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    /// Oldest first.
    pub fn values(&self) -> Vec<f64> {
        self.values.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct HistorySet {
    rings: BTreeMap<Series, Ring>,
    seq: BTreeMap<Family, u64>,
    point: BTreeMap<Family, BTreeMap<Series, f64>>,
}

impl HistorySet {
    /// Pushes fresh samples; non-finite values are skipped. Every family that
    /// received one gets `seq + 1` and a new `point`.
    pub fn push(&mut self, samples: &[(Series, f64)]) {
        let mut points: BTreeMap<Family, BTreeMap<Series, f64>> = BTreeMap::new();
        for (series, v) in samples.iter().filter(|(_, v)| v.is_finite()) {
            let v = series.round(*v);
            self.rings.entry(*series).or_default().push(v);
            points
                .entry(series.family())
                .or_default()
                .insert(*series, v);
        }
        for (family, point) in points {
            *self.seq.entry(family).or_insert(0) += 1;
            self.point.insert(family, point);
        }
    }

    pub fn seq(&self, f: Family) -> u64 {
        self.seq.get(&f).copied().unwrap_or(0)
    }

    pub fn len(&self, s: Series) -> usize {
        self.rings.get(&s).map_or(0, Ring::len)
    }

    /// `{"cpu": 0.231}`: the values pushed at the current `seq`.
    pub fn point_json(&self, f: Family) -> Value {
        let map: Map<String, Value> = self
            .point
            .get(&f)
            .into_iter()
            .flatten()
            .map(|(s, v)| (s.as_str().to_string(), Value::from(*v)))
            .collect();
        Value::Object(map)
    }

    /// `{"cpu": [..]}`, oldest first, every series of the family.
    pub fn series_json(&self, f: Family) -> Value {
        let map: Map<String, Value> = Series::ALL
            .into_iter()
            .filter(|s| s.family() == f)
            .map(|s| {
                let values = self.rings.get(&s).map(Ring::values).unwrap_or_default();
                let values: Vec<Value> = values.into_iter().map(Value::from).collect();
                (s.as_str().to_string(), Value::Array(values))
            })
            .collect();
        Value::Object(map)
    }

    /// The feature stopped: its rings and point go; `seq` keeps counting so
    /// clients notice the gap and refetch.
    pub fn clear(&mut self, f: Family) {
        self.rings.retain(|s, _| s.family() != f);
        self.point.remove(&f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ring_keeps_the_newest_120() {
        let mut r = Ring::default();
        for i in 0..130 {
            r.push(f64::from(i));
        }
        let v = r.values();
        assert_eq!(v.len(), 120);
        assert_eq!(v[0], 10.0);
        assert_eq!(v[119], 129.0);
    }

    #[test]
    fn seq_and_point_follow_pushes_per_family() {
        let mut h = HistorySet::default();
        h.push(&[(Series::Cpu, 0.23149), (Series::NetDown, 1234.6)]);
        assert_eq!(h.seq(Family::Cpu), 1);
        assert_eq!(h.seq(Family::Network), 1);
        assert_eq!(h.seq(Family::Gpu), 0);
        assert_eq!(h.point_json(Family::Cpu), json!({"cpu": 0.231}));
        assert_eq!(h.point_json(Family::Network), json!({"net_down": 1235.0}));
        h.push(&[(Series::Memory, 0.5), (Series::MemoryApp, 0.25)]);
        assert_eq!(h.seq(Family::Cpu), 1);
        assert_eq!(
            h.point_json(Family::Memory),
            json!({"memory": 0.5, "memory_app": 0.25})
        );
        h.push(&[(Series::Cpu, f64::NAN)]);
        assert_eq!(h.seq(Family::Cpu), 1);
    }

    #[test]
    fn series_json_lists_every_series_of_the_family() {
        let mut h = HistorySet::default();
        h.push(&[(Series::DiskRead, 10.0)]);
        h.push(&[(Series::DiskRead, 20.0), (Series::DiskWrite, 5.0)]);
        assert_eq!(
            h.series_json(Family::Disk),
            json!({"disk_read": [10.0, 20.0], "disk_write": [5.0]})
        );
        h.clear(Family::Disk);
        assert_eq!(
            h.series_json(Family::Disk),
            json!({"disk_read": [], "disk_write": []})
        );
        assert_eq!(h.seq(Family::Disk), 2);
        assert_eq!(h.point_json(Family::Disk), json!({}));
    }
}
