// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory figures from /proc/meminfo and pressure from PSI (§4.8, D16, D18).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemInfo {
    pub total: u64,
    pub available: Option<u64>,
    pub free: u64,
    pub anon: u64,
    pub cached: u64,
    pub buffers: u64,
    pub sreclaimable: u64,
    pub shmem: u64,
    pub swap_total: u64,
    pub swap_free: u64,
    pub zswap: Option<u64>,
}

impl MemInfo {
    /// `MemAvailable`, or the old-kernel estimate.
    pub fn effective_available(&self) -> u64 {
        self.available.unwrap_or_else(|| {
            (self.free + self.cached + self.buffers + self.sreclaimable).saturating_sub(self.shmem)
        })
    }
}

/// Values are bytes (`kB` × 1024). `None` without `MemTotal`.
pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let mut v: BTreeMap<&str, u64> = BTreeMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(Ok(n)) = parts.next().map(str::parse::<u64>) else {
            continue;
        };
        let bytes = if parts.next() == Some("kB") {
            n * 1024
        } else {
            n
        };
        v.insert(key.trim(), bytes);
    }
    let get = |k: &str| v.get(k).copied().unwrap_or(0);
    Some(MemInfo {
        total: *v.get("MemTotal")?,
        available: v.get("MemAvailable").copied(),
        free: get("MemFree"),
        anon: get("AnonPages"),
        cached: get("Cached"),
        buffers: get("Buffers"),
        sreclaimable: get("SReclaimable"),
        shmem: get("Shmem"),
        swap_total: get("SwapTotal"),
        swap_free: get("SwapFree"),
        zswap: v.get("Zswap").copied(),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryView {
    pub total: u64,
    /// `MemTotal − MemAvailable` (as `free` and GNOME show it).
    pub used: u64,
    /// `AnonPages`, never above `used`.
    pub app: u64,
    /// `Cached + Buffers + SReclaimable − Shmem`, never negative.
    pub cached: u64,
    /// zram plus enabled zswap; `None` when neither exists.
    pub compressed: Option<u64>,
    /// `None` without swap.
    pub swap_used: Option<u64>,
    pub swap_total: Option<u64>,
}

pub fn memory_view(m: &MemInfo, zram: Option<u64>, zswap_enabled: bool) -> MemoryView {
    let used = m.total.saturating_sub(m.effective_available()).min(m.total);
    let zswap = if zswap_enabled { m.zswap } else { None };
    let compressed = match (zram, zswap) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    };
    let has_swap = m.swap_total > 0;
    MemoryView {
        total: m.total,
        used,
        app: m.anon.min(used),
        cached: (m.cached + m.buffers + m.sreclaimable).saturating_sub(m.shmem),
        compressed,
        swap_used: has_swap.then(|| m.swap_total.saturating_sub(m.swap_free)),
        swap_total: has_swap.then_some(m.swap_total),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Psi {
    pub some_avg10: f64,
    pub full_avg10: Option<f64>,
}

pub fn parse_psi(text: &str) -> Option<Psi> {
    let avg10 = |prefix: &str| {
        text.lines()
            .find(|l| l.starts_with(prefix))?
            .split_whitespace()
            .find_map(|f| f.strip_prefix("avg10="))?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    };
    Some(Psi {
        some_avg10: avg10("some ")?,
        full_avg10: avg10("full "),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    Normal,
    Caution,
    Critical,
}

impl Pressure {
    pub fn as_str(self) -> &'static str {
        match self {
            Pressure::Normal => "normal",
            Pressure::Caution => "caution",
            Pressure::Critical => "critical",
        }
    }
}

/// PSI: critical some ≥ 40 or full ≥ 10, caution some ≥ 10 or full ≥ 1.
/// Without PSI: available below 2 % critical, below 5 % caution.
pub fn pressure_level(psi: Option<&Psi>, mem: Option<&MemInfo>) -> Option<Pressure> {
    if let Some(p) = psi {
        let full = p.full_avg10.unwrap_or(0.0);
        return Some(if p.some_avg10 >= 40.0 || full >= 10.0 {
            Pressure::Critical
        } else if p.some_avg10 >= 10.0 || full >= 1.0 {
            Pressure::Caution
        } else {
            Pressure::Normal
        });
    }
    let m = mem.filter(|m| m.total > 0)?;
    let share = m.effective_available() as f64 / m.total as f64;
    Some(if share < 0.02 {
        Pressure::Critical
    } else if share < 0.05 {
        Pressure::Caution
    } else {
        Pressure::Normal
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:       16213997 kB\nMemFree:         1048576 kB\n\
MemAvailable:    7326281 kB\nBuffers:          400000 kB\nCached:          4000000 kB\n\
SwapCached:        10000 kB\nAnonPages:       6017580 kB\nShmem:            600000 kB\n\
SReclaimable:     118306 kB\nSwapTotal:       4194300 kB\nSwapFree:        2411700 kB\n\
Zswap:                 0 kB\nZswapped:              0 kB\nHugePages_Total:       0\n";

    const PSI: &str = "some avg10=0.00 avg60=0.00 avg300=0.02 total=6424463\n\
full avg10=0.00 avg60=0.00 avg300=0.01 total=4817219\n";

    #[test]
    fn meminfo_formulas() {
        let m = parse_meminfo(MEMINFO).unwrap();
        assert_eq!(m.total, 16213997 * 1024);
        let v = memory_view(&m, None, false);
        assert_eq!(v.used, (16213997 - 7326281) * 1024);
        assert_eq!(v.app, 6017580 * 1024);
        assert_eq!(v.cached, (4000000 + 400000 + 118306 - 600000) * 1024);
        assert_eq!(v.compressed, None); // no zram, zswap off
        assert_eq!(v.swap_used, Some((4194300 - 2411700) * 1024));
        assert_eq!(memory_view(&m, Some(5), true).compressed, Some(5));
        assert_eq!(memory_view(&m, None, true).compressed, Some(0));
    }

    #[test]
    fn edge_cases_stay_in_range() {
        let m = MemInfo {
            total: 100,
            available: Some(10),
            anon: 500,
            shmem: 9999,
            ..Default::default()
        };
        let v = memory_view(&m, None, false);
        assert_eq!((v.used, v.app, v.cached), (90, 90, 0));
        assert_eq!(v.swap_used, None);
        let old = MemInfo {
            total: 100,
            free: 10,
            cached: 30,
            shmem: 5,
            ..Default::default()
        };
        assert_eq!(old.effective_available(), 35);
        assert!(parse_meminfo("MemFree: 1 kB\n").is_none());
    }

    #[test]
    fn psi_levels() {
        let p = parse_psi(PSI).unwrap();
        assert_eq!(pressure_level(Some(&p), None), Some(Pressure::Normal));
        let lvl = |some, full| {
            pressure_level(
                Some(&Psi {
                    some_avg10: some,
                    full_avg10: Some(full),
                }),
                None,
            )
        };
        assert_eq!(lvl(10.0, 0.0), Some(Pressure::Caution));
        assert_eq!(lvl(0.0, 1.0), Some(Pressure::Caution));
        assert_eq!(lvl(40.0, 0.0), Some(Pressure::Critical));
        assert_eq!(lvl(0.0, 10.0), Some(Pressure::Critical));
    }

    #[test]
    fn fallback_without_psi() {
        let m = |avail| MemInfo {
            total: 1000,
            available: Some(avail),
            ..Default::default()
        };
        assert_eq!(pressure_level(None, Some(&m(10))), Some(Pressure::Critical));
        assert_eq!(pressure_level(None, Some(&m(40))), Some(Pressure::Caution));
        assert_eq!(pressure_level(None, Some(&m(500))), Some(Pressure::Normal));
        assert_eq!(pressure_level(None, None), None);
    }
}
