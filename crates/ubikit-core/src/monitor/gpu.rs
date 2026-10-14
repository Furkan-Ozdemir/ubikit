// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU usage sources (§4.7): amdgpu's busy percent, the NVIDIA driver's
//! nvidia-smi stream, or DRM fdinfo engine time (or GPU cycles) of the user's
//! own clients.
//! nouveau reports nothing (fdinfo has no drm-* keys on this machine).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuInfo {
    /// `0000:00:02.0`.
    pub pci: String,
    /// `card1`.
    pub card: String,
    pub driver: String,
    /// `ID_MODEL_FROM_DATABASE` from udev.
    pub name: Option<String>,
    /// A missing `boot_vga` file reads as false.
    pub boot_vga: bool,
    /// `power/runtime_status` is `suspended`.
    pub asleep: bool,
    /// amdgpu `gpu_busy_percent`, 0–100.
    pub amd_busy: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageSource {
    Amdgpu,
    NvidiaSmi,
    Fdinfo,
}

impl UsageSource {
    pub fn as_str(self) -> &'static str {
        match self {
            UsageSource::Amdgpu => "amdgpu",
            UsageSource::NvidiaSmi => "nvidia_smi",
            UsageSource::Fdinfo => "fdinfo",
        }
    }
}

/// Drivers known to publish `drm-engine-*` (or, for xe, `drm-cycles-*` with
/// `drm-total-cycles-*`) in fdinfo.
pub const FDINFO_DRIVERS: &[&str] = &[
    "i915", "xe", "msm", "panfrost", "panthor", "v3d", "etnaviv", "lima", "asahi", "powervr",
];

pub fn usage_source(driver: &str, nvidia_available: bool) -> Option<UsageSource> {
    match driver {
        "amdgpu" => Some(UsageSource::Amdgpu),
        "nvidia" if nvidia_available => Some(UsageSource::NvidiaSmi),
        d if FDINFO_DRIVERS.contains(&d) => Some(UsageSource::Fdinfo),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrmClientSample {
    pub pid: u32,
    pub pdev: String,
    pub client_id: u64,
    /// Engine class → busy nanoseconds.
    pub engines: BTreeMap<String, u64>,
    /// Engine class → capacity (missing = 1).
    pub capacity: BTreeMap<String, u32>,
    /// Engine class → busy GPU cycles (`drm-cycles-*`, e.g. xe).
    pub cycles: BTreeMap<String, u64>,
    /// Engine class → GPU timestamp in the same unit
    /// (`drm-total-cycles-*`); with `cycles` it replaces `engines`.
    pub total_cycles: BTreeMap<String, u64>,
}

/// One `/proc/<pid>/fdinfo/<fd>` of a DRM fd; `None` without `drm-pdev` and
/// `drm-client-id` (e.g. nouveau).
pub fn parse_fdinfo(pid: u32, text: &str) -> Option<DrmClientSample> {
    let mut s = DrmClientSample {
        pid,
        ..Default::default()
    };
    let (mut pdev, mut client) = (None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "drm-pdev" => pdev = Some(value.to_string()),
            "drm-client-id" => client = value.parse().ok(),
            k => {
                if let Some(class) = k.strip_prefix("drm-total-cycles-") {
                    if let Ok(c) = value.parse() {
                        s.total_cycles.insert(class.to_string(), c);
                    }
                } else if let Some(class) = k.strip_prefix("drm-cycles-") {
                    if let Ok(c) = value.parse() {
                        s.cycles.insert(class.to_string(), c);
                    }
                } else if let Some(class) = k.strip_prefix("drm-engine-capacity-") {
                    if let Ok(c) = value.parse() {
                        s.capacity.insert(class.to_string(), c);
                    }
                } else if let Some(class) = k.strip_prefix("drm-engine-") {
                    if let Some(ns) = value
                        .strip_suffix(" ns")
                        .and_then(|n| n.trim().parse().ok())
                    {
                        s.engines.insert(class.to_string(), ns);
                    }
                }
            }
        }
    }
    s.pdev = pdev?;
    s.client_id = client?;
    Some(s)
}

/// Busy share of the GPU clock from `drm-cycles-*` / `drm-total-cycles-*`
/// (xe); `None` when either scan lacks the pair. A stalled timestamp is idle.
fn cycle_fraction(cur: &DrmClientSample, prev: &DrmClientSample, class: &str) -> Option<f64> {
    let pair = |s: &DrmClientSample| Some((*s.cycles.get(class)?, *s.total_cycles.get(class)?));
    let ((busy, total), (busy0, total0)) = (pair(cur)?, pair(prev)?);
    let span = total.saturating_sub(total0);
    Some(if span == 0 {
        0.0
    } else {
        busy.saturating_sub(busy0) as f64 / span as f64
    })
}

/// Busy share of wall time from `drm-engine-*` nanoseconds.
fn ns_fraction(
    cur: &DrmClientSample,
    prev: &DrmClientSample,
    class: &str,
    dt_ns: f64,
) -> Option<f64> {
    let ns = *cur.engines.get(class)?;
    let before = prev.engines.get(class).copied().unwrap_or(ns);
    Some(ns.saturating_sub(before) as f64 / dt_ns)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FdinfoUsage {
    /// PCI address → busiest engine class, 0..1.
    pub per_gpu: BTreeMap<String, f64>,
    /// pid → percent of one GPU (busiest class of its clients), summed per pid.
    pub per_pid: BTreeMap<u32, f64>,
}

type ClientKey = (String, u64);

/// Engine time deltas between two scans. Several fds of one client share a
/// `(pdev, client-id)` and count once.
#[derive(Clone, Debug, Default)]
pub struct FdinfoMeter {
    prev: Option<(BTreeMap<ClientKey, DrmClientSample>, Mono)>,
}

impl FdinfoMeter {
    pub fn update(
        &mut self,
        samples: &[DrmClientSample],
        now: Mono,
        max_gap: Duration,
    ) -> Option<FdinfoUsage> {
        let mut cur: BTreeMap<ClientKey, DrmClientSample> = BTreeMap::new();
        for s in samples {
            cur.entry((s.pdev.clone(), s.client_id))
                .or_insert_with(|| s.clone());
        }
        let prev = self.prev.replace((cur, now));
        let (prev, at) = prev?;
        let dt = now.saturating_sub(at);
        if dt.is_zero() || dt > max_gap {
            return None;
        }
        let dt_ns = dt.as_nanos() as f64;
        let (cur, _) = self.prev.as_ref().expect("just stored");
        let mut class_busy: BTreeMap<(String, String), f64> = BTreeMap::new();
        let mut usage = FdinfoUsage::default();
        for (key, c) in cur {
            usage.per_gpu.entry(c.pdev.clone()).or_insert(0.0);
            let Some(p) = prev.get(key) else { continue };
            let mut client_max: f64 = 0.0;
            let classes: BTreeSet<&String> =
                c.engines.keys().chain(c.total_cycles.keys()).collect();
            for class in classes {
                let cap = f64::from(c.capacity.get(class).copied().unwrap_or(1).max(1));
                let Some(fraction) =
                    cycle_fraction(c, p, class).or_else(|| ns_fraction(c, p, class, dt_ns))
                else {
                    continue;
                };
                let busy = fraction / cap;
                *class_busy
                    .entry((c.pdev.clone(), class.clone()))
                    .or_insert(0.0) += busy;
                client_max = client_max.max(busy);
            }
            *usage.per_pid.entry(c.pid).or_insert(0.0) += (client_max * 100.0).min(100.0);
        }
        for ((pdev, _), busy) in class_busy {
            let slot = usage.per_gpu.entry(pdev).or_insert(0.0);
            *slot = slot.max(busy.clamp(0.0, 1.0));
        }
        Some(usage)
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NvidiaReading {
    pub pci: String,
    /// 0..1.
    pub usage: Option<f64>,
    pub temperature: Option<f64>,
}

/// `00000000:01:00.0` → `0000:01:00.0`, lower case.
pub fn normalize_pci(bus_id: &str) -> String {
    let id = bus_id.trim().to_ascii_lowercase();
    match id.split_once(':') {
        Some((domain, rest)) if domain.len() > 4 => {
            format!("{}:{rest}", &domain[domain.len() - 4..])
        }
        _ => id,
    }
}

/// One line of `nvidia-smi --query-gpu=pci.bus_id,utilization.gpu,temperature.gpu
/// --format=csv,noheader,nounits`.
pub fn parse_nvidia_csv(line: &str) -> Option<NvidiaReading> {
    let mut f = line.split(',').map(str::trim);
    let pci = normalize_pci(f.next().filter(|s| !s.is_empty())?);
    let usage = f
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|v| (v / 100.0).clamp(0.0, 1.0));
    let temperature = f.next().and_then(|v| v.parse::<f64>().ok());
    Some(NvidiaReading {
        pci,
        usage,
        temperature,
    })
}

/// Primary: the boot VGA device if it has a usage source, else the first
/// GPU that has one (D15).
pub fn primary_gpu(gpus: &[GpuInfo], has_source: impl Fn(&GpuInfo) -> bool) -> Option<usize> {
    gpus.iter()
        .position(|g| g.boot_vga && has_source(g))
        .or_else(|| gpus.iter().position(&has_source))
}

pub fn display_name(g: &GpuInfo) -> String {
    g.name
        .clone()
        .unwrap_or_else(|| format!("GPU ({})", g.driver))
}

/// One entry of `monitor_gpu.gpus` (§7.2).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GpuView {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub primary: bool,
    pub usage: Option<f64>,
    pub usage_source: Option<UsageSource>,
    pub temperature: Option<f64>,
    pub asleep: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELL_FD: &str = "pos:\t0\nflags:\t02100002\nmnt_id:\t26\nino:\t1027\n\
drm-driver:\ti915\ndrm-client-id:\t19\ndrm-pdev:\t0000:00:02.0\n\
drm-total-system0:\t404224 KiB\ndrm-shared-system0:\t148 MiB\n\
drm-engine-render:\t52830104170 ns\ndrm-engine-copy:\t0 ns\n\
drm-engine-video:\t0 ns\ndrm-engine-video-enhance:\t0 ns\n";

    fn ms(v: u64) -> Mono {
        Duration::from_millis(v)
    }

    fn client(pid: u32, id: u64, render_ns: u64) -> DrmClientSample {
        DrmClientSample {
            pid,
            pdev: "0000:00:02.0".into(),
            client_id: id,
            engines: BTreeMap::from([("render".into(), render_ns), ("copy".into(), 0)]),
            ..Default::default()
        }
    }

    #[test]
    fn parses_i915_fdinfo_and_skips_nouveau() {
        let s = parse_fdinfo(2210, SHELL_FD).unwrap();
        assert_eq!(
            (s.pid, s.pdev.as_str(), s.client_id),
            (2210, "0000:00:02.0", 19)
        );
        assert_eq!(s.engines["render"], 52_830_104_170);
        assert_eq!(s.engines.len(), 4);
        assert!(s.capacity.is_empty());
        assert!(parse_fdinfo(1, "pos:\t0\nflags:\t02\nmnt_id:\t26\nino:\t9\n").is_none());
    }

    #[test]
    fn duplicate_fds_of_one_client_count_once() {
        let mut m = FdinfoMeter::default();
        let gap = Duration::from_secs(30);
        let first = [client(10, 19, 0), client(10, 19, 0), client(11, 20, 0)];
        assert_eq!(m.update(&first, ms(0), gap), None);
        // 250 ms of render in one second, seen through two fds of client 19.
        let second = [
            client(10, 19, 250_000_000),
            client(10, 19, 250_000_000),
            client(11, 20, 100_000_000),
        ];
        let u = m.update(&second, ms(1000), gap).unwrap();
        assert!((u.per_gpu["0000:00:02.0"] - 0.35).abs() < 1e-9);
        assert!((u.per_pid[&10] - 25.0).abs() < 1e-9);
        assert!((u.per_pid[&11] - 10.0).abs() < 1e-9);
    }

    #[test]
    fn capacity_divides_and_gaps_rebase() {
        let mut m = FdinfoMeter::default();
        let gap = Duration::from_secs(30);
        let mut a = client(1, 1, 0);
        a.capacity.insert("render".into(), 2);
        let mut b = client(1, 1, 1_000_000_000);
        b.capacity.insert("render".into(), 2);
        m.update(&[a.clone()], ms(0), gap);
        let u = m.update(&[b.clone()], ms(1000), gap).unwrap();
        assert!((u.per_gpu["0000:00:02.0"] - 0.5).abs() < 1e-9);
        assert_eq!(m.update(&[a], ms(60_000), gap), None);
    }

    /// Trimmed from the kernel's xe usage-stats example: busy and total GPU
    /// cycles per class, no `drm-engine-*` nanoseconds.
    const XE_FD: &str = "drm-driver:\txe\ndrm-client-id:\t3\ndrm-pdev:\t0000:03:00.0\n\
drm-total-gtt:\t192 KiB\n\
drm-cycles-rcs:\t28257900\ndrm-total-cycles-rcs:\t7655183225\n\
drm-cycles-vcs:\t0\ndrm-total-cycles-vcs:\t7655183225\ndrm-engine-capacity-vcs:\t2\n";

    fn xe_client(rcs: (u64, u64), vcs: (u64, u64)) -> DrmClientSample {
        DrmClientSample {
            pid: 7,
            pdev: "0000:03:00.0".into(),
            client_id: 3,
            cycles: BTreeMap::from([("rcs".into(), rcs.0), ("vcs".into(), vcs.0)]),
            total_cycles: BTreeMap::from([("rcs".into(), rcs.1), ("vcs".into(), vcs.1)]),
            capacity: BTreeMap::from([("vcs".into(), 2)]),
            ..Default::default()
        }
    }

    #[test]
    fn parses_xe_cycles() {
        let s = parse_fdinfo(7, XE_FD).unwrap();
        assert!(s.engines.is_empty());
        assert_eq!(s.cycles["rcs"], 28_257_900);
        assert_eq!(s.total_cycles["rcs"], 7_655_183_225);
        assert_eq!(s.total_cycles["vcs"], 7_655_183_225);
        assert_eq!(s.capacity["vcs"], 2);
        assert!(usage_source("xe", false) == Some(UsageSource::Fdinfo));
    }

    #[test]
    fn xe_usage_comes_from_cycle_deltas() {
        let mut m = FdinfoMeter::default();
        let gap = Duration::from_secs(30);
        m.update(&[xe_client((0, 1000), (0, 1000))], ms(0), gap);
        // rcs busy 250 of 1000 cycles; vcs 1000 of 1000 over two engines.
        let u = m
            .update(&[xe_client((250, 2000), (1000, 2000))], ms(1000), gap)
            .unwrap();
        assert!((u.per_gpu["0000:03:00.0"] - 0.5).abs() < 1e-9);
        assert!((u.per_pid[&7] - 50.0).abs() < 1e-9);
        // A stalled GPU timestamp reads as idle, not NaN.
        let u = m
            .update(&[xe_client((250, 2000), (1000, 2000))], ms(2000), gap)
            .unwrap();
        assert_eq!(u.per_gpu["0000:03:00.0"], 0.0);
        assert_eq!(u.per_pid[&7], 0.0);
    }

    #[test]
    fn cycles_win_over_ns_and_lone_cycles_are_ignored() {
        // Busy cycles without a total (panthor style) do not replace the ns.
        let mut m = FdinfoMeter::default();
        let gap = Duration::from_secs(30);
        let mut a = client(1, 1, 0);
        a.cycles.insert("render".into(), 0);
        let mut b = client(1, 1, 300_000_000);
        b.cycles.insert("render".into(), 999);
        m.update(&[a.clone()], ms(0), gap);
        let u = m.update(&[b.clone()], ms(1000), gap).unwrap();
        assert!((u.per_gpu["0000:00:02.0"] - 0.3).abs() < 1e-9);
        // With a total too, the cycle ratio is used instead of the ns.
        a.total_cycles.insert("render".into(), 0);
        b.total_cycles.insert("render".into(), 999 * 10);
        let mut m = FdinfoMeter::default();
        m.update(&[a], ms(0), gap);
        let u = m.update(&[b], ms(1000), gap).unwrap();
        assert!((u.per_gpu["0000:00:02.0"] - 0.1).abs() < 1e-9);
    }

    #[test]
    fn nvidia_csv_and_pci_ids() {
        let r = parse_nvidia_csv("00000000:01:00.0, 37, 54").unwrap();
        assert_eq!(r.pci, "0000:01:00.0");
        assert_eq!(r.usage, Some(0.37));
        assert_eq!(r.temperature, Some(54.0));
        let na = parse_nvidia_csv("00000000:01:00.0, [N/A], 40").unwrap();
        assert_eq!(na.usage, None);
        assert!(parse_nvidia_csv("").is_none());
    }

    #[test]
    fn sources_and_primary_selection() {
        assert_eq!(usage_source("i915", false), Some(UsageSource::Fdinfo));
        assert_eq!(usage_source("nouveau", true), None);
        assert_eq!(usage_source("nvidia", false), None);
        assert_eq!(usage_source("nvidia", true), Some(UsageSource::NvidiaSmi));
        let gpus = vec![
            GpuInfo {
                pci: "0000:00:02.0".into(),
                driver: "i915".into(),
                boot_vga: true,
                ..Default::default()
            },
            GpuInfo {
                pci: "0000:01:00.0".into(),
                driver: "nouveau".into(),
                ..Default::default()
            },
        ];
        let has = |g: &GpuInfo| usage_source(&g.driver, false).is_some();
        assert_eq!(primary_gpu(&gpus, has), Some(0));
        let reversed: Vec<_> = gpus.iter().rev().cloned().collect();
        assert_eq!(primary_gpu(&reversed, has), Some(1));
        assert_eq!(display_name(&gpus[1]), "GPU (nouveau)");
    }
}
