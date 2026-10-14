// SPDX-License-Identifier: GPL-3.0-or-later
//! CPU usage from /proc/stat, core topology and uptime (§4.5). Busy is
//! user+nice+system+irq+softirq+steal; iowait counts as idle (D13).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

/// user, nice, system, idle, iowait, irq, softirq, steal.
pub type Ticks = [u64; 8];

pub const CPU_MAX_GAP: Duration = Duration::from_millis(12_500);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuTimes {
    pub total: Ticks,
    pub cores: Vec<Ticks>,
}

/// `cpu` and `cpuN` lines; missing trailing fields (old kernels) read as 0.
pub fn parse_proc_stat(text: &str) -> Option<CpuTimes> {
    let mut total = None;
    let mut cores = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(name) = fields.next() else { continue };
        let Some(index) = name.strip_prefix("cpu") else {
            continue;
        };
        let mut t = [0u64; 8];
        for slot in t.iter_mut() {
            *slot = match fields.next() {
                Some(v) => v.parse().ok()?,
                None => 0,
            };
        }
        if index.is_empty() {
            total = Some(t);
        } else if index.parse::<usize>().is_ok() {
            cores.push(t);
        }
    }
    Some(CpuTimes {
        total: total?,
        cores,
    })
}

pub fn busy(t: &Ticks) -> u64 {
    t[0] + t[1] + t[2] + t[5] + t[6] + t[7]
}

fn idle(t: &Ticks) -> u64 {
    t[3] + t[4]
}

/// Counter difference that survives a 32-bit wrap.
fn delta(prev: u64, cur: u64) -> u64 {
    if cur >= prev {
        cur - prev
    } else {
        u64::from((cur as u32).wrapping_sub(prev as u32))
    }
}

/// Busy share between two samples; `None` when nothing was counted.
pub fn usage(prev: &Ticks, cur: &Ticks) -> Option<f64> {
    let b = delta(busy(prev), busy(cur));
    let total = b + delta(idle(prev), idle(cur));
    (total > 0).then(|| (b as f64 / total as f64).clamp(0.0, 1.0))
}

/// Per core; a core whose counters did not move is `None`, not 0.
pub fn core_usage(prev: &[Ticks], cur: &[Ticks]) -> Vec<Option<f64>> {
    cur.iter()
        .enumerate()
        .map(|(i, c)| prev.get(i).and_then(|p| usage(p, c)))
        .collect()
}

/// The first sample is only a baseline; more than 12.5 s since the last
/// one (sleep, or CPU not needed) gives no value and a new baseline.
#[derive(Clone, Debug, Default)]
pub struct CpuMeter {
    prev: Option<(Ticks, Mono)>,
}

impl CpuMeter {
    pub fn update(&mut self, cur: Ticks, now: Mono) -> Option<f64> {
        let out = match self.prev {
            Some((p, at)) if now.saturating_sub(at) <= CPU_MAX_GAP => usage(&p, &cur),
            _ => None,
        };
        self.prev = Some((cur, now));
        out
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Debug, Default)]
pub struct CoreMeter {
    prev: Option<(Vec<Ticks>, Mono)>,
}

impl CoreMeter {
    pub fn update(&mut self, cur: Vec<Ticks>, now: Mono) -> Option<Vec<Option<f64>>> {
        let out = match &self.prev {
            Some((p, at)) if now.saturating_sub(*at) <= CPU_MAX_GAP && p.len() == cur.len() => {
                Some(core_usage(p, &cur))
            }
            _ => None,
        };
        self.prev = Some((cur, now));
        out
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Cpu,
    Performance,
    Efficiency,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CoreGroup {
    pub kind: GroupKind,
    pub count: usize,
    /// Logical CPU indexes, ascending.
    pub cores: Vec<usize>,
    /// Width weight of the group's bars (1.25 performance, 1.0 otherwise).
    pub weight: f32,
}

/// `0-7,16` → [0..=7, 16]; `None` when malformed.
pub fn parse_cpu_list(s: &str) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
                if a > b {
                    return None;
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().ok()?),
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

/// Intel hybrid (`/sys/devices/cpu_core/cpus` + `cpu_atom/cpus`) gives
/// Performance and Efficiency groups when the two lists exactly cover the
/// cores in /proc/stat; anything else is one "CPU" group.
pub fn topology_groups(
    ncores: usize,
    core_list: Option<&str>,
    atom_list: Option<&str>,
) -> Vec<CoreGroup> {
    let single = || {
        vec![CoreGroup {
            kind: GroupKind::Cpu,
            count: ncores,
            cores: (0..ncores).collect(),
            weight: 1.0,
        }]
    };
    let (Some(p), Some(e)) = (
        core_list.and_then(parse_cpu_list),
        atom_list.and_then(parse_cpu_list),
    ) else {
        return single();
    };
    let mut all: Vec<usize> = p.iter().chain(e.iter()).copied().collect();
    all.sort_unstable();
    if p.is_empty() || e.is_empty() || all != (0..ncores).collect::<Vec<_>>() {
        return single();
    }
    vec![
        CoreGroup {
            kind: GroupKind::Performance,
            count: p.len(),
            cores: p,
            weight: 1.25,
        },
        CoreGroup {
            kind: GroupKind::Efficiency,
            count: e.len(),
            cores: e,
            weight: 1.0,
        },
    ]
}

/// First field of /proc/uptime, seconds (includes suspend).
pub fn parse_uptime(text: &str) -> Option<f64> {
    text.split_whitespace()
        .next()?
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  1347750 932 409475 4163509 56295 0 5262 0 246124 0\n\
cpu0 112000 80 34000 347000 4700 0 3000 0 20000 0\n\
cpu1 112100 70 34100 346900 4690 0 200 0 20100 0\n\
intr 123 0 0\nctxt 456\n";

    fn t(s: f64) -> Mono {
        Duration::from_secs_f64(s)
    }

    #[test]
    fn parses_the_total_and_core_lines() {
        let c = parse_proc_stat(STAT).unwrap();
        assert_eq!(c.total, [1347750, 932, 409475, 4163509, 56295, 0, 5262, 0]);
        assert_eq!(c.cores.len(), 2);
        assert_eq!(busy(&c.total), 1347750 + 932 + 409475 + 5262);
        assert!(parse_proc_stat("intr 1 2\n").is_none());
        let short = parse_proc_stat("cpu 1 2 3 4\n").unwrap();
        assert_eq!(short.total, [1, 2, 3, 4, 0, 0, 0, 0]);
    }

    #[test]
    fn iowait_counts_as_idle() {
        let a = [100, 0, 0, 100, 0, 0, 0, 0];
        let b = [150, 0, 0, 100, 50, 0, 0, 0];
        assert_eq!(usage(&a, &b), Some(0.5));
        assert_eq!(usage(&a, &a), None);
    }

    #[test]
    fn a_still_core_is_none_and_wraps_are_survived() {
        let prev = vec![
            [10, 0, 0, 10, 0, 0, 0, 0],
            [u32::MAX as u64 - 5, 0, 0, 10, 0, 0, 0, 0],
        ];
        let cur = vec![[10, 0, 0, 10, 0, 0, 0, 0], [4, 0, 0, 20, 0, 0, 0, 0]];
        let u = core_usage(&prev, &cur);
        assert_eq!(u[0], None);
        assert_eq!(u[1], Some(10.0 / 20.0));
    }

    #[test]
    fn meter_needs_a_baseline_and_drops_long_gaps() {
        let mut m = CpuMeter::default();
        let a = [100, 0, 0, 100, 0, 0, 0, 0];
        let b = [200, 0, 0, 100, 0, 0, 0, 0];
        let c = [300, 0, 0, 200, 0, 0, 0, 0];
        assert_eq!(m.update(a, t(0.0)), None);
        assert_eq!(m.update(b, t(2.0)), Some(1.0));
        // 60 s later: no value, only a new baseline (SystemMonitorCPUTests).
        assert_eq!(m.update(c, t(62.0)), None);
        assert_eq!(m.update([400, 0, 0, 200, 0, 0, 0, 0], t(64.0)), Some(1.0));
        let mut cores = CoreMeter::default();
        assert_eq!(cores.update(vec![a, a], t(0.0)), None);
        assert_eq!(
            cores.update(vec![b, a], t(1.0)),
            Some(vec![Some(1.0), None])
        );
    }

    #[test]
    fn topology_is_hybrid_only_when_the_lists_match() {
        let g = topology_groups(12, None, None);
        assert_eq!((g.len(), g[0].kind, g[0].count), (1, GroupKind::Cpu, 12));
        let h = topology_groups(20, Some("0-11"), Some("12-19"));
        assert_eq!(h[0].kind, GroupKind::Performance);
        assert_eq!((h[0].count, h[0].weight), (12, 1.25));
        assert_eq!((h[1].kind, h[1].count), (GroupKind::Efficiency, 8));
        // Lists that do not cover /proc/stat fall back to one group.
        assert_eq!(topology_groups(20, Some("0-11"), Some("12-17")).len(), 1);
        assert_eq!(parse_cpu_list("0-3,8"), Some(vec![0, 1, 2, 3, 8]));
        assert_eq!(parse_cpu_list("3-1"), None);
        assert_eq!(parse_uptime("5122.84 41635.13\n"), Some(5122.84));
    }
}
